//! The rows of a log as a viewer shows them, and what is selected in them.
//!
//! The window asks only for the rows in view, and each is read from the log
//! when it is asked for, so a log of any length costs a viewer the same.

use std::cell::RefCell;
use std::sync::Arc;

use ephervex_core::live_diagnostics::{
    LogCopy, LogFilter, LogIndex, LogLevel, LogRow, LogWindow, WindowChange,
};
use ephervex_i18n::{Arg, lookup_args};
use slint::{Model, ModelNotify, ModelTracker};

use crate::ui::LogChunk;

/// The fewest columns the content is laid out for.
const MIN_COLUMNS: usize = 80;

/// The model the window reads a log's rows through.
#[derive(Default)]
pub(super) struct LogRows {
    window: RefCell<Option<LogWindow>>,
    notify: ModelNotify,
}

impl LogRows {
    /// Shows `index` through `filter`, saying what that did to the rows.
    pub(super) fn show(&self, index: &Arc<LogIndex>, filter: LogFilter) -> WindowChange {
        let before = self.row_count();
        let change = {
            let mut window = self.window.borrow_mut();
            match window.as_mut() {
                Some(window) if window.filter() == filter => window.set_index(Arc::clone(index)),
                _ => {
                    let shown = LogWindow::new(Arc::clone(index), filter);
                    let rows = shown.row_count();
                    *window = Some(shown);
                    WindowChange {
                        reset: true,
                        dropped: 0,
                        kept: 0,
                        rows,
                    }
                }
            }
        };
        self.announce(before, change);
        change
    }

    /// Shows no log at all.
    pub(super) fn clear(&self) {
        if self.window.take().is_some() {
            self.notify.reset();
        }
    }

    fn announce(&self, before: usize, change: WindowChange) {
        if change.reset || change.dropped > 0 {
            self.notify.reset();
            return;
        }
        for row in change.kept..before.min(change.rows) {
            self.notify.row_changed(row);
        }
        if change.rows > before {
            self.notify.row_added(before, change.rows - before);
        } else if change.rows < before {
            self.notify.row_removed(change.rows, before - change.rows);
        }
    }

    pub(super) fn columns(&self) -> usize {
        self.window
            .borrow()
            .as_ref()
            .map_or(0, LogWindow::columns)
            .max(MIN_COLUMNS)
    }

    /// The index the rows are of.
    pub(super) fn index(&self) -> Option<Arc<LogIndex>> {
        self.window
            .borrow()
            .as_ref()
            .map(|window| Arc::clone(window.index()))
    }

    /// One row's text as it is shown.
    pub(super) fn text(&self, row: usize) -> Option<String> {
        self.row(row).map(|(text, _)| text)
    }

    fn row(&self, row: usize) -> Option<(String, LogLevel)> {
        let LogRow {
            text,
            level,
            omitted_bytes,
            ..
        } = self.window.borrow_mut().as_mut()?.row(row)?;
        let text = omitted_bytes.map_or(text, |bytes| {
            lookup_args("gui-log-bytes-omitted", [("count", Arg::from(bytes))])
        });
        Some((text, level))
    }
}

impl Model for LogRows {
    type Data = LogChunk;

    fn row_count(&self) -> usize {
        self.window
            .borrow()
            .as_ref()
            .map_or(0, LogWindow::row_count)
    }

    fn row_data(&self, row: usize) -> Option<Self::Data> {
        self.row(row).map(|(text, level)| LogChunk {
            text: text.into(),
            level: level.as_str().into(),
        })
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }
}

/// One end of a selection: a row, and a byte offset into that row's text.
///
/// Byte offsets rather than columns, because that is what the text item takes
/// and because a column is only a byte offset while a line stays ASCII. The
/// conversion happens once, here, where the row's text is available.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SelectionPoint {
    pub(super) row: usize,
    pub(super) offset: usize,
}

/// What is currently selected across the log's rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LogSelection {
    /// Where the drag began. Stays put while the other end moves.
    anchor: SelectionPoint,
    /// Where the pointer is now.
    focus: SelectionPoint,
}

impl LogSelection {
    /// Moves one end of the selection to a character column on a row.
    ///
    /// `extending` keeps the anchor of that selection where it is, which is
    /// what a shift-click and the whole of a drag both do; without it the
    /// selection starts over at this point.
    pub(super) fn at(
        rows: &LogRows,
        row: usize,
        column: usize,
        extending: Option<Self>,
    ) -> Option<Self> {
        let offset = column_offset(&rows.text(row)?, column);
        let focus = SelectionPoint { row, offset };
        Some(Self {
            anchor: extending.map_or(focus, |existing| existing.anchor),
            focus,
        })
    }

    /// Selects the word under a column, the way a double click does.
    ///
    /// "Word" is wider than a natural-language one because a log is not prose:
    /// the things worth grabbing out of one are ids, versions and file names,
    /// so the run continues through the punctuation those are built from. A
    /// UUID, a mod version and a jar name each come out whole.
    pub(super) fn word_at(rows: &LogRows, row: usize, column: usize) -> Option<Self> {
        let text = rows.text(row)?;
        let (start, end) = word_bounds(&text, column_offset(&text, column))?;
        Some(Self {
            anchor: SelectionPoint { row, offset: start },
            focus: SelectionPoint { row, offset: end },
        })
    }

    /// Selects every row currently shown.
    pub(super) fn all(rows: &LogRows) -> Option<Self> {
        let last = rows.row_count().checked_sub(1)?;
        Some(Self {
            anchor: SelectionPoint { row: 0, offset: 0 },
            focus: SelectionPoint {
                row: last,
                offset: rows.text(last).map_or(0, |text| text.len()),
            },
        })
    }

    /// The two ends in reading order, which is not the order they were made in:
    /// a drag upwards puts the anchor last.
    pub(super) const fn ordered(&self) -> (SelectionPoint, SelectionPoint) {
        let backwards = self.focus.row < self.anchor.row
            || (self.focus.row == self.anchor.row && self.focus.offset < self.anchor.offset);
        if backwards {
            (self.focus, self.anchor)
        } else {
            (self.anchor, self.focus)
        }
    }

    pub(super) const fn is_empty(&self) -> bool {
        self.anchor.row == self.focus.row && self.anchor.offset == self.focus.offset
    }

    /// The selection after the rows changed.
    ///
    /// Rows are addressed by number. A selection among the rows that were kept
    /// moves up with them; one that touches a row that was dropped or changed
    /// would highlight different text than was selected, so it goes.
    pub(super) fn after(self, change: WindowChange) -> Option<Self> {
        let (start, end) = self.ordered();
        let kept = start.row >= change.dropped && end.row - change.dropped < change.kept;
        let moved = |point: SelectionPoint| SelectionPoint {
            row: point.row - change.dropped,
            ..point
        };
        kept.then(|| Self {
            anchor: moved(self.anchor),
            focus: moved(self.focus),
        })
    }

    pub(super) const fn copy(&self, filter: LogFilter) -> LogCopy {
        let (start, end) = self.ordered();
        LogCopy::Selection {
            filter,
            start: (start.row, start.offset),
            end: (end.row, end.offset),
        }
    }
}

/// The byte offset of a character column. A column past the end of a short
/// line is the end of that line, which is what dragging across a ragged block
/// of text does constantly.
fn column_offset(text: &str, column: usize) -> usize {
    text.char_indices()
        .nth(column)
        .map_or(text.len(), |(offset, _)| offset)
}

/// Whether a character belongs to the middle of a log's idea of a word.
///
/// Alphanumerics plus the punctuation identifiers are built from, so
/// `6d000c93-8762-4090-89d8-097277cd6237`, `26.1.2-7.0.3` and
/// `ftb-library-neoforge-26.1.2.7.jar` are each one word. A path separator is
/// deliberately not one: a double click inside a path should give a segment,
/// not the whole line.
fn is_word_character(character: char) -> bool {
    character.is_alphanumeric() || matches!(character, '-' | '_' | '.' | '+' | '@' | '#')
}

/// The byte range of the word containing `offset`.
///
/// A click on something that is not a word character takes that one character,
/// which is what makes a double click on a bracket or a space do something
/// small and predictable rather than nothing. `None` when there is nothing
/// under the click at all.
fn word_bounds(text: &str, offset: usize) -> Option<(usize, usize)> {
    // A click past the end belongs to the last character, so double-clicking
    // the empty space after a line still selects its final word.
    let anchor = if offset >= text.len() {
        text.char_indices().next_back().map(|(at, _)| at)?
    } else {
        offset
    };
    let character = text[anchor..].chars().next()?;
    if !is_word_character(character) {
        return Some((anchor, anchor + character.len_utf8()));
    }

    let start = text[..anchor]
        .char_indices()
        .rev()
        .take_while(|(_, character)| is_word_character(*character))
        .last()
        .map_or(anchor, |(at, _)| at);
    let end = text[anchor..]
        .char_indices()
        .take_while(|(_, character)| is_word_character(*character))
        .last()
        .map_or(anchor, |(at, character)| anchor + at + character.len_utf8());
    Some((start, end))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::controller::test_log::TestLog;

    /// The thing a log is read for is an id, a version or a file name, and a
    /// double click has to give one of those whole.
    #[test]
    fn a_double_click_takes_the_whole_identifier_under_it() {
        let line = "instance 6d000c93-8762-4090-89d8-097277cd6237 started";
        let uuid = line.find("6d00").expect("the id");
        let (start, end) = word_bounds(line, uuid + 4).expect("a word");
        assert_eq!(&line[start..end], "6d000c93-8762-4090-89d8-097277cd6237");

        let jar = "mods/ftb-library-neoforge-26.1.2.7.jar";
        let inside = jar.find("library").expect("inside the name");
        let (start, end) = word_bounds(jar, inside).expect("a word");
        assert_eq!(
            &jar[start..end],
            "ftb-library-neoforge-26.1.2.7.jar",
            "a path separator bounds the word, so a click gives one segment"
        );
    }

    /// A click on something that is not a word takes exactly that character,
    /// which is small and predictable rather than nothing at all.
    #[test]
    fn a_double_click_off_a_word_takes_one_character() {
        let line = "LibX 26.1.2 (libx)";
        let space = line.find(' ').expect("a space");
        assert_eq!(word_bounds(line, space), Some((space, space + 1)));

        let bracket = line.find('(').expect("a bracket");
        assert_eq!(word_bounds(line, bracket), Some((bracket, bracket + 1)));
    }

    #[test]
    fn a_double_click_past_the_end_of_a_line_still_finds_its_last_word() {
        let line = "NeoForge 26.1.2.101";
        let (start, end) = word_bounds(line, line.len() + 40).expect("a word");
        assert_eq!(&line[start..end], "26.1.2.101");

        assert_eq!(word_bounds("", 0), None, "an empty row has no word");
    }

    /// Offsets are bytes, and a log is not always ASCII.
    #[test]
    fn a_word_containing_multibyte_characters_is_taken_whole() {
        let line = "mod Ünïcödé-1.0 loaded";
        let inside = line.find("nïc").expect("inside the word");
        let (start, end) = word_bounds(line, inside).expect("a word");
        assert_eq!(&line[start..end], "Ünïcödé-1.0");
    }

    /// Selects from one point to another and returns what a copy reads.
    fn selected(lines: &[&str], from: (usize, usize), to: (usize, usize)) -> String {
        let mut log = TestLog::new(lines);
        let rows = LogRows::default();
        rows.show(&log.read(), LogFilter::all());
        let start = LogSelection::at(&rows, from.0, from.1, None).expect("a row");
        let selection = LogSelection::at(&rows, to.0, to.1, Some(start)).expect("a row");
        copied(&rows, selection)
    }

    fn copied(rows: &LogRows, selection: LogSelection) -> String {
        rows.index()
            .expect("a log")
            .copy(selection.copy(LogFilter::all()), usize::MAX, &|_| {
                String::new()
            })
            .expect("text")
    }

    #[test]
    fn a_selection_across_rows_copies_exactly_what_it_covers_in_either_direction() {
        let lines = ["first line", "second line", "third line"];
        let expected = "line\nsecond line\nthird";
        assert_eq!(selected(&lines, (0, 6), (2, 5)), expected);
        assert_eq!(selected(&lines, (2, 5), (0, 6)), expected);
    }

    /// A column is a count of characters; an offset is a count of bytes, into
    /// text whose tabs are spaces.
    #[test]
    fn columns_become_offsets_into_the_text_as_it_is_shown() {
        assert_eq!(selected(&["héllo wörld"], (0, 0), (0, 5)), "héllo");
        assert_eq!(selected(&["\tat Foo.bar"], (0, 4), (0, 6)), "at");
        assert_eq!(
            selected(&["short", "a much longer line"], (0, 900), (1, 6)),
            "\na much",
            "past the end of a line is its end"
        );
    }

    #[test]
    fn a_double_click_and_select_all_take_a_word_and_every_row() {
        let mut log = TestLog::new(&["start 26.1.2.101 end", "two"]);
        let rows = LogRows::default();
        rows.show(&log.read(), LogFilter::all());
        let word = LogSelection::word_at(&rows, 0, 8).expect("a word");
        assert_eq!(copied(&rows, word), "26.1.2.101");
        let all = LogSelection::all(&rows).expect("rows");
        assert_eq!(copied(&rows, all), "start 26.1.2.101 end\ntwo");
        assert!(
            LogSelection::at(&rows, 0, 2, None)
                .expect("a caret")
                .is_empty()
        );
    }
}
