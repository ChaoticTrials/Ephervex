//! Splitting the bytes of a log into lines and grouping them into records.
//!
//! The scanner that builds an index and the reader that shows a block both go
//! through this module, so a row number always means the same line to both.

use std::borrow::Cow;
use std::fs::File;
use std::io;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use ephervex_server::CapturedLine;

use super::{LogLevel, is_continuation, parse_log_level};

/// The most bytes of one line a row shows. A longer line is shown in several.
pub(super) const ROW_BYTES: usize = 16 * 1024;
/// How far one record is read as a whole. The lines past it are a further part
/// of the record: they keep its level but are searched on their own.
pub(super) const PART_BYTES: u64 = 64 * 1024;
/// Longer than any line a capture holds. Bytes that reach it without a line
/// ending are not a captured line.
const MAX_CAPTURE_UNIT_BYTES: usize = 1024 * 1024;
/// How much is read from a file at once.
const READ_BYTES: u64 = 256 * 1024;

/// How the lines of a segment are stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Format {
    /// The text itself, as Minecraft writes its logs.
    Plain,
    /// One JSON object per line, as a server's output is captured.
    Capture,
}

/// One stored line, or the piece of a plain line that fits in a row.
#[derive(Debug)]
pub(super) struct Line<'a> {
    text: Cow<'a, str>,
    /// Bytes the capture left out of the line.
    omitted: Option<usize>,
    /// Whether the line is over, so what follows starts another.
    ended: bool,
    format: Format,
}

/// One row of a [`Line`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RowText<'a> {
    Text {
        text: &'a str,
        /// The row carries on the line of the row before it.
        continues: bool,
    },
    /// Says how many bytes the capture left out of the line above.
    Omitted(usize),
}

impl Format {
    /// How many of `bytes` the next line takes, or `None` while it is not
    /// known. `at_end` says nothing follows `bytes`, which makes an
    /// unterminated last line of plain text complete.
    fn unit_len(self, bytes: &[u8], at_end: bool) -> Option<usize> {
        let limit = match self {
            // Room for a line ending behind a row that is exactly full.
            Self::Plain => ROW_BYTES + 2,
            Self::Capture => MAX_CAPTURE_UNIT_BYTES,
        };
        let head = &bytes[..bytes.len().min(limit)];
        if let Some(end) = head.iter().position(|byte| *byte == b'\n') {
            return Some(end + 1);
        }
        if head.len() == limit {
            return Some(match self {
                Self::Plain => row_cut(head),
                Self::Capture => limit,
            });
        }
        (at_end && self == Self::Plain && !bytes.is_empty()).then_some(bytes.len())
    }

    /// Reads one line, or `None` for bytes that are not one.
    pub(super) fn decode(self, unit: &[u8]) -> Option<Line<'_>> {
        match self {
            Self::Plain => {
                let ended = unit.last() == Some(&b'\n');
                let text = unit
                    .strip_suffix(b"\n")
                    .map_or(unit, |line| line.strip_suffix(b"\r").unwrap_or(line));
                Some(Line {
                    text: String::from_utf8_lossy(text),
                    omitted: None,
                    ended,
                    format: self,
                })
            }
            Self::Capture => {
                let captured: CapturedLine = serde_json::from_slice(unit).ok()?;
                let mut text = captured.text;
                if text.ends_with('\n') {
                    text.pop();
                    if text.ends_with('\r') {
                        text.pop();
                    }
                }
                Some(Line {
                    text: Cow::Owned(text),
                    omitted: (captured.truncated || captured.omitted_bytes > 0)
                        .then_some(captured.omitted_bytes),
                    ended: true,
                    format: self,
                })
            }
        }
    }
}

/// Where a line too long for one row is cut: at most [`ROW_BYTES`] in, never
/// inside a character or between the two bytes of a line ending.
fn row_cut(bytes: &[u8]) -> usize {
    let inside_character = |at: usize| bytes[at] & 0b1100_0000 == 0b1000_0000;
    let cut = (ROW_BYTES - 3..=ROW_BYTES)
        .rev()
        .find(|at| !inside_character(*at))
        .unwrap_or(ROW_BYTES);
    if bytes[cut - 1] == b'\r' {
        cut - 1
    } else {
        cut
    }
}

impl Line<'_> {
    /// The rows this line is shown as. `continues` says the line carries on
    /// the one before it.
    pub(super) fn rows(&self, continues: bool) -> Vec<RowText<'_>> {
        if self.format == Format::Plain {
            return vec![RowText::Text {
                text: &self.text,
                continues,
            }];
        }
        let mut rows = Vec::with_capacity(1);
        for line in self.text.split('\n') {
            let mut rest = line;
            let mut continues = false;
            while rest.len() > ROW_BYTES {
                let (head, tail) = rest.split_at(rest.floor_char_boundary(ROW_BYTES));
                rows.push(RowText::Text {
                    text: head,
                    continues,
                });
                continues = true;
                rest = tail;
            }
            rows.push(RowText::Text {
                text: rest,
                continues,
            });
        }
        rows.extend(self.omitted.map(RowText::Omitted));
        rows
    }
}

/// What the lines read so far say about the next one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct RecordState {
    /// The level of the record in progress, or `None` before the first.
    level: Option<LogLevel>,
    multi_line: bool,
    /// The last line was cut to fit a row, so what follows carries it on.
    mid_line: bool,
}

/// What a line begins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Begins {
    Nothing,
    /// A further part of a record that is too long to be read as a whole.
    Part,
    Record,
}

/// Where one line belongs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Placed {
    pub(super) level: LogLevel,
    pub(super) begins: Begins,
    pub(super) continues_line: bool,
    /// The line holds the query.
    pub(super) matches: bool,
    /// The query begins in the piece of the line before this one, which a
    /// reader that starts here does not see.
    pub(super) matches_across: bool,
}

/// Groups lines into records and looks for a query in them.
#[derive(Debug, Clone)]
pub(super) struct LineParser {
    record: RecordState,
    /// Bytes of the part in progress, or `None` when the next line has to
    /// begin one.
    part_bytes: Option<u64>,
    query: Option<Arc<str>>,
    /// The end of a line cut to fit a row, for a match across the cut.
    carry: String,
}

impl LineParser {
    /// A parser for lines that follow `record`, starting with a new part.
    pub(super) const fn resuming(record: RecordState, query: Option<Arc<str>>) -> Self {
        Self {
            record,
            part_bytes: None,
            query,
            carry: String::new(),
        }
    }

    pub(super) const fn record(&self) -> RecordState {
        self.record
    }

    /// Makes the next line begin a part, as the first line of a block does.
    pub(super) const fn end_part(&mut self) {
        self.part_bytes = None;
    }

    pub(super) fn place(&mut self, line: &Line<'_>, bytes: u64) -> Placed {
        let text = &*line.text;
        let continues_line = self.record.mid_line;
        let (level, starts_record) = match self.record.level {
            Some(level) if continues_line => (level, false),
            Some(level) => match parse_log_level(text) {
                LogLevel::Other if is_continuation(text, level, self.record.multi_line) => {
                    (level, false)
                }
                parsed => (parsed, true),
            },
            None => (parse_log_level(text), true),
        };
        let starts_part = starts_record
            || self
                .part_bytes
                .is_none_or(|part| part.saturating_add(bytes) > PART_BYTES);
        if starts_part {
            self.part_bytes = Some(0);
        }
        if !continues_line {
            self.carry.clear();
        }
        self.part_bytes = self.part_bytes.map(|part| part.saturating_add(bytes));
        self.record = RecordState {
            level: Some(level),
            multi_line: if starts_record {
                text.contains('\n')
            } else {
                self.record.multi_line || !continues_line
            },
            mid_line: !line.ended,
        };
        let (matches, matches_across) = self.find_query(text);
        Placed {
            level,
            begins: match (starts_record, starts_part) {
                (true, _) => Begins::Record,
                (false, true) => Begins::Part,
                (false, false) => Begins::Nothing,
            },
            continues_line,
            matches,
            matches_across,
        }
    }

    /// Whether the query is in `text`, counting one that begins in the piece
    /// before it, and whether there is such a one.
    fn find_query(&mut self, text: &str) -> (bool, bool) {
        let Some(query) = &self.query else {
            return (false, false);
        };
        // One byte short of the query, so a match that ends or begins at the
        // cut is not taken for one across it.
        let part = query.len().saturating_sub(1);
        let across_the_cut = !self.carry.is_empty() && {
            let mut joined = std::mem::take(&mut self.carry);
            joined.push_str(&text[..text.floor_char_boundary(part)]);
            joined.contains(&**query)
        };
        let found = across_the_cut || text.contains(&**query);
        if self.record.mid_line {
            let from = text.len().saturating_sub(part);
            self.carry.push_str(&text[text.ceil_char_boundary(from)..]);
        }
        (found, across_the_cut)
    }
}

/// Where the bytes of a segment are.
#[derive(Debug)]
pub(super) enum Content {
    /// A file kept open, so its text stays readable under the index built from
    /// it when another file takes its name.
    Open(File),
    /// A file opened for each read.
    Path(PathBuf),
    /// Lines that could not be saved to a file.
    Memory(Vec<u8>),
    /// A file of which reads that begin past a position fail.
    #[cfg(test)]
    FailingPast(PathBuf, u64),
}

enum Handle<'a> {
    Borrowed(&'a File),
    Owned(File),
    Memory(&'a [u8]),
    #[cfg(test)]
    FailingPast(File, u64),
}

impl Handle<'_> {
    fn read_at(&self, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
        match self {
            Self::Borrowed(file) => read_file_at(file, buffer, offset),
            Self::Owned(file) => read_file_at(file, buffer, offset),
            #[cfg(test)]
            Self::FailingPast(_, limit) if offset >= *limit => {
                Err(io::Error::other("the disk does not answer"))
            }
            #[cfg(test)]
            Self::FailingPast(file, _) => read_file_at(file, buffer, offset),
            Self::Memory(bytes) => {
                let rest = usize::try_from(offset)
                    .ok()
                    .and_then(|offset| bytes.get(offset..))
                    .unwrap_or_default();
                let length = rest.len().min(buffer.len());
                buffer[..length].copy_from_slice(&rest[..length]);
                Ok(length)
            }
        }
    }
}

/// Reads at a position without moving one shared by other readers of the file.
fn read_file_at(file: &File, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
    #[cfg(unix)]
    {
        std::os::unix::fs::FileExt::read_at(file, buffer, offset)
    }
    #[cfg(windows)]
    {
        std::os::windows::fs::FileExt::seek_read(file, buffer, offset)
    }
}

impl Content {
    /// Fills `buffer` from `offset`, returning how much of it the content had.
    pub(super) fn read_into(&self, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
        read_fully(&self.handle()?, buffer, offset)
    }

    fn handle(&self) -> io::Result<Handle<'_>> {
        Ok(match self {
            Self::Open(file) => Handle::Borrowed(file),
            Self::Path(path) => Handle::Owned(File::open(path)?),
            Self::Memory(bytes) => Handle::Memory(bytes),
            #[cfg(test)]
            Self::FailingPast(path, limit) => Handle::FailingPast(File::open(path)?, *limit),
        })
    }
}

fn read_fully(handle: &Handle<'_>, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        match handle.read_at(&mut buffer[filled..], offset + filled as u64) {
            Ok(0) => break,
            Ok(read) => filled += read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(filled)
}

/// Reads the lines of one byte range, a bounded piece at a time.
pub(super) struct UnitReader<'a> {
    handle: Handle<'a>,
    format: Format,
    buffer: Vec<u8>,
    /// How much of the buffer was handed out.
    taken: usize,
    /// Where the buffer starts in the content.
    offset: u64,
    end: u64,
    /// Whether an unterminated line at the end of the range is a line.
    whole: bool,
}

impl<'a> UnitReader<'a> {
    pub(super) fn new(
        content: &'a Content,
        format: Format,
        range: Range<u64>,
        whole: bool,
    ) -> io::Result<Self> {
        Ok(Self {
            handle: content.handle()?,
            format,
            buffer: Vec::new(),
            taken: 0,
            offset: range.start,
            end: range.end,
            whole,
        })
    }

    /// The next line's bytes and where they are, or `None` when the range
    /// holds no further complete line.
    pub(super) fn next(&mut self) -> io::Result<Option<(u64, &[u8])>> {
        loop {
            let exhausted = self.offset + self.buffer.len() as u64 >= self.end;
            let at_end = exhausted && self.whole;
            if let Some(length) = self.format.unit_len(&self.buffer[self.taken..], at_end) {
                let start = self.taken;
                self.taken += length;
                return Ok(Some((
                    self.offset + start as u64,
                    &self.buffer[start..self.taken],
                )));
            }
            if exhausted {
                return Ok(None);
            }
            self.fill()?;
        }
    }

    fn fill(&mut self) -> io::Result<()> {
        self.buffer.drain(..self.taken);
        self.offset += self.taken as u64;
        self.taken = 0;
        let held = self.buffer.len();
        let position = self.offset + held as u64;
        let wanted = usize::try_from((self.end - position).min(READ_BYTES)).unwrap_or(0);
        self.buffer.resize(held + wanted, 0);
        let read = read_fully(&self.handle, &mut self.buffer[held..], position)?;
        self.buffer.truncate(held + read);
        if read < wanted {
            // The file is shorter than it was when the range was taken.
            self.end = position + read as u64;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use LogLevel::{Error, Info, Other};

    use super::*;

    fn units(content: &str, whole: bool) -> Vec<String> {
        let content = Content::Memory(content.as_bytes().to_vec());
        let end = match &content {
            Content::Memory(bytes) => bytes.len() as u64,
            _ => 0,
        };
        let mut reader = UnitReader::new(&content, Format::Plain, 0..end, whole).expect("reader");
        let mut units = Vec::new();
        while let Some((_, unit)) = reader.next().expect("read") {
            let line = Format::Plain.decode(unit).expect("line");
            units.push(line.text.into_owned());
        }
        units
    }

    fn placed(lines: &[&str], query: Option<&str>) -> Vec<Placed> {
        let mut parser = LineParser::resuming(RecordState::default(), query.map(Arc::from));
        lines
            .iter()
            .map(|line| {
                let line = Format::Plain.decode(line.as_bytes()).expect("line");
                parser.place(&line, 1)
            })
            .collect()
    }

    #[test]
    fn an_unterminated_last_line_is_a_line_only_when_nothing_follows() {
        assert_eq!(units("one\r\ntwo", false), ["one"]);
        assert_eq!(units("one\r\ntwo", true), ["one", "two"]);
    }

    #[test]
    fn a_line_longer_than_a_row_is_cut_between_characters_and_loses_nothing() {
        for lead in 0..4 {
            let line = format!("{}{}", "x".repeat(ROW_BYTES - lead), "💥".repeat(3));
            let units = units(&format!("{line}\n"), false);
            assert_eq!(units.len(), 2, "lead {lead}");
            assert!(units.iter().all(|unit| unit.len() <= ROW_BYTES));
            assert_eq!(units.concat(), line);
        }
        let full = "x".repeat(ROW_BYTES);
        assert_eq!(units(&format!("{full}\r\n"), false), [full], "no empty row");
    }

    #[test]
    fn a_stack_trace_is_one_record_with_the_level_of_its_first_line() {
        let placed = placed(
            &[
                "[12:00:00] [main/INFO]: starting\n",
                "[12:00:01] [main/ERROR]: launch failed\n",
                "java.lang.IllegalStateException: broken state\n",
                "\tat example.mod.Entry.start(Entry.java:42)\n",
                "\n",
                "Caused by: java.io.IOException: unavailable\n",
                "plain stdout\n",
            ],
            None,
        );
        let levels: Vec<_> = placed.iter().map(|line| line.level).collect();
        assert_eq!(levels, [Info, Error, Error, Error, Error, Error, Other]);
        let starts: Vec<_> = placed
            .iter()
            .map(|line| line.begins == Begins::Record)
            .collect();
        assert_eq!(starts, [true, true, false, false, false, false, true]);
    }

    #[test]
    fn a_match_across_the_cut_of_a_long_line_is_found() {
        let found = placed(&["first half nee", "dle second half\n"], Some("needle"));
        assert!(!found[0].matches && found[1].matches);
        for whole in [["first needle", "second"], ["first", "needle second"]] {
            let placed = placed(&whole, Some("needle"));
            assert_eq!(placed.iter().filter(|line| line.matches).count(), 1);
            assert!(placed.iter().all(|line| !line.matches_across));
        }
        let separate = placed(&["ends in nee\n", "dle starts\n"], Some("needle"));
        assert!(separate.iter().all(|line| !line.matches));
    }

    #[test]
    fn a_captured_line_shows_its_own_line_breaks_and_what_was_left_out() {
        let captured = CapturedLine {
            timestamp: chrono::Utc::now(),
            stream: ephervex_server::CaptureStream::Stderr,
            text: "one\ntwo".to_owned(),
            truncated: true,
            omitted_bytes: 7,
        };
        let json = serde_json::to_vec(&captured).expect("json");
        let line = Format::Capture.decode(&json).expect("line");
        let text = |text| RowText::Text {
            text,
            continues: false,
        };
        assert_eq!(
            line.rows(false),
            [text("one"), text("two"), RowText::Omitted(7)]
        );
        assert!(Format::Capture.decode(b"{\"torn\n").is_none());
    }
}
