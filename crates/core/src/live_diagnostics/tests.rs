//! A log read through its scanner, index, and window together.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fmt::Write as _;
use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ephervex_model::ServerId;
use ephervex_server::{CaptureStream, CapturedLine, ServerEvent};

use super::*;
use crate::diagnostics::DiagnosticScope;

/// Reads everything the scanner's log holds and returns the shown rows.
pub(crate) fn read_rows(scanner: &mut LogScanner) -> Vec<String> {
    read_to_end(scanner);
    rows(&mut LogWindow::new(scanner.index(), LogFilter::all()))
}

/// The captured lines of the newest run in `directory`.
pub(crate) fn captured_rows(directory: &Path) -> Vec<String> {
    read_rows(&mut LogScanner::capture(
        directory.to_path_buf(),
        UnsavedOutput::default(),
        None,
    ))
}

/// Steps until nothing is waiting, saying whether anything changed.
fn read_to_end(scanner: &mut LogScanner) -> bool {
    let mut changed = false;
    loop {
        let progress = scanner.step().expect("read the log");
        changed |= progress.changed;
        if !progress.behind {
            return changed;
        }
    }
}

fn rows(window: &mut LogWindow) -> Vec<String> {
    (0..window.row_count())
        .map(|row| window.row(row).expect("a counted row").text)
        .collect()
}

fn file_scanner(path: &Path, query: Option<&str>) -> LogScanner {
    LogScanner::file(
        DiagnosticScope::Launcher,
        "latest.log".to_owned(),
        path.to_path_buf(),
        query,
    )
}

fn only(levels: &[LogLevel]) -> LogFilter {
    let mut filter = LogFilter::none();
    for level in levels {
        filter.set(*level, true);
    }
    filter
}

struct LogFile {
    _directory: tempfile::TempDir,
    path: PathBuf,
}

impl LogFile {
    fn new(content: &str) -> Self {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("latest.log");
        std::fs::write(&path, content).expect("write");
        Self {
            _directory: directory,
            path,
        }
    }

    fn append(&self, content: &str) {
        let mut file = OpenOptions::new()
            .append(true)
            .open(&self.path)
            .expect("open");
        file.write_all(content.as_bytes()).expect("append");
    }
}

fn warnings(count: usize) -> String {
    let mut text = String::new();
    for line in 0..count {
        writeln!(text, "[12:00:01] [main/WARN]: warning {line}").expect("write");
    }
    text
}

fn informations(count: usize) -> String {
    let mut text = String::new();
    for line in 0..count {
        writeln!(text, "[12:00:00] [main/INFO]: info {line}").expect("write");
    }
    text
}

#[test]
fn a_few_lines_before_very_many_warnings_stay_reachable_whatever_is_shown() {
    const WARNINGS: usize = 200_000;
    let log = LogFile::new(&(informations(50) + &warnings(WARNINGS)));
    let mut scanner = file_scanner(&log.path, None);
    read_to_end(&mut scanner);
    let index = scanner.index();
    assert_eq!(index.records(LogLevel::Info), 50);
    assert_eq!(index.records(LogLevel::Warn), WARNINGS as u64);
    assert_eq!(index.record_count(), WARNINGS as u64 + 50);

    let mut window = LogWindow::new(index, LogFilter::all());
    assert_eq!(window.row_count(), WARNINGS + 50);
    let text = |window: &mut LogWindow, row| window.row(row).expect("row").text;
    let last = format!("[12:00:01] [main/WARN]: warning {}", WARNINGS - 1);
    assert_eq!(text(&mut window, WARNINGS + 49), last);
    assert_eq!(text(&mut window, 0), "[12:00:00] [main/INFO]: info 0");
    assert_eq!(
        text(&mut window, WARNINGS / 2),
        format!("[12:00:01] [main/WARN]: warning {}", WARNINGS / 2 - 50)
    );

    window.set_filter(only(&[LogLevel::Info]));
    assert_eq!(window.row_count(), 50);
    assert_eq!(text(&mut window, 49), "[12:00:00] [main/INFO]: info 49");

    window.set_filter(only(&[LogLevel::Warn]));
    assert_eq!(window.row_count(), WARNINGS);
    assert_eq!(text(&mut window, WARNINGS - 1), last);

    for level in LogLevel::ALL {
        let mut without = LogFilter::all();
        without.set(level, false);
        window.set_filter(without);
        let hidden = match level {
            LogLevel::Info => 50,
            LogLevel::Warn => WARNINGS,
            _ => 0,
        };
        assert_eq!(window.row_count(), WARNINGS + 50 - hidden, "{level:?}");
    }
}

#[test]
fn a_window_holds_a_bounded_part_of_the_log_wherever_it_was_read() {
    let log = LogFile::new(&warnings(60_000));
    let mut scanner = file_scanner(&log.path, None);
    read_to_end(&mut scanner);
    let mut window = LogWindow::new(scanner.index(), LogFilter::all());
    for row in (0..window.row_count()).rev() {
        assert_eq!(
            window.row(row).expect("row").text,
            format!("[12:00:01] [main/WARN]: warning {row}")
        );
        let (rows, bytes) = window.cached();
        assert!(
            rows <= 2_000 && bytes <= 256 * 1024,
            "{rows} rows, {bytes} bytes"
        );
    }
}

#[test]
fn a_search_finds_records_far_from_what_was_read_and_covers_every_level() {
    let trace = "[12:00:02] [main/ERROR]: launch failed\n\
                 java.lang.IllegalStateException: the needle\n\
                 \tat example.Entry.start(Entry.java:42)\n";
    let log = LogFile::new(&(warnings(30_000) + trace + &warnings(30_000)));
    let mut scanner = file_scanner(&log.path, Some("needle"));
    read_to_end(&mut scanner);
    let index = scanner.index();
    assert_eq!(index.record_count(), 1);
    // The matching record is shown whole, and the level filter leaves a search alone.
    let mut window = LogWindow::new(index, LogFilter::none());
    assert_eq!(
        rows(&mut window),
        [
            "[12:00:02] [main/ERROR]: launch failed",
            "java.lang.IllegalStateException: the needle",
            "    at example.Entry.start(Entry.java:42)",
        ]
    );
}

#[test]
fn lines_written_while_a_filter_or_a_search_is_active_go_through_it() {
    let log = LogFile::new(&(informations(2) + &warnings(2)));
    let mut scanner = file_scanner(&log.path, None);
    let mut search = file_scanner(&log.path, Some("info"));
    read_to_end(&mut scanner);
    read_to_end(&mut search);
    let mut window = LogWindow::new(scanner.index(), only(&[LogLevel::Info]));
    let mut found = LogWindow::new(search.index(), LogFilter::all());
    assert_eq!((window.row_count(), found.row_count()), (2, 2));

    log.append(&(warnings(3) + "[12:00:05] [main/INFO]: late info\n"));
    assert!(read_to_end(&mut scanner) && read_to_end(&mut search));
    let grown = WindowChange {
        reset: false,
        dropped: 0,
        kept: 2,
        rows: 3,
    };
    assert_eq!(window.set_index(scanner.index()), grown);
    assert_eq!(found.set_index(search.index()), grown);
    assert_eq!(
        window.row(2).expect("row").text,
        "[12:00:05] [main/INFO]: late info"
    );
    assert_eq!(
        found.row(2).expect("row").text,
        "[12:00:05] [main/INFO]: late info"
    );
    assert!(!read_to_end(&mut scanner), "nothing was written since");
}

#[test]
fn an_unterminated_last_line_is_shown_once_quiet_and_completed_in_place() {
    let log = LogFile::new("[12:00:00] [main/INFO]: one\n[12:00:01] [main/WA");
    let mut scanner = file_scanner(&log.path, None);
    assert_eq!(read_rows(&mut scanner), ["[12:00:00] [main/INFO]: one"]);
    let shown = read_rows(&mut scanner);
    assert_eq!(shown.last().expect("row"), "[12:00:01] [main/WA");
    assert!(!read_to_end(&mut scanner), "nothing was written since");

    let mut window = LogWindow::new(scanner.index(), LogFilter::all());
    assert_eq!(window.row(1).expect("row").level, LogLevel::Other);
    log.append("RN]: two\n");
    read_to_end(&mut scanner);
    let change = window.set_index(scanner.index());
    assert_eq!((change.reset, change.kept, change.rows), (false, 1, 2));
    let row = window.row(1).expect("row");
    assert_eq!(row.text, "[12:00:01] [main/WARN]: two");
    assert_eq!(row.level, LogLevel::Warn);
}

#[test]
fn a_replaced_shortened_or_rewritten_file_starts_the_log_over() {
    let log = LogFile::new(&informations(3));
    let mut scanner = file_scanner(&log.path, None);
    read_to_end(&mut scanner);
    let mut window = LogWindow::new(scanner.index(), LogFilter::all());

    let mut expect_reset = |scanner: &mut LogScanner, count: usize| {
        read_to_end(scanner);
        let change = window.set_index(scanner.index());
        assert!(change.reset);
        assert_eq!(change.rows, count);
    };
    std::fs::rename(&log.path, log.path.with_extension("old")).expect("rotate");
    std::fs::write(&log.path, warnings(2)).expect("write");
    expect_reset(&mut scanner, 2);
    std::fs::write(&log.path, warnings(1)).expect("shorten in place");
    expect_reset(&mut scanner, 1);
    std::fs::write(&log.path, informations(9)).expect("rewrite longer in place");
    expect_reset(&mut scanner, 9);
}

#[test]
fn a_line_longer_than_a_row_is_shown_whole_and_copied_as_one_line() {
    let line = format!("[12:00:00] [main/WARN]: {}", "ü".repeat(40_000));
    let log = LogFile::new(&format!("{line}\n[12:00:01] [main/INFO]: next\n"));
    let mut scanner = file_scanner(&log.path, None);
    let shown = read_rows(&mut scanner);
    assert_eq!(shown[..shown.len() - 1].concat(), line);
    let index = scanner.index();
    assert_eq!(index.record_count(), 2);
    let copied = index
        .copy(LogCopy::Shown(LogFilter::all()), LOG_COPY_BYTES, &|_| {
            String::new()
        })
        .expect("copy");
    assert_eq!(copied, format!("{line}\n[12:00:01] [main/INFO]: next"));
}

#[test]
fn a_copy_takes_the_shown_rows_a_selection_of_them_or_refuses_what_is_too_large() {
    let log = LogFile::new(
        "[a] [main/INFO]: one\n[b] [main/WARN]: two\n\tat x\n[c] [main/INFO]: three\n",
    );
    let mut scanner = file_scanner(&log.path, None);
    read_to_end(&mut scanner);
    let index = scanner.index();
    let copy = |what, limit| index.copy(what, limit, &|_| String::new());
    let shown = LogCopy::Shown(LogFilter::all());
    assert_eq!(
        copy(shown, LOG_COPY_BYTES).expect("whole"),
        "[a] [main/INFO]: one\n[b] [main/WARN]: two\n\tat x\n[c] [main/INFO]: three"
    );
    let info = only(&[LogLevel::Info]);
    assert_eq!(
        copy(LogCopy::Shown(info), LOG_COPY_BYTES).expect("filtered"),
        "[a] [main/INFO]: one\n[c] [main/INFO]: three"
    );
    let selection = LogCopy::Selection {
        filter: info,
        start: (0, 17),
        end: (1, 5),
    };
    assert_eq!(
        copy(selection, LOG_COPY_BYTES).expect("selection"),
        "one\n[c] ["
    );
    let too_large = copy(shown, 30).expect_err("over the limit");
    assert_eq!(too_large.message_id(), "error-log-copy-too-large");
}

fn captured(text: &str) -> CapturedLine {
    CapturedLine {
        timestamp: chrono::Utc::now(),
        stream: CaptureStream::Stdout,
        text: text.to_owned(),
        truncated: false,
        omitted_bytes: 0,
    }
}

struct Capture {
    directory: tempfile::TempDir,
    unsaved: UnsavedOutput,
}

impl Capture {
    fn new() -> Self {
        Self {
            directory: tempfile::tempdir().expect("temp dir"),
            unsaved: UnsavedOutput::default(),
        }
    }

    fn scanner(&self) -> LogScanner {
        LogScanner::capture(
            self.directory.path().to_path_buf(),
            self.unsaved.clone(),
            None,
        )
    }

    fn write(&self, segment: &str, texts: &[&str]) {
        let mut json = String::new();
        for text in texts {
            json += &serde_json::to_string(&captured(text)).expect("json");
            json.push('\n');
        }
        self.write_raw(segment, &json);
    }

    fn write_raw(&self, segment: &str, text: &str) {
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.directory.path().join(segment))
            .expect("open")
            .write_all(text.as_bytes())
            .expect("append");
    }

    fn remove(&self, segment: &str) {
        std::fs::remove_file(self.directory.path().join(segment)).expect("remove");
    }

    /// Records that retention removed lines of the capture.
    fn note_removed_lines(&self) {
        let retention = ephervex_server::CaptureRetention {
            removed_lines: 5,
            ..Default::default()
        };
        std::fs::write(
            self.directory
                .path()
                .join(ephervex_server::CAPTURE_INDEX_FILE),
            serde_json::to_vec(&retention).expect("json"),
        )
        .expect("write");
    }
}

const RUN: &str = "capture-20260101T000000.000Z-0.jsonl";
const RUN_NEXT: &str = "capture-20260101T000001.000Z-1.continued.jsonl";
const RUN_LAST: &str = "capture-20260101T000002.000Z-2.continued.jsonl";
const LATER_RUN: &str = "capture-20260102T000000.000Z-3.jsonl";

#[test]
fn a_capture_that_does_not_exist_yet_is_an_empty_log() {
    let capture = Capture::new();
    let mut scanner = LogScanner::capture(
        capture.directory.path().join("absent"),
        UnsavedOutput::default(),
        None,
    );
    assert!(read_rows(&mut scanner).is_empty());
    assert!(!scanner.index().output_removed());
}

#[test]
fn a_console_shows_the_latest_run_across_its_segments_and_starts_over_with_the_next() {
    let capture = Capture::new();
    capture.write("capture-20250101T000000.000Z-9.jsonl", &["earlier run"]);
    capture.write(RUN, &["one", "two"]);
    let mut scanner = capture.scanner();
    assert_eq!(read_rows(&mut scanner), ["one", "two"]);

    capture.write(RUN, &["three"]);
    capture.write(RUN_NEXT, &["four"]);
    assert_eq!(read_rows(&mut scanner), ["one", "two", "three", "four"]);
    assert!(!scanner.index().output_removed());

    capture.write(LATER_RUN, &["next run"]);
    assert_eq!(read_rows(&mut scanner), ["next run"]);
}

#[test]
fn a_captured_line_is_read_once_the_writer_finished_it() {
    let capture = Capture::new();
    let json = serde_json::to_string(&captured("split")).expect("json");
    let (head, tail) = json.split_at(json.len() / 2);
    capture.write(RUN, &["one"]);
    capture.write_raw(RUN, head);
    let mut scanner = capture.scanner();
    assert_eq!(read_rows(&mut scanner), ["one"]);
    assert!(!read_to_end(&mut scanner), "the half line changes nothing");
    capture.write_raw(RUN, &format!("{tail}\n"));
    assert_eq!(read_rows(&mut scanner), ["one", "split"]);
}

#[test]
fn removing_the_oldest_output_of_a_run_drops_its_rows_and_says_so() {
    let capture = Capture::new();
    capture.write(RUN, &["one", "two"]);
    capture.write(RUN_NEXT, &["three"]);
    let mut scanner = capture.scanner();
    read_to_end(&mut scanner);
    let mut window = LogWindow::new(scanner.index(), LogFilter::all());

    capture.remove(RUN);
    capture.note_removed_lines();
    capture.write(RUN_LAST, &["four"]);
    read_to_end(&mut scanner);
    let change = window.set_index(scanner.index());
    let expected = WindowChange {
        reset: false,
        dropped: 2,
        kept: 1,
        rows: 2,
    };
    assert_eq!(change, expected);
    assert_eq!(rows(&mut window), ["three", "four"]);
    assert!(scanner.index().output_removed());

    // A console opened afterwards says the same.
    let mut opened_later = capture.scanner();
    assert_eq!(read_rows(&mut opened_later), ["three", "four"]);
    assert!(opened_later.index().output_removed());
}

#[test]
fn output_that_could_not_be_saved_follows_the_saved_lines() {
    let capture = Capture::new();
    let output = |text: &str| ServerEvent::Output(captured(text));
    for text in ["one", "two"] {
        capture.write(RUN, &[text]);
        capture.unsaved.observe(&output(text));
    }
    let mut scanner = capture.scanner();
    assert_eq!(read_rows(&mut scanner), ["one", "two"]);

    // The line a write fails on is announced before the failure.
    capture.write_raw(RUN, "{\"torn");
    capture.unsaved.observe(&output("lost one"));
    capture.unsaved.observe(&ServerEvent::CaptureUnavailable {
        detail: "disk full".to_owned(),
    });
    capture.unsaved.observe(&output("lost two"));
    let all = ["one", "two", "lost one", "lost two"];
    assert_eq!(read_rows(&mut scanner), all);
    assert!(!read_to_end(&mut scanner), "nothing arrived since");
    assert_eq!(read_rows(&mut capture.scanner()), all);

    // The supervisor's capture stays broken for the run that a restart begins.
    capture.unsaved.observe(&ServerEvent::Restarting);
    assert!(read_rows(&mut scanner).is_empty());
    capture.unsaved.observe(&output("restarted"));
    assert_eq!(read_rows(&mut scanner), ["restarted"]);

    // A run that another process starts later is the one shown.
    capture
        .unsaved
        .observe(&ServerEvent::Finished { exit: None });
    assert_eq!(read_rows(&mut scanner), ["restarted"]);
    capture.write("capture-29990101T000000.000Z-z.jsonl", &["elsewhere"]);
    assert_eq!(read_rows(&mut scanner), ["elsewhere"]);
}

#[test]
fn unsaved_output_keeps_only_its_newest_lines_and_says_that_some_are_missing() {
    let capture = Capture::new();
    capture.unsaved.observe(&ServerEvent::CaptureUnavailable {
        detail: "disk full".to_owned(),
    });
    for line in 0..200 {
        let text = format!("{line} {}", "x".repeat(4_000));
        capture
            .unsaved
            .observe(&ServerEvent::Output(captured(&text)));
    }
    let mut scanner = capture.scanner();
    let shown = read_rows(&mut scanner);
    assert!(shown.len() < 100 && shown.last().expect("row").starts_with("199 "));
    assert!(scanner.index().output_removed());
}

/// A reader that scrolled up in a run of which nothing could be saved stays
/// where it is while the server goes on printing.
#[test]
fn unsaved_lines_keep_their_place_when_others_arrive_or_the_oldest_go_away() {
    let capture = Capture::new();
    let print = |line: usize| {
        let text = format!("{line} {}", "x".repeat(4_000));
        let output = ServerEvent::Output(captured(&text));
        capture.unsaved.observe(&output);
    };
    print(0);
    capture.unsaved.observe(&ServerEvent::CaptureUnavailable {
        detail: "disk full".to_owned(),
    });
    let mut scanner = capture.scanner();
    read_to_end(&mut scanner);
    let mut window = LogWindow::new(scanner.index(), LogFilter::all());
    let mut dropped = 0;
    for line in 1..200 {
        print(line);
        let before = window.row_count();
        read_to_end(&mut scanner);
        let change = window.set_index(scanner.index());
        let expected = WindowChange {
            reset: false,
            dropped: before + 1 - change.rows,
            kept: change.rows - 1,
            rows: change.rows,
        };
        assert_eq!(change, expected);
        dropped += change.dropped;
        let first = window.row(0).expect("row").text;
        assert!(first.starts_with(&format!("{dropped} ")), "{first:.9}");
        let last = window.row(change.rows - 1).expect("row").text;
        assert!(last.starts_with(&format!("{line} ")));
    }
    assert!(dropped > 100);
    assert!(scanner.index().output_removed());
}

#[test]
fn a_match_is_found_wherever_it_is_in_a_line_too_long_for_one_part() {
    const LINE: usize = 400_000;
    for at in (10_000..LINE)
        .step_by(9_973)
        .chain([65_530, 65_533, 65_536, 131_068])
    {
        let line = format!("{}needle{}", "x".repeat(at), "x".repeat(LINE - at));
        let log = LogFile::new(&format!("before\n{line}\nafter\n"));
        let mut scanner = file_scanner(&log.path, Some("needle"));
        scanner.limit_blocks(1, 1_000);
        read_to_end(&mut scanner);
        let index = scanner.index();
        assert_eq!(index.record_count(), 1, "at {at}");
        let mut window = LogWindow::new(index, LogFilter::all());
        let shown = rows(&mut window);
        assert!(!shown.is_empty() && shown.iter().all(|row| !row.is_empty()));
        assert_eq!(shown.len(), window.row_count(), "at {at}");
        assert!(
            shown
                .iter()
                .all(|row| row.starts_with(['x', 'n', 'e', 'd', 'l']))
        );
    }
}

#[test]
fn a_console_belongs_to_a_server_the_registry_knows() {
    let base = tempfile::tempdir().expect("temp dir");
    let app =
        crate::App::open_at(ephervex_storage::Paths::rooted_at(base.path())).expect("app opens");
    let unknown = app.server_console_scanner(ServerId::new(), &UnsavedOutput::default(), None);
    assert!(unknown.is_err());
}

#[test]
fn an_index_of_a_log_too_large_for_its_blocks_merges_them_and_keeps_every_row() {
    let log = LogFile::new(&(informations(500) + &warnings(4_000) + &informations(500)));
    for query in [None, Some("info 4")] {
        let mut small = file_scanner(&log.path, query);
        small.limit_blocks(512, 8);
        let mut plain = file_scanner(&log.path, query);
        let expected = read_rows(&mut plain);
        assert_eq!(read_rows(&mut small), expected);
        assert!(small.index().blocks.len() <= 8);
        assert_eq!(small.index().record_count(), plain.index().record_count());
    }
}

#[test]
fn a_line_that_is_finished_later_is_counted_once_whenever_blocks_are_merged() {
    for lines in 1..80 {
        let log = LogFile::new(&warnings(lines));
        let mut small = file_scanner(&log.path, None);
        small.limit_blocks(128, 4);
        read_to_end(&mut small);
        log.append("[12:00:02] [main/INFO]: unfin");
        while !small.index().unfinished_tail {
            small.step().expect("read the log");
        }
        assert_eq!(small.index().record_count(), lines as u64 + 1);
        log.append("ished\n[12:00:03] [main/INFO]: more\n");
        let expected = read_rows(&mut file_scanner(&log.path, None));
        assert_eq!(read_rows(&mut small), expected, "{lines} lines");
        assert_eq!(small.index().record_count(), lines as u64 + 2);
        assert!(small.index().blocks.len() <= 4);
    }
}

#[test]
fn a_page_read_after_the_file_was_cut_short_is_blank_rather_than_wrong() {
    let log = LogFile::new(&warnings(5_000));
    let mut scanner = file_scanner(&log.path, None);
    read_to_end(&mut scanner);
    let mut window = LogWindow::new(Arc::clone(&scanner.index()), LogFilter::all());
    std::fs::write(&log.path, "").expect("truncate");
    assert_eq!(window.row(4_999).expect("a counted row").text, "");
}

/// Measures a log far larger than ordinary tests write. Run it with
/// `cargo test --release -p ephervex-core -- --ignored --nocapture a_log_of_ten`.
#[test]
#[ignore = "writes a log of about 400 MB"]
fn a_log_of_ten_million_lines_is_indexed_and_read_at_both_ends() {
    let log = LogFile::new(&informations(50));
    for _ in 0..10 {
        log.append(&warnings(1_000_000));
    }
    let started = std::time::Instant::now();
    let mut scanner = file_scanner(&log.path, None);
    read_to_end(&mut scanner);
    println!("indexed in {:?}", started.elapsed());
    let started = std::time::Instant::now();
    let mut window = LogWindow::new(scanner.index(), LogFilter::all());
    for row in [0, 5_000_000, window.row_count() - 1] {
        window.row(row).expect("row");
    }
    window.set_filter(only(&[LogLevel::Info]));
    assert_eq!(window.row_count(), 50);
    println!(
        "read at three places and filtered in {:?}",
        started.elapsed()
    );
}
