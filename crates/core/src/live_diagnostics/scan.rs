//! Reading a log once, in bounded steps, to learn where its rows are.

use std::collections::VecDeque;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use chrono::{DateTime, Utc};
use ephervex_server::{CapturedLine, ServerEvent, segment_continues_run, segment_instant};

use super::display_columns;
use super::index::{Block, LogIndex, Segment};
use super::lines::{Begins, Content, Format, LineParser, RecordState, RowText, UnitReader};
use crate::CoreResult;
use crate::diagnostics::DiagnosticScope;
use crate::server::{capture_segment_paths, read_capture_retention};

/// How much of a log one block covers, until the log needs too many of them.
const BLOCK_BYTES: u64 = 64 * 1024;
/// The most blocks an index holds. Past it, blocks are merged in pairs and new
/// ones cover twice as much, so the index stays a few megabytes at any size.
const MAX_BLOCKS: usize = 32 * 1024;
/// How much one step reads at most, so a reader can be stopped, and its
/// progress shown, while a large log is read.
const STEP_BYTES: u64 = 4 * 1024 * 1024;
/// How much of a file before the position is compared to notice that the file
/// was rewritten in place.
const BOUNDARY_BYTES: u64 = 64;
/// How much output that could not be saved is kept in memory.
const UNSAVED_BYTES: usize = 256 * 1024;

/// What one step of a [`LogScanner`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogProgress {
    /// The index differs from the one before the step.
    pub changed: bool,
    /// More of the log is waiting to be read.
    pub behind: bool,
}

/// Builds the index of one log and keeps it current while the log grows.
#[derive(Debug)]
pub struct LogScanner {
    source: Source,
    builder: IndexBuilder,
}

#[derive(Debug)]
enum Source {
    File(FileSource),
    Capture(CaptureSource),
}

impl LogScanner {
    /// Reads the file a listing of `scope` names `name`, at `path`.
    pub(crate) fn file(
        scope: DiagnosticScope,
        name: String,
        path: PathBuf,
        query: Option<&str>,
    ) -> Self {
        Self {
            source: Source::File(FileSource {
                scope,
                name,
                path,
                opened: None,
            }),
            builder: IndexBuilder::new(query),
        }
    }

    /// Reads the newest run in a server's capture directory, followed by the
    /// lines of it that could not be saved there.
    pub(crate) fn capture(directory: PathBuf, unsaved: UnsavedOutput, query: Option<&str>) -> Self {
        Self {
            source: Source::Capture(CaptureSource {
                directory,
                unsaved,
                run: None,
            }),
            builder: IndexBuilder::new(query),
        }
    }

    /// The listed file this reads, whose name has to be resolved again before
    /// each step because the file behind it can be replaced.
    pub(crate) fn listed_file(&self) -> Option<(DiagnosticScope, &str)> {
        match &self.source {
            Source::File(file) => Some((file.scope, &file.name)),
            Source::Capture(_) => None,
        }
    }

    /// Where the log is on disk.
    #[must_use]
    pub fn path(&self) -> &Path {
        match &self.source {
            Source::File(file) => &file.path,
            Source::Capture(capture) => &capture.directory,
        }
    }

    /// Uses blocks small enough for a test to need more than `count` of them.
    #[cfg(test)]
    pub(super) const fn limit_blocks(&mut self, bytes: u64, count: usize) {
        self.builder.first_block_bytes = bytes;
        self.builder.block_bytes = bytes;
        self.builder.max_blocks = count;
    }

    /// The index as far as the log was read.
    #[must_use]
    pub fn index(&self) -> Arc<LogIndex> {
        Arc::new(self.builder.index.clone())
    }

    /// Reads a bounded further part of the log.
    pub(crate) fn step(&mut self) -> CoreResult<LogProgress> {
        match &mut self.source {
            Source::File(file) => file.step(&mut self.builder).map_err(|source| {
                ephervex_storage::DiagnosticError::Unreadable {
                    path: file.path.clone(),
                    source,
                }
                .into()
            }),
            Source::Capture(capture) => capture.step(&mut self.builder),
        }
    }

    /// Notes that the log's file is not there. What was read stays shown until
    /// another file takes its place.
    pub(crate) fn note_missing(&mut self) -> LogProgress {
        let changed = !self.builder.index.complete;
        self.builder.index.complete = true;
        LogProgress {
            changed,
            behind: false,
        }
    }
}

/// The part of a record being read, for an index that covers a query: its rows
/// count once a line of it matches.
#[derive(Debug, Clone, Copy, Default)]
struct Part {
    matched: bool,
    waiting_rows: u32,
    waiting_columns: u16,
}

/// What an unterminated last line changed, to take it back once it goes on.
#[derive(Debug)]
struct UnfinishedLine {
    blocks: usize,
    last: Option<Block>,
    parser: LineParser,
    part: Part,
}

#[derive(Debug)]
struct IndexBuilder {
    index: LogIndex,
    parser: LineParser,
    part: Part,
    first_block_bytes: u64,
    block_bytes: u64,
    max_blocks: usize,
    next_segment: u64,
    unfinished: Option<UnfinishedLine>,
}

impl IndexBuilder {
    fn new(query: Option<&str>) -> Self {
        let query: Option<Arc<str>> = query.filter(|query| !query.is_empty()).map(Arc::from);
        Self {
            index: LogIndex::new(query.clone()),
            parser: LineParser::resuming(RecordState::default(), query),
            part: Part::default(),
            first_block_bytes: BLOCK_BYTES,
            block_bytes: BLOCK_BYTES,
            max_blocks: MAX_BLOCKS,
            next_segment: 0,
            unfinished: None,
        }
    }

    /// Starts over, for a log whose content was replaced.
    fn reset(&mut self) {
        let query = self.index.query.clone();
        self.index = LogIndex::new(query.clone());
        self.parser = LineParser::resuming(RecordState::default(), query);
        self.part = Part::default();
        self.block_bytes = self.first_block_bytes;
        self.unfinished = None;
    }

    fn add_segment(&mut self, format: Format, content: Content) -> Arc<Segment> {
        let segment = Arc::new(Segment {
            id: self.next_segment,
            format,
            content,
        });
        self.next_segment += 1;
        self.index.segments.push(Arc::clone(&segment));
        self.parser.end_part();
        segment
    }

    /// Reads complete lines of `segment` from `position` until `to` or until
    /// the budget is spent.
    ///
    /// `position` moves past each line as it is added, so after a read that
    /// failed halfway the next one goes on behind the lines already indexed.
    ///
    /// `whole` says the segment ends at `to`, so an unterminated last line is
    /// read too.
    fn read(
        &mut self,
        segment: &Segment,
        position: &mut u64,
        to: u64,
        whole: bool,
        budget: &mut u64,
    ) -> io::Result<()> {
        if *position >= to || *budget == 0 {
            return Ok(());
        }
        let range = *position..to;
        let mut reader = UnitReader::new(&segment.content, segment.format, range, whole)?;
        while *budget > 0 {
            let Some((offset, unit)) = reader.next()? else {
                break;
            };
            let bytes = unit.len() as u64;
            self.add_unit(segment, offset, unit);
            *position = offset + bytes;
            *budget = budget.saturating_sub(bytes);
        }
        Ok(())
    }

    fn add_unit(&mut self, segment: &Segment, offset: u64, unit: &[u8]) {
        let bytes = unit.len() as u64;
        let before = self.parser.record();
        let adjoins = self
            .index
            .blocks
            .last()
            .is_some_and(|block| block.segment == segment.id && block.end() == offset);
        if !adjoins {
            self.parser.end_part();
        }
        let line = segment.format.decode(unit);
        let placed = line.as_ref().map(|line| self.parser.place(line, bytes));
        let starts_part = placed.is_some_and(|placed| placed.begins != Begins::Nothing);
        let full = self
            .index
            .blocks
            .last()
            .is_some_and(|block| block.bytes >= self.block_bytes);
        if !adjoins || (starts_part && full) {
            self.make_room_for_a_block();
            self.index
                .blocks
                .push(Block::new(segment.id, offset, before));
            if let Some(block) = self.index.blocks.last_mut() {
                block.completes_match = placed.is_some_and(|placed| placed.matches_across);
            }
        }
        let Some(block) = self.index.blocks.last_mut() else {
            return;
        };
        block.bytes += bytes;
        let (Some(line), Some(placed)) = (line, placed) else {
            return;
        };
        if starts_part {
            self.part = Part::default();
        }
        let (rows, columns) = line.rows(placed.continues_line).into_iter().fold(
            (0_u32, 0_u16),
            |(rows, columns), row| {
                let width = match row {
                    RowText::Text { text, .. } => {
                        u16::try_from(display_columns(text)).unwrap_or(u16::MAX)
                    }
                    RowText::Omitted(_) => 0,
                };
                (rows + 1, columns.max(width))
            },
        );
        if self.index.query.is_none() {
            block.add_rows(placed.level, rows, columns);
            if placed.begins == Begins::Record {
                block.add_record(placed.level);
            }
            return;
        }
        self.part.waiting_rows += rows;
        self.part.waiting_columns = self.part.waiting_columns.max(columns);
        if placed.matches && !self.part.matched {
            self.part.matched = true;
            block.add_record(placed.level);
        }
        if self.part.matched {
            block.add_rows(
                placed.level,
                self.part.waiting_rows,
                self.part.waiting_columns,
            );
            self.part.waiting_rows = 0;
        }
    }

    fn make_room_for_a_block(&mut self) {
        while self.index.blocks.len() >= self.max_blocks {
            self.block_bytes *= 2;
            let mut merged: Vec<Block> = Vec::with_capacity(self.max_blocks);
            let mut open = false;
            for block in self.index.blocks.drain(..) {
                match merged.last_mut() {
                    Some(last)
                        if open && last.segment == block.segment && last.end() == block.offset =>
                    {
                        last.absorb(&block);
                        open = false;
                    }
                    _ => {
                        merged.push(block);
                        open = true;
                    }
                }
            }
            let stuck = merged.len() >= self.max_blocks;
            self.index.blocks = merged;
            if stuck {
                return;
            }
        }
    }

    /// Reads the unterminated line at the end of a segment as if it were over.
    fn add_unfinished_line(&mut self, segment: &Segment, from: u64, to: u64) -> io::Result<()> {
        // First, because blocks merged after the snapshot could not be put back.
        self.make_room_for_a_block();
        let unfinished = UnfinishedLine {
            blocks: self.index.blocks.len(),
            last: self.index.blocks.last().cloned(),
            parser: self.parser.clone(),
            part: self.part,
        };
        self.unfinished = Some(unfinished);
        self.index.unfinished_tail = true;
        let (mut position, mut budget) = (from, u64::MAX);
        let read = self.read(segment, &mut position, to, true, &mut budget);
        if read.is_err() {
            self.withdraw_unfinished_line();
        }
        read
    }

    /// Takes the unterminated last line back, because the log goes on.
    fn withdraw_unfinished_line(&mut self) {
        let Some(unfinished) = self.unfinished.take() else {
            return;
        };
        self.index.blocks.truncate(unfinished.blocks);
        if let Some(last) = unfinished.last {
            self.index.blocks.pop();
            self.index.blocks.push(last);
        }
        self.parser = unfinished.parser;
        self.part = unfinished.part;
        self.index.unfinished_tail = false;
    }

    /// Forgets the segments `keep` refuses, with their rows.
    fn keep_segments(&mut self, keep: impl Fn(u64) -> bool) {
        self.index.segments.retain(|segment| keep(segment.id));
        self.index.blocks.retain(|block| keep(block.segment));
    }
}

/// A log Minecraft writes, which it can truncate or replace at any time.
#[derive(Debug)]
struct FileSource {
    scope: DiagnosticScope,
    name: String,
    path: PathBuf,
    opened: Option<OpenedFile>,
}

#[derive(Debug)]
struct OpenedFile {
    identity: FileIdentity,
    segment: Arc<Segment>,
    /// How far complete lines were read.
    position: u64,
    /// The bytes before the position.
    boundary: Vec<u8>,
    /// The file's length at the last look.
    length: u64,
}

impl FileSource {
    fn step(&mut self, builder: &mut IndexBuilder) -> io::Result<LogProgress> {
        let file = match File::open(&self.path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let changed = !builder.index.complete;
                builder.index.complete = true;
                return Ok(LogProgress {
                    changed,
                    behind: false,
                });
            }
            Err(error) => return Err(error),
        };
        let metadata = file.metadata()?;
        let identity = FileIdentity::from_metadata(&metadata);
        let length = metadata.len();
        let same = match &self.opened {
            Some(opened) => {
                opened.identity == identity && length >= opened.length && opened.is_unchanged()?
            }
            None => false,
        };
        if !same {
            builder.reset();
            let segment = builder.add_segment(Format::Plain, Content::Open(file));
            self.opened = Some(OpenedFile {
                identity,
                segment,
                position: 0,
                boundary: Vec::new(),
                length: 0,
            });
        }
        let Some(opened) = self.opened.as_mut() else {
            return Ok(LogProgress {
                changed: false,
                behind: false,
            });
        };
        let quiet = same && length == opened.length;
        opened.length = length;
        if quiet && builder.unfinished.is_some() {
            return Ok(LogProgress {
                changed: false,
                behind: false,
            });
        }

        let resumed = builder.unfinished.is_some();
        let was_complete = builder.index.complete;
        builder.withdraw_unfinished_line();
        let mut budget = STEP_BYTES;
        let from = opened.position;
        let read = builder.read(
            &opened.segment,
            &mut opened.position,
            length,
            false,
            &mut budget,
        );
        // Also after a failed read, whose lines stay in the index.
        opened.remember_boundary()?;
        read?;
        let behind = budget == 0 && opened.position < length;
        // A line without an ending may still be being written. It is shown once
        // the file was left alone between two looks.
        let show_unfinished = quiet && !behind && opened.position < length;
        if show_unfinished {
            let segment = Arc::clone(&opened.segment);
            builder.add_unfinished_line(&segment, opened.position, length)?;
        }
        builder.index.read_bytes = opened.position;
        builder.index.total_bytes = length;
        builder.index.complete = !behind;
        Ok(LogProgress {
            changed: !same
                || resumed
                || show_unfinished
                || opened.position != from
                || was_complete == behind,
            behind,
        })
    }
}

impl OpenedFile {
    /// Whether the bytes before the position are the ones that were read. A
    /// file truncated and written past its old length between two looks has
    /// others there.
    fn is_unchanged(&self) -> io::Result<bool> {
        let mut current = vec![0; self.boundary.len()];
        let start = self.position - self.boundary.len() as u64;
        let read = self.segment.content.read_into(&mut current, start)?;
        Ok(read == current.len() && current == self.boundary)
    }

    fn remember_boundary(&mut self) -> io::Result<()> {
        let bytes = self.position.min(BOUNDARY_BYTES);
        self.boundary.resize(usize::try_from(bytes).unwrap_or(0), 0);
        let read = self
            .segment
            .content
            .read_into(&mut self.boundary, self.position - bytes)?;
        self.boundary.truncate(read);
        if read as u64 != bytes {
            // The file shrank meanwhile, which the next look finds.
            self.boundary = vec![0; usize::try_from(bytes).unwrap_or(0)];
        }
        Ok(())
    }
}

/// The capture of a server's output, whose segments a run goes through.
#[derive(Debug)]
struct CaptureSource {
    directory: PathBuf,
    unsaved: UnsavedOutput,
    run: Option<CapturedRun>,
}

/// Where the reader stands in the newest run.
#[derive(Debug)]
struct CapturedRun {
    start: RunStart,
    /// The segments of the run read so far, oldest first.
    read: Vec<ReadSegment>,
    /// The lines kept in memory, and what they changed.
    memory: Option<MemoryLines>,
}

/// What tells two runs apart.
#[derive(Debug, Clone, PartialEq, Eq)]
enum RunStart {
    /// The segment that began the run.
    Segment(String),
    /// Retention removed the segment that began the run.
    Removed,
    /// Nothing of the run could be saved.
    Unsaved(u64),
}

#[derive(Debug)]
struct ReadSegment {
    name: String,
    segment: Arc<Segment>,
    position: u64,
    /// The file's length when all of it was looked at. A line the writer did
    /// not finish leaves the position behind it.
    looked_at: u64,
}

/// The shown lines that could not be saved.
#[derive(Debug)]
struct MemoryLines {
    run: u64,
    /// Each segment made of them, and the number of the line after its last.
    segments: VecDeque<(u64, u64)>,
    /// The number of the next line to show.
    next: u64,
    /// The state behind the saved lines, for when more of them arrive.
    parser: LineParser,
    part: Part,
}

impl CaptureSource {
    fn step(&mut self, builder: &mut IndexBuilder) -> CoreResult<LogProgress> {
        let mut files = capture_segment_paths(&self.directory)?;
        files.sort();
        let first = files.iter().rposition(|path| !continues_run(path));
        let mut files = files.split_off(first.unwrap_or(0));
        let began = files.first().and_then(|path| segment_instant(path));
        let unsaved = self.unsaved.snapshot(began);
        if unsaved.whole_run {
            files.clear();
        }
        let start = if unsaved.whole_run {
            RunStart::Unsaved(unsaved.run)
        } else if first.is_some() {
            files
                .first()
                .and_then(|path| segment_name(path))
                .map_or(RunStart::Removed, RunStart::Segment)
        } else {
            RunStart::Removed
        };

        let mut changed = false;
        let same_run = self.run.as_ref().is_some_and(|run| {
            run.start == start
                || (start == RunStart::Removed && !matches!(run.start, RunStart::Unsaved(_)))
        });
        if !same_run {
            builder.reset();
            // A run that kept its first segment lost nothing, whatever earlier
            // runs lost.
            builder.index.output_removed = start == RunStart::Removed
                && !files.is_empty()
                && read_capture_retention(&self.directory).removed_lines > 0;
            self.run = Some(CapturedRun {
                start: start.clone(),
                read: Vec::new(),
                memory: None,
            });
            changed = true;
        }
        let Some(run) = self.run.as_mut() else {
            return Ok(LogProgress {
                changed,
                behind: false,
            });
        };
        if run.start != start {
            run.start = start;
            builder.index.output_removed = true;
            changed = true;
        }
        changed |= run.forget_removed(&files, builder);

        let lengths: Vec<u64> = files
            .iter()
            .map(|path| std::fs::metadata(path).map_or(0, |metadata| metadata.len()))
            .collect();
        let mut budget = STEP_BYTES;
        let mut behind = false;
        for (path, length) in files.iter().zip(&lengths) {
            if budget == 0 {
                behind = true;
                break;
            }
            let read = run.read_segment(path, *length, builder, &mut budget)?;
            changed |= read;
            behind |= budget == 0;
        }
        if !behind {
            changed |= run.show_unsaved(&unsaved, &self.unsaved, builder);
        }
        changed |= builder.index.complete == behind;
        builder.index.complete = !behind;
        builder.index.read_bytes = run.read.iter().map(|segment| segment.position).sum();
        builder.index.total_bytes = lengths.iter().sum();
        Ok(LogProgress { changed, behind })
    }
}

impl CapturedRun {
    /// Drops the segments retention removed, which are the oldest ones.
    fn forget_removed(&mut self, files: &[PathBuf], builder: &mut IndexBuilder) -> bool {
        let listed: Vec<String> = files.iter().filter_map(|path| segment_name(path)).collect();
        let (kept, removed): (Vec<_>, Vec<_>) = std::mem::take(&mut self.read)
            .into_iter()
            .partition(|segment| listed.contains(&segment.name));
        self.read = kept;
        if removed.is_empty() {
            return false;
        }
        builder.keep_segments(|id| removed.iter().all(|segment| segment.segment.id != id));
        builder.index.output_removed = true;
        true
    }

    /// Reads what one segment of the run gained, saying whether it did.
    fn read_segment(
        &mut self,
        path: &Path,
        length: u64,
        builder: &mut IndexBuilder,
        budget: &mut u64,
    ) -> CoreResult<bool> {
        let Some(name) = segment_name(path) else {
            return Ok(false);
        };
        let known = self.read.iter().position(|segment| segment.name == name);
        if known.is_some_and(|at| self.read[at].looked_at >= length) {
            return Ok(false);
        }
        // The saved lines come before the ones kept in memory.
        self.withdraw_unsaved(builder);
        let at = known.unwrap_or_else(|| {
            let segment = builder.add_segment(Format::Capture, Content::Path(path.to_path_buf()));
            self.read.push(ReadSegment {
                name,
                segment,
                position: 0,
                looked_at: 0,
            });
            self.read.len() - 1
        });
        let read = &mut self.read[at];
        let from = read.position;
        match builder.read(&read.segment, &mut read.position, length, false, budget) {
            Ok(()) => {
                if *budget > 0 {
                    read.looked_at = length;
                }
                Ok(read.position != from)
            }
            // Retention removed it after it was listed, which the next look
            // finds.
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(source) => Err(ephervex_server::ServerError::Io {
                path: path.to_path_buf(),
                source,
            }
            .into()),
        }
    }

    /// Shows the lines that could not be saved after the saved ones.
    ///
    /// New lines are added to the ones shown, which keep their place.
    fn show_unsaved(
        &mut self,
        unsaved: &UnsavedRun,
        source: &UnsavedOutput,
        builder: &mut IndexBuilder,
    ) -> bool {
        let mut changed = false;
        if self
            .memory
            .as_ref()
            .is_some_and(|memory| memory.run != unsaved.run || unsaved.is_empty())
        {
            self.withdraw_unsaved(builder);
            changed = true;
        }
        if unsaved.dropped && !builder.index.output_removed {
            builder.index.output_removed = true;
            changed = true;
        }
        if unsaved.is_empty() {
            return changed;
        }
        let memory = self.memory.get_or_insert_with(|| MemoryLines {
            run: unsaved.run,
            segments: VecDeque::new(),
            next: unsaved.first,
            parser: builder.parser.clone(),
            part: builder.part,
        });
        while let Some((segment, _)) = memory
            .segments
            .pop_front_if(|(_, end)| *end <= unsaved.first)
        {
            builder.keep_segments(|id| id != segment);
            changed = true;
        }
        let Some((json, next)) = source.lines_from(unsaved.run, memory.next) else {
            return changed;
        };
        let length = json.len() as u64;
        let segment = builder.add_segment(Format::Capture, Content::Memory(json));
        memory.segments.push_back((segment.id, next));
        memory.next = next;
        let (mut position, mut budget) = (0, u64::MAX);
        // Reading memory does not fail.
        let _ = builder.read(&segment, &mut position, length, false, &mut budget);
        true
    }

    fn withdraw_unsaved(&mut self, builder: &mut IndexBuilder) {
        if let Some(memory) = self.memory.take() {
            builder.keep_segments(|id| memory.segments.iter().all(|(segment, _)| *segment != id));
            builder.parser = memory.parser;
            builder.part = memory.part;
        }
    }
}

fn segment_name(path: &Path) -> Option<String> {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(str::to_owned)
}

fn continues_run(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(segment_continues_run)
}

/// The output of a server run whose capture stopped being written.
///
/// A capture that cannot be written, as on a full disk, never stops a server,
/// and its output still arrives as events. A process that receives them notes
/// each one here, and a [`LogScanner`] shows the lines after the saved ones.
/// Only the newest are kept.
#[derive(Debug, Clone, Default)]
pub struct UnsavedOutput(Arc<Mutex<UnsavedState>>);

#[derive(Debug, Default)]
struct UnsavedState {
    /// Counts the runs, so two that could not be saved are told apart.
    run: u64,
    unavailable: bool,
    whole_run: bool,
    dropped: bool,
    /// Lines of the run that arrived while it was still being saved.
    saved_lines: u64,
    /// The newest of them. The line a write fails on arrives before the news.
    last_saved: Option<CapturedLine>,
    lines: VecDeque<Vec<u8>>,
    /// The number of the oldest line kept, counted from the run's first
    /// unsaved one.
    first: u64,
    bytes: usize,
    /// When the run ended, as far as this process was told.
    ended_at: Option<DateTime<Utc>>,
}

/// Which unsaved lines there are at one moment.
#[derive(Debug)]
struct UnsavedRun {
    run: u64,
    whole_run: bool,
    dropped: bool,
    /// The number of the oldest line, and of the one after the newest.
    first: u64,
    end: u64,
}

impl UnsavedRun {
    const fn is_empty(&self) -> bool {
        self.first == self.end
    }
}

impl UnsavedOutput {
    fn lock(&self) -> MutexGuard<'_, UnsavedState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Notes one event of the run, in the order they arrive.
    pub fn observe(&self, event: &ServerEvent) {
        let mut state = self.lock();
        match event {
            ServerEvent::Preparing { .. } => state.begin_run(false),
            // A restart keeps the supervisor, and with it a capture that
            // stopped being written.
            ServerEvent::Restarting => {
                let unavailable = state.unavailable;
                state.begin_run(unavailable);
            }
            ServerEvent::Finished { .. } => state.ended_at = Some(Utc::now()),
            ServerEvent::Output(line) if state.unavailable => state.keep(line),
            ServerEvent::Output(line) => {
                state.saved_lines += 1;
                state.last_saved = Some(line.clone());
            }
            ServerEvent::OutputDropped { .. } if state.unavailable => {
                state.dropped = true;
            }
            ServerEvent::CaptureUnavailable { .. } if !state.unavailable => {
                state.unavailable = true;
                state.whole_run = state.saved_lines <= 1;
                if let Some(line) = state.last_saved.take() {
                    state.keep(&line);
                }
            }
            _ => {}
        }
    }

    /// Notes that nothing further of the run arrives here, however it goes on.
    pub fn stop_observing(&self) {
        self.lock().ended_at.get_or_insert_with(Utc::now);
    }

    /// The lines there are, unless `latest_run` on disk began after their run.
    fn snapshot(&self, latest_run: Option<DateTime<Utc>>) -> UnsavedRun {
        let state = self.lock();
        let superseded = state
            .ended_at
            .is_some_and(|ended| latest_run.is_some_and(|began| began > ended));
        if superseded {
            return UnsavedRun {
                run: state.run,
                whole_run: false,
                dropped: false,
                first: 0,
                end: 0,
            };
        }
        UnsavedRun {
            run: state.run,
            whole_run: state.whole_run,
            dropped: state.dropped,
            first: state.first,
            end: state.first + state.lines.len() as u64,
        }
    }

    /// The lines of `run` from number `from` on and the number after them, or
    /// `None` when there are none.
    fn lines_from(&self, run: u64, from: u64) -> Option<(Vec<u8>, u64)> {
        let state = self.lock();
        let skipped = usize::try_from(from.saturating_sub(state.first)).ok()?;
        if state.run != run || skipped >= state.lines.len() {
            return None;
        }
        let json = state
            .lines
            .iter()
            .skip(skipped)
            .flatten()
            .copied()
            .collect();
        Some((json, state.first + state.lines.len() as u64))
    }
}

impl UnsavedState {
    fn begin_run(&mut self, unavailable: bool) {
        *self = Self {
            run: self.run + 1,
            unavailable,
            whole_run: unavailable,
            ..Self::default()
        };
    }

    fn keep(&mut self, line: &CapturedLine) {
        let Ok(mut json) = serde_json::to_vec(line) else {
            return;
        };
        json.push(b'\n');
        self.bytes += json.len();
        self.lines.push_back(json);
        while self.bytes > UNSAVED_BYTES && self.lines.len() > 1 {
            if let Some(oldest) = self.lines.pop_front() {
                self.bytes -= oldest.len();
                self.first += 1;
                self.dropped = true;
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileIdentity {
    #[cfg(unix)]
    device: u64,
    #[cfg(unix)]
    inode: u64,
    #[cfg(not(unix))]
    created: Option<std::time::SystemTime>,
}

impl FileIdentity {
    fn from_metadata(metadata: &std::fs::Metadata) -> Self {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            Self {
                device: metadata.dev(),
                inode: metadata.ino(),
            }
        }
        #[cfg(not(unix))]
        {
            Self {
                created: metadata.created().ok(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use crate::live_diagnostics::LogWindow;

    /// Makes the scanner's reads past `limit` fail, or succeed again.
    fn fail_past(scanner: &mut LogScanner, limit: Option<u64>) {
        let path = scanner.path().to_path_buf();
        let segment = match &mut scanner.source {
            Source::File(file) => &mut file.opened.as_mut().expect("opened").segment,
            Source::Capture(capture) => {
                let run = capture.run.as_mut().expect("a run");
                &mut run.read.last_mut().expect("a segment").segment
            }
        };
        let path = match &segment.content {
            Content::Path(path) | Content::FailingPast(path, _) => path.clone(),
            _ => path,
        };
        *segment = Arc::new(Segment {
            id: segment.id,
            format: segment.format,
            content: limit.map_or_else(
                || Content::Path(path.clone()),
                |limit| Content::FailingPast(path.clone(), limit),
            ),
        });
    }

    fn rows(scanner: &LogScanner) -> Vec<String> {
        let mut window = LogWindow::new(scanner.index(), crate::live_diagnostics::LogFilter::all());
        (0..window.row_count())
            .map(|row| window.row(row).expect("row").text)
            .collect()
    }

    /// Reads a first line, then fails halfway through the `rest`.
    fn goes_on_after_a_failed_read(scanner: &mut LogScanner, path: &Path, rest: &str) {
        scanner.step().expect("the first line");
        let first = std::fs::read_to_string(path).expect("content");
        std::fs::write(path, first + rest).expect("grow");
        // The next read begins past it, wherever in a line the first one ends,
        // and the bytes compared before that position begin below it.
        fail_past(scanner, Some(256 * 1024 - 20));
        scanner.step().expect_err("the read fails");
        let (index, before) = (scanner.index(), rows(scanner));
        assert!(before.len() > 1, "part of the rest was read");
        scanner.step().expect_err("it still fails");
        assert_eq!(rows(scanner), before);
        fail_past(scanner, None);
        while scanner.step().expect("readable again").behind {}
        assert!(scanner.index().is_complete());
        assert!(scanner.index().is_same_log(&index), "it went on");
    }

    #[test]
    fn a_read_that_fails_halfway_repeats_and_loses_no_line_once_it_works_again() {
        let directory = tempfile::tempdir().expect("directory");
        let path = directory.path().join("latest.log");
        let lines: Vec<String> = (0..10_000)
            .map(|line| format!("[12:00:01] [main/WARN]: warning {line}"))
            .collect();
        std::fs::write(&path, format!("{}\n", lines[0])).expect("write");
        let scope = DiagnosticScope::Launcher;
        let mut scanner = LogScanner::file(scope, "latest.log".to_owned(), path.clone(), None);
        goes_on_after_a_failed_read(&mut scanner, &path, &(lines[1..].join("\n") + "\n"));
        assert_eq!(rows(&scanner), lines);
        assert_eq!(scanner.index().record_count(), 10_000);
    }

    #[test]
    fn a_capture_that_fails_halfway_repeats_and_loses_no_line_once_it_works_again() {
        let directory = tempfile::tempdir().expect("directory");
        let path = directory
            .path()
            .join("capture-20260101T000000.000Z-0.jsonl");
        let lines: Vec<String> = (0..10_000).map(|line| format!("line {line}")).collect();
        let stored = |lines: &[String]| -> String {
            lines
                .iter()
                .map(|line| {
                    let line = CapturedLine::from_bytes(
                        ephervex_server::CaptureStream::Stdout,
                        line.as_bytes(),
                    );
                    serde_json::to_string(&line).expect("json") + "\n"
                })
                .collect()
        };
        std::fs::write(&path, stored(&lines[..1])).expect("write");
        let unsaved = UnsavedOutput::default();
        let mut scanner = LogScanner::capture(directory.path().to_path_buf(), unsaved, None);
        goes_on_after_a_failed_read(&mut scanner, &path, &stored(&lines[1..]));
        assert_eq!(rows(&scanner), lines);
    }
}
