//! The hardened ZIP reader every importer shares.
//!
//! A pack archive is untrusted input taken straight out of a bug report, so
//! this reader assumes the archive is hostile and is written to be boring:
//!
//! * **Every entry name is validated before it becomes a path.** The rules live
//!   in [`crate::path`] and are shared with `ephervex-java`'s tar reader, so
//!   there is one definition of "safe relative path" in the workspace rather
//!   than one per archive format.
//! * **Launcher metadata is untouchable.** A pack entry named
//!   `.launcher/instance.json` is refused rather than sanitized, even though
//!   overrides are extracted into the *game* directory where it could do no
//!   harm today. The rule belongs to the extractor, not to the caller that
//!   happens to have chosen a safe destination (ADR 0002).
//! * **Symlinks are refused outright.** `ephervex-java` resolves them because a
//!   real JDK tarball is full of them; a modpack override tree is not, and the
//!   safest handling of a feature no legitimate input uses is to refuse it and
//!   say so.
//! * **Limits are enforced against a shared budget.** Entry count, total bytes,
//!   and per-entry bytes are counted across every read and extraction made
//!   through one [`PackArchive`], so a bomb cannot be split across the manifest,
//!   `overrides/`, and `client-overrides/` to stay under three separate caps.
//! * **Declared sizes are never trusted.** Each entry is read through a bounded
//!   reader, because the central directory's size field is attacker-controlled
//!   text like everything else in the file. The bound is the tighter of the
//!   entry's own ceiling and what is left of the shared total, so no entry is
//!   accepted past either.
//! * **Manifests have their own, much smaller ceiling.** A manifest is held in
//!   memory to be parsed, so the disk-sized entry ceiling is the wrong bound.
//!
//! Extraction is synchronous. `zip` is a blocking API, and wrapping it in
//! `spawn_blocking` is the caller's decision because only the caller knows
//! whether it is on a runtime. An override layer extraction polls a
//! cancellation token between entries and between chunks of an entry.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;
use tracing::{debug, instrument};
use zip::ZipArchive;

use crate::detect::{PackFormat, PackLocation, entry_components, is_directory_name, locate};
use crate::error::{PackError, PackResult};
use crate::path::{DestinationLinks, contained_join, is_reserved, safe_relative_path};

/// Bounds on what an archive may expand into.
///
/// "For local developer use, limits can be generous, but they must exist." The
/// defaults are sized for a large real-world modpack - a few thousand files and
/// a couple of gigabytes once resource packs are counted - and are configurable
/// so a caller with a bigger archive can raise them deliberately rather than
/// discovering there was never a ceiling at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExtractionLimits {
    pub max_entries: u64,
    pub max_total_bytes: u64,
    /// Guards against one entry claiming the whole budget, which is what a bomb
    /// built from a single stream looks like.
    pub max_entry_bytes: u64,
    /// The largest manifest read into memory. A large real-world index is a
    /// few megabytes.
    pub max_manifest_bytes: u64,
    /// The most artifacts one manifest may declare. Independent of
    /// `max_entries`: a compact manifest names far more files than its
    /// archive has entries, and each one costs a provider request.
    pub max_declared_files: u64,
    /// The most download addresses one declared file may list. A failed batch
    /// download falls back to trying a file's addresses one request at a time.
    pub max_download_addresses_per_file: u64,
    /// The most download addresses all declared files may list together,
    /// counted as written, including addresses the allowlist will refuse.
    pub max_download_addresses: u64,
}

impl Default for ExtractionLimits {
    fn default() -> Self {
        Self {
            max_entries: 100_000,
            max_total_bytes: 8 * 1024 * 1024 * 1024,
            max_entry_bytes: 2 * 1024 * 1024 * 1024,
            max_manifest_bytes: 64 * 1024 * 1024,
            max_declared_files: 10_000,
            max_download_addresses_per_file: 16,
            max_download_addresses: 20_000,
        }
    }
}

/// How many more bytes one entry may produce, and which limit says so.
#[derive(Debug, Clone, Copy)]
struct Allowance {
    limit: &'static str,
    allowed: u64,
    /// Already counted against `allowed` before this entry.
    spent: u64,
}

impl Allowance {
    const fn bytes(self) -> u64 {
        self.allowed.saturating_sub(self.spent)
    }

    /// Refuses `produced` bytes when they overrun the allowance.
    const fn check(self, produced: u64) -> PackResult<()> {
        if produced > self.bytes() {
            return Err(PackError::LimitExceeded {
                limit: self.limit,
                allowed: self.allowed,
                reached: self.spent.saturating_add(produced),
            });
        }
        Ok(())
    }
}

/// A ZIP central directory file header: the signature that starts it, and the
/// length of its fixed part, which `zip` reads in one call per entry.
const CENTRAL_HEADER_SIGNATURE: [u8; 4] = *b"PK\x01\x02";
const CENTRAL_HEADER_FIXED_LEN: usize = 46;

/// The ZIP64 end-of-central-directory record: its signature, the length of the
/// fixed part `zip` reads in one call, and where the total entry count sits in
/// it (a little-endian `u64`).
const END_RECORD64_SIGNATURE: [u8; 4] = *b"PK\x06\x06";
const END_RECORD64_FIXED_LEN: usize = 56;
const END_RECORD64_ENTRY_COUNT: std::ops::Range<usize> = 32..40;

/// Counts central directory headers as `zip` parses them and refuses further
/// reads once the entry limit is crossed.
///
/// `zip` allocates a record for every header it parses, and when the first
/// end-of-central-directory candidate fails it retries earlier ones, so a
/// count checked after `ZipArchive::new` comes too late. The budget is shared
/// across every candidate and is disarmed once the archive is open, so entry
/// contents are never counted. Only a read of exactly the fixed header length
/// counts: `zip` also scans for the first header with larger buffered reads.
///
/// A ZIP64 end record is checked the same way, before any header is parsed:
/// `zip` reserves room for the entry count it declares, and only the archive's
/// own size bounds that number. A ZIP32 count is a `u16`, so the room it
/// reserves is already small.
#[derive(Debug)]
struct HeaderBudget {
    allowed: u64,
    /// Headers parsed so far, or the entry count a ZIP64 end record declared
    /// when that is what crossed the limit.
    seen: AtomicU64,
    armed: AtomicBool,
    exceeded: AtomicBool,
}

impl HeaderBudget {
    fn new(allowed: u64) -> Arc<Self> {
        Arc::new(Self {
            allowed,
            seen: AtomicU64::new(0),
            armed: AtomicBool::new(true),
            exceeded: AtomicBool::new(false),
        })
    }

    fn disarm(&self) {
        self.armed.store(false, Ordering::Relaxed);
    }

    fn exceeded(&self) -> Option<u64> {
        self.exceeded
            .load(Ordering::Relaxed)
            .then(|| self.seen.load(Ordering::Relaxed))
    }

    fn refusal() -> io::Error {
        io::Error::other("the archive declares more entries than the entry-count limit allows")
    }

    /// Looks at one read `zip` made, where `requested` is the buffer it offered.
    fn observe(&self, read: &[u8], requested: usize) {
        if !self.armed.load(Ordering::Relaxed) || read.len() != requested {
            return;
        }
        if requested == CENTRAL_HEADER_FIXED_LEN && read.starts_with(&CENTRAL_HEADER_SIGNATURE) {
            if self.seen.fetch_add(1, Ordering::Relaxed) >= self.allowed {
                self.exceeded.store(true, Ordering::Relaxed);
            }
        } else if requested == END_RECORD64_FIXED_LEN && read.starts_with(&END_RECORD64_SIGNATURE) {
            let declared = read
                .get(END_RECORD64_ENTRY_COUNT)
                .and_then(|field| <[u8; 8]>::try_from(field).ok())
                .map_or(u64::MAX, u64::from_le_bytes);
            if declared > self.allowed {
                self.seen.store(declared, Ordering::Relaxed);
                self.exceeded.store(true, Ordering::Relaxed);
            }
        }
    }
}

/// Where an archive's bytes come from.
#[derive(Debug)]
enum ArchiveSource {
    File(File),
    /// An archive held in memory, such as a jar packed inside another jar.
    Memory(io::Cursor<Vec<u8>>),
}

impl Read for ArchiveSource {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::File(file) => file.read(buf),
            Self::Memory(cursor) => cursor.read(buf),
        }
    }
}

impl Seek for ArchiveSource {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        match self {
            Self::File(file) => file.seek(position),
            Self::Memory(cursor) => cursor.seek(position),
        }
    }
}

/// The archive as `zip` sees it, with [`HeaderBudget`] applied.
#[derive(Debug)]
struct BudgetedFile {
    file: ArchiveSource,
    budget: Arc<HeaderBudget>,
}

impl Read for BudgetedFile {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.budget.exceeded.load(Ordering::Relaxed) {
            return Err(HeaderBudget::refusal());
        }
        let read = self.file.read(buf)?;
        self.budget.observe(&buf[..read], buf.len());
        if self.budget.exceeded.load(Ordering::Relaxed) {
            return Err(HeaderBudget::refusal());
        }
        Ok(read)
    }
}

impl Seek for BudgetedFile {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        if self.budget.exceeded.load(Ordering::Relaxed) {
            return Err(HeaderBudget::refusal());
        }
        self.file.seek(position)
    }
}

/// What one extraction produced.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExtractionReport {
    pub files: u64,
    pub directories: u64,
    /// Entries the caller's own policy declined. Always zero for an extraction
    /// that asked no questions.
    pub skipped: u64,
    pub bytes: u64,
}

/// What an extraction should do with one entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryDecision {
    Extract,
    /// Leave the entry out and count it. For a destination the launcher owns,
    /// where the archive's copy is simply not wanted.
    Skip,
    /// Refuse the whole extraction. For an entry that should never have been
    /// offered at all.
    Refuse,
}

impl ExtractionReport {
    /// Whether anything was written at all.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.files == 0 && self.directories == 0
    }
}

/// An opened pack archive.
///
/// Holds the file open for the life of the import: the manifest is read first,
/// the override layers are extracted afterwards, and re-opening between the two
/// would let the file be swapped underneath the launcher.
#[derive(Debug)]
pub struct PackArchive {
    path: PathBuf,
    zip: ZipArchive<BudgetedFile>,
    limits: ExtractionLimits,
    /// Which pack format the archive is and where its files live, decided once
    /// when the archive is opened so every later read resolves against the same
    /// root detection chose.
    location: Option<PackLocation>,
    /// Manifests already read, so a later read of the same manifest returns the
    /// bytes that were parsed without reading or charging the entry again.
    manifests: BTreeMap<&'static str, Vec<u8>>,
    /// Bytes and entries consumed so far, across every read of this archive.
    spent_bytes: u64,
    spent_entries: u64,
}

impl PackArchive {
    /// Opens an archive and reads its central directory.
    pub fn open(path: &Path, limits: ExtractionLimits) -> PackResult<Self> {
        let file = File::open(path).map_err(|source| PackError::Unreadable {
            path: path.to_path_buf(),
            source,
        })?;
        Self::open_source(path, ArchiveSource::File(file), limits)
    }

    /// Opens an archive already read into memory, under the same limits as
    /// one on disk. `label` names it in errors, since it has no path of its own.
    pub(crate) fn open_in_memory(
        label: &Path,
        bytes: Vec<u8>,
        limits: ExtractionLimits,
    ) -> PackResult<Self> {
        Self::open_source(label, ArchiveSource::Memory(io::Cursor::new(bytes)), limits)
    }

    fn open_source(path: &Path, file: ArchiveSource, limits: ExtractionLimits) -> PackResult<Self> {
        let budget = HeaderBudget::new(limits.max_entries);
        let opened = ZipArchive::new(BudgetedFile {
            file,
            budget: Arc::clone(&budget),
        });
        budget.disarm();
        if let Some(reached) = budget.exceeded() {
            return Err(PackError::LimitExceeded {
                limit: "entry-count",
                allowed: limits.max_entries,
                reached,
            });
        }
        let zip = opened.map_err(|source| PackError::ArchiveInvalid {
            path: path.to_path_buf(),
            source: Box::new(source),
        })?;

        let location = locate(decoded_names(&zip));
        Ok(Self {
            path: path.to_path_buf(),
            zip,
            limits,
            location,
            manifests: BTreeMap::new(),
            spent_bytes: 0,
            spent_entries: 0,
        })
    }

    /// The limits this archive was opened with.
    #[must_use]
    pub(crate) const fn limits(&self) -> &ExtractionLimits {
        &self.limits
    }

    /// Every entry name exactly as the central directory spells it, in archive
    /// order. Untrusted text: never a path until it has been validated.
    pub(crate) fn entry_names(&self) -> impl Iterator<Item = Cow<'_, str>> {
        decoded_names(&self.zip)
    }

    /// The archive's own path on disk.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The archive's file name, for display and for recording where an instance
    /// came from. Never used to build a path.
    #[must_use]
    pub fn file_name(&self) -> Option<&str> {
        self.path.file_name().and_then(|name| name.to_str())
    }

    /// Which pack format this archive is, if any (format detection).
    #[must_use]
    pub fn format(&self) -> Option<PackFormat> {
        self.location.as_ref().map(|location| location.format)
    }

    /// Whether the archive contains an entry with this exact name.
    #[must_use]
    pub fn contains(&self, name: &str) -> bool {
        self.zip.index_for_name(name).is_some()
    }

    /// Whether the archive contains anything beneath a directory prefix.
    ///
    /// Directory entries are optional in a ZIP - plenty of writers emit only
    /// file entries - so this asks about *contents* rather than about the
    /// directory entry itself. The prefix is read from the archive root;
    /// [`Self::contains_layer`] is the pack-relative form.
    #[must_use]
    pub fn contains_prefix(&self, prefix: &str) -> bool {
        self.has_entries_under(&entry_components(prefix).unwrap_or_default())
    }

    /// Whether the pack carries an override layer at `prefix`, resolved against
    /// the root detection selected.
    pub(crate) fn contains_layer(&self, prefix: &str) -> bool {
        self.has_entries_under(&self.under_pack_root(prefix))
    }

    fn has_entries_under(&self, prefix: &[String]) -> bool {
        if prefix.is_empty() {
            return !self.zip.is_empty();
        }
        decoded_names(&self.zip).any(|name| {
            entry_components(&name).is_some_and(|parts| {
                parts.starts_with(prefix)
                    && (parts.len() > prefix.len() || is_directory_name(&name))
            })
        })
    }

    /// Refuses the archive when extracting beneath `prefix` would refuse any entry.
    ///
    /// Extraction opens and validates every entry in the archive, including
    /// those outside the prefix being extracted, so one unsafe name, one
    /// encrypted entry, or one compression method the reader lacks anywhere
    /// fails an import that has already created its instance or run the loader
    /// installer. Running the same checks up front keeps that failure ahead of
    /// any side effect. Entries are opened the way extraction opens them, so
    /// the two cannot disagree about what is readable.
    pub(crate) fn require_extractable_entries(&mut self, prefix: &str) -> PackResult<()> {
        self.require_extractable_under(&[normalize_prefix(prefix)])
    }

    /// [`Self::require_extractable_entries`] for the archive root and for each
    /// override layer, resolved beneath the pack root the way
    /// [`Self::extract_layer_filtered`] resolves it.
    ///
    /// A name such as `overrides/.launcher/x` is only reserved once the layer
    /// prefix is stripped, so checking the root alone lets it through.
    pub(crate) fn require_extractable_layers<'a>(
        &mut self,
        layer_prefixes: impl IntoIterator<Item = &'a str>,
    ) -> PackResult<()> {
        let mut prefixes = vec![String::new()];
        for layer in layer_prefixes {
            prefixes.push(normalize_prefix(&self.under_pack_root(layer).join("/")));
        }
        self.require_extractable_under(&prefixes)
    }

    /// Refuses the archive when one tracked path is shipped with different bytes
    /// by more than one override layer.
    ///
    /// The recipe records one entry per path, so it cannot describe a file that
    /// is one thing on the client and another on a server. Only paths shipped
    /// more than once are read, and every read is bounded by the entry ceiling
    /// and by the total ceiling shared across them. Identical bytes are
    /// accepted, since the entry then describes every side truthfully.
    pub(crate) fn require_layers_agree<'a>(
        &mut self,
        layer_prefixes: impl IntoIterator<Item = &'a str>,
        is_tracked: impl Fn(&Path) -> bool,
    ) -> PackResult<()> {
        let prefixes: Vec<String> = layer_prefixes
            .into_iter()
            .map(|layer| normalize_prefix(&self.under_pack_root(layer).join("/")))
            .collect();
        let mut shipped: BTreeMap<PathBuf, Vec<usize>> = BTreeMap::new();
        for index in 0..self.zip.len() {
            let entry = self
                .zip
                .by_index(index)
                .map_err(|source| PackError::ArchiveInvalid {
                    path: self.path.clone(),
                    source: Box::new(source),
                })?;
            if entry.is_dir() || entry.is_symlink() {
                continue;
            }
            for prefix in &prefixes {
                if let Some(relative) = entry_under(entry.name_raw(), prefix)? {
                    if is_tracked(&relative) {
                        shipped.entry(relative).or_default().push(index);
                    }
                    break;
                }
            }
        }

        let archive_path = self.path.clone();
        let mut bytes_read = 0_u64;
        for (path, indexes) in shipped {
            if indexes.len() < 2 {
                continue;
            }
            let mut first: Option<[u8; 32]> = None;
            for index in indexes {
                let allowance = self
                    .allowance_after(bytes_read, &[("entry-size", self.limits.max_entry_bytes)]);
                let mut entry =
                    self.zip
                        .by_index(index)
                        .map_err(|source| PackError::ArchiveInvalid {
                            path: archive_path.clone(),
                            source: Box::new(source),
                        })?;
                allowance.check(entry.size())?;
                let mut hasher = Sha256::new();
                let read = stream_entry(&mut entry, allowance, &archive_path, &mut |chunk| {
                    hasher.update(chunk);
                    Ok(())
                })?;
                bytes_read = bytes_read.saturating_add(read);
                let digest: [u8; 32] = hasher.finalize().into();
                match first {
                    None => first = Some(digest),
                    Some(expected) if expected != digest => {
                        return Err(PackError::OverrideLayersDisagree { path });
                    }
                    Some(_) => {}
                }
            }
        }
        Ok(())
    }

    fn require_extractable_under(&mut self, prefixes: &[String]) -> PackResult<()> {
        for index in 0..self.zip.len() {
            let entry = self
                .zip
                .by_index(index)
                .map_err(|source| PackError::ArchiveInvalid {
                    path: self.path.clone(),
                    source: Box::new(source),
                })?;
            for prefix in prefixes {
                entry_under(entry.name_raw(), prefix)?;
            }
        }
        Ok(())
    }

    /// `relative` placed beneath the directory the pack's own files sit in.
    fn under_pack_root(&self, relative: &str) -> Vec<String> {
        let wrapper = self
            .location
            .as_ref()
            .and_then(|location| location.wrapper.clone());
        wrapper
            .into_iter()
            .chain(entry_components(relative).unwrap_or_default())
            .collect()
    }

    /// The index of the file entry that is `components` once names are read the
    /// way extraction reads them. An entry spelled exactly as asked for wins,
    /// then the first one in archive order.
    fn file_index(&self, components: &[String]) -> Option<usize> {
        if let Some(index) = self.zip.index_for_name(&components.join("/")) {
            return Some(index);
        }
        (0..self.zip.len()).find(|&index| {
            self.zip
                .name_for_index(index)
                .and_then(Result::ok)
                .is_some_and(|name| {
                    !is_directory_name(&name)
                        && entry_components(&name).is_some_and(|parts| parts == components)
                })
        })
    }

    /// The one top-level directory every entry lives under, if there is one.
    ///
    /// Archives published for people to unzip themselves are usually wrapped in
    /// a single folder so that unpacking them in a downloads directory does not
    /// scatter files everywhere. Stripping that wrapper is destructive when it
    /// is guessed wrong -- everything lands one level from where it belongs --
    /// so this answers `None` unless the shape is unambiguous.
    ///
    /// Two conditions. Nothing may sit at the archive's root, and there may be
    /// only one top-level directory: either would mean the directory is content
    /// rather than a wrapper. And that directory must itself contain a
    /// directory, because an archive holding one folder of loose files is
    /// exactly as consistent with being a content folder as with being a
    /// wrapper, and there is no evidence in the archive to tell them apart.
    ///
    /// Computed from the central directory, before anything is written.
    #[must_use]
    pub fn single_root(&self) -> Option<String> {
        let mut root: Option<String> = None;
        let mut nested_directory = false;
        for name in decoded_names(&self.zip) {
            let name = name.replace('\\', "/");
            let trimmed = name.trim_start_matches("./");
            let (first, rest) = trimmed.split_once('/')?;
            if first.is_empty() || first == "." || first == ".." {
                return None;
            }
            nested_directory |= rest.contains('/');
            match &root {
                Some(existing) if existing != first => return None,
                Some(_) => {}
                None => root = Some(first.to_owned()),
            }
        }
        nested_directory.then_some(root).flatten()
    }

    /// Reads a manifest into memory, bounded by the manifest ceiling.
    ///
    /// Manifests are the only thing read this way; everything else is streamed
    /// to disk.
    ///
    /// The manifest is looked up beside the pack's other files, in the root
    /// detection selected. It is read and charged once; asking again returns
    /// the same bytes.
    pub fn read_manifest(&mut self, name: &'static str) -> PackResult<Vec<u8>> {
        self.read_optional_manifest(name)?
            .ok_or(PackError::ManifestMissing { entry: name })
    }

    /// [`Self::read_manifest`] for a file the pack may not carry.
    ///
    /// `None` when the archive has no such file beside the pack's own.
    pub(crate) fn read_optional_manifest(
        &mut self,
        name: &'static str,
    ) -> PackResult<Option<Vec<u8>>> {
        if let Some(bytes) = self.manifests.get(name) {
            return Ok(Some(bytes.clone()));
        }
        let Some(index) = self.file_index(&self.under_pack_root(name)) else {
            return Ok(None);
        };
        let bytes = self.read_into_memory(index)?;
        self.manifests.insert(name, bytes.clone());
        Ok(Some(bytes))
    }

    /// Reads the file entry at `name`, counted from the archive's own root
    /// rather than the pack's, into memory under the manifest ceiling.
    ///
    /// `None` when the archive has no such file.
    pub(crate) fn read_root_entry(&mut self, name: &str) -> PackResult<Option<Vec<u8>>> {
        let Some(index) = entry_components(name).and_then(|parts| self.file_index(&parts)) else {
            return Ok(None);
        };
        self.read_into_memory(index).map(Some)
    }

    /// The last `keep` bytes of a file of an override layer, so a long log can
    /// be read without being held in memory whole.
    ///
    /// `None` when the layer has no such file. See [`Self::stream_layer_file`]
    /// for the limits it is read under.
    pub(crate) fn read_layer_file_tail(
        &mut self,
        prefix: &str,
        relative: &str,
        keep: usize,
        ceiling: u64,
    ) -> PackResult<Option<Vec<u8>>> {
        let mut tail: std::collections::VecDeque<u8> = std::collections::VecDeque::new();
        let found = self.stream_layer_file(prefix, relative, ceiling, &mut |chunk| {
            tail.extend(chunk);
            let excess = tail.len().saturating_sub(keep);
            tail.drain(..excess);
            Ok(())
        })?;
        Ok(found.then(|| tail.into()))
    }

    /// The SHA-1 of a file of an override layer, streamed rather than read
    /// into memory. `None` when the layer has no such file.
    pub(crate) fn hash_layer_file(
        &mut self,
        prefix: &str,
        relative: &str,
    ) -> PackResult<Option<ephervex_model::Hash>> {
        use sha1::Digest as _;

        let mut hasher = sha1::Sha1::new();
        let ceiling = self.limits.max_entry_bytes;
        let found = self.stream_layer_file(prefix, relative, ceiling, &mut |chunk| {
            hasher.update(chunk);
            Ok(())
        })?;
        Ok(found
            .then(|| {
                ephervex_model::Hash::new(
                    ephervex_model::HashAlgorithm::Sha1,
                    &hex::encode(hasher.finalize()),
                )
            })
            .flatten())
    }

    /// Streams one file of an override layer to `sink`, returning whether the
    /// layer has it.
    ///
    /// Held to `ceiling` and the per-entry ceiling, so a hostile entry is
    /// still bounded, but not charged to the archive's total budget: nothing
    /// read here is written anywhere, and extraction charges the same entry
    /// when it writes it.
    fn stream_layer_file(
        &mut self,
        prefix: &str,
        relative: &str,
        ceiling: u64,
        sink: &mut dyn FnMut(&[u8]) -> PackResult<()>,
    ) -> PackResult<bool> {
        let mut components = self.under_pack_root(prefix);
        components.extend(entry_components(relative).unwrap_or_default());
        let Some(index) = self.file_index(&components) else {
            return Ok(false);
        };
        let allowance = self.allowance_after(
            0,
            &[("entry-size", ceiling.min(self.limits.max_entry_bytes))],
        );
        let path = self.path.clone();
        let mut entry = self
            .zip
            .by_index(index)
            .map_err(|source| PackError::ArchiveInvalid {
                path: path.clone(),
                source: Box::new(source),
            })?;
        allowance.check(entry.size())?;
        stream_entry(&mut entry, allowance, &path, sink)?;
        Ok(true)
    }

    /// The names of the files directly inside one directory of an override
    /// layer. `directory` is its path in the game directory.
    pub(crate) fn layer_file_names(&self, prefix: &str, directory: &str) -> Vec<String> {
        let mut parent = self.under_pack_root(prefix);
        parent.extend(entry_components(directory).unwrap_or_default());
        self.entry_names()
            .filter(|name| !is_directory_name(name))
            .filter_map(|name| {
                let parts = entry_components(&name)?;
                (parts.len() == parent.len() + 1 && parts.starts_with(&parent))
                    .then(|| parts[parent.len()].clone())
            })
            .collect()
    }

    /// Reads one entry into memory, bounded by the manifest and entry ceilings.
    fn read_into_memory(&mut self, index: usize) -> PackResult<Vec<u8>> {
        let allowance = self.allowance(&[
            ("manifest-size", self.limits.max_manifest_bytes),
            ("entry-size", self.limits.max_entry_bytes),
        ]);
        self.charge_entry()?;

        let path = self.path.clone();
        let mut entry = self
            .zip
            .by_index(index)
            .map_err(|source| PackError::ArchiveInvalid {
                path: path.clone(),
                source: Box::new(source),
            })?;
        // The declared size can lie, so the read below is bounded as well.
        allowance.check(entry.size())?;

        let ceiling = usize::try_from(allowance.bytes().saturating_add(1)).unwrap_or(usize::MAX);
        let mut bytes = Vec::with_capacity(usize::try_from(entry.size()).unwrap_or(0));
        let read = stream_entry(&mut entry, allowance, &path, &mut |chunk| {
            // Doubling growth, capped so an understated size cannot double the
            // ceiling either.
            let needed = bytes.len().saturating_add(chunk.len());
            if needed > bytes.capacity() {
                let grown = needed.max(bytes.len().saturating_mul(2)).min(ceiling);
                bytes.reserve_exact(grown.max(needed) - bytes.len());
            }
            bytes.extend_from_slice(chunk);
            Ok(())
        })?;
        drop(entry);
        self.spend_bytes(read);
        Ok(bytes)
    }

    /// Extracts everything beneath `prefix` into `destination`.
    ///
    /// The prefix is stripped, so `overrides/config/a.toml` lands at
    /// `<destination>/config/a.toml`. Extracting a prefix that does not exist is
    /// not an error - a pack with no `server-overrides/` is perfectly normal -
    /// and returns an empty report.
    ///
    /// Later layers overwrite earlier ones, which is why entries are visited in
    /// "later layer wins" asks for; the caller controls the order.
    #[instrument(skip(self), fields(archive = %self.path.display(), destination = %destination.display()))]
    pub fn extract_prefix(
        &mut self,
        prefix: &str,
        destination: &Path,
    ) -> PackResult<ExtractionReport> {
        self.extract_prefix_filtered(prefix, destination, &mut |_| EntryDecision::Extract)
    }

    /// The same extraction, with the caller deciding entry by entry.
    ///
    /// `decide` is asked about each entry's path relative to `destination`,
    /// before anything is written. It exists so a policy about which
    /// destinations belong to the archive can live with the caller that owns
    /// that destination, rather than in a reader that is shared by every
    /// importer.
    #[instrument(skip(self, decide), fields(archive = %self.path.display(), destination = %destination.display()))]
    pub fn extract_prefix_filtered(
        &mut self,
        prefix: &str,
        destination: &Path,
        decide: &mut dyn FnMut(&Path) -> EntryDecision,
    ) -> PackResult<ExtractionReport> {
        let prefix = normalize_prefix(prefix);
        self.extract_under(&prefix, destination, decide, None)
    }

    /// The same extraction for an override layer, resolved against the root
    /// detection selected. `prefix` stays the layer's own name (`overrides`),
    /// which is what a recipe records.
    ///
    /// Stops with [`PackError::Canceled`] once `cancel` fires, between entries
    /// and between chunks of one entry. The entry being written is removed.
    pub(crate) fn extract_layer_filtered(
        &mut self,
        prefix: &str,
        destination: &Path,
        decide: &mut dyn FnMut(&Path) -> EntryDecision,
        cancel: &CancellationToken,
    ) -> PackResult<ExtractionReport> {
        let prefix = self.under_pack_root(prefix).join("/");
        self.extract_under(
            &normalize_prefix(&prefix),
            destination,
            decide,
            Some(cancel),
        )
    }

    fn extract_under(
        &mut self,
        prefix: &str,
        destination: &Path,
        decide: &mut dyn FnMut(&Path) -> EntryDecision,
        cancel: Option<&CancellationToken>,
    ) -> PackResult<ExtractionReport> {
        if !self.contains_prefix(prefix) {
            return Ok(ExtractionReport::default());
        }

        std::fs::create_dir_all(destination).map_err(|source| PackError::Unwritable {
            path: destination.to_path_buf(),
            source,
        })?;
        // The root has to exist and be canonical before any entry resolves
        // against it, or containment is measured against a path that could
        // itself contain a symlink.
        let root = std::fs::canonicalize(destination).map_err(|source| PackError::Unwritable {
            path: destination.to_path_buf(),
            source,
        })?;

        let archive_path = self.path.clone();
        let mut report = ExtractionReport::default();
        let mut links = DestinationLinks::new(&root);
        for index in 0..self.zip.len() {
            check_not_canceled(cancel)?;
            let (name, relative, is_dir, declared) = {
                let entry =
                    self.zip
                        .by_index(index)
                        .map_err(|source| PackError::ArchiveInvalid {
                            path: archive_path.clone(),
                            source: Box::new(source),
                        })?;

                let name = String::from_utf8_lossy(entry.name_raw()).into_owned();
                let Some(relative) = entry_under(entry.name_raw(), prefix)? else {
                    continue;
                };
                if entry.is_symlink() {
                    // A modpack override tree has no legitimate symlink, and
                    // the safest handling of a feature nothing needs is to
                    // refuse it rather than to resolve it.
                    return Err(PackError::EntryTypeUnsupported {
                        entry: name,
                        kind: "symlink",
                    });
                }
                (name, relative, entry.is_dir(), entry.size())
            };

            match decide(&relative) {
                EntryDecision::Extract => {}
                EntryDecision::Skip => {
                    report.skipped += 1;
                    continue;
                }
                EntryDecision::Refuse => {
                    return Err(PackError::EntryPathUnsafe { entry: name });
                }
            }

            let Some(target) = contained_join(&root, &relative) else {
                return Err(PackError::EntryPathUnsafe { entry: name });
            };
            // Containment above is lexical. A destination that is already a
            // link would carry the write somewhere else.
            if links.walks_a_link(&relative) {
                return Err(PackError::EntryPathUnsafe { entry: name });
            }

            if is_dir {
                std::fs::create_dir_all(&target).map_err(|source| PackError::Unwritable {
                    path: target.clone(),
                    source,
                })?;
                report.directories += 1;
                continue;
            }

            let allowance = self.allowance(&[("entry-size", self.limits.max_entry_bytes)]);
            self.charge_entry()?;
            allowance.check(declared)?;
            let written = self.write_entry(index, &target, allowance, cancel)?;
            self.spend_bytes(written);
            report.files += 1;
            report.bytes = report.bytes.saturating_add(written);
        }

        debug!(
            prefix,
            files = report.files,
            directories = report.directories,
            skipped = report.skipped,
            bytes = report.bytes,
            "extracted a pack override layer"
        );
        Ok(report)
    }

    /// Streams one entry to disk through a reader bounded by `allowance`.
    fn write_entry(
        &mut self,
        index: usize,
        target: &Path,
        allowance: Allowance,
        cancel: Option<&CancellationToken>,
    ) -> PackResult<u64> {
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|source| PackError::Unwritable {
                path: parent.to_path_buf(),
                source,
            })?;
        }

        let archive_path = self.path.clone();
        let mut entry = self
            .zip
            .by_index(index)
            .map_err(|source| PackError::ArchiveInvalid {
                path: archive_path.clone(),
                source: Box::new(source),
            })?;

        let mut file = File::create(target).map_err(|source| PackError::Unwritable {
            path: target.to_path_buf(),
            source,
        })?;
        let copied = stream_entry(&mut entry, allowance, &archive_path, &mut |chunk| {
            check_not_canceled(cancel)?;
            file.write_all(chunk)
                .map_err(|source| PackError::Unwritable {
                    path: target.to_path_buf(),
                    source,
                })
        });
        if copied.is_err() {
            // A refused or broken entry is removed rather than left looking
            // complete.
            drop(file);
            let _ = std::fs::remove_file(target);
        }

        // Permission bits are deliberately not carried over from the archive.
        // Nothing in a modpack override needs to be executable, and honoring a
        // mode from untrusted input is how an archive gets to choose what runs
        copied
    }

    /// The tightest of an entry's own ceilings and what is left of the shared
    /// total. Ties go to the earliest ceiling, and any ceiling beats the total.
    fn allowance(&self, ceilings: &[(&'static str, u64)]) -> Allowance {
        self.allowance_after(self.spent_bytes, ceilings)
    }

    /// [`Self::allowance`] with `spent` bytes already charged to the total.
    fn allowance_after(&self, spent: u64, ceilings: &[(&'static str, u64)]) -> Allowance {
        let total = Allowance {
            limit: "total-size",
            allowed: self.limits.max_total_bytes,
            spent,
        };
        ceilings
            .iter()
            .rev()
            .map(|&(limit, allowed)| Allowance {
                limit,
                allowed,
                spent: 0,
            })
            .fold(total, |tightest, ceiling| {
                if ceiling.bytes() <= tightest.bytes() {
                    ceiling
                } else {
                    tightest
                }
            })
    }

    /// Counts one more entry against the shared budget.
    fn charge_entry(&mut self) -> PackResult<()> {
        self.spent_entries = self.spent_entries.saturating_add(1);
        if self.spent_entries > self.limits.max_entries {
            return Err(PackError::LimitExceeded {
                limit: "entry-count",
                allowed: self.limits.max_entries,
                reached: self.spent_entries,
            });
        }
        Ok(())
    }

    /// Records bytes an entry produced within its allowance.
    const fn spend_bytes(&mut self, bytes: u64) {
        self.spent_bytes = self.spent_bytes.saturating_add(bytes);
    }
}

pub(crate) fn check_not_canceled(cancel: Option<&CancellationToken>) -> PackResult<()> {
    if cancel.is_some_and(CancellationToken::is_cancelled) {
        return Err(PackError::Canceled);
    }
    Ok(())
}

/// Streams an entry into `sink`, stopping one byte past the allowance so an
/// entry that fills it exactly is distinguishable from one that overruns it.
///
/// A failed read is the archive's fault, typically a corrupt entry failing its
/// checksum, so it is reported against the archive rather than the destination.
fn stream_entry(
    entry: &mut impl Read,
    allowance: Allowance,
    archive: &Path,
    sink: &mut dyn FnMut(&[u8]) -> PackResult<()>,
) -> PackResult<u64> {
    let mut reader = entry.take(allowance.bytes().saturating_add(1));
    let mut buffer = vec![0; 64 * 1024];
    let mut produced = 0_u64;
    loop {
        let read = match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(source) => {
                return Err(PackError::ArchiveInvalid {
                    path: archive.to_path_buf(),
                    source: Box::new(zip::result::ZipError::Io(source)),
                });
            }
        };
        sink(&buffer[..read])?;
        produced = produced.saturating_add(read as u64);
    }
    allowance.check(produced)?;
    Ok(produced)
}

/// Entry names as text, in archive order. A name the archive cannot decode
/// stands in as a replacement character: it matches no manifest and no wrapper
/// directory, but it is still an entry, so it cannot hide that the root holds
/// more than one folder.
fn decoded_names<R: Read + Seek>(zip: &ZipArchive<R>) -> impl Iterator<Item = Cow<'_, str>> {
    zip.file_names()
        .map(|name| name.unwrap_or(Cow::Borrowed("\u{fffd}")))
}

/// Validates one entry name and returns its path relative to `prefix`, or
/// `None` when the entry is not under the prefix.
///
/// A free function rather than a method so it can run while an entry borrowed
/// from the archive is still alive - and because it is pure: an entry name and
/// a prefix in, a decision out.
fn entry_under(raw: &[u8], prefix: &str) -> PackResult<Option<PathBuf>> {
    let name = String::from_utf8_lossy(raw).into_owned();
    let Some(full) = safe_relative_path(raw, 0) else {
        return Err(PackError::EntryPathUnsafe { entry: name });
    };
    if is_reserved(&full) {
        return Err(PackError::EntryReserved { entry: name });
    }

    let prefix_path = Path::new(prefix.trim_end_matches('/'));
    let Ok(relative) = full.strip_prefix(prefix_path) else {
        return Ok(None);
    };
    if relative.as_os_str().is_empty() {
        // The prefix directory entry itself.
        return Ok(None);
    }
    // Checked again after stripping: `overrides/.launcher/x` is a pack trying
    // to write launcher metadata into whatever the layer's destination is.
    if is_reserved(relative) {
        return Err(PackError::EntryReserved { entry: name });
    }
    Ok(Some(relative.to_path_buf()))
}

/// A directory prefix with exactly one trailing slash and no leading `./`.
///
/// The archive root is the empty string rather than `"/"`: every entry name is
/// relative, so a root prefix has to be a prefix every name already starts
/// with.
fn normalize_prefix(prefix: &str) -> String {
    let trimmed = prefix
        .replace('\\', "/")
        .trim_start_matches("./")
        .trim_matches('/')
        .to_owned();
    if trimmed.is_empty() {
        return trimmed;
    }
    format!("{trimmed}/")
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    /// Writes a ZIP from `(name, contents)` pairs, using the raw name so a
    /// hostile entry can be built at all.
    fn zip_file(path: &Path, entries: &[(&str, &[u8])]) {
        let file = File::create(path).expect("create archive");
        let mut writer = zip::ZipWriter::new(file);
        let options: zip::write::FileOptions<'_, '_, ()> =
            zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (name, body) in entries {
            writer.start_file(*name, options).expect("start entry");
            writer.write_all(body).expect("write entry");
        }
        writer.finish().expect("finish");
    }

    /// Writes `stored` entries followed by one DEFLATE entry whose headers
    /// declare `declared` as its uncompressed size, whatever it inflates to.
    fn zip_with_understated_entry(
        path: &Path,
        stored: &[(&str, &[u8])],
        name: &str,
        body: &[u8],
        declared: u32,
    ) {
        let file = File::create(path).expect("create archive");
        let mut writer = zip::ZipWriter::new(file);
        let plain: zip::write::FileOptions<'_, '_, ()> =
            zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (stored_name, stored_body) in stored {
            writer.start_file(*stored_name, plain).expect("start entry");
            writer.write_all(stored_body).expect("write entry");
        }
        let deflated = plain.compression_method(zip::CompressionMethod::Deflated);
        writer.start_file(name, deflated).expect("start entry");
        writer.write_all(body).expect("write entry");
        writer.finish().expect("finish");

        let mut bytes = std::fs::read(path).expect("read archive");
        let last = |signature: &[u8]| {
            bytes
                .windows(4)
                .rposition(|window| window == signature)
                .expect("entry header")
        };
        let (local, central) = (last(b"PK\x03\x04"), last(b"PK\x01\x02"));
        let actual = u32::try_from(body.len()).expect("small body").to_le_bytes();
        // Little-endian size fields, checked so a misplaced patch fails loudly.
        for offset in [local + 22, central + 24] {
            assert_eq!(bytes[offset..offset + 4], actual, "uncompressed size field");
            bytes[offset..offset + 4].copy_from_slice(&declared.to_le_bytes());
        }
        std::fs::write(path, bytes).expect("rewrite archive");
    }

    fn open(path: &Path) -> PackArchive {
        PackArchive::open(path, ExtractionLimits::default()).expect("open")
    }

    #[test]
    fn a_manifest_over_its_ceiling_is_refused_on_its_declared_size() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("bomb.mrpack");
        let body = vec![b' '; 64 * 1024];
        zip_with_understated_entry(&archive, &[], "modrinth.index.json", &body, 64 * 1024);

        let mut pack = PackArchive::open(
            &archive,
            ExtractionLimits {
                max_manifest_bytes: 1024,
                ..ExtractionLimits::default()
            },
        )
        .expect("open");
        let error = pack
            .read_manifest("modrinth.index.json")
            .expect_err("a manifest over its ceiling is refused");
        assert!(
            matches!(
                error,
                PackError::LimitExceeded {
                    limit: "manifest-size",
                    allowed: 1024,
                    reached: 65536,
                }
            ),
            "refused on the declared size before inflating: {error:?}"
        );
    }

    // The ZIP reader refuses an entry whose data runs past its declared size, so
    // an archive that understates it is rejected before any limit of ours is
    // reached.
    #[test]
    fn a_manifest_understating_its_size_is_refused() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("bomb.mrpack");
        let body = vec![b' '; 64 * 1024];
        zip_with_understated_entry(&archive, &[], "modrinth.index.json", &body, 1);

        let mut pack = PackArchive::open(
            &archive,
            ExtractionLimits {
                max_manifest_bytes: 1024,
                ..ExtractionLimits::default()
            },
        )
        .expect("open");
        let error = pack
            .read_manifest("modrinth.index.json")
            .expect_err("a manifest larger than it declares is refused");
        assert!(
            matches!(error, PackError::ArchiveInvalid { .. }),
            "refused as an invalid archive: {error:?}"
        );
    }

    // The cap is the launcher's own and does not depend on what the ZIP reader
    // enforces, so it is exercised with a source that never ends.
    #[test]
    fn an_entry_that_never_ends_is_cut_off_one_byte_past_its_allowance() {
        let allowance = Allowance {
            limit: "entry-size",
            allowed: 100,
            spent: 40,
        };
        let mut written = 0_u64;
        let error = stream_entry(
            &mut io::repeat(b'x'),
            allowance,
            Path::new("bomb.mrpack"),
            &mut |chunk| {
                written += u64::try_from(chunk.len()).expect("chunk length");
                Ok(())
            },
        )
        .expect_err("an endless entry is refused");
        assert!(
            matches!(
                error,
                PackError::LimitExceeded {
                    limit: "entry-size",
                    allowed: 100,
                    reached: 101,
                }
            ),
            "unexpected error: {error:?}"
        );
        assert_eq!(written, 61, "reading stops one byte past what is left");
    }

    #[test]
    fn a_ceiling_tied_with_the_remaining_total_is_the_limit_reported() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("pack.mrpack");
        zip_file(&archive, &[("overrides/a.txt", b"a")]);
        let pack = PackArchive::open(
            &archive,
            ExtractionLimits {
                max_total_bytes: 100,
                max_entry_bytes: 100,
                ..ExtractionLimits::default()
            },
        )
        .expect("open");

        assert_eq!(pack.allowance(&[("entry-size", 100)]).limit, "entry-size");
    }

    #[test]
    fn a_manifest_at_both_ceilings_is_refused_under_the_manifest_ceiling() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("bomb.mrpack");
        zip_with_understated_entry(&archive, &[], "modrinth.index.json", &[b' '; 4096], 4096);

        let mut pack = PackArchive::open(
            &archive,
            ExtractionLimits {
                max_manifest_bytes: 1024,
                max_entry_bytes: 1024,
                ..ExtractionLimits::default()
            },
        )
        .expect("open");
        let error = pack
            .read_manifest("modrinth.index.json")
            .expect_err("a manifest over its ceiling is refused");
        assert!(
            matches!(
                error,
                PackError::LimitExceeded {
                    limit: "manifest-size",
                    ..
                }
            ),
            "unexpected error: {error:?}"
        );
    }

    #[test]
    fn entries_that_fill_their_allowance_exactly_are_accepted() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("pack.mrpack");
        zip_file(
            &archive,
            &[
                ("modrinth.index.json", &[b' '; 64]),
                ("overrides/a.bin", &[b'x'; 36]),
            ],
        );

        let mut pack = PackArchive::open(
            &archive,
            ExtractionLimits {
                max_total_bytes: 100,
                max_manifest_bytes: 64,
                ..ExtractionLimits::default()
            },
        )
        .expect("open");
        assert_eq!(
            pack.read_manifest("modrinth.index.json")
                .expect("a manifest at its ceiling is read")
                .len(),
            64
        );
        let report = pack
            .extract_prefix("overrides", &dir.path().join("out"))
            .expect("an entry filling the remaining total is extracted");
        assert_eq!(report.bytes, 36);
    }

    #[test]
    fn a_corrupt_entry_is_reported_against_the_archive_and_leaves_no_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("broken.mrpack");
        let body = b"0123456789abcdef".repeat(64);
        zip_file(&archive, &[("overrides/a.bin", &body)]);

        let mut bytes = std::fs::read(&archive).expect("read archive");
        let at = bytes
            .windows(body.len())
            .position(|window| window == body.as_slice())
            .expect("stored body");
        bytes[at] ^= 0xff;
        std::fs::write(&archive, bytes).expect("rewrite archive");

        let destination = dir.path().join("out");
        let error = open(&archive)
            .extract_prefix("overrides", &destination)
            .expect_err("a checksum mismatch is refused");
        assert!(
            matches!(&error, PackError::ArchiveInvalid { path, .. } if *path == archive),
            "unexpected error: {error:?}"
        );
        assert!(
            !destination.join("a.bin").exists(),
            "the broken entry is removed rather than left behind"
        );
    }

    #[test]
    fn an_entry_understating_its_size_is_refused_and_leaves_no_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("bomb.mrpack");
        zip_with_understated_entry(
            &archive,
            &[("modrinth.index.json", &[b' '; 40])],
            "overrides/big.bin",
            &[b'x'; 80],
            1,
        );

        let mut pack = PackArchive::open(
            &archive,
            ExtractionLimits {
                max_total_bytes: 100,
                ..ExtractionLimits::default()
            },
        )
        .expect("open");
        pack.read_manifest("modrinth.index.json")
            .expect("the manifest fits");
        let destination = dir.path().join("out");
        let error = pack
            .extract_prefix("overrides", &destination)
            .expect_err("an entry larger than it declares is refused");
        assert!(
            matches!(error, PackError::ArchiveInvalid { .. }),
            "refused as an invalid archive: {error:?}"
        );
        assert!(
            !destination.join("big.bin").exists(),
            "the partially written entry is removed rather than left behind"
        );
    }

    #[test]
    fn an_override_layer_is_extracted_with_its_prefix_stripped() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("pack.mrpack");
        zip_file(
            &archive,
            &[
                ("modrinth.index.json", b"{}"),
                ("overrides/config/a.toml", b"a=1"),
                ("overrides/mods/local.jar", b"jar"),
            ],
        );

        let destination = dir.path().join("minecraft");
        let report = open(&archive)
            .extract_prefix("overrides", &destination)
            .expect("extract");

        assert_eq!(report.files, 2);
        assert_eq!(
            std::fs::read_to_string(destination.join("config/a.toml")).expect("read"),
            "a=1"
        );
        assert!(destination.join("mods/local.jar").is_file());
        assert!(!destination.join("overrides").exists());
    }

    #[test]
    fn a_missing_layer_is_not_an_error() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("pack.mrpack");
        zip_file(&archive, &[("modrinth.index.json", b"{}")]);

        let report = open(&archive)
            .extract_prefix("server-overrides", &dir.path().join("out"))
            .expect("extract");
        assert!(report.is_empty(), "a pack without a layer is normal");
    }

    #[test]
    fn a_layer_extraction_removes_the_entry_in_flight_and_writes_no_later_one_once_canceled() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("pack.mrpack");
        zip_file(
            &archive,
            &[
                ("modrinth.index.json", b"{}"),
                ("overrides/a.txt", b"a"),
                ("overrides/b.txt", b"b"),
            ],
        );
        let destination = dir.path().join("out");
        let cancel = CancellationToken::new();

        let error = open(&archive)
            .extract_layer_filtered(
                "overrides",
                &destination,
                &mut |_| {
                    cancel.cancel();
                    EntryDecision::Extract
                },
                &cancel,
            )
            .expect_err("a canceled extraction stops");

        assert!(matches!(error, PackError::Canceled), "{error:?}");
        assert!(
            !destination.join("a.txt").exists(),
            "the entry being written when the cancel arrives is removed"
        );
        assert!(
            !destination.join("b.txt").exists(),
            "no entry after the cancel is written"
        );
    }

    #[test]
    fn a_layer_extraction_with_a_fired_token_writes_nothing() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("pack.mrpack");
        let body = vec![7_u8; 256 * 1024];
        zip_file(
            &archive,
            &[("modrinth.index.json", b"{}"), ("overrides/big.bin", &body)],
        );
        let destination = dir.path().join("out");
        let cancel = CancellationToken::new();
        cancel.cancel();

        let error = open(&archive)
            .extract_layer_filtered(
                "overrides",
                &destination,
                &mut |_| EntryDecision::Extract,
                &cancel,
            )
            .expect_err("a token that fired before extraction starts nothing");

        assert!(matches!(error, PackError::Canceled), "{error:?}");
        assert!(!destination.join("big.bin").exists());
    }

    #[test]
    fn later_layers_overwrite_earlier_ones() {
        // overrides, then client-overrides, and the later layer wins.
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("pack.mrpack");
        zip_file(
            &archive,
            &[
                ("overrides/config/a.toml", b"common"),
                ("client-overrides/config/a.toml", b"client"),
            ],
        );

        let destination = dir.path().join("minecraft");
        let mut pack = open(&archive);
        pack.extract_prefix("overrides", &destination)
            .expect("common");
        pack.extract_prefix("client-overrides", &destination)
            .expect("client");

        assert_eq!(
            std::fs::read_to_string(destination.join("config/a.toml")).expect("read"),
            "client"
        );
    }

    #[test]
    fn a_traversing_entry_is_refused_rather_than_sanitized() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("evil.mrpack");
        zip_file(
            &archive,
            &[("overrides/../../../../etc/ephervex-owned", b"pwned")],
        );

        let error = open(&archive)
            .extract_prefix("overrides", &dir.path().join("out"))
            .expect_err("must refuse");
        assert!(matches!(error, PackError::EntryPathUnsafe { .. }));
        assert_eq!(error.message_id(), "error-pack-entry-unsafe");
    }

    #[test]
    fn launcher_metadata_can_never_be_written_by_a_pack() {
        // ADR 0002: pack contents must not be able to overwrite `.launcher/`.
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("evil.mrpack");
        zip_file(
            &archive,
            &[("overrides/.launcher/instance.json", b"{\"id\":\"stolen\"}")],
        );

        let error = open(&archive)
            .extract_prefix("overrides", &dir.path().join("out"))
            .expect_err("must refuse");
        assert!(matches!(error, PackError::EntryReserved { .. }));
    }

    #[test]
    fn a_top_level_launcher_entry_is_refused_even_outside_the_extracted_layer() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("evil.mrpack");
        zip_file(
            &archive,
            &[
                (".launcher/instance.json", b"{}"),
                ("overrides/config/a.toml", b"a"),
            ],
        );

        let error = open(&archive)
            .extract_prefix("overrides", &dir.path().join("out"))
            .expect_err("must refuse");
        assert!(matches!(error, PackError::EntryReserved { .. }));
    }

    #[test]
    fn the_entry_count_limit_is_enforced_when_the_archive_is_opened() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("bomb.mrpack");
        let entries: Vec<(String, Vec<u8>)> = (0..8)
            .map(|index| (format!("overrides/{index}.txt"), b"x".to_vec()))
            .collect();
        let borrowed: Vec<(&str, &[u8])> = entries
            .iter()
            .map(|(name, body)| (name.as_str(), body.as_slice()))
            .collect();
        zip_file(&archive, &borrowed);

        let error = PackArchive::open(
            &archive,
            ExtractionLimits {
                max_entries: 4,
                ..ExtractionLimits::default()
            },
        )
        .expect_err("must refuse");
        assert!(matches!(
            error,
            PackError::LimitExceeded {
                limit: "entry-count",
                ..
            }
        ));
    }

    /// How many central directory headers `zip` parses before the budget stops it.
    fn headers_parsed_before_refusal(path: &Path, max_entries: u64) -> (bool, u64) {
        let budget = HeaderBudget::new(max_entries);
        let file = ArchiveSource::File(File::open(path).expect("open archive"));
        let opened = ZipArchive::new(BudgetedFile {
            file,
            budget: Arc::clone(&budget),
        });
        (opened.is_ok(), budget.seen.load(Ordering::Relaxed))
    }

    fn numbered_entries(count: usize) -> Vec<(String, Vec<u8>)> {
        (0..count)
            .map(|index| (format!("overrides/{index}.txt"), b"x".to_vec()))
            .collect()
    }

    fn write_numbered_zip(path: &Path, count: usize) {
        let entries = numbered_entries(count);
        let borrowed: Vec<(&str, &[u8])> = entries
            .iter()
            .map(|(name, body)| (name.as_str(), body.as_slice()))
            .collect();
        zip_file(path, &borrowed);
    }

    #[test]
    fn central_directory_parsing_stops_once_the_entry_limit_is_crossed() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("many.mrpack");
        write_numbered_zip(&archive, 500);

        let (opened, parsed) = headers_parsed_before_refusal(&archive, 2);
        assert!(!opened, "an over-limit directory must not open");
        assert_eq!(parsed, 3, "parsing must stop at the first excess header");

        let error = PackArchive::open(
            &archive,
            ExtractionLimits {
                max_entries: 2,
                ..ExtractionLimits::default()
            },
        )
        .expect_err("must refuse");
        assert!(matches!(
            error,
            PackError::LimitExceeded {
                limit: "entry-count",
                allowed: 2,
                reached: 3,
            }
        ));
    }

    /// A 200-entry archive followed by a second end record whose directory
    /// parses five headers and then breaks on a sixth. With the gap, that
    /// directory does not end exactly at its end record.
    fn write_archive_with_a_broken_trailing_end_record(
        archive: &Path,
        gap_before_end_record: bool,
    ) {
        write_numbered_zip(archive, 200);
        let mut bytes = std::fs::read(archive).expect("read archive");

        let u16_at =
            |bytes: &[u8], at: usize| usize::from(u16::from_le_bytes([bytes[at], bytes[at + 1]]));
        let end = bytes
            .windows(4)
            .rposition(|window| window == b"PK\x05\x06")
            .expect("end record");
        let mut cursor = usize::try_from(u32::from_le_bytes(
            bytes[end + 16..end + 20].try_into().expect("offset field"),
        ))
        .expect("offset");
        let mut copied = Vec::new();
        for _ in 0..5 {
            let length = 46
                + u16_at(&bytes, cursor + 28)
                + u16_at(&bytes, cursor + 30)
                + u16_at(&bytes, cursor + 32);
            copied.extend_from_slice(&bytes[cursor..cursor + length]);
            cursor += length;
        }
        // A sixth header whose name length runs past the end of the file.
        let mut broken = bytes[cursor..cursor + 46].to_vec();
        broken[28..30].copy_from_slice(&u16::MAX.to_le_bytes());
        copied.extend_from_slice(&broken);

        let directory_offset = u32::try_from(bytes.len()).expect("small archive");
        let directory_size = u32::try_from(copied.len()).expect("small directory");
        bytes.extend_from_slice(&copied);
        if gap_before_end_record {
            bytes.extend_from_slice(&[0; 4]);
        }
        bytes.extend_from_slice(b"PK\x05\x06");
        bytes.extend_from_slice(&[0; 4]); // disk numbers
        bytes.extend_from_slice(&6u16.to_le_bytes()); // entries on this disk
        bytes.extend_from_slice(&6u16.to_le_bytes()); // entries in total
        bytes.extend_from_slice(&directory_size.to_le_bytes());
        bytes.extend_from_slice(&directory_offset.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes()); // comment length
        std::fs::write(archive, bytes).expect("rewrite archive");
    }

    #[test]
    fn an_earlier_end_record_cannot_be_used_to_parse_past_the_entry_limit() {
        // A trailing end record whose directory parses a few headers and then
        // breaks makes `zip` fall back to the previous end record, which
        // declares far more entries. Both candidates draw on one budget.
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("fallback.mrpack");
        write_archive_with_a_broken_trailing_end_record(&archive, true);

        // Five headers from the trailing record, then six from the earlier one.
        let (_, parsed) = headers_parsed_before_refusal(&archive, 10);
        assert_eq!(parsed, 11, "fallback candidates share one entry budget");
        let error = PackArchive::open(
            &archive,
            ExtractionLimits {
                max_entries: 10,
                ..ExtractionLimits::default()
            },
        )
        .expect_err("must refuse");
        assert!(matches!(
            error,
            PackError::LimitExceeded {
                limit: "entry-count",
                ..
            }
        ));
    }

    // `zip` does not fall back past an end record whose directory ends exactly
    // at it, so the earlier record's far larger directory is never parsed.
    #[test]
    fn a_broken_trailing_end_record_that_abuts_its_directory_is_not_fallen_back_from() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("abutting.mrpack");
        write_archive_with_a_broken_trailing_end_record(&archive, false);

        let (opened, parsed) = headers_parsed_before_refusal(&archive, 10);
        assert!(!opened, "the broken trailing record is not recovered from");
        assert_eq!(parsed, 6, "only the trailing record's own headers are read");
        let error =
            PackArchive::open(&archive, ExtractionLimits::default()).expect_err("must refuse");
        assert!(
            matches!(error, PackError::ArchiveInvalid { .. }),
            "{error:?}"
        );
    }

    #[test]
    fn an_archive_with_exactly_the_entry_limit_opens() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("exact.mrpack");
        write_numbered_zip(&archive, 6);

        let pack = PackArchive::open(
            &archive,
            ExtractionLimits {
                max_entries: 6,
                ..ExtractionLimits::default()
            },
        )
        .expect("the limit itself is allowed");
        assert!(pack.contains("overrides/5.txt"));
    }

    /// Rewrites a ZIP32 archive so a ZIP64 end record declares `declared`
    /// entries, over the same directory that really holds `real` of them.
    fn declare_zip64_entry_count(path: &Path, real: u64, declared: u64) {
        let mut bytes = std::fs::read(path).expect("read archive");
        let end = bytes
            .windows(4)
            .rposition(|window| window == b"PK\x05\x06")
            .expect("end record");
        let directory_size = u64::from(u32::from_le_bytes(
            bytes[end + 12..end + 16].try_into().expect("size field"),
        ));
        let directory_offset = u64::from(u32::from_le_bytes(
            bytes[end + 16..end + 20].try_into().expect("offset field"),
        ));
        bytes.truncate(end);

        let record_offset = bytes.len() as u64;
        bytes.extend_from_slice(b"PK\x06\x06");
        bytes.extend_from_slice(&44u64.to_le_bytes()); // record size
        bytes.extend_from_slice(&45u16.to_le_bytes()); // made by
        bytes.extend_from_slice(&45u16.to_le_bytes()); // needed to extract
        bytes.extend_from_slice(&[0; 8]); // disk numbers
        bytes.extend_from_slice(&real.min(declared).to_le_bytes()); // on this disk
        bytes.extend_from_slice(&declared.to_le_bytes()); // in total
        bytes.extend_from_slice(&directory_size.to_le_bytes());
        bytes.extend_from_slice(&directory_offset.to_le_bytes());
        bytes.extend_from_slice(b"PK\x06\x07");
        bytes.extend_from_slice(&0u32.to_le_bytes()); // disk with the record
        bytes.extend_from_slice(&record_offset.to_le_bytes());
        bytes.extend_from_slice(&1u32.to_le_bytes()); // disks
        bytes.extend_from_slice(b"PK\x05\x06");
        bytes.extend_from_slice(&[0; 4]); // disk numbers
        bytes.extend_from_slice(&u16::MAX.to_le_bytes());
        bytes.extend_from_slice(&u16::MAX.to_le_bytes());
        bytes.extend_from_slice(&u32::MAX.to_le_bytes());
        bytes.extend_from_slice(&u32::MAX.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes()); // comment length
        std::fs::write(path, bytes).expect("rewrite archive");
    }

    #[test]
    fn a_zip64_entry_count_over_the_limit_is_refused_before_any_header_is_parsed() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("declared.mrpack");
        write_numbered_zip(&archive, 3);
        declare_zip64_entry_count(&archive, 3, 1 << 40);

        let (opened, declared) = headers_parsed_before_refusal(&archive, 10);
        assert!(!opened, "an over-limit count must not open");
        assert_eq!(declared, 1 << 40, "the declared count is what was refused");

        let error = PackArchive::open(
            &archive,
            ExtractionLimits {
                max_entries: 10,
                ..ExtractionLimits::default()
            },
        )
        .expect_err("must refuse");
        assert!(matches!(
            error,
            PackError::LimitExceeded {
                limit: "entry-count",
                allowed: 10,
                reached,
            } if reached == 1 << 40
        ));
    }

    #[test]
    fn a_zip64_entry_count_at_the_limit_opens() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("zip64.mrpack");
        write_numbered_zip(&archive, 3);
        declare_zip64_entry_count(&archive, 3, 3);

        let pack = PackArchive::open(
            &archive,
            ExtractionLimits {
                max_entries: 3,
                ..ExtractionLimits::default()
            },
        )
        .expect("the limit itself is allowed");
        assert!(pack.contains("overrides/2.txt"));
    }

    #[test]
    fn entry_contents_that_look_like_directory_headers_are_not_counted() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("lookalike.mrpack");
        let body = b"PK\x01\x02".repeat(64);
        zip_file(&archive, &[("manifest.json", &body)]);

        let mut pack = PackArchive::open(
            &archive,
            ExtractionLimits {
                max_entries: 1,
                ..ExtractionLimits::default()
            },
        )
        .expect("one entry fits");
        assert_eq!(pack.read_manifest("manifest.json").expect("read"), body);
    }

    #[test]
    fn one_oversize_entry_is_refused_and_leaves_no_partial_file() {
        // The per-entry ceiling, distinct from the shared total: a single
        // entry that inflates past it must not be written even in part.
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("bomb.mrpack");
        zip_file(&archive, &[("overrides/huge.bin", &vec![b'x'; 8192])]);

        let mut pack = PackArchive::open(
            &archive,
            ExtractionLimits {
                max_entry_bytes: 1024,
                ..ExtractionLimits::default()
            },
        )
        .expect("open");

        let destination = dir.path().join("out");
        let error = pack
            .extract_prefix("overrides", &destination)
            .expect_err("an entry over its own ceiling is refused");
        assert!(
            matches!(
                error,
                PackError::LimitExceeded {
                    limit: "entry-size",
                    allowed: 1024,
                    ..
                }
            ),
            "unexpected error: {error:?}"
        );
        assert!(
            !destination.join("huge.bin").exists(),
            "the partially written entry is removed rather than left behind"
        );
    }

    #[test]
    fn a_symlink_entry_is_refused_rather_than_resolved() {
        // A modpack override tree has no legitimate symlink, and resolving one
        // is how an archive reaches outside the directory it was given.
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("linked.mrpack");
        {
            let file = File::create(&archive).expect("create archive");
            let mut writer = zip::ZipWriter::new(file);
            let options: zip::write::FileOptions<'_, '_, ()> = zip::write::FileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            writer
                .add_symlink("overrides/escape.txt", "/etc/passwd", options)
                .expect("write a symlink entry");
            writer.finish().expect("finish");
        }

        let destination = dir.path().join("out");
        let error = open(&archive)
            .extract_prefix("overrides", &destination)
            .expect_err("a symlink entry is refused");
        assert!(
            matches!(
                error,
                PackError::EntryTypeUnsupported {
                    kind: "symlink",
                    ..
                }
            ),
            "unexpected error: {error:?}"
        );
        assert!(!destination.join("escape.txt").exists());
    }

    #[cfg(unix)]
    #[test]
    fn an_entry_beneath_an_existing_directory_link_is_refused_rather_than_followed() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("pack.mrpack");
        zip_file(&archive, &[("overrides/config/x.toml", b"archive")]);
        let sibling = dir.path().join("sibling");
        std::fs::create_dir_all(&sibling).expect("sibling");
        std::fs::write(sibling.join("x.toml"), b"sibling").expect("sibling file");
        let destination = dir.path().join("out");
        std::fs::create_dir_all(&destination).expect("destination");
        std::os::unix::fs::symlink(&sibling, destination.join("config")).expect("link");

        let error = open(&archive)
            .extract_prefix("overrides", &destination)
            .expect_err("a linked ancestor is refused");

        assert!(
            matches!(error, PackError::EntryPathUnsafe { .. }),
            "unexpected error: {error:?}"
        );
        assert_eq!(
            std::fs::read(sibling.join("x.toml")).expect("read"),
            b"sibling"
        );
    }

    #[cfg(unix)]
    #[test]
    fn an_entry_that_is_itself_an_existing_link_is_refused_rather_than_followed() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("pack.mrpack");
        zip_file(&archive, &[("overrides/config/x.toml", b"archive")]);
        let outside = dir.path().join("outside.toml");
        std::fs::write(&outside, b"outside").expect("outside file");
        let destination = dir.path().join("out");
        std::fs::create_dir_all(destination.join("config")).expect("config");
        std::os::unix::fs::symlink(&outside, destination.join("config/x.toml")).expect("link");

        let error = open(&archive)
            .extract_prefix("overrides", &destination)
            .expect_err("a linked destination file is refused");

        assert!(
            matches!(error, PackError::EntryPathUnsafe { .. }),
            "unexpected error: {error:?}"
        );
        assert_eq!(std::fs::read(&outside).expect("read"), b"outside");
    }

    #[test]
    fn the_size_budget_is_shared_across_layers_rather_than_per_layer() {
        // A bomb split across `overrides/` and `client-overrides/` must not
        // stay under two separate ceilings.
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("bomb.mrpack");
        let payload = vec![b'x'; 4096];
        zip_file(
            &archive,
            &[
                ("overrides/a.bin", &payload),
                ("client-overrides/b.bin", &payload),
            ],
        );

        let mut pack = PackArchive::open(
            &archive,
            ExtractionLimits {
                max_total_bytes: 6000,
                ..ExtractionLimits::default()
            },
        )
        .expect("open");

        let destination = dir.path().join("out");
        pack.extract_prefix("overrides", &destination)
            .expect("the first layer fits");
        let error = pack
            .extract_prefix("client-overrides", &destination)
            .expect_err("the second overruns the shared budget");
        assert!(matches!(
            error,
            PackError::LimitExceeded {
                limit: "total-size",
                ..
            }
        ));
    }

    #[test]
    fn a_manifest_is_read_and_charged_once_however_often_it_is_asked_for() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("pack.mrpack");
        zip_file(&archive, &[("modrinth.index.json", br#"{"name":"x"}"#)]);
        let limits = ExtractionLimits {
            max_entries: 1,
            ..ExtractionLimits::default()
        };

        let mut pack = PackArchive::open(&archive, limits).expect("open");
        let first = pack.read_manifest("modrinth.index.json").expect("first");
        let second = pack.read_manifest("modrinth.index.json").expect("second");
        assert_eq!(first, second);
    }

    #[test]
    fn a_manifest_is_found_under_the_wrapper_or_dot_prefix_detection_selected() {
        for name in [
            "Wrapper/manifest.json",
            "./manifest.json",
            "./Wrapper/manifest.json",
        ] {
            let dir = tempfile::tempdir().expect("temp dir");
            let archive = dir.path().join("pack.zip");
            zip_file(
                &archive,
                &[
                    (name, b"{}"),
                    (&name.replace("manifest.json", "overrides/a.txt"), b"a"),
                ],
            );

            let mut pack = open(&archive);
            assert_eq!(pack.format(), Some(PackFormat::CurseForgePack), "{name}");
            assert_eq!(
                pack.read_manifest("manifest.json").expect("read"),
                b"{}",
                "{name}"
            );
            assert!(pack.contains_layer("overrides"), "{name}");
        }
    }

    #[test]
    fn a_manifest_is_read_by_name_and_a_missing_one_says_so() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("pack.mrpack");
        zip_file(&archive, &[("modrinth.index.json", br#"{"name":"x"}"#)]);

        let mut pack = open(&archive);
        assert_eq!(pack.format(), Some(PackFormat::ModrinthPack));
        assert!(pack.contains("modrinth.index.json"));
        assert_eq!(
            pack.read_manifest("modrinth.index.json").expect("read"),
            br#"{"name":"x"}"#
        );

        let error = pack
            .read_manifest("manifest.json")
            .expect_err("not present");
        assert!(matches!(
            error,
            PackError::ManifestMissing {
                entry: "manifest.json"
            }
        ));
    }

    #[test]
    fn a_file_that_is_not_a_zip_is_refused_with_its_own_path() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("not-a-pack.mrpack");
        std::fs::write(&path, b"this is not a zip").expect("write");

        let error = PackArchive::open(&path, ExtractionLimits::default()).expect_err("must refuse");
        assert!(matches!(error, PackError::ArchiveInvalid { .. }));
        assert_eq!(error.failing_path(), Some(path));
    }
}
