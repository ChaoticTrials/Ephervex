//! A log on disk for tests, read the way the backend reads one.

#![allow(clippy::expect_used)]

use std::io::Write as _;
use std::path::PathBuf;
use std::sync::Arc;

use ephervex_core::live_diagnostics::{LogIndex, LogScanner};
use ephervex_core::{App, DiagnosticScope, Paths};

const NAME: &str = "test.log";

pub(super) struct TestLog {
    app: App,
    path: PathBuf,
    scanner: LogScanner,
    _root: tempfile::TempDir,
}

impl TestLog {
    pub(super) fn new(lines: &[impl AsRef<str>]) -> Self {
        let root = tempfile::tempdir().expect("temp dir");
        let app = App::open_at(Paths::rooted_at(root.path())).expect("app opens");
        let directory = app.paths().launcher_logs_dir();
        std::fs::create_dir_all(&directory).expect("logs");
        let log = Self {
            path: directory.join(NAME),
            scanner: scanner(&app, None),
            app,
            _root: root,
        };
        log.append(lines);
        log
    }

    pub(super) fn append(&self, lines: &[impl AsRef<str>]) {
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .expect("open");
        for line in lines {
            writeln!(file, "{}", line.as_ref()).expect("write");
        }
    }

    /// The log as far as it is written.
    pub(super) fn read(&mut self) -> Arc<LogIndex> {
        read(&self.app, &mut self.scanner)
    }

    /// The records that hold `query`.
    pub(super) fn search(&self, query: &str) -> Arc<LogIndex> {
        read(&self.app, &mut scanner(&self.app, Some(query)))
    }
}

fn scanner(app: &App, query: Option<&str>) -> LogScanner {
    app.log_scanner(DiagnosticScope::Launcher, NAME, query)
        .expect("a listed log")
}

fn read(app: &App, scanner: &mut LogScanner) -> Arc<LogIndex> {
    while app.advance_log(scanner).expect("read").behind {}
    scanner.index()
}
