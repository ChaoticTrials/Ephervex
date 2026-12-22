//! Where the rows of a log are, without any of their text.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::lines::{Content, Format, RecordState};
use super::{LogFilter, LogLevel};

const LEVELS: usize = LogLevel::ALL.len();

/// One file, or other run of bytes, that holds part of a log.
#[derive(Debug)]
pub(super) struct Segment {
    /// Increases along the log, and is never given to two segments of it.
    pub(super) id: u64,
    pub(super) format: Format,
    pub(super) content: Content,
}

/// A run of whole lines, beginning with a record or a further part of one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Block {
    pub(super) segment: u64,
    pub(super) offset: u64,
    pub(super) bytes: u64,
    /// What the lines before the block say about its first one.
    pub(super) before: RecordState,
    /// The first line completes a match that begins before the block.
    pub(super) completes_match: bool,
    /// How many rows of each level the block shows.
    pub(super) rows: [u32; LEVELS],
    /// How many records of each level begin in the block.
    pub(super) records: [u32; LEVELS],
    /// The widest row of each level, in columns.
    pub(super) columns: [u16; LEVELS],
}

impl Block {
    pub(super) const fn new(segment: u64, offset: u64, before: RecordState) -> Self {
        Self {
            segment,
            offset,
            bytes: 0,
            before,
            completes_match: false,
            rows: [0; LEVELS],
            records: [0; LEVELS],
            columns: [0; LEVELS],
        }
    }

    pub(super) const fn end(&self) -> u64 {
        self.offset + self.bytes
    }

    pub(super) fn add_rows(&mut self, level: LogLevel, rows: u32, columns: u16) {
        let slot = level.slot();
        self.rows[slot] = self.rows[slot].saturating_add(rows);
        self.columns[slot] = self.columns[slot].max(columns);
    }

    pub(super) fn add_record(&mut self, level: LogLevel) {
        let slot = level.slot();
        self.records[slot] = self.records[slot].saturating_add(1);
    }

    /// Takes in the block that follows this one in the same segment.
    pub(super) fn absorb(&mut self, next: &Self) {
        self.bytes += next.bytes;
        for slot in 0..LEVELS {
            self.rows[slot] = self.rows[slot].saturating_add(next.rows[slot]);
            self.records[slot] = self.records[slot].saturating_add(next.records[slot]);
            self.columns[slot] = self.columns[slot].max(next.columns[slot]);
        }
    }
}

/// Where the rows of one log are, as far as it was read.
///
/// An index holds counts and positions only, so its size is bounded however
/// large the log is. One built for a query covers the records that hold it.
#[derive(Debug, Clone)]
pub struct LogIndex {
    /// Differs between two indexes unless one is the other read further.
    pub(super) id: u64,
    pub(super) segments: Vec<Arc<Segment>>,
    pub(super) blocks: Vec<Block>,
    pub(super) query: Option<Arc<str>>,
    /// The last row is a line without an ending, which can still change.
    pub(super) unfinished_tail: bool,
    pub(super) output_removed: bool,
    pub(super) complete: bool,
    pub(super) read_bytes: u64,
    pub(super) total_bytes: u64,
}

impl LogIndex {
    pub(super) fn new(query: Option<Arc<str>>) -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            segments: Vec::new(),
            blocks: Vec::new(),
            query,
            unfinished_tail: false,
            output_removed: false,
            complete: false,
            read_bytes: 0,
            total_bytes: 0,
        }
    }

    /// Whether `other` covers the same log and query, read further or less far.
    /// A log whose file was replaced is another one.
    #[must_use]
    pub const fn is_same_log(&self, other: &Self) -> bool {
        self.id == other.id
    }

    /// Whether everything the log held at the last look was read.
    #[must_use]
    pub const fn is_complete(&self) -> bool {
        self.complete
    }

    /// How much of the log was read, from 0 to 100.
    #[must_use]
    pub fn percent_read(&self) -> u8 {
        if self.complete || self.total_bytes == 0 {
            return 100;
        }
        let percent = self.read_bytes.saturating_mul(100) / self.total_bytes;
        u8::try_from(percent.min(99)).unwrap_or(99)
    }

    /// Whether output of this run is missing: its oldest part was deleted to
    /// bound disk use, or lines that could not be saved were dropped.
    #[must_use]
    pub const fn output_removed(&self) -> bool {
        self.output_removed
    }

    /// How many records of `level` the index covers.
    #[must_use]
    pub fn records(&self, level: LogLevel) -> u64 {
        let slot = level.slot();
        self.blocks
            .iter()
            .map(|block| u64::from(block.records[slot]))
            .sum()
    }

    /// How many records the index covers.
    #[must_use]
    pub fn record_count(&self) -> u64 {
        LogLevel::ALL.iter().map(|level| self.records(*level)).sum()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.blocks
            .iter()
            .all(|block| block.rows.iter().all(|rows| *rows == 0))
    }

    /// Whether rows of `level` are shown. A search covers every level,
    /// whatever the filter hides.
    pub(super) fn shows(&self, filter: LogFilter, level: LogLevel) -> bool {
        self.query.is_some() || filter.is_enabled(level)
    }

    pub(super) fn rows_in(&self, block: &Block, filter: LogFilter) -> usize {
        LogLevel::ALL
            .iter()
            .filter(|level| self.shows(filter, **level))
            .map(|level| block.rows[level.slot()] as usize)
            .sum()
    }

    pub(super) fn segment(&self, id: u64) -> Option<&Arc<Segment>> {
        self.segments
            .binary_search_by_key(&id, |segment| segment.id)
            .ok()
            .map(|at| &self.segments[at])
    }
}
