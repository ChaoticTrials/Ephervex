//! Reading a complete Minecraft log or server output for display.
//!
//! A log can be far larger than memory, so nothing here holds one. A
//! [`LogScanner`] reads the files behind a log in bounded pieces and builds a
//! [`LogIndex`]: where each block of the log is and how many rows of each level
//! it holds, but none of its text. A [`LogWindow`] turns row numbers into text
//! by reading the block a row is in, and keeps only a small cache of it.

mod index;
mod lines;
mod scan;
mod window;

#[cfg(test)]
pub(crate) mod tests;

pub use index::LogIndex;
pub use scan::{LogProgress, LogScanner, UnsavedOutput};
pub use window::{LOG_COPY_BYTES, LogCopy, LogCopyError, LogRow, LogWindow, WindowChange};

/// A reliably recognized Minecraft or Log4j severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
    Fatal,
    /// Output without a recognized logger level.
    Other,
}

impl LogLevel {
    pub const ALL: [Self; 7] = [
        Self::Trace,
        Self::Debug,
        Self::Info,
        Self::Warn,
        Self::Error,
        Self::Fatal,
        Self::Other,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Trace => "trace",
            Self::Debug => "debug",
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Error => "error",
            Self::Fatal => "fatal",
            Self::Other => "other",
        }
    }

    /// The level's place in [`Self::ALL`].
    const fn slot(self) -> usize {
        match self {
            Self::Trace => 0,
            Self::Debug => 1,
            Self::Info => 2,
            Self::Warn => 3,
            Self::Error => 4,
            Self::Fatal => 5,
            Self::Other => 6,
        }
    }

    const fn bit(self) -> u8 {
        1 << self.slot()
    }
}

/// Session-local severity selection for a live viewer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogFilter {
    enabled: u8,
}

impl Default for LogFilter {
    fn default() -> Self {
        Self::all()
    }
}

impl LogFilter {
    const ALL_BITS: u8 = (1 << LogLevel::ALL.len()) - 1;

    #[must_use]
    pub const fn all() -> Self {
        Self {
            enabled: Self::ALL_BITS,
        }
    }

    #[must_use]
    pub const fn none() -> Self {
        Self { enabled: 0 }
    }

    #[must_use]
    pub const fn is_all(self) -> bool {
        self.enabled == Self::ALL_BITS
    }

    #[must_use]
    pub const fn is_enabled(self, level: LogLevel) -> bool {
        self.enabled & level.bit() != 0
    }

    pub const fn set(&mut self, level: LogLevel, enabled: bool) {
        if enabled {
            self.enabled |= level.bit();
        } else {
            self.enabled &= !level.bit();
        }
    }

    pub const fn set_all(&mut self, enabled: bool) {
        self.enabled = if enabled { Self::ALL_BITS } else { 0 };
    }

    pub const fn toggle(&mut self, level: LogLevel) {
        self.enabled ^= level.bit();
    }
}

/// Parses severity only from bracketed logger fields.
#[must_use]
pub fn parse_log_level(text: &str) -> LogLevel {
    let mut remainder = text.trim_start();
    let mut groups = 0;

    while let Some(after_open) = remainder.strip_prefix('[') {
        let Some(close) = after_open.find(']') else {
            break;
        };
        let field = &after_open[..close];
        groups += 1;

        if let Some(level) = level_from_logger_field(field, groups) {
            return level;
        }

        remainder = after_open[close + 1..].trim_start();
    }

    LogLevel::Other
}

fn level_from_logger_field(field: &str, group: usize) -> Option<LogLevel> {
    let candidate = field.rsplit('/').next().unwrap_or(field).trim();
    let has_thread = candidate.len() != field.trim().len();

    if !has_thread && group == 1 && field.contains(':') {
        return None;
    }

    if candidate.eq_ignore_ascii_case("TRACE") {
        Some(LogLevel::Trace)
    } else if candidate.eq_ignore_ascii_case("DEBUG") {
        Some(LogLevel::Debug)
    } else if candidate.eq_ignore_ascii_case("INFO") {
        Some(LogLevel::Info)
    } else if candidate.eq_ignore_ascii_case("WARN") {
        Some(LogLevel::Warn)
    } else if candidate.eq_ignore_ascii_case("ERROR") {
        Some(LogLevel::Error)
    } else if candidate.eq_ignore_ascii_case("FATAL") {
        Some(LogLevel::Fatal)
    } else {
        None
    }
}

/// Whether an unleveled line belongs to the record before it, whose level is
/// `level` and which has more than one line when `multi_line`.
fn is_continuation(text: &str, level: LogLevel, multi_line: bool) -> bool {
    let trimmed = text.trim_start();
    let indented = trimmed.len() != text.len();
    let failure = matches!(level, LogLevel::Error | LogLevel::Fatal);

    (indented
        && (trimmed.starts_with("at ")
            || trimmed.starts_with("... ")
            || trimmed.starts_with("- locked")
            || trimmed.starts_with("- waiting")
            || trimmed.starts_with("- parking")))
        || trimmed.starts_with("Caused by:")
        || trimmed.starts_with("Suppressed:")
        || (failure && looks_like_throwable_header(trimmed))
        || (failure && multi_line && trimmed.is_empty())
}

fn looks_like_throwable_header(text: &str) -> bool {
    if text.starts_with("Exception in thread \"") {
        return true;
    }
    let class = text.split_once(':').map_or(text, |(class, _)| class);
    !class.contains(char::is_whitespace)
        && class.contains('.')
        && class.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '$' | '_')
        })
        && (class.ends_with("Exception")
            || class.ends_with("Error")
            || class.ends_with("Throwable"))
}

/// How many columns a tab advances to. Four, like most log viewers.
const TAB_WIDTH: usize = 4;

/// Replaces tabs with the spaces they stand for.
///
/// A tab has no glyph, so a font draws it as the missing-character box, and a
/// viewer that maps a pointer position to a column needs every character to be
/// one column wide. A tab stop is counted from the start of its own line.
#[must_use]
pub fn expand_tabs(text: &str) -> String {
    if !text.contains('\t') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut column = 0;
    for character in text.chars() {
        match character {
            '\t' => {
                let width = TAB_WIDTH - (column % TAB_WIDTH);
                out.extend(std::iter::repeat_n(' ', width));
                column += width;
            }
            '\n' => {
                out.push('\n');
                column = 0;
            }
            other => {
                out.push(other);
                column += 1;
            }
        }
    }
    out
}

/// How many columns one line takes once its tabs are expanded.
fn display_columns(line: &str) -> usize {
    if line.is_ascii() && !line.contains('\t') {
        return line.len();
    }
    line.chars().fold(0, |column, character| {
        if character == '\t' {
            column + TAB_WIDTH - (column % TAB_WIDTH)
        } else {
            column + 1
        }
    })
}

#[cfg(test)]
mod parsing_tests {
    use super::*;

    #[test]
    fn severity_parser_recognizes_vanilla_and_modded_logger_fields() {
        let cases = [
            ("[12:00:00] [main/TRACE]: trace", LogLevel::Trace),
            ("[12:00:00] [main/DEBUG]: debug", LogLevel::Debug),
            ("[12:00:00] [Render thread/INFO]: ready", LogLevel::Info),
            ("[12:00:00] [Server thread/WARN]: slow", LogLevel::Warn),
            ("[12:00:00] [main/ERROR]: failed", LogLevel::Error),
            ("[12:00:00] [main/FATAL]: stopped", LogLevel::Fatal),
            (
                "[13Aug2026 12:00:00.123] [modloading-worker-0/INFO] [net.neoforged.fml/LOADING]: Loaded",
                LogLevel::Info,
            ),
            (
                "[12:00:00] [Server thread/WARN] [solapplepie/]: Item is not food",
                LogLevel::Warn,
            ),
        ];

        for (text, expected) in cases {
            assert_eq!(parse_log_level(text), expected, "{text}");
        }
    }

    #[test]
    fn severity_parser_leaves_unstructured_output_unclassified() {
        assert_eq!(parse_log_level("server is ready"), LogLevel::Other);
        assert_eq!(
            parse_log_level("this message says ERROR but has no logger field"),
            LogLevel::Other
        );
        assert_eq!(
            parse_log_level("[12:00:00] ordinary output"),
            LogLevel::Other
        );
    }

    /// A crash report and FML's mod list are tab indented on nearly every line.
    #[test]
    fn tabs_become_the_spaces_they_stand_for() {
        assert_eq!(expand_tabs("\t\tFTB Library"), "        FTB Library");
        assert_eq!(expand_tabs("no tabs here"), "no tabs here");
        assert_eq!(expand_tabs("ab\tc"), "ab  c", "two columns to the stop");
        assert_eq!(expand_tabs("abcd\te"), "abcd    e", "a full stop");
        assert_eq!(
            expand_tabs("abcd\ne\tf"),
            "abcd\ne   f",
            "the second line counts from its own start"
        );
    }

    #[test]
    fn a_lines_columns_are_counted_as_its_expanded_text_shows_them() {
        for line in ["", "plain", "ab\tc", "\t\tLibX", "Ünïcödé\t-1.0"] {
            assert_eq!(display_columns(line), expand_tabs(line).chars().count());
        }
    }
}
