//! Moving an instance or server directory to a different storage root.
//!
//! # Why this is not the tree copy
//!
//! [`crate::copy`] deliberately does not follow a symlinked directory, and
//! reports it instead, because a user who links `mods/` into a shared folder
//! means "use these mods" rather than "give me a second copy of them". That is
//! right for a duplicate and wrong for a move: the instance is not gaining a
//! second existence, it is changing address, and a link it had before the move
//! is a link it still has afterwards.
//!
//! A dedicated server makes the difference concrete. Its `libraries` is a link
//! into the shared library store, so moving one with the copy's rules would
//! produce a server whose libraries are gone.
//!
//! Links are therefore recreated verbatim. Their targets lie outside the tree
//! being moved, so the same target still means the same thing at the new
//! address.
//!
//! # Why a rename is not enough on its own
//!
//! The temporary root comes from `std::env::temp_dir()`, which on a normal
//! Linux desktop is tmpfs, while the data root is on a disk. `rename` between
//! them fails with `CrossesDevices`, so copying and then removing the source is
//! the ordinary path rather than the exceptional one, and the rename is the
//! fast path for the case where both roots happen to share a filesystem.
//!
//! # Why a copy is staged
//!
//! A copy takes as long as the tree is large, and an interruption must never
//! leave part of a host at the address the host is moving to: reconciliation
//! would take it for the whole host once the source is gone. So a copy is made
//! into a hidden directory beside the destination, flushed, and renamed into
//! place in one step (ADR 0025).
//!
//! The flush covers exactly the files and directories the copy wrote, and runs
//! on a bounded pool beside the copy, so its cost does not grow as one device
//! round trip per entry. A filesystem-wide flush would also wait for every
//! unrelated dirty page on the data root's filesystem, and its error reporting
//! varies with the filesystem, so it is not used.
//!
//! # Why names are checked before a copy
//!
//! Filesystems differ in how long a name may be, and a copy only meets the
//! limit after writing everything before it. The tree's names are checked
//! against the destination's own limit first, and a tree that does not fit is
//! refused untouched rather than renamed or shortened.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, SyncSender};
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::removal::remove_tree_if_present;

/// What a relocation moved.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RelocationReport {
    pub files: usize,
    pub directories: usize,
    /// Symlinks recreated at the destination, pointing where they pointed.
    pub links: usize,
    /// Whether the whole tree moved as one rename, which is atomic and leaves
    /// no window in which the instance exists twice.
    pub renamed: bool,
}

/// A relocation failure and the entry it is about.
///
/// The entry is what a user can act on: a name too long for the destination
/// filesystem or a file that cannot be read is fixed at that entry, which a bare
/// `std::io::Error` does not name.
#[derive(Debug, thiserror::Error)]
#[error("{source}")]
pub(crate) struct RelocationError {
    /// For a failure on one entry of the tree being moved, the entry's address
    /// in that tree, so the user can find it. For a failure on the move itself,
    /// such as creating the destination, the destination's location. `None`
    /// when no location is known.
    pub path: Option<PathBuf>,
    #[source]
    pub source: std::io::Error,
}

impl RelocationError {
    fn without_path(source: std::io::Error) -> Self {
        Self { path: None, source }
    }
}

/// Names `path` as the location of an I/O failure.
fn at(path: &Path) -> impl FnOnce(std::io::Error) -> RelocationError + use<'_> {
    move |source| RelocationError {
        path: Some(path.to_path_buf()),
        source,
    }
}

/// Names a refused move reports, enough to recognize the cause without listing
/// a tree's every entry.
const NAME_LIMIT_EXAMPLES: usize = 3;

/// Entries whose names are longer than the destination filesystem allows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NameLimitExceeded {
    /// The longest name, in bytes, the destination filesystem accepts.
    pub limit: usize,
    /// How many entries of the tree have a longer name.
    pub count: usize,
    /// The first few such entries, relative to the root being moved.
    pub examples: Vec<PathBuf>,
}

/// Why a relocation did not happen.
#[derive(Debug, thiserror::Error)]
pub(crate) enum RelocationFailure {
    /// The tree has names the destination filesystem cannot hold. Nothing was
    /// copied, and the source is untouched.
    #[error("{} names are longer than the {} bytes the destination allows", .0.count, .0.limit)]
    NamesTooLong(NameLimitExceeded),
    /// A step on one entry, or on the move itself, failed.
    #[error(transparent)]
    Entry(#[from] RelocationError),
}

/// What a staging directory's name ends with.
const STAGE_SUFFIX: &str = ".moving";

/// Entries flushed at once. A device or network share overlaps many
/// outstanding flushes far better than it serves them one at a time.
const FLUSH_WORKERS: usize = 16;

/// Entries copied but not yet picked up by a flush worker. Together with the
/// workers this bounds the descriptors held open however many files a tree has.
const FLUSH_QUEUE: usize = 64;

/// Moves `source` to `destination`, keeping symlinks as symlinks.
///
/// `destination` must not already exist: this is a move onto a free path, not a
/// merge into an occupied one. The tree arrives there in one rename either way.
/// A copy leaves `source` in place for the caller to remove once the move is
/// recorded. The caller holds the move's claim, so a staging directory an
/// interrupted copy left is this move's to replace.
pub(crate) fn relocate_tree(
    source: &Path,
    destination: &Path,
    progress: &mut dyn FnMut(usize),
) -> Result<RelocationReport, RelocationFailure> {
    if let Some(parent) = destination.parent() {
        std::fs::create_dir_all(parent).map_err(at(parent))?;
    }
    discard_stage_of(destination)?;

    if rename_is_allowed() {
        match std::fs::rename(source, destination) {
            Ok(()) => {
                // Durable before the caller records the move, like a copy.
                crate::atomic::sync_parent(destination).map_err(at(destination))?;
                crate::atomic::sync_parent(source).map_err(at(source))?;
                return Ok(RelocationReport {
                    renamed: true,
                    ..RelocationReport::default()
                });
            }
            Err(error) if error.kind() == std::io::ErrorKind::CrossesDevices => {}
            Err(error) => return Err(at(destination)(error).into()),
        }
    }

    // A rename keeps every name as it is, so only a copy can meet a limit the
    // source filesystem did not have.
    if let Some(parent) = destination.parent() {
        let limit = name_limit_of(parent).map_err(at(parent))?;
        if let Some(exceeded) = names_beyond_limit(source, limit).map_err(at(source))? {
            return Err(RelocationFailure::NamesTooLong(exceeded));
        }
    }
    Ok(copy_through_stage(source, destination, progress)?)
}

/// The longest file name, in bytes, that the filesystem holding `directory`
/// accepts. Asked of the filesystem rather than assumed, because it differs
/// between filesystems and an encrypted home directory is far below the usual.
fn name_limit_of(directory: &Path) -> std::io::Result<usize> {
    #[cfg(test)]
    if let Some(limit) = NAME_LIMIT.get() {
        return Ok(limit);
    }
    let limit = rustix::fs::statvfs(directory)?.f_namemax;
    Ok(usize::try_from(limit).unwrap_or(usize::MAX))
}

/// The entries under `source` whose names are longer than `limit` bytes, or
/// `None` when every name fits. Entries a copy skips are not counted, and a
/// symlink's target is text rather than a name in the tree.
fn names_beyond_limit(source: &Path, limit: usize) -> std::io::Result<Option<NameLimitExceeded>> {
    let mut exceeded = NameLimitExceeded {
        limit,
        count: 0,
        examples: Vec::new(),
    };
    collect_long_names(source, Path::new(""), &mut exceeded)?;
    Ok((exceeded.count > 0).then_some(exceeded))
}

fn collect_long_names(
    directory: &Path,
    relative: &Path,
    exceeded: &mut NameLimitExceeded,
) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;

    for entry in std::fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        let kind = std::fs::symlink_metadata(&path)?.file_type();
        if !(kind.is_symlink() || kind.is_dir() || kind.is_file()) {
            continue;
        }
        let name = entry.file_name();
        let shown = relative.join(&name);
        if name.as_bytes().len() > exceeded.limit {
            exceeded.count += 1;
            if exceeded.examples.len() < NAME_LIMIT_EXAMPLES {
                exceeded.examples.push(shown.clone());
            }
        }
        if kind.is_dir() {
            collect_long_names(&path, &shown, exceeded)?;
        }
    }
    Ok(())
}

/// The fallback for a destination on another filesystem.
fn copy_through_stage(
    source: &Path,
    destination: &Path,
    progress: &mut dyn FnMut(usize),
) -> Result<RelocationReport, RelocationError> {
    let stage = stage_for(destination).map_err(at(destination))?;
    let mut report = RelocationReport::default();
    let copied = copy_into(source, &stage, progress, &mut report)
        .and_then(|()| std::fs::rename(&stage, destination).map_err(at(destination)));
    if let Err(error) = copied {
        // Best effort: the next move of this host discards it too.
        let _ = discard_stage(destination);
        return Err(error);
    }
    // The rename has to be durable before the caller records the move, or a
    // crash could leave a record naming a directory that is not there.
    if let Err(error) = crate::atomic::sync_parent(destination) {
        let _ = discard_tree(destination);
        return Err(at(destination)(error));
    }
    Ok(report)
}

/// Deletes the tree at `path`.
///
/// Renamed aside first, so a deletion that fails partway leaves nothing at
/// `path` that could pass for the host.
pub(crate) fn discard_tree(path: &Path) -> std::io::Result<()> {
    #[cfg(test)]
    if FAIL_DISCARD_OF.with_borrow(|refused| refused.as_deref() == Some(path)) {
        return Err(std::io::Error::other("discarding is refused"));
    }
    discard_stage(path)?;
    match std::fs::rename(path, stage_for(path)?) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
        Ok(()) => {}
    }
    discard_stage(path)
}

/// Where a copy into `destination` is made before it is renamed into place:
/// hidden, and beside it so that rename stays on one filesystem.
fn stage_for(destination: &Path) -> std::io::Result<PathBuf> {
    let name = destination
        .file_name()
        .ok_or_else(|| std::io::Error::other("a move's destination has no name"))?;
    let mut hidden = std::ffi::OsString::from(".");
    hidden.push(name);
    hidden.push(STAGE_SUFFIX);
    Ok(destination.with_file_name(hidden))
}

/// The destination name of a copy that was never renamed into place, if
/// `directory` is one.
pub(crate) fn staged_name(directory: &Path) -> Option<&str> {
    directory
        .file_name()?
        .to_str()?
        .strip_prefix('.')?
        .strip_suffix(STAGE_SUFFIX)
}

fn discard_stage(destination: &Path) -> std::io::Result<()> {
    remove_tree_if_present(&stage_for(destination)?)
}

/// [`discard_stage`], naming the staging directory when it cannot be removed.
fn discard_stage_of(destination: &Path) -> Result<(), RelocationError> {
    let stage = stage_for(destination).map_err(at(destination))?;
    remove_tree_if_present(&stage).map_err(at(&stage))
}

/// Removes a staging directory that holds nothing but directories, which is
/// all a copy killed before its first file landed has made. Returns whether it
/// was removed.
///
/// A file, link, or other entry anywhere in the tree is copied content, and the
/// whole tree is then left alone. The caller holds the host's claim, so no move
/// is filling the stage while it is checked and removed.
pub(crate) fn discard_stage_without_content(stage: &Path) -> std::io::Result<bool> {
    if !holds_only_directories(stage)? {
        return Ok(false);
    }
    remove_directories(stage)?;
    Ok(true)
}

fn holds_only_directories(path: &Path) -> std::io::Result<bool> {
    if !std::fs::symlink_metadata(path)?.file_type().is_dir() {
        return Ok(false);
    }
    for entry in std::fs::read_dir(path)? {
        if !holds_only_directories(&entry?.path())? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Removes directories deepest first with `remove_dir`, which refuses a
/// directory that is not empty, so an entry that appeared since the check
/// survives. Anything that is no longer a real directory is an error, so a
/// link swapped in since the check is never entered.
fn remove_directories(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let metadata = std::fs::symlink_metadata(path)?;
    if !metadata.file_type().is_dir() {
        return Err(std::io::Error::other(
            "a staging entry stopped being a directory",
        ));
    }
    // A copied directory can carry a mode that forbids removing its entries.
    let mode = metadata.permissions().mode();
    if mode & 0o700 != 0o700 {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode | 0o700))?;
    }
    for entry in std::fs::read_dir(path)? {
        remove_directories(&entry?.path())?;
    }
    std::fs::remove_dir(path)
}

/// Copies `source` into the new directory `destination` and flushes everything
/// it wrote, returning only once all of it is durable.
fn copy_into(
    source: &Path,
    destination: &Path,
    progress: &mut dyn FnMut(usize),
    report: &mut RelocationReport,
) -> Result<(), RelocationError> {
    flush_concurrently(|flusher| {
        create_private_directory(destination).map_err(at(destination))?;
        copy_entries(source, destination, progress, report, flusher)
    })
}

/// Creates `directory`, private while it fills; the source's mode is applied
/// after its entries.
fn create_private_directory(directory: &Path) -> std::io::Result<()> {
    std::os::unix::fs::DirBuilderExt::mode(&mut std::fs::DirBuilder::new(), 0o700).create(directory)
}

/// Copies the directory `source` into `destination`, which exists, naming
/// `source`'s entries when one fails: they are what the user can rename or
/// remove, where the copy being made is hidden and discarded.
fn copy_entries(
    source: &Path,
    destination: &Path,
    progress: &mut dyn FnMut(usize),
    report: &mut RelocationReport,
    flusher: &Flusher<'_>,
) -> Result<(), RelocationError> {
    use std::os::unix::fs::PermissionsExt;

    let source_permissions = std::fs::Permissions::from_mode(
        std::fs::metadata(source)
            .map_err(at(source))?
            .permissions()
            .mode()
            & 0o7777,
    );
    report.directories += 1;

    for entry in std::fs::read_dir(source).map_err(at(source))? {
        let entry = entry.map_err(at(source))?;
        let from = entry.path();
        let to = destination.join(entry.file_name());
        // `symlink_metadata` describes the entry itself; a directory entry's
        // own `file_type` can be `Unknown` on some filesystems.
        let kind = std::fs::symlink_metadata(&from)
            .map_err(at(&from))?
            .file_type();

        if kind.is_symlink() {
            // The target is copied as text, without resolving it. A link whose
            // target is already gone is still the link the instance had.
            let target = std::fs::read_link(&from).map_err(at(&from))?;
            std::os::unix::fs::symlink(target, &to).map_err(at(&from))?;
            report.links += 1;
        } else if kind.is_dir() {
            create_private_directory(&to).map_err(at(&from))?;
            copy_entries(&from, &to, progress, report, flusher)?;
        } else if kind.is_file() {
            flusher.submit(copy_file(&from, &to)?, &from)?;
            report.files += 1;
            progress(report.files);
        }
        // Anything else -- a socket, a fifo, a device node -- has no business
        // in an instance directory and is not something to reproduce.
    }
    // Opened before the mode narrows, so even an unreadable directory flushes.
    // Flushed before the rename that publishes it, like every file in it.
    let directory = File::open(destination).map_err(at(source))?;
    directory
        .set_permissions(source_permissions)
        .map_err(at(source))?;
    flusher.submit(directory, source)
}

/// Copies one file and returns it, written and with its mode applied but not
/// yet flushed. A failure names `from`, whichever of the two files it was on.
fn copy_file(from: &Path, to: &Path) -> Result<File, RelocationError> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

    let mut input = File::open(from).map_err(at(from))?;
    let permissions = input.metadata().map_err(at(from))?.permissions();
    // Created with the source's mode, so a private file is never readable by
    // others while it is copied.
    let mut output = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(permissions.mode())
        .open(to)
        .map_err(at(from))?;
    std::io::copy(&mut input, &mut output).map_err(at(from))?;
    // The mode above is narrowed by the umask; the source's is kept exactly.
    output.set_permissions(permissions).map_err(at(from))?;
    Ok(output)
}

/// A written file or directory waiting to be flushed, and the entry of the
/// tree being moved that it is a copy of.
type Pending = (File, PathBuf);

/// Hands written files and directories to the workers that flush them.
struct Flusher<'a> {
    queue: SyncSender<Pending>,
    failure: &'a Mutex<Option<RelocationError>>,
}

impl Flusher<'_> {
    /// Queues `entry`, the copy of `origin`, to be flushed, waiting while the
    /// workers are saturated. Refuses once any flush has failed, so a copy stops
    /// early; the flush's own error is what `flush_concurrently` reports.
    fn submit(&self, entry: File, origin: &Path) -> Result<(), RelocationError> {
        let refused = || at(origin)(std::io::Error::other("an earlier flush failed"));
        if lock(self.failure).is_some() {
            return Err(refused());
        }
        self.queue
            .send((entry, origin.to_path_buf()))
            .map_err(|_| refused())
    }
}

/// Runs `copy`, which submits what it writes, and returns once every submitted
/// entry has been flushed. A flush failure is reported ahead of the copy's own
/// error, because the copy only stopped because of it.
fn flush_concurrently<T>(
    copy: impl FnOnce(&Flusher<'_>) -> Result<T, RelocationError>,
) -> Result<T, RelocationError> {
    let (queue, pending) = std::sync::mpsc::sync_channel(FLUSH_QUEUE);
    let pending = Mutex::new(pending);
    let failure = Mutex::new(None);
    let (pending_ref, failure_ref) = (&pending, &failure);

    let copied = std::thread::scope(move |scope| {
        let mut workers = 0;
        for _ in 0..FLUSH_WORKERS {
            let spawned = std::thread::Builder::new()
                .spawn_scoped(scope, move || flush_submitted(pending_ref, failure_ref));
            match spawned {
                Ok(_) => workers += 1,
                // Fewer workers only slow the flush; none would block the copy.
                Err(error) if workers == 0 => return Err(RelocationError::without_path(error)),
                Err(_) => break,
            }
        }
        // Dropped on return, which closes the queue and lets the workers end.
        let flusher = Flusher {
            queue,
            failure: failure_ref,
        };
        copy(&flusher)
    });

    match lock(&failure).take() {
        Some(error) => Err(error),
        None => copied,
    }
}

/// A worker: flushes entries until the queue closes. After a failure it keeps
/// draining without flushing, so the copy is never left blocked on a full queue.
fn flush_submitted(pending: &Mutex<Receiver<Pending>>, failure: &Mutex<Option<RelocationError>>) {
    loop {
        let received = lock(pending).recv();
        let Ok((entry, origin)) = received else {
            return;
        };
        if lock(failure).is_some() {
            continue;
        }
        if let Err(error) = entry.sync_all() {
            lock(failure).get_or_insert(at(&origin)(error));
        }
    }
}

/// Locks `mutex`, treating a worker that panicked as no reason to lose the
/// state, since every critical section here leaves it consistent.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
thread_local! {
    static FORCE_COPY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static NAME_LIMIT: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    static FAIL_DISCARD_OF: std::cell::RefCell<Option<PathBuf>> =
        const { std::cell::RefCell::new(None) };
}

/// Makes this thread's removal of the tree at `path` fail, so a move whose old
/// copy cannot be removed is reachable without depending on file permissions.
/// `None` restores removal.
#[cfg(test)]
pub(crate) fn fail_discarding(path: Option<PathBuf>) {
    FAIL_DISCARD_OF.set(path);
}

/// Makes this thread's moves copy even where a rename would work. Every test
/// environment keeps its roots on one filesystem, where the copy users take
/// from a tmpfs temporary root is otherwise never reached.
#[cfg(test)]
pub(crate) fn force_copy(on: bool) {
    FORCE_COPY.set(on);
}

/// Makes this thread's destination accept names of at most `limit` bytes, so a
/// refusal is reachable without a filesystem that has a small limit. `None`
/// asks the filesystem again.
#[cfg(test)]
pub(crate) fn limit_names_to(limit: Option<usize>) {
    NAME_LIMIT.set(limit);
}

fn rename_is_allowed() -> bool {
    #[cfg(test)]
    {
        !FORCE_COPY.get()
    }
    #[cfg(not(test))]
    {
        true
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn write(path: &Path, contents: &str) {
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(path, contents).expect("write");
    }

    fn ignore_progress() -> impl FnMut(usize) {
        |_| {}
    }

    #[test]
    fn a_relocated_tree_keeps_its_shape_and_leaves_nothing_behind() {
        let base = tempfile::tempdir().expect("temp dir");
        let source = base.path().join("source");
        let destination = base.path().join("destination");

        write(&source.join("minecraft/options.txt"), "guiScale:2\n");
        write(&source.join("minecraft/mods/example.jar"), "not a jar");
        write(&source.join(".launcher/instance.json"), "{}");
        std::fs::create_dir_all(source.join("minecraft/saves")).expect("mkdir");

        let report =
            relocate_tree(&source, &destination, &mut ignore_progress()).expect("relocate");

        assert!(report.renamed, "one filesystem is one rename");
        assert!(!source.exists(), "the instance is not in two places");
        assert_eq!(
            std::fs::read_to_string(destination.join("minecraft/options.txt")).expect("read"),
            "guiScale:2\n"
        );
        assert!(destination.join("minecraft/mods/example.jar").is_file());
        assert!(destination.join("minecraft/saves").is_dir());
        assert!(destination.join(".launcher/instance.json").is_file());
    }

    /// The case the tree copy gets deliberately wrong. A server's `libraries`
    /// is a link into the shared store, so a move that dropped it would produce
    /// a server that cannot start.
    #[test]
    fn a_symlinked_directory_survives_a_relocation_as_a_link() {
        let base = tempfile::tempdir().expect("temp dir");
        let source = base.path().join("source");
        let destination = base.path().join("destination");
        let shared = base.path().join("shared/libraries");
        write(&shared.join("net/example/library.jar"), "a shared library");

        std::fs::create_dir_all(source.join("server")).expect("mkdir");
        std::os::unix::fs::symlink(&shared, source.join("server/libraries")).expect("link");
        write(
            &source.join("server/server.properties"),
            "online-mode=false\n",
        );

        let report =
            copy_through_stage(&source, &destination, &mut ignore_progress()).expect("copy");

        assert_eq!(report.links, 1);
        assert_eq!(
            report.files, 1,
            "the link's contents are not copied by value"
        );
        let moved = destination.join("server/libraries");
        assert!(
            std::fs::symlink_metadata(&moved)
                .expect("the link is there")
                .file_type()
                .is_symlink(),
            "the link has to arrive as a link, not as a copy of what it points at"
        );
        assert_eq!(std::fs::read_link(&moved).expect("target"), shared);
        assert!(
            moved.join("net/example/library.jar").is_file(),
            "and it still resolves to the shared store"
        );
    }

    #[test]
    fn a_symlinked_file_arrives_as_a_link_rather_than_as_its_contents() {
        let base = tempfile::tempdir().expect("temp dir");
        let source = base.path().join("source");
        let destination = base.path().join("destination");
        let outside = base.path().join("outside/debug.jar");
        write(&outside, "a local build under test");

        std::fs::create_dir_all(source.join("minecraft/mods")).expect("mkdir");
        std::os::unix::fs::symlink(&outside, source.join("minecraft/mods/debug.jar"))
            .expect("link");

        copy_through_stage(&source, &destination, &mut ignore_progress()).expect("copy");

        let moved = destination.join("minecraft/mods/debug.jar");
        assert!(
            std::fs::symlink_metadata(&moved)
                .expect("the link is there")
                .file_type()
                .is_symlink()
        );
        assert_eq!(std::fs::read_link(&moved).expect("target"), outside);
    }

    /// A link into the instance's own tree keeps working, because the shape
    /// around it is the same at the new address.
    #[test]
    fn a_relative_link_inside_the_tree_still_resolves_after_the_move() {
        let base = tempfile::tempdir().expect("temp dir");
        let source = base.path().join("source");
        let destination = base.path().join("destination");

        write(&source.join("minecraft/config/example.toml"), "value = 1\n");
        std::os::unix::fs::symlink("config/example.toml", source.join("minecraft/current.toml"))
            .expect("link");

        copy_through_stage(&source, &destination, &mut ignore_progress()).expect("copy");

        assert_eq!(
            std::fs::read_to_string(destination.join("minecraft/current.toml")).expect("read"),
            "value = 1\n"
        );
    }

    #[test]
    fn a_broken_link_is_carried_over_rather_than_failing_the_move() {
        let base = tempfile::tempdir().expect("temp dir");
        let source = base.path().join("source");
        let destination = base.path().join("destination");

        std::fs::create_dir_all(&source).expect("mkdir");
        std::os::unix::fs::symlink(base.path().join("nothing-here"), source.join("dangling"))
            .expect("link");
        write(&source.join("real.txt"), "still copied");

        let report =
            copy_through_stage(&source, &destination, &mut ignore_progress()).expect("copy");

        assert_eq!(report.links, 1);
        assert_eq!(report.files, 1);
        assert!(
            std::fs::symlink_metadata(destination.join("dangling"))
                .expect("the link is there")
                .file_type()
                .is_symlink()
        );
    }

    #[test]
    fn a_failed_relocation_leaves_the_source_where_it_was() {
        let base = tempfile::tempdir().expect("temp dir");
        let source = base.path().join("source");
        // A file, so creating the destination directory under it cannot work.
        let destination = base.path().join("occupied/destination");
        write(&source.join("minecraft/options.txt"), "guiScale:2\n");
        write(&base.path().join("occupied"), "not a directory");

        let error = relocate_tree(&source, &destination, &mut ignore_progress())
            .expect_err("a destination under a file cannot be created");

        assert!(source.join("minecraft/options.txt").is_file(), "{error}");
    }

    /// The failure of a step on one entry, which is what every refusal other
    /// than the names a destination cannot hold is.
    fn entry_failure(failure: RelocationFailure) -> RelocationError {
        match failure {
            RelocationFailure::Entry(error) => error,
            other @ RelocationFailure::NamesTooLong(_) => {
                panic!("expected a failure on one entry, got {other:?}")
            }
        }
    }

    #[test]
    fn a_failure_creating_the_destination_names_where_the_files_were_going() {
        let base = tempfile::tempdir().expect("temp dir");
        let source = base.path().join("source");
        write(&source.join("minecraft/options.txt"), "guiScale:2\n");
        write(&base.path().join("occupied"), "not a directory");

        let error = entry_failure(
            relocate_tree(
                &source,
                &base.path().join("occupied/destination"),
                &mut ignore_progress(),
            )
            .expect_err("a destination under a file cannot be created"),
        );

        assert_eq!(
            error.path.as_deref(),
            Some(base.path().join("occupied").as_path())
        );
    }

    #[test]
    fn a_copy_that_cannot_read_an_entry_names_that_entry() {
        use std::os::unix::fs::MetadataExt;

        // Permission bits do not bind the superuser, so nothing would fail.
        if std::fs::metadata("/proc/self").expect("stat").uid() == 0 {
            return;
        }
        let base = tempfile::tempdir().expect("temp dir");
        let source = base.path().join("source");
        let destination = base.path().join("destination");
        let unreadable = source.join("minecraft/mods/sealed.jar");
        write(&source.join("minecraft/options.txt"), "guiScale:2\n");
        write(&unreadable, "jar");
        chmod(&unreadable, 0o000);

        force_copy(true);
        let error = entry_failure(
            relocate_tree(&source, &destination, &mut ignore_progress())
                .expect_err("an unreadable file cannot be copied"),
        );
        force_copy(false);

        assert_eq!(error.path.as_deref(), Some(unreadable.as_path()));
        assert_eq!(error.source.kind(), std::io::ErrorKind::PermissionDenied);
        assert!(!destination.exists());
    }

    #[test]
    fn a_failed_flush_names_the_entry_it_was_for() {
        let result = flush_concurrently(|flusher| {
            flusher.submit(
                File::open("/dev/null").expect("open"),
                Path::new("/instance/minecraft/saves/level.dat"),
            )
        });

        let error = result.expect_err("a flush that fails is the copy's failure");
        assert_eq!(
            error.path.as_deref(),
            Some(Path::new("/instance/minecraft/saves/level.dat"))
        );
    }

    #[test]
    fn an_interrupted_copy_leaves_nothing_at_the_destination() {
        let base = tempfile::tempdir().expect("temp dir");
        let source = base.path().join("source");
        let destination = base.path().join("destination");
        for name in ["one.jar", "two.jar", "three.jar"] {
            write(&source.join("minecraft/mods").join(name), name);
        }

        crate::test_support::interrupt_copy_after(&source, &destination, 1);

        assert!(!destination.exists());
        assert_eq!(
            staged_name(&stage_for(&destination).expect("stage")),
            Some("destination")
        );
        assert!(source.join("minecraft/mods/one.jar").is_file());
    }

    #[test]
    fn a_move_replaces_what_an_interrupted_copy_left() {
        let base = tempfile::tempdir().expect("temp dir");
        let source = base.path().join("source");
        let destination = base.path().join("destination");
        for name in ["one.jar", "two.jar", "three.jar"] {
            write(&source.join("minecraft/mods").join(name), name);
        }
        crate::test_support::interrupt_copy_after(&source, &destination, 1);

        force_copy(true);
        let report = relocate_tree(&source, &destination, &mut ignore_progress()).expect("move");
        force_copy(false);

        assert!(!report.renamed);
        assert_eq!(report.files, 3);
        assert!(!stage_for(&destination).expect("stage").exists());
        assert!(
            source.is_dir(),
            "the caller removes the source once it is recorded"
        );
    }

    #[test]
    fn a_copied_file_keeps_its_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let base = tempfile::tempdir().expect("temp dir");
        let source = base.path().join("source");
        let destination = base.path().join("destination");
        write(&source.join("server/run.sh"), "#!/bin/sh\n");
        std::fs::set_permissions(
            source.join("server/run.sh"),
            std::fs::Permissions::from_mode(0o755),
        )
        .expect("chmod");

        copy_through_stage(&source, &destination, &mut ignore_progress()).expect("copy");

        let mode = std::fs::metadata(destination.join("server/run.sh"))
            .expect("copied")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o755);
    }

    fn mode_of(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).expect("stat").permissions().mode() & 0o7777
    }

    fn chmod(path: &Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).expect("chmod");
    }

    #[test]
    fn copied_directories_keep_their_permissions_whatever_the_umask() {
        let base = tempfile::tempdir().expect("temp dir");
        let source = base.path().join("source");
        let destination = base.path().join("destination");
        write(&source.join("private/world/level.dat"), "data");
        write(&source.join("open/readme.txt"), "text");
        chmod(&source.join("private/world"), 0o700);
        chmod(&source.join("private"), 0o750);
        chmod(&source.join("open"), 0o777);
        chmod(&source, 0o700);

        copy_through_stage(&source, &destination, &mut ignore_progress()).expect("copy");

        assert_eq!(mode_of(&destination), 0o700, "the tree root");
        assert_eq!(mode_of(&destination.join("private")), 0o750);
        assert_eq!(mode_of(&destination.join("private/world")), 0o700);
        assert_eq!(mode_of(&destination.join("open")), 0o777);
    }

    #[test]
    fn a_read_only_directory_is_copied_with_its_entries_and_its_mode() {
        let base = tempfile::tempdir().expect("temp dir");
        let source = base.path().join("source");
        let destination = base.path().join("destination");
        write(&source.join("frozen/inner/file.txt"), "kept");
        chmod(&source.join("frozen/inner"), 0o500);
        chmod(&source.join("frozen"), 0o555);

        let copied = copy_through_stage(&source, &destination, &mut ignore_progress());

        // Let the temporary directory clean up after itself.
        remove_tree_if_present(&source).expect("remove source");
        copied.expect("copy");
        assert_eq!(mode_of(&destination.join("frozen")), 0o555);
        assert_eq!(mode_of(&destination.join("frozen/inner")), 0o500);
        assert_eq!(
            std::fs::read_to_string(destination.join("frozen/inner/file.txt")).expect("read"),
            "kept"
        );
        discard_tree(&destination).expect("a read-only tree can be discarded");
        assert!(!destination.exists());
    }

    #[test]
    fn an_interrupted_copy_of_read_only_directories_is_replaced_by_the_next_move() {
        let base = tempfile::tempdir().expect("temp dir");
        let source = base.path().join("source");
        let destination = base.path().join("destination");
        write(&source.join("frozen/one.jar"), "one");
        write(&source.join("frozen/two.jar"), "two");
        chmod(&source.join("frozen"), 0o555);
        // A copy that finished but was never renamed into place.
        let stage = stage_for(&destination).expect("stage");
        let mut leftover = RelocationReport::default();
        copy_into(&source, &stage, &mut ignore_progress(), &mut leftover).expect("stage");
        assert_eq!(mode_of(&stage.join("frozen")), 0o555);

        force_copy(true);
        let moved = relocate_tree(&source, &destination, &mut ignore_progress());
        force_copy(false);

        remove_tree_if_present(&source).expect("remove source");
        let report = moved.expect("the leftover stage is discarded");
        assert_eq!(report.files, 2);
        assert_eq!(mode_of(&destination.join("frozen")), 0o555);
        assert!(!stage_for(&destination).expect("stage").exists());
        discard_tree(&destination).expect("discard");
    }

    #[test]
    fn removing_a_staging_skeleton_never_enters_a_link_swapped_in_for_a_directory() {
        let base = tempfile::tempdir().expect("temp dir");
        let outside = base.path().join("outside");
        std::fs::create_dir_all(outside.join("inner")).expect("mkdir");
        chmod(&outside.join("inner"), 0o500);
        let stage = base.path().join("stage");
        std::fs::create_dir_all(&stage).expect("mkdir");
        std::os::unix::fs::symlink(&outside, stage.join("mods")).expect("link");

        remove_directories(&stage).expect_err("a link is not a directory to remove");

        assert!(outside.join("inner").is_dir());
        assert_eq!(mode_of(&outside.join("inner")), 0o500);
        chmod(&outside.join("inner"), 0o700);
    }

    #[test]
    fn a_staging_directory_is_kept_when_a_link_sits_anywhere_in_it() {
        let base = tempfile::tempdir().expect("temp dir");
        let stage = base.path().join("stage");
        std::fs::create_dir_all(stage.join("minecraft")).expect("mkdir");
        std::os::unix::fs::symlink(base.path(), stage.join("minecraft/linked")).expect("link");

        assert!(!discard_stage_without_content(&stage).expect("checked"));
        assert!(stage.join("minecraft").is_dir());
    }

    #[test]
    fn a_staging_skeleton_without_content_is_discarded() {
        let base = tempfile::tempdir().expect("temp dir");
        let stage = base.path().join("stage");
        std::fs::create_dir_all(stage.join("minecraft/mods")).expect("mkdir");

        assert!(discard_stage_without_content(&stage).expect("discard"));
        assert!(!stage.exists());
    }

    #[test]
    fn a_discarded_tree_leaves_nothing_behind() {
        let base = tempfile::tempdir().expect("temp dir");
        let source = base.path().join("source");
        let destination = base.path().join("destination");
        write(&source.join("minecraft/options.txt"), "guiScale:2\n");
        copy_through_stage(&source, &destination, &mut ignore_progress()).expect("copy");

        discard_tree(&destination).expect("discard");

        assert!(!destination.exists());
        assert!(!stage_for(&destination).expect("stage").exists());
    }

    #[test]
    fn a_tree_larger_than_the_flush_queue_and_workers_is_copied_and_flushed() {
        let base = tempfile::tempdir().expect("temp dir");
        let source = base.path().join("source");
        let destination = base.path().join("destination");
        for directory in 0..30 {
            for file in 0..60 {
                write(
                    &source.join(format!("d{directory}/f{file}.bin")),
                    &format!("{directory}/{file}"),
                );
            }
        }

        force_copy(true);
        let moved = relocate_tree(&source, &destination, &mut ignore_progress());
        force_copy(false);

        let report = moved.expect("a tree larger than the queue and the workers combined");
        assert_eq!(report.files, 1800);
        assert_eq!(report.directories, 31);
        assert_eq!(
            std::fs::read_to_string(destination.join("d29/f59.bin")).expect("read"),
            "29/59"
        );
        assert!(!stage_for(&destination).expect("stage").exists());
    }

    #[test]
    fn a_failed_flush_fails_the_copy_without_blocking_it() {
        // Flushing a character device is refused, whatever the filesystem.
        let result = flush_concurrently(|flusher| {
            for _ in 0..10 * FLUSH_QUEUE {
                flusher.submit(
                    File::open("/dev/null").map_err(at(Path::new("/dev/null")))?,
                    Path::new("/dev/null"),
                )?;
            }
            Ok(())
        });

        let error = result.expect_err("a flush that fails is the copy's failure");
        assert_ne!(
            error.to_string(),
            "an earlier flush failed",
            "the flush's own error is reported, not the copy's refusal"
        );
    }

    #[test]
    fn a_flush_still_pending_when_the_copy_returns_is_awaited_and_reported() {
        let base = tempfile::tempdir().expect("temp dir");
        // The refused flush is the last entry and the copy returns at once, so
        // only waiting for the workers can surface it.
        let result = flush_concurrently(|flusher| {
            for index in 0..3 * FLUSH_QUEUE {
                let path = base.path().join(index.to_string());
                flusher.submit(File::create(&path).map_err(at(&path))?, &path)?;
            }
            flusher.submit(
                File::open("/dev/null").map_err(at(Path::new("/dev/null")))?,
                Path::new("/dev/null"),
            )
        });

        result.expect_err("a flush that fails after the copy finished is still reported");
    }

    #[test]
    fn every_copied_file_is_reported_as_it_lands() {
        let base = tempfile::tempdir().expect("temp dir");
        let source = base.path().join("source");
        let destination = base.path().join("destination");
        write(&source.join("minecraft/mods/one.jar"), "one");
        write(&source.join("minecraft/mods/two.jar"), "two");
        write(&source.join("minecraft/options.txt"), "three");

        let mut seen = Vec::new();
        copy_through_stage(&source, &destination, &mut |count| seen.push(count)).expect("copy");

        assert_eq!(
            seen,
            vec![1, 2, 3],
            "a multi-gigabyte move has to be able to say how far along it is"
        );
    }

    #[test]
    fn names_longer_than_the_limit_are_counted_with_their_paths_relative_to_the_tree() {
        let base = tempfile::tempdir().expect("temp dir");
        let source = base.path().join("source");
        write(&source.join("short/a.txt"), "fits");
        for index in 0..5 {
            write(
                &source.join(format!("data/{index}-{}", "n".repeat(20))),
                "long",
            );
        }
        std::fs::create_dir_all(source.join(format!("{}/inner", "d".repeat(30)))).expect("mkdir");
        // A link's target is text, not a name in the tree.
        std::os::unix::fs::symlink("t".repeat(40), source.join("link")).expect("link");

        let exceeded = names_beyond_limit(&source, 15)
            .expect("scan")
            .expect("names do not fit");

        assert_eq!(exceeded.limit, 15);
        assert_eq!(exceeded.count, 6, "five files and one directory");
        assert_eq!(exceeded.examples.len(), NAME_LIMIT_EXAMPLES);
        for example in &exceeded.examples {
            assert!(example.is_relative(), "{example:?}");
            assert!(source.join(example).exists(), "{example:?} is in the tree");
        }
    }

    #[test]
    fn a_tree_whose_names_all_fit_has_nothing_beyond_the_limit() {
        let base = tempfile::tempdir().expect("temp dir");
        let source = base.path().join("source");
        write(
            &source.join(format!("dir/{}", "n".repeat(20))),
            "exactly at limit",
        );

        assert_eq!(names_beyond_limit(&source, 20).expect("scan"), None);
    }

    #[test]
    fn names_are_measured_in_bytes_because_the_filesystem_limit_is() {
        let base = tempfile::tempdir().expect("temp dir");
        let source = base.path().join("source");
        // Ten characters, twenty bytes.
        write(&source.join("\u{e9}".repeat(10)), "accents");

        assert_eq!(names_beyond_limit(&source, 20).expect("scan"), None);
        assert_eq!(
            names_beyond_limit(&source, 19)
                .expect("scan")
                .expect("over")
                .count,
            1
        );
    }

    #[test]
    fn a_copy_whose_names_exceed_the_destination_limit_is_refused_before_anything_is_written() {
        let base = tempfile::tempdir().expect("temp dir");
        let source = base.path().join("source");
        let destination = base.path().join("destination");
        write(&source.join("minecraft/options.txt"), "guiScale:2\n");
        let long = format!("minecraft/recipes/{}.json", "r".repeat(60));
        write(&source.join(&long), "{}");

        force_copy(true);
        limit_names_to(Some(40));
        let outcome = relocate_tree(&source, &destination, &mut ignore_progress());
        limit_names_to(None);
        force_copy(false);

        let Err(RelocationFailure::NamesTooLong(exceeded)) = outcome else {
            panic!("the move has to be refused for its names, got {outcome:?}");
        };
        assert_eq!(exceeded.limit, 40);
        assert_eq!(exceeded.count, 1);
        assert_eq!(exceeded.examples, vec![PathBuf::from(&long)]);
        assert!(source.join(&long).is_file(), "the source is untouched");
        assert!(source.join("minecraft/options.txt").is_file());
        assert!(!destination.exists(), "nothing reached the destination");
        assert!(
            !stage_for(&destination).expect("stage").exists(),
            "no staging directory is left behind"
        );
    }

    #[test]
    fn a_copy_whose_names_fit_the_destination_limit_still_moves() {
        let base = tempfile::tempdir().expect("temp dir");
        let source = base.path().join("source");
        let destination = base.path().join("destination");
        write(
            &source.join(format!("minecraft/{}.json", "r".repeat(30))),
            "{}",
        );

        force_copy(true);
        limit_names_to(Some(40));
        let report = relocate_tree(&source, &destination, &mut ignore_progress()).expect("move");
        limit_names_to(None);
        force_copy(false);

        assert!(!report.renamed);
        assert_eq!(report.files, 1);
        assert!(
            destination
                .join(format!("minecraft/{}.json", "r".repeat(30)))
                .is_file()
        );
    }

    #[test]
    fn the_destination_filesystems_own_limit_is_what_a_move_is_checked_against() {
        let base = tempfile::tempdir().expect("temp dir");
        let limit = name_limit_of(base.path()).expect("limit");
        let reported = rustix::fs::statvfs(base.path()).expect("statvfs").f_namemax;
        assert_eq!(limit as u64, reported);
        assert!(limit > 0);
    }
}
