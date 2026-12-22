//! Turning row numbers into text by reading only the part of a log they are in.

use std::io;
use std::ops::ControlFlow;
use std::sync::Arc;

use super::index::{Block, LogIndex};
use super::lines::{Begins, LineParser, RowText, UnitReader};
use super::{LogFilter, LogLevel, expand_tabs};

/// How much text one viewer keeps in memory.
const CACHE_BYTES: usize = 256 * 1024;
const CACHE_ROWS: usize = 2_000;
/// How much of it one read fills, so rows around a page boundary stay cached.
const PAGE_BYTES: usize = 64 * 1024;
const PAGE_ROWS: usize = 500;

/// The most text one copy puts on the clipboard.
pub const LOG_COPY_BYTES: usize = 32 * 1024 * 1024;

/// One row of a log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogRow {
    pub text: String,
    pub level: LogLevel,
    /// Set on a row that says how many bytes the capture left out of the line
    /// above, which has no text of its own.
    pub omitted_bytes: Option<usize>,
    /// The row carries on the line of the row before it.
    pub continues_line: bool,
}

/// What a newer index changed about the rows of a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowChange {
    /// The rows have nothing to do with the ones before.
    pub reset: bool,
    /// How many rows went away at the beginning.
    pub dropped: usize,
    /// How many of the rows after those are the same as before.
    pub kept: usize,
    /// How many rows there are now.
    pub rows: usize,
}

/// The rows of a log that a filter shows, read from the log as they are asked
/// for. Only a small cache of their text is held.
#[derive(Debug)]
pub struct LogWindow {
    index: Arc<LogIndex>,
    filter: LogFilter,
    /// The first row of each block, and the row count after them.
    starts: Vec<usize>,
    /// The most recently used last.
    pages: Vec<Page>,
}

#[derive(Debug)]
struct Page {
    segment: u64,
    offset: u64,
    /// The block's size when the page was read. A block that grew since can
    /// show more rows after the page's last.
    block_bytes: u64,
    /// The page's first row, counted in its block.
    first: usize,
    rows: Vec<LogRow>,
    bytes: usize,
}

impl Page {
    const fn is_of(&self, block: &Block) -> bool {
        self.segment == block.segment
            && self.offset == block.offset
            && self.block_bytes == block.bytes
    }
}

impl LogWindow {
    #[must_use]
    pub fn new(index: Arc<LogIndex>, filter: LogFilter) -> Self {
        let mut window = Self {
            index,
            filter,
            starts: Vec::new(),
            pages: Vec::new(),
        };
        window.count_rows();
        window
    }

    #[must_use]
    pub const fn index(&self) -> &Arc<LogIndex> {
        &self.index
    }

    #[must_use]
    pub const fn filter(&self) -> LogFilter {
        self.filter
    }

    /// Shows the rows of other levels.
    pub fn set_filter(&mut self, filter: LogFilter) {
        if self.filter != filter {
            self.filter = filter;
            self.pages.clear();
            self.count_rows();
        }
    }

    /// Shows a newer index, or that of another log.
    pub fn set_index(&mut self, index: Arc<LogIndex>) -> WindowChange {
        if self.index.id != index.id {
            self.index = index;
            self.pages.clear();
            self.count_rows();
            return WindowChange {
                reset: true,
                dropped: 0,
                kept: 0,
                rows: self.row_count(),
            };
        }
        let rows_where = |keep: &dyn Fn(u64) -> bool| -> usize {
            self.index
                .blocks
                .iter()
                .filter(|block| keep(block.segment))
                .map(|block| self.index.rows_in(block, self.filter))
                .sum()
        };
        let oldest = index
            .segments
            .first()
            .map_or(u64::MAX, |segment| segment.id);
        let dropped = rows_where(&|segment| segment < oldest);
        // Segments that went away further on end what stayed in place.
        let hole = self
            .index
            .segments
            .iter()
            .map(|segment| segment.id)
            .find(|id| *id >= oldest && index.segment(*id).is_none())
            .unwrap_or(u64::MAX);
        let mut kept = rows_where(&|segment| (oldest..hole).contains(&segment));
        if self.index.unfinished_tail {
            // What followed can have made another row, or for a search several,
            // of an unterminated line.
            let unsettled = match self.index.blocks.last() {
                Some(block) if self.index.query.is_some() => self.index.rows_in(block, self.filter),
                _ => 1,
            };
            kept = kept.saturating_sub(unsettled);
        }
        self.index = index;
        self.count_rows();
        let blocks = &self.index.blocks;
        self.pages.retain(|page| {
            blocks
                .binary_search_by_key(&(page.segment, page.offset), |block| {
                    (block.segment, block.offset)
                })
                .is_ok_and(|at| page.is_of(&blocks[at]))
        });
        WindowChange {
            reset: false,
            dropped,
            kept: kept.min(self.row_count()),
            rows: self.row_count(),
        }
    }

    fn count_rows(&mut self) {
        let mut rows = 0;
        self.starts.clear();
        self.starts.push(0);
        for block in &self.index.blocks {
            rows += self.index.rows_in(block, self.filter);
            self.starts.push(rows);
        }
    }

    #[must_use]
    pub fn row_count(&self) -> usize {
        self.starts.last().copied().unwrap_or(0)
    }

    /// How many columns the widest row takes.
    #[must_use]
    pub fn columns(&self) -> usize {
        self.index
            .blocks
            .iter()
            .flat_map(|block| {
                LogLevel::ALL
                    .iter()
                    .filter(|level| self.index.shows(self.filter, **level))
                    .map(|level| usize::from(block.columns[level.slot()]))
            })
            .max()
            .unwrap_or(0)
    }

    /// One row with its tabs expanded, or `None` past the last.
    ///
    /// A row that can no longer be read, because its file was truncated or
    /// removed since it was indexed, is blank until the next index arrives.
    pub fn row(&mut self, row: usize) -> Option<LogRow> {
        if row >= self.row_count() {
            return None;
        }
        let at = self.starts.partition_point(|start| *start <= row) - 1;
        let in_block = row - self.starts[at];
        let block = &self.index.blocks[at];
        let cached = self.pages.iter().position(|page| {
            page.is_of(block) && in_block.wrapping_sub(page.first) < page.rows.len()
        });
        let page = match cached {
            Some(at) => self.pages.remove(at),
            None => match self.read_page(block, in_block) {
                Ok(Some(page)) => page,
                Ok(None) => return Some(LogRow::blank()),
                Err(error) => {
                    tracing::debug!(%error, "a row of a log could not be read");
                    return Some(LogRow::blank());
                }
            },
        };
        let found = page.rows.get(in_block - page.first).cloned();
        self.keep_page(page);
        found
    }

    /// How many rows and bytes of text the window holds.
    #[cfg(test)]
    pub(super) fn cached(&self) -> (usize, usize) {
        (
            self.pages.iter().map(|page| page.rows.len()).sum(),
            self.pages.iter().map(|page| page.bytes).sum(),
        )
    }

    fn keep_page(&mut self, page: Page) {
        let mut bytes = page.bytes;
        let mut rows = page.rows.len();
        let kept = self
            .pages
            .iter()
            .rev()
            .take_while(|page| {
                bytes += page.bytes;
                rows += page.rows.len();
                bytes <= CACHE_BYTES && rows <= CACHE_ROWS
            })
            .count();
        self.pages.drain(..self.pages.len() - kept);
        self.pages.push(page);
    }

    /// Reads the page of `block` that holds its row `wanted`.
    fn read_page(&self, block: &Block, wanted: usize) -> io::Result<Option<Page>> {
        let mut page = Page {
            segment: block.segment,
            offset: block.offset,
            block_bytes: block.bytes,
            first: 0,
            rows: Vec::new(),
            bytes: 0,
        };
        let filter = self.filter;
        let _ = visit_rows(&self.index, block, filter, &mut |mut row| {
            row.text = expand_tabs(&row.text);
            let full = page.rows.len() >= PAGE_ROWS || page.bytes + row.text.len() > PAGE_BYTES;
            if full && !page.rows.is_empty() {
                let next = page.first + page.rows.len();
                if wanted < next {
                    return ControlFlow::Break(());
                }
                page.first = next;
                page.rows.clear();
                page.bytes = 0;
            }
            page.bytes += row.text.len();
            page.rows.push(row);
            ControlFlow::Continue(())
        })?;
        Ok((wanted < page.first + page.rows.len()).then_some(page))
    }
}

impl LogRow {
    const fn blank() -> Self {
        Self {
            text: String::new(),
            level: LogLevel::Other,
            omitted_bytes: None,
            continues_line: false,
        }
    }
}

/// Hands out the rows of one block that are shown, as they are stored.
fn visit_rows(
    index: &LogIndex,
    block: &Block,
    filter: LogFilter,
    visit: &mut dyn FnMut(LogRow) -> ControlFlow<()>,
) -> io::Result<ControlFlow<()>> {
    let Some(segment) = index.segment(block.segment) else {
        return Ok(ControlFlow::Continue(()));
    };
    let mut parser = LineParser::resuming(block.before, index.query.clone());
    let mut reader = UnitReader::new(
        &segment.content,
        segment.format,
        block.offset..block.end(),
        true,
    )?;
    // The rows of a part wait until one of its lines matches the query.
    let mut matched = false;
    let mut waiting: Vec<LogRow> = Vec::new();
    while let Some((offset, unit)) = reader.next()? {
        let Some(line) = segment.format.decode(unit) else {
            continue;
        };
        let placed = parser.place(&line, unit.len() as u64);
        let mut follows_shown = true;
        if index.query.is_some() {
            if placed.begins != Begins::Nothing {
                follows_shown = matched;
                matched = false;
                waiting.clear();
            }
            matched |= placed.matches || (block.completes_match && offset == block.offset);
        } else if !filter.is_enabled(placed.level) {
            continue;
        }
        for row in line.rows(placed.continues_line) {
            let row = match row {
                RowText::Text { text, continues } => LogRow {
                    text: text.to_owned(),
                    level: placed.level,
                    omitted_bytes: None,
                    continues_line: continues && (follows_shown || !placed.continues_line),
                },
                RowText::Omitted(bytes) => LogRow {
                    text: String::new(),
                    level: placed.level,
                    omitted_bytes: Some(bytes),
                    continues_line: false,
                },
            };
            waiting.push(row);
        }
        if index.query.is_none() || matched {
            for row in waiting.drain(..) {
                if visit(row).is_break() {
                    return Ok(ControlFlow::Break(()));
                }
            }
        }
    }
    Ok(ControlFlow::Continue(()))
}

/// What to copy out of a log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogCopy {
    /// The rows a filter shows, or the ones a search found.
    Shown(LogFilter),
    /// The shown rows between two points, each a row and a byte offset into its
    /// displayed text.
    Selection {
        filter: LogFilter,
        start: (usize, usize),
        end: (usize, usize),
    },
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum LogCopyError {
    #[error("the text to copy is larger than {limit} bytes")]
    TooLarge { limit: usize },
    #[error("the log could not be read")]
    Unreadable(#[from] io::Error),
}

impl LogCopyError {
    /// The `ephervex-i18n` message id describing this failure to a user.
    #[must_use]
    pub const fn message_id(&self) -> &'static str {
        match self {
            Self::TooLarge { .. } => "error-log-copy-too-large",
            Self::Unreadable(_) => "error-log-copy-unreadable",
        }
    }
}

impl LogIndex {
    /// Reads text out of the log, at most `limit` bytes of it.
    ///
    /// `describe_omitted` words the rows that say what a capture left out.
    pub fn copy(
        &self,
        what: LogCopy,
        limit: usize,
        describe_omitted: &dyn Fn(usize) -> String,
    ) -> Result<String, LogCopyError> {
        let (filter, start, end) = match what {
            LogCopy::Shown(filter) => (filter, (0, 0), (usize::MAX, usize::MAX)),
            LogCopy::Selection { filter, start, end } => (filter, start, end),
        };
        let as_displayed = matches!(what, LogCopy::Selection { .. });
        let mut copied = String::new();
        let mut any = false;
        let mut next_row = 0;
        for block in &self.blocks {
            let rows = self.rows_in(block, filter);
            let mut row = next_row;
            next_row += rows;
            if rows == 0 || next_row <= start.0 {
                continue;
            }
            if row > end.0 {
                break;
            }
            let mut too_large = false;
            let _ = visit_rows(self, block, filter, &mut |visited| {
                let at = row;
                row += 1;
                if at < start.0 {
                    return ControlFlow::Continue(());
                }
                if at > end.0 {
                    return ControlFlow::Break(());
                }
                let text = match visited.omitted_bytes {
                    Some(bytes) => describe_omitted(bytes),
                    None if as_displayed => expand_tabs(&visited.text),
                    None => visited.text,
                };
                let from = if at == start.0 { start.1 } else { 0 };
                let to = if at == end.0 { end.1 } else { usize::MAX };
                let from = text.floor_char_boundary(from);
                let to = text.floor_char_boundary(to).max(from);
                if any && !visited.continues_line {
                    copied.push('\n');
                }
                any = true;
                too_large = copied.len() + (to - from) > limit;
                if too_large {
                    return ControlFlow::Break(());
                }
                copied.push_str(&text[from..to]);
                ControlFlow::Continue(())
            })?;
            if too_large {
                return Err(LogCopyError::TooLarge { limit });
            }
        }
        Ok(copied)
    }
}
