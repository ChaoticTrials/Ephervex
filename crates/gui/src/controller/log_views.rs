//! What each Logs or Console pane is reading.
//!
//! A viewer belongs to a pane, not to a host: two panes on one server can read
//! its console and one of its saved logs, and two panes on two hosts can
//! follow both live logs. The backend reads the logs and reports where their
//! rows are; a log two viewers show is read once for both.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::Sender;

use ephervex_core::live_diagnostics::{LogCopy, LogFilter, LogIndex, LogLevel, expand_tabs};
use ephervex_core::{DiagnosticScope, InstalledHost};
use ephervex_i18n::{Arg, lookup, lookup_args};
use ephervex_model::InstanceId;
use slint::{Model as _, ModelRc, SharedString, VecModel};

use super::log_rows::{LogRows, LogSelection};
use super::{diagnostic_rows, send, to_i32};
use crate::backend::{
    self, Command, DiagnosticContent, DiagnosticData, LiveLogGeneration, LiveLogSource,
    LiveLogUpdate,
};
use crate::ui::{AppWindow, LogLaunchChoice, LogView};
use crate::workspace_layout::{PaneId, Surface};

/// The log a viewer shows and how: a live one, or a saved file.
#[derive(Default)]
struct ShownLog {
    source: Option<LiveLogSource>,
    rows: Rc<LogRows>,
    filter: LogFilter,
    /// What the rows are narrowed to, or nothing for the whole log.
    query: String,
    /// Rows that arrived while the viewer was not following.
    pending_lines: usize,
    /// Whether the log shown was once read to its end, so what comes after is
    /// new rather than still being read.
    caught_up: bool,
    /// What the pointer has selected across rows, if anything.
    selection: Option<LogSelection>,
}

impl ShownLog {
    /// Points the viewer at a log, starting over even if it showed that one.
    fn open(&mut self, source: LiveLogSource) {
        self.close();
        self.source = Some(source);
    }

    fn close(&mut self) {
        self.source = None;
        self.rows.clear();
        self.query.clear();
        self.pending_lines = 0;
        self.caught_up = false;
        self.selection = None;
    }

    /// The reader of everything the log holds.
    fn whole(&self) -> Option<ReaderKey> {
        self.source.clone().map(|source| (source, String::new()))
    }

    /// The reader of the rows shown.
    fn shown(&self) -> Option<ReaderKey> {
        self.source
            .clone()
            .map(|source| (source, self.query.clone()))
    }
}

/// What a reader covers: a log, and the query its records have to hold, empty
/// for all of them.
type ReaderKey = (LiveLogSource, String);

/// A reader the backend was asked to run.
struct Reader {
    generation: LiveLogGeneration,
    /// How far it got, once it reported.
    log: Option<Arc<LogIndex>>,
    /// Why it cannot read the log.
    failure: Option<String>,
}

/// What a viewer reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LogMode {
    /// The log being written: the `latest.log` of the client launch the
    /// viewer follows, or a server's output.
    Live,
    /// The host's saved log files, one opened at a time.
    Files,
    /// The host's crash reports, one opened at a time.
    Crashes,
}

impl LogMode {
    const fn id(self) -> &'static str {
        match self {
            Self::Live => "live",
            Self::Files => "files",
            Self::Crashes => "crashes",
        }
    }

    fn parse(id: &str) -> Option<Self> {
        [Self::Live, Self::Files, Self::Crashes]
            .into_iter()
            .find(|mode| mode.id() == id)
    }

    /// The diagnostic kind the mode lists, as the backend names it.
    const fn listing(self) -> Option<&'static str> {
        match self {
            Self::Live => None,
            Self::Files => Some("log"),
            Self::Crashes => Some("crash-report"),
        }
    }
}

struct Viewer {
    pane: PaneId,
    host: InstalledHost,
    surface: Surface,
    mode: LogMode,
    /// The saved file open in [`LogMode::Files`] or [`LogMode::Crashes`].
    file: String,
    files: ModelRc<crate::ui::DiagnosticRow>,
    /// The crash report open in [`LogMode::Crashes`], read as a plain document.
    report: String,
    /// The client launch whose live log [`LogMode::Live`] follows: `None` for
    /// the first launch, or the handle of one run alongside it.
    launch: Option<String>,
    log: ShownLog,
    wrap: bool,
    follow: bool,
}

impl Viewer {
    fn new(pane: PaneId, host: InstalledHost, surface: Surface) -> Self {
        Self {
            pane,
            host,
            surface,
            mode: LogMode::Live,
            file: String::new(),
            files: ModelRc::default(),
            report: String::new(),
            launch: None,
            log: ShownLog::default(),
            wrap: false,
            follow: true,
        }
    }

    fn live_source(&self) -> LiveLogSource {
        match self.host {
            InstalledHost::Instance(instance) => LiveLogSource::Client {
                instance,
                launch: self.launch.clone(),
            },
            InstalledHost::Server(server) => LiveLogSource::Server(server),
        }
    }

    /// The client launches this viewer's live log can follow, first launch
    /// first: the ones `running` names, and the one it follows even after
    /// that launch has ended. Empty for a server.
    fn launch_choices(&self, running: &HashMap<InstanceId, Vec<String>>) -> Vec<Option<String>> {
        let InstalledHost::Instance(instance) = self.host else {
            return Vec::new();
        };
        let mut choices: Vec<Option<String>> = std::iter::once(None)
            .chain(
                running
                    .get(&instance)
                    .into_iter()
                    .flatten()
                    .map(|handle| Some(handle.clone())),
            )
            .collect();
        if !choices.contains(&self.launch) {
            choices.push(self.launch.clone());
        }
        choices
    }

    fn scope(&self) -> DiagnosticScope {
        match self.host {
            InstalledHost::Instance(instance) => DiagnosticScope::Client(instance),
            InstalledHost::Server(server) => DiagnosticScope::Server(server),
        }
    }
}

/// Every pane's viewer, and the window rows they render into.
pub(super) struct LogViews {
    /// Indexed like the window's log views; a free slot is `None`.
    slots: Vec<Option<Viewer>>,
    model: Rc<VecModel<LogView>>,
    commands: Sender<Command>,
    /// Servers whose run has been asked for but does not exist yet. What their
    /// logs hold belongs to the run before, so they are not read meanwhile.
    starting: HashSet<LiveLogSource>,
    /// The readers the viewers need. Viewers that show the same log share one.
    readers: HashMap<ReaderKey, Reader>,
    /// The generation the next requested reader is given.
    next_generation: u64,
    /// The launches each client was last seen running alongside its first,
    /// which the viewers on it offer to follow.
    client_launches: HashMap<InstanceId, Vec<String>>,
}

impl LogViews {
    pub(super) fn new(commands: Sender<Command>) -> Self {
        Self {
            slots: Vec::new(),
            model: Rc::new(VecModel::default()),
            commands,
            starting: HashSet::new(),
            readers: HashMap::new(),
            next_generation: 0,
            client_launches: HashMap::new(),
        }
    }

    pub(super) fn attach(&self, ui: &AppWindow) {
        ui.set_log_views(ModelRc::from(Rc::clone(&self.model)));
    }

    /// The window row a pane's viewer renders into, or -1 for a pane without one.
    pub(super) fn slot_of(&self, pane: PaneId) -> i32 {
        self.slot(pane).map_or(-1, to_i32)
    }

    fn slot(&self, pane: PaneId) -> Option<usize> {
        self.slots
            .iter()
            .position(|viewer| viewer.as_ref().is_some_and(|viewer| viewer.pane == pane))
    }

    fn viewer_mut(&mut self, pane: PaneId) -> Option<(usize, &mut Viewer)> {
        let slot = self.slot(pane)?;
        self.slots[slot].as_mut().map(|viewer| (slot, viewer))
    }

    /// Gives every pane on Logs or Console a viewer on its own host, and lets
    /// every other viewer go.
    ///
    /// A pane that keeps its host and surface keeps its viewer untouched.
    pub(super) fn sync(&mut self, panes: &[(PaneId, InstalledHost, Surface)]) {
        for slot in 0..self.slots.len() {
            let keep = self.slots[slot].as_ref().is_some_and(|viewer| {
                panes.iter().any(|&(pane, host, surface)| {
                    pane == viewer.pane && host == viewer.host && surface == viewer.surface
                })
            });
            if !keep && self.slots[slot].take().is_some() {
                self.model.set_row_data(slot, LogView::default());
            }
        }
        for &(pane, host, surface) in panes {
            if !surface.reads_log() || self.slot(pane).is_some() {
                continue;
            }
            let viewer = Viewer::new(pane, host, surface);
            let slot = if let Some(free) = self.slots.iter().position(Option::is_none) {
                self.slots[free] = Some(viewer);
                free
            } else {
                self.slots.push(Some(viewer));
                self.model.push(LogView::default());
                self.slots.len() - 1
            };
            self.open_live(slot);
            self.write_launches(slot);
        }
        self.sync_readers();
    }

    /// Runs exactly the readers the viewers need, and shows what a new viewer
    /// needs that was already read.
    fn sync_readers(&mut self) {
        let wanted: HashSet<ReaderKey> = self
            .slots
            .iter()
            .flatten()
            .flat_map(|viewer| [viewer.log.whole(), viewer.log.shown()])
            .flatten()
            .filter(|(source, _)| !self.starting.contains(source))
            .collect();
        let commands = &self.commands;
        self.readers.retain(|key, reader| {
            let needed = wanted.contains(key);
            if !needed {
                send(commands, Command::CloseLiveLog(reader.generation));
            }
            needed
        });
        for (source, query) in wanted {
            let key = (source, query);
            if self.readers.contains_key(&key) {
                continue;
            }
            self.next_generation += 1;
            let generation = LiveLogGeneration::from_raw(self.next_generation);
            let (source, query) = key.clone();
            send(
                &self.commands,
                Command::OpenLiveLog {
                    source,
                    query: (!query.is_empty()).then_some(query),
                    generation,
                },
            );
            self.readers.insert(
                key,
                Reader {
                    generation,
                    log: None,
                    failure: None,
                },
            );
        }
    }

    /// Lets go of the readers of `source` that failed, so that it is read anew.
    fn retry_failed(&mut self, source: &LiveLogSource) {
        let commands = &self.commands;
        self.readers.retain(|(read, _), reader| {
            let retried = read == source && reader.failure.is_some();
            if retried {
                send(commands, Command::CloseLiveLog(reader.generation));
            }
            !retried
        });
    }

    /// Points a viewer at its host's live log and shows all of it.
    fn open_live(&mut self, slot: usize) {
        let Some(viewer) = self.slots[slot].as_mut() else {
            return;
        };
        viewer.mode = LogMode::Live;
        viewer.file.clear();
        viewer.report.clear();
        viewer.follow = true;
        let source = viewer.live_source();
        viewer.log.open(source.clone());
        self.retry_failed(&source);
        self.sync_readers();
        self.render(slot);
    }

    /// Starts every viewer on `source` over, as a server that is beginning a
    /// new run begins a new console. The log is not read until the run exists,
    /// because what it holds until then is the run before.
    pub(super) fn reopen(&mut self, source: &LiveLogSource) {
        self.starting.insert(source.clone());
        let mut reopened = Vec::new();
        for (slot, viewer) in self.slots.iter_mut().enumerate() {
            if let Some(viewer) = viewer
                && viewer.log.source.as_ref() == Some(source)
            {
                viewer.log.open(source.clone());
                viewer.follow = true;
                reopened.push(slot);
            }
        }
        // Closes the readers of the run before, whose rows would be drawn again.
        self.sync_readers();
        for slot in reopened {
            self.render(slot);
        }
    }

    /// Ends the wait for a started run: from here on the log holds the run, or
    /// no run is coming.
    pub(super) fn settle_start(&mut self, source: &LiveLogSource) {
        if self.starting.remove(source) {
            self.sync_readers();
        }
    }

    /// Takes how far a reader got, noting the viewers it concerns.
    pub(super) fn apply(&mut self, update: LiveLogUpdate, changed: &mut HashSet<usize>) {
        // A reader that was closed can still deliver one last update; it must
        // not reach a viewer of the reader that took its place.
        let Some((key, reader)) = self
            .readers
            .iter_mut()
            .find(|(_, reader)| reader.generation == update.generation)
        else {
            return;
        };
        match update.log {
            Ok(log) => {
                reader.log = Some(log);
                reader.failure = None;
            }
            Err(failure) => reader.failure = Some(failure),
        }
        changed.extend(
            self.slots
                .iter()
                .enumerate()
                .filter(|(_, viewer)| {
                    viewer.as_ref().is_some_and(|viewer| {
                        viewer.log.source.as_ref() == Some(&key.0)
                            && (key.1.is_empty() || viewer.log.query == key.1)
                    })
                })
                .map(|(slot, _)| slot),
        );
    }

    /// Draws what one poll's updates did to each viewer.
    pub(super) fn settle(&mut self, changed: &HashSet<usize>) {
        for slot in changed {
            self.render(*slot);
        }
    }

    fn update_row(&self, slot: usize, change: impl FnOnce(&mut LogView)) {
        if let Some(mut row) = self.model.row_data(slot) {
            change(&mut row);
            self.model.set_row_data(slot, row);
        }
    }

    /// Writes one viewer into its row.
    ///
    /// New rows are shown whether or not the viewer follows: following decides
    /// only where the view scrolls to, and a viewer that is not following
    /// counts what arrived below its position as unseen.
    fn render(&mut self, slot: usize) {
        let Some(viewer) = self.slots.get_mut(slot).and_then(Option::as_mut) else {
            return;
        };
        let log = &mut viewer.log;
        let of = |key: Option<ReaderKey>| {
            key.and_then(|key| self.readers.get(&key))
                .and_then(|reader| reader.log.as_ref())
        };
        let failure = [log.whole(), log.shown()]
            .into_iter()
            .flatten()
            .find_map(|key| self.readers.get(&key)?.failure.as_deref());
        let whole = of(log.whole());
        let shown = of(log.shown());
        let mut row = self.model.row_data(slot).unwrap_or_default();
        if viewer.follow {
            // A following view is always at the newest output.
            log.pending_lines = 0;
        }
        if let Some(index) = shown {
            let before = log.rows.row_count();
            let showed = log.rows.index();
            let change = log.rows.show(index, log.filter);
            let added = change
                .rows
                .saturating_sub(before.saturating_sub(change.dropped));
            let other_log = showed.is_none_or(|showed| !showed.is_same_log(index));
            if other_log {
                log.pending_lines = 0;
                log.caught_up = false;
                row.openings = row.openings.wrapping_add(1);
            } else if !change.reset && log.caught_up && !viewer.follow {
                // Counted from the rows, because that is what the pane shows:
                // a filter or search hides lines, and a stack trace is one
                // record of many rows.
                log.pending_lines = log.pending_lines.saturating_add(added);
            }
            log.caught_up |= index.is_complete();
            log.selection = log.selection.and_then(|selection| selection.after(change));
            if change.reset || change.dropped > 0 || change.rows != before || change.kept < before {
                row.dropped_rows = row.dropped_rows.wrapping_add(to_i32(change.dropped));
                row.revision = row.revision.wrapping_add(1);
            }
        }
        row.mode = viewer.mode.id().into();
        row.file = viewer.file.as_str().into();
        row.files = viewer.files.clone();
        row.report = viewer.report.as_str().into();
        row.chunks = ModelRc::from(Rc::clone(&log.rows));
        row.has_content = whole.is_some_and(|index| !index.is_empty());
        row.status = shown
            .map(|index| record_status(&log.query, index))
            .unwrap_or_default()
            .into();
        row.failure = failure.unwrap_or_default().into();
        row.reading = failure.is_none()
            && log.source.is_some()
            && [whole, shown]
                .into_iter()
                .any(|index| index.is_none_or(|index| !index.is_complete()))
            && !log
                .source
                .as_ref()
                .is_some_and(|source| self.starting.contains(source));
        row.progress = if row.reading {
            reading_progress(shown).into()
        } else {
            SharedString::default()
        };
        row.output_removed = whole.is_some_and(|index| index.output_removed());
        row.pending_lines = to_i32(log.pending_lines);
        row.content_columns = to_i32(log.rows.columns().min(100_000));
        row.query = log.query.as_str().into();
        row.narrowed = !log.query.is_empty() || log.filter != LogFilter::all();
        row.wrap_lines = viewer.wrap;
        row.follow = viewer.follow;
        row.trace_enabled = log.filter.is_enabled(LogLevel::Trace);
        row.debug_enabled = log.filter.is_enabled(LogLevel::Debug);
        row.info_enabled = log.filter.is_enabled(LogLevel::Info);
        row.warn_enabled = log.filter.is_enabled(LogLevel::Warn);
        row.error_enabled = log.filter.is_enabled(LogLevel::Error);
        row.fatal_enabled = log.filter.is_enabled(LogLevel::Fatal);
        row.other_enabled = log.filter.is_enabled(LogLevel::Other);
        let count = |level| whole.map_or(0, |index| count_i32(index.records(level)));
        row.trace_count = count(LogLevel::Trace);
        row.debug_count = count(LogLevel::Debug);
        row.info_count = count(LogLevel::Info);
        row.warn_count = count(LogLevel::Warn);
        row.error_count = count(LogLevel::Error);
        row.fatal_count = count(LogLevel::Fatal);
        row.other_count = count(LogLevel::Other);
        write_selection(log, &mut row);
        self.model.set_row_data(slot, row);
    }

    /// Puts one viewer's selection on screen, in the reading order the rows expect.
    fn render_selection(&self, slot: usize) {
        let Some(viewer) = self.slots.get(slot).and_then(Option::as_ref) else {
            return;
        };
        self.update_row(slot, |row| write_selection(&viewer.log, row));
    }

    /// Records which launches a client is running alongside its first, and
    /// offers them in every viewer on that client.
    pub(super) fn set_client_launches(&mut self, instance: InstanceId, launches: Vec<String>) {
        if self.client_launches.get(&instance) == Some(&launches) {
            return;
        }
        self.client_launches.insert(instance, launches);
        for slot in 0..self.slots.len() {
            let on_instance = self.slots[slot]
                .as_ref()
                .is_some_and(|viewer| viewer.host == InstalledHost::Instance(instance));
            if on_instance {
                self.write_launches(slot);
            }
        }
    }

    /// Points a pane's live log at one launch of its client: `""` is the
    /// first launch, anything else the handle of one run alongside it.
    pub(super) fn follow_launch(&mut self, pane: PaneId, handle: &str) {
        let launch = (!handle.is_empty()).then(|| handle.to_owned());
        let Some((slot, viewer)) = self.viewer_mut(pane) else {
            return;
        };
        if !matches!(viewer.host, InstalledHost::Instance(_)) || viewer.launch == launch {
            return;
        }
        viewer.launch = launch;
        if viewer.mode == LogMode::Live {
            self.open_live(slot);
        }
        self.write_launches(slot);
    }

    /// Writes the launches a viewer can follow, and the one it follows, into
    /// its row.
    fn write_launches(&self, slot: usize) {
        let Some(viewer) = self.slots.get(slot).and_then(Option::as_ref) else {
            return;
        };
        let (choices, chosen) = launch_rows(viewer, &self.client_launches);
        self.update_row(slot, |row| {
            row.launches = choices;
            row.launch = chosen;
        });
    }

    /// Switches a pane's viewer between the live log, saved logs, and crash reports.
    pub(super) fn show(&mut self, pane: PaneId, mode: LogMode) {
        let Some(slot) = self.slot(pane) else {
            return;
        };
        if mode == LogMode::Live {
            self.open_live(slot);
            return;
        }
        let Some(viewer) = self.slots[slot].as_mut() else {
            return;
        };
        viewer.mode = mode;
        viewer.file.clear();
        viewer.report.clear();
        viewer.files = ModelRc::default();
        viewer.log.close();
        let scope = viewer.scope();
        self.render(slot);
        self.sync_readers();
        if let Some(kind) = mode.listing().and_then(backend::parse_diagnostic_kind) {
            send(&self.commands, Command::LoadDiagnostics { scope, kind });
        }
    }

    /// Opens one saved file in a pane's viewer: a log through the filtered
    /// view the live log uses, a crash report as a plain document.
    pub(super) fn open_file(&mut self, pane: PaneId, name: &str) {
        let Some((slot, viewer)) = self.viewer_mut(pane) else {
            return;
        };
        let scope = viewer.scope();
        name.clone_into(&mut viewer.file);
        match viewer.mode {
            LogMode::Live => {}
            LogMode::Files => {
                let source = LiveLogSource::File {
                    scope,
                    name: name.to_owned(),
                };
                viewer.log.open(source.clone());
                // A saved log is read rather than watched. The view still
                // opens at the end, which is where a log is read from.
                viewer.follow = false;
                self.retry_failed(&source);
                self.sync_readers();
                self.render(slot);
            }
            LogMode::Crashes => {
                viewer.report.clear();
                self.render(slot);
                if let Some(kind) = backend::parse_diagnostic_kind("crash-report") {
                    send(
                        &self.commands,
                        Command::OpenDiagnostic {
                            pane,
                            scope,
                            kind,
                            name: name.to_owned(),
                        },
                    );
                }
            }
        }
    }

    /// Searches the crash report a pane has open.
    pub(super) fn search_report(&self, pane: PaneId, query: &str) {
        let Some(viewer) = self.slot(pane).and_then(|slot| self.slots[slot].as_ref()) else {
            return;
        };
        if viewer.mode != LogMode::Crashes || viewer.file.is_empty() {
            return;
        }
        let scope = viewer.scope();
        if let Some(kind) = backend::parse_diagnostic_kind("crash-report") {
            send(
                &self.commands,
                Command::SearchDiagnostic {
                    pane,
                    scope,
                    kind,
                    name: viewer.file.clone(),
                    query: query.to_owned(),
                },
            );
        }
    }

    /// Opens the folder the pane's current kind of file lives in.
    pub(super) fn open_folder(&self, pane: PaneId) {
        let Some(viewer) = self.slot(pane).and_then(|slot| self.slots[slot].as_ref()) else {
            return;
        };
        let scope = viewer.scope();
        if let Some(kind) = backend::parse_diagnostic_kind(viewer.mode.listing().unwrap_or("log")) {
            send(
                &self.commands,
                Command::OpenDiagnosticFolder { scope, kind },
            );
        }
    }

    /// A host's file listing, for every viewer showing that host's files of that kind.
    pub(super) fn apply_listing(
        &mut self,
        rows: &[DiagnosticData],
        scope: &str,
        scope_id: &str,
        kind: &str,
    ) {
        let listed = ModelRc::new(VecModel::from(diagnostic_rows(rows.to_vec())));
        for slot in 0..self.slots.len() {
            let Some(viewer) = self.slots[slot].as_mut() else {
                continue;
            };
            if viewer.host.kind() != scope
                || viewer.host.id() != scope_id
                || viewer.mode.listing() != Some(kind)
            {
                continue;
            }
            viewer.files = listed.clone();
            self.render(slot);
        }
    }

    /// A crash report's text, for the pane that asked for it. Another pane
    /// with the same report open keeps its own document and search.
    pub(super) fn apply_report(&mut self, content: &DiagnosticContent) {
        let text = expand_tabs(&content.text);
        self.show_report(content.pane, content.scope, &content.name, &text);
    }

    /// A report that could not be read, shown where its text would be in the
    /// pane that asked.
    pub(super) fn apply_report_unavailable(
        &mut self,
        pane: PaneId,
        scope: DiagnosticScope,
        name: &str,
        message: &str,
    ) {
        self.show_report(pane, scope, name, message);
    }

    /// Drops a reply for a pane that has since moved to another file or mode.
    fn show_report(&mut self, pane: PaneId, scope: DiagnosticScope, name: &str, text: &str) {
        let Some((slot, viewer)) = self.viewer_mut(pane) else {
            return;
        };
        if viewer.mode == LogMode::Crashes && viewer.file == name && viewer.scope() == scope {
            text.clone_into(&mut viewer.report);
            self.render(slot);
        }
    }

    fn with_viewer(&mut self, pane: PaneId, change: impl FnOnce(&mut Viewer)) {
        if let Some((slot, viewer)) = self.viewer_mut(pane) {
            change(viewer);
            self.render(slot);
        }
    }

    pub(super) fn set_level(&mut self, pane: PaneId, level: &str, enabled: bool) {
        self.with_viewer(pane, |viewer| {
            if level == "all" {
                viewer.log.filter.set_all(enabled);
            } else if let Some(level) = parse_log_level_name(level) {
                viewer.log.filter.set(level, enabled);
            }
            // The rows shown changed, so the count of unseen ones no longer
            // refers to them.
            viewer.log.pending_lines = 0;
        });
    }

    /// Narrows a pane's rows to the records that hold `query`. The rows before
    /// it stay until the first part of the log was searched.
    pub(super) fn search(&mut self, pane: PaneId, query: &str) {
        let Some((slot, viewer)) = self.viewer_mut(pane) else {
            return;
        };
        let Some(source) = viewer.log.source.clone() else {
            return;
        };
        if viewer.log.query != query {
            query.clone_into(&mut viewer.log.query);
            viewer.log.pending_lines = 0;
        }
        self.retry_failed(&source);
        self.sync_readers();
        self.render(slot);
    }

    pub(super) fn set_wrap(&mut self, pane: PaneId, wrap: bool) {
        self.with_viewer(pane, |viewer| viewer.wrap = wrap);
    }

    /// Following controls only where the view scrolls to: new records are
    /// drawn either way. Resuming it takes the view to the newest output and
    /// counts everything as seen.
    pub(super) fn set_follow(&mut self, pane: PaneId, follow: bool) {
        self.with_viewer(pane, |viewer| viewer.follow = follow);
    }

    /// Copies part of a pane's log, which the backend reads from disk.
    fn copy(&self, pane: PaneId, part: CopiedPart) {
        let Some(log) = self
            .slot(pane)
            .and_then(|slot| self.slots[slot].as_ref())
            .map(|viewer| &viewer.log)
        else {
            return;
        };
        // A log still being read would be copied only in part.
        let complete = |key: Option<ReaderKey>| {
            let index = self.readers.get(&key?)?.log.clone()?;
            index.is_complete().then_some(index)
        };
        let (index, what) = match part {
            CopiedPart::Whole => (
                complete(log.whole()),
                Some(LogCopy::Shown(LogFilter::all())),
            ),
            CopiedPart::Shown => (complete(log.shown()), Some(LogCopy::Shown(log.filter))),
            CopiedPart::Selection => (
                log.rows.index(),
                log.selection
                    .filter(|selection| !selection.is_empty())
                    .map(|selection| selection.copy(log.filter)),
            ),
        };
        if let (Some(log), Some(what)) = (index, what) {
            send(&self.commands, Command::CopyLog { log, what });
        }
    }

    pub(super) fn select_at(&mut self, pane: PaneId, row: usize, column: usize, extend: bool) {
        self.select(pane, |log| {
            let extending = log.selection.filter(|_| extend);
            LogSelection::at(&log.rows, row, column, extending).or(log.selection)
        });
    }

    pub(super) fn select_word_at(&mut self, pane: PaneId, row: usize, column: usize) {
        self.select(pane, |log| {
            LogSelection::word_at(&log.rows, row, column).or(log.selection)
        });
    }

    pub(super) fn select_all(&mut self, pane: PaneId) {
        self.select(pane, |log| LogSelection::all(&log.rows));
    }

    fn select(&mut self, pane: PaneId, choose: impl FnOnce(&ShownLog) -> Option<LogSelection>) {
        if let Some((slot, viewer)) = self.viewer_mut(pane) {
            viewer.log.selection = choose(&viewer.log);
            self.render_selection(slot);
        }
    }
}

/// Which part of a log to copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CopiedPart {
    Whole,
    /// The rows the filters and the search leave.
    Shown,
    Selection,
}

/// How many records are shown, in the words of a search while there is one.
fn record_status(query: &str, index: &LogIndex) -> String {
    let count = usize::try_from(index.record_count()).unwrap_or(usize::MAX);
    let id = if query.is_empty() {
        "gui-log-records"
    } else {
        "gui-log-search-matches"
    };
    lookup_args(id, [("count", Arg::from(count))])
}

/// How far the rows a viewer shows were read. A search reads the log anew.
fn reading_progress(index: Option<&Arc<LogIndex>>) -> String {
    let percent = index.map_or(0, |index| index.percent_read());
    lookup_args("gui-log-reading", [("percent", Arg::from(percent))])
}

fn count_i32(count: u64) -> i32 {
    i32::try_from(count).unwrap_or(i32::MAX)
}

fn parse_log_level_name(value: &str) -> Option<LogLevel> {
    match value {
        "trace" => Some(LogLevel::Trace),
        "debug" => Some(LogLevel::Debug),
        "info" => Some(LogLevel::Info),
        "warn" => Some(LogLevel::Warn),
        "error" => Some(LogLevel::Error),
        "fatal" => Some(LogLevel::Fatal),
        "other" => Some(LogLevel::Other),
        _ => None,
    }
}

/// The launch choices a viewer's row offers, and the handle of the one it
/// follows (`""` for the first launch). A client running one launch offers
/// none, since there is nothing to choose between.
fn launch_rows(
    viewer: &Viewer,
    running: &HashMap<InstanceId, Vec<String>>,
) -> (ModelRc<LogLaunchChoice>, SharedString) {
    let choices = viewer.launch_choices(running);
    let rows: Vec<LogLaunchChoice> = if choices.len() > 1 {
        choices
            .iter()
            .map(|launch| LogLaunchChoice {
                handle: launch.as_deref().unwrap_or_default().into(),
                label: launch
                    .as_deref()
                    .map_or_else(
                        || lookup("gui-log-first-launch"),
                        |handle| lookup_args("gui-log-launch", [("launch", Arg::from(handle))]),
                    )
                    .into(),
            })
            .collect()
    } else {
        Vec::new()
    };
    (
        ModelRc::new(VecModel::from(rows)),
        viewer.launch.as_deref().unwrap_or_default().into(),
    )
}

/// Writes a selection in reading order, bumping the revision rows react to:
/// a selection is a call on a text item rather than a binding.
fn write_selection(log: &ShownLog, row: &mut LogView) {
    if let Some(selection) = log.selection.filter(|selection| !selection.is_empty()) {
        let (start, end) = selection.ordered();
        row.selection_start_row = to_i32(start.row);
        row.selection_start_offset = to_i32(start.offset);
        row.selection_end_row = to_i32(end.row);
        row.selection_end_offset = to_i32(end.offset);
        row.has_selection = true;
    } else {
        // A press with no drag is not a selection, and must clear the one it
        // replaced rather than leave it highlighted.
        row.selection_start_row = -1;
        row.selection_end_row = -1;
        row.has_selection = false;
    }
    row.selection_revision = row.selection_revision.saturating_add(1);
}

/// The pane callbacks of every log viewer.
pub(super) fn register(ui: &AppWindow, views: &Rc<std::cell::RefCell<LogViews>>) {
    views.borrow().attach(ui);
    let pane = |value: i32| u32::try_from(value).ok().map(PaneId::from_raw);

    let state = Rc::clone(views);
    ui.on_log_show(move |id, mode| {
        if let (Some(id), Some(mode)) = (pane(id), LogMode::parse(&mode)) {
            state.borrow_mut().show(id, mode);
        }
    });
    let state = Rc::clone(views);
    ui.on_log_follow_launch(move |id, handle| {
        if let Some(id) = pane(id) {
            state.borrow_mut().follow_launch(id, &handle);
        }
    });
    let state = Rc::clone(views);
    ui.on_log_open_file(move |id, name| {
        if let Some(id) = pane(id) {
            state.borrow_mut().open_file(id, &name);
        }
    });
    let state = Rc::clone(views);
    ui.on_log_search_report(move |id, query| {
        if let Some(id) = pane(id) {
            state.borrow().search_report(id, &query);
        }
    });
    let state = Rc::clone(views);
    ui.on_log_open_folder(move |id| {
        if let Some(id) = pane(id) {
            state.borrow().open_folder(id);
        }
    });
    let state = Rc::clone(views);
    ui.on_log_set_level(move |id, level, enabled| {
        if let Some(id) = pane(id) {
            state.borrow_mut().set_level(id, &level, enabled);
        }
    });
    let state = Rc::clone(views);
    ui.on_log_search(move |id, query| {
        if let Some(id) = pane(id) {
            state.borrow_mut().search(id, &query);
        }
    });
    let state = Rc::clone(views);
    ui.on_log_wrap(move |id, wrap| {
        if let Some(id) = pane(id) {
            state.borrow_mut().set_wrap(id, wrap);
        }
    });
    let state = Rc::clone(views);
    ui.on_log_follow(move |id, follow| {
        if let Some(id) = pane(id) {
            state.borrow_mut().set_follow(id, follow);
        }
    });
    let state = Rc::clone(views);
    ui.on_log_copy(move |id| {
        if let Some(id) = pane(id) {
            state.borrow().copy(id, CopiedPart::Whole);
        }
    });
    let state = Rc::clone(views);
    ui.on_log_copy_shown(move |id| {
        if let Some(id) = pane(id) {
            state.borrow().copy(id, CopiedPart::Shown);
        }
    });
    let state = Rc::clone(views);
    ui.on_log_copy_selection(move |id| {
        if let Some(id) = pane(id) {
            state.borrow().copy(id, CopiedPart::Selection);
        }
    });
    let state = Rc::clone(views);
    ui.on_log_select_at(move |id, row, column, extend| {
        if let (Some(id), Ok(row), Ok(column)) =
            (pane(id), usize::try_from(row), usize::try_from(column))
        {
            state.borrow_mut().select_at(id, row, column, extend);
        }
    });
    let state = Rc::clone(views);
    ui.on_log_select_word_at(move |id, row, column| {
        if let (Some(id), Ok(row), Ok(column)) =
            (pane(id), usize::try_from(row), usize::try_from(column))
        {
            state.borrow_mut().select_word_at(id, row, column);
        }
    });
    let state = Rc::clone(views);
    ui.on_log_select_all(move |id| {
        if let Some(id) = pane(id) {
            state.borrow_mut().select_all(id);
        }
    });
}

#[cfg(test)]
impl LogViews {
    /// Reports `log` as the reader of all of `source` does.
    pub(super) fn report(&mut self, source: &LiveLogSource, log: Arc<LogIndex>) {
        let generation = self
            .readers
            .get(&(source.clone(), String::new()))
            .map(|reader| reader.generation);
        let log = Ok(log);
        if let Some(generation) = generation {
            let mut changed = HashSet::new();
            let source = source.clone();
            self.apply(
                LiveLogUpdate {
                    source,
                    generation,
                    log,
                },
                &mut changed,
            );
            self.settle(&changed);
        }
    }

    /// Every row a pane shows.
    pub(super) fn shown_text(&self, pane: PaneId) -> String {
        let rows = self
            .slot(pane)
            .and_then(|slot| self.slots[slot].as_ref())
            .map(|viewer| Rc::clone(&viewer.log.rows));
        rows.map_or_else(String::new, |rows| {
            let shown: Vec<_> = rows.iter().map(|row| row.text).collect();
            shown.join("\n")
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use std::sync::mpsc::Receiver;

    use ephervex_core::live_diagnostics::WindowChange;
    use ephervex_model::{InstanceId, ServerId};

    use super::*;
    use crate::controller::test_log::TestLog;

    fn views() -> (LogViews, Receiver<Command>) {
        let (sender, commands) = std::sync::mpsc::channel();
        (LogViews::new(sender), commands)
    }

    fn row(views: &LogViews, pane: PaneId) -> LogView {
        let slot = views.slot(pane).expect("the pane has a viewer");
        views.model.row_data(slot).expect("row")
    }

    fn lines(views: &LogViews, pane: PaneId) -> Vec<String> {
        row(views, pane)
            .chunks
            .iter()
            .map(|chunk| chunk.text.to_string())
            .collect()
    }

    /// Reports `log` as the reader of `source` for `query` does.
    fn report(views: &mut LogViews, source: &LiveLogSource, query: &str, log: Arc<LogIndex>) {
        let generation = generation(views, source, query).expect("the log is being read");
        deliver(views, source, generation, log);
    }

    fn generation(
        views: &LogViews,
        source: &LiveLogSource,
        query: &str,
    ) -> Option<LiveLogGeneration> {
        views
            .readers
            .get(&(source.clone(), query.to_owned()))
            .map(|reader| reader.generation)
    }

    fn deliver(
        views: &mut LogViews,
        source: &LiveLogSource,
        generation: LiveLogGeneration,
        log: Arc<LogIndex>,
    ) {
        deliver_report(views, source, generation, Ok(log));
    }

    fn deliver_report(
        views: &mut LogViews,
        source: &LiveLogSource,
        generation: LiveLogGeneration,
        log: Result<Arc<LogIndex>, String>,
    ) {
        let mut changed = HashSet::new();
        let source = source.clone();
        let update = LiveLogUpdate {
            source,
            generation,
            log,
        };
        views.apply(update, &mut changed);
        views.settle(&changed);
    }

    /// One pane on a client's live log, which holds `lines`.
    fn client_log(lines: &[String]) -> (LogViews, Receiver<Command>, LiveLogSource, TestLog) {
        let (mut views, commands) = views();
        let host = InstanceId::new();
        let source = LiveLogSource::client(host);
        views.sync(&[(A, InstalledHost::Instance(host), Surface::Logs)]);
        let mut log = TestLog::new(lines);
        report(&mut views, &source, "", log.read());
        (views, commands, source, log)
    }

    /// Writes `lines` to the log and reports it.
    fn grow(views: &mut LogViews, source: &LiveLogSource, log: &mut TestLog, lines: &[String]) {
        log.append(lines);
        report(views, source, "", log.read());
    }

    fn log_line(level: &str, text: &str) -> String {
        format!("[12:00:00] [main/{level}]: {text}")
    }

    fn sent(commands: &Receiver<Command>) -> Vec<String> {
        commands
            .try_iter()
            .map(|command| match command {
                Command::OpenLiveLog {
                    source,
                    query: None,
                    ..
                } => format!("open {}", source.kind()),
                Command::OpenLiveLog { query, .. } => {
                    format!("search {}", query.unwrap_or_default())
                }
                Command::CloseLiveLog(_) => "close".to_owned(),
                Command::LoadDiagnostics { .. } => "list".to_owned(),
                _ => "other".to_owned(),
            })
            .collect()
    }

    const A: PaneId = PaneId::from_raw(1);
    const B: PaneId = PaneId::from_raw(2);

    #[test]
    fn two_panes_follow_two_hosts_and_each_log_lands_only_in_its_own() {
        let (mut views, _) = views();
        let (first, second) = (InstanceId::new(), InstanceId::new());
        views.sync(&[
            (A, InstalledHost::Instance(first), Surface::Logs),
            (B, InstalledHost::Instance(second), Surface::Logs),
        ]);

        let mut log = TestLog::new(&["first client"]);
        report(&mut views, &LiveLogSource::client(first), "", log.read());
        let mut log = TestLog::new(&["second client"]);
        report(&mut views, &LiveLogSource::client(second), "", log.read());

        assert_eq!(lines(&views, A), ["first client"]);
        assert_eq!(lines(&views, B), ["second client"]);
    }

    #[test]
    fn two_panes_on_one_host_read_one_log_with_their_own_filters() {
        let (mut views, commands) = views();
        let host = InstanceId::new();
        let source = LiveLogSource::client(host);
        views.sync(&[
            (A, InstalledHost::Instance(host), Surface::Logs),
            (B, InstalledHost::Instance(host), Surface::Logs),
        ]);
        assert_eq!(sent(&commands), ["open client"]);
        let ready = log_line("INFO", "ready");
        let mut log = TestLog::new(&[ready.clone(), log_line("ERROR", "broke")]);
        report(&mut views, &source, "", log.read());

        views.set_level(A, "info", false);
        views.set_wrap(A, true);
        views.search(B, "ready");
        assert_eq!(sent(&commands), ["search ready"]);
        report(&mut views, &source, "ready", log.search("ready"));

        assert_eq!(lines(&views, A).len(), 1, "A hides INFO");
        assert!(row(&views, A).wrap_lines);
        assert_eq!(lines(&views, B), [ready]);
        assert!(row(&views, B).info_enabled, "B keeps its own levels");
        assert!(!row(&views, B).wrap_lines);
        assert_eq!(row(&views, A).query, "", "A keeps its own search");

        views.search(B, "");
        assert_eq!(sent(&commands), ["close"], "the search is no longer read");
        assert_eq!(lines(&views, B).len(), 2, "the whole log is back at once");
    }

    #[test]
    fn a_pane_switching_to_saved_files_leaves_the_other_panes_console_live() {
        let (mut views, commands) = views();
        let server = InstalledHost::Server(ServerId::new());
        views.sync(&[(A, server, Surface::Console), (B, server, Surface::Logs)]);
        sent(&commands);

        views.show(B, LogMode::Files);

        assert_eq!(row(&views, A).mode, "live");
        assert_eq!(row(&views, B).mode, "files");
        assert_eq!(
            sent(&commands),
            ["list"],
            "the console still reads the server, so nothing is closed"
        );
    }

    #[test]
    fn a_console_opened_for_a_starting_run_reads_nothing_until_the_run_settles() {
        let (mut views, commands) = views();
        let server = ServerId::new();
        let host = InstalledHost::Server(server);
        let source = LiveLogSource::Server(server);

        views.reopen(&source);
        views.sync(&[(A, host, Surface::Console)]);
        assert!(sent(&commands).is_empty(), "no snapshot of the run before");

        views.settle_start(&source);
        assert_eq!(
            sent(&commands),
            ["open server"],
            "a console opened meanwhile follows the capture once the run settles"
        );
        views.sync(&[(A, host, Surface::Console), (B, host, Surface::Logs)]);
        assert!(
            sent(&commands).is_empty(),
            "a second viewer reads the console that is already open"
        );
    }

    #[test]
    fn a_console_closed_before_its_run_settles_opens_nothing() {
        let (mut views, commands) = views();
        let server = ServerId::new();
        let host = InstalledHost::Server(server);
        let source = LiveLogSource::Server(server);

        views.reopen(&source);
        views.sync(&[(A, host, Surface::Console)]);
        views.sync(&[(A, InstalledHost::Server(ServerId::new()), Surface::Console)]);
        sent(&commands);

        views.settle_start(&source);
        assert!(sent(&commands).is_empty());
    }

    #[test]
    fn a_report_on_the_run_before_is_dropped_while_the_next_run_starts() {
        let (mut views, commands) = views();
        let server = ServerId::new();
        let source = LiveLogSource::Server(server);
        views.sync(&[(A, InstalledHost::Server(server), Surface::Console)]);
        let before = generation(&views, &source, "").expect("reader");
        sent(&commands);
        views.reopen(&source);
        assert_eq!(sent(&commands), ["close"]);

        let mut log = TestLog::new(&["earlier run"]);
        deliver(&mut views, &source, before, log.read());

        assert!(lines(&views, A).is_empty());
        assert!(!row(&views, A).reading, "there is nothing to read yet");
        assert!(views.starting.contains(&source), "the wait goes on");
    }

    #[test]
    fn a_client_log_stops_only_when_no_pane_reads_it() {
        let (mut views, commands) = views();
        let host = InstalledHost::Instance(InstanceId::new());
        views.sync(&[(A, host, Surface::Logs), (B, host, Surface::Logs)]);
        assert_eq!(
            sent(&commands),
            ["open client"],
            "the second pane reads the log the first one opened"
        );

        views.sync(&[(A, host, Surface::Logs), (B, host, Surface::Overview)]);
        assert!(sent(&commands).is_empty(), "A still reads it");
        assert_eq!(views.slot_of(B), -1);

        views.sync(&[(A, host, Surface::Mods)]);
        assert_eq!(sent(&commands), ["close"]);
    }

    fn opened(commands: &Receiver<Command>) -> Vec<String> {
        commands
            .try_iter()
            .filter_map(|command| match command {
                Command::OpenLiveLog { source, .. } => Some(format!("open {}", source.id())),
                Command::CloseLiveLog(_) => Some("close".to_owned()),
                _ => None,
            })
            .collect()
    }

    fn offered(views: &LogViews, pane: PaneId) -> Vec<(String, String)> {
        row(views, pane)
            .launches
            .iter()
            .map(|choice| (choice.handle.to_string(), choice.label.to_string()))
            .collect()
    }

    #[test]
    fn a_client_running_one_launch_offers_no_launch_to_choose() {
        let (mut views, _) = views();
        let instance = InstanceId::new();
        views.sync(&[(A, InstalledHost::Instance(instance), Surface::Logs)]);

        views.set_client_launches(instance, Vec::new());

        assert!(offered(&views, A).is_empty());
        assert_eq!(row(&views, A).launch, "");
    }

    #[test]
    fn a_launch_run_alongside_is_offered_and_its_own_log_is_followed() {
        let (mut views, commands) = views();
        let instance = InstanceId::new();
        views.sync(&[
            (A, InstalledHost::Instance(instance), Surface::Logs),
            (B, InstalledHost::Instance(instance), Surface::Logs),
        ]);
        assert_eq!(opened(&commands), [format!("open {instance}")]);

        views.set_client_launches(instance, vec!["second".to_owned()]);
        assert_eq!(
            offered(&views, A),
            [
                (String::new(), lookup("gui-log-first-launch")),
                (
                    "second".to_owned(),
                    lookup_args("gui-log-launch", [("launch", Arg::from("second"))])
                ),
            ]
        );

        views.follow_launch(A, "second");
        assert_eq!(row(&views, A).launch, "second");
        assert_eq!(
            opened(&commands),
            [format!("open {instance}#second")],
            "B still reads the first launch's log"
        );

        let first = LiveLogSource::client(instance);
        let second = LiveLogSource::Client {
            instance,
            launch: Some("second".to_owned()),
        };
        report(
            &mut views,
            &first,
            "",
            TestLog::new(&["first client"]).read(),
        );
        report(
            &mut views,
            &second,
            "",
            TestLog::new(&["second client"]).read(),
        );
        assert_eq!(lines(&views, A), ["second client"]);
        assert_eq!(lines(&views, B), ["first client"]);

        views.follow_launch(B, "second");
        assert_eq!(
            opened(&commands),
            ["close"],
            "B joins the reader A has, and nobody reads the first launch now"
        );
        assert_eq!(lines(&views, B), ["second client"]);
    }

    #[test]
    fn a_followed_launch_stays_offered_after_it_ends() {
        let (mut views, _) = views();
        let instance = InstanceId::new();
        views.sync(&[(A, InstalledHost::Instance(instance), Surface::Logs)]);
        views.set_client_launches(instance, vec!["second".to_owned()]);
        views.follow_launch(A, "second");

        views.set_client_launches(instance, Vec::new());

        let handles: Vec<String> = offered(&views, A)
            .into_iter()
            .map(|(handle, _)| handle)
            .collect();
        assert_eq!(
            handles,
            ["", "second"],
            "the log it shows can still be left"
        );
    }

    #[test]
    fn a_pane_opened_on_a_log_that_is_already_read_shows_it_whole_without_a_new_reader() {
        let (mut views, commands, source, mut log) =
            client_log(&[log_line("INFO", "first"), log_line("INFO", "second")]);
        let LiveLogSource::Client { instance, .. } = source else {
            unreachable!()
        };
        let host = InstalledHost::Instance(instance);
        sent(&commands);

        views.sync(&[(A, host, Surface::Logs), (B, host, Surface::Logs)]);

        assert!(sent(&commands).is_empty(), "the reader is not restarted");
        assert_eq!(lines(&views, B), lines(&views, A));
        assert_eq!(lines(&views, B).len(), 2);

        grow(&mut views, &source, &mut log, &[log_line("INFO", "third")]);
        assert_eq!(lines(&views, A).len(), 3);
        assert_eq!(lines(&views, B).len(), 3, "every pane receives new records");
    }

    #[test]
    fn leaving_a_log_with_a_pane_still_on_it_keeps_the_reader_until_the_last_pane_leaves() {
        let (mut views, commands) = views();
        let instance = InstanceId::new();
        let host = InstalledHost::Instance(instance);
        views.sync(&[(A, host, Surface::Logs), (B, host, Surface::Logs)]);
        sent(&commands);

        views.sync(&[(B, host, Surface::Logs)]);
        assert!(sent(&commands).is_empty());

        views.sync(&[]);
        assert_eq!(sent(&commands), ["close"]);
        assert!(views.readers.is_empty());
    }

    #[test]
    fn a_report_from_a_reader_that_was_closed_never_reaches_the_one_that_replaced_it() {
        let (mut views, _) = views();
        let host = InstanceId::new();
        let source = LiveLogSource::client(host);
        let pane = [(A, InstalledHost::Instance(host), Surface::Logs)];
        views.sync(&pane);
        let retired = generation(&views, &source, "").expect("reader");
        let mut log = TestLog::new(&["from the old reader"]);

        views.sync(&[]);
        deliver(&mut views, &source, retired, log.read());
        views.sync(&pane);
        deliver(&mut views, &source, retired, log.read());
        assert!(lines(&views, A).is_empty(), "the stale report is dropped");

        let mut log = TestLog::new(&["from the new reader"]);
        report(&mut views, &source, "", log.read());
        assert_eq!(lines(&views, A), ["from the new reader"]);
    }

    #[test]
    fn new_records_are_drawn_at_once_when_a_pane_is_not_following() {
        let before = log_line("INFO", "before");
        let (mut views, _, source, mut log) = client_log(std::slice::from_ref(&before));
        assert_eq!(row(&views, A).pending_lines, 0);

        views.set_follow(A, false);
        let revision = row(&views, A).revision;
        let next = [log_line("INFO", "after"), log_line("WARN", "later")];
        grow(&mut views, &source, &mut log, &next);

        let [after, later] = next;
        assert_eq!(
            lines(&views, A),
            [before, after, later],
            "the records are in the viewer before it follows again"
        );
        assert!(!row(&views, A).follow);
        assert_eq!(row(&views, A).pending_lines, 2);
        assert!(row(&views, A).revision > revision);

        grow(&mut views, &source, &mut log, &[log_line("INFO", "more")]);
        assert_eq!(row(&views, A).pending_lines, 3, "the count keeps growing");
        views.search(A, "");
        assert_eq!(row(&views, A).pending_lines, 3, "nothing else is searched");

        views.set_follow(A, true);
        assert_eq!(row(&views, A).pending_lines, 0);
        assert_eq!(lines(&views, A).len(), 4);
    }

    #[test]
    fn a_few_lines_before_very_many_warnings_come_back_once_warnings_are_hidden() {
        const WARNINGS: usize = 20_000;
        let mut written: Vec<String> = (0..50)
            .map(|line| log_line("INFO", &line.to_string()))
            .collect();
        written.extend((0..WARNINGS).map(|line| log_line("WARN", &line.to_string())));
        let (mut views, _, source, mut log) = client_log(&written);
        let shown = |views: &LogViews| {
            let rows = row(views, A).chunks;
            let text = |at| rows.row_data(at).map(|row| row.text.to_string());
            (rows.row_count(), text(0), text(rows.row_count() - 1))
        };
        let first = Some(log_line("INFO", "0"));
        let last = Some(log_line("WARN", &(WARNINGS - 1).to_string()));
        assert_eq!(shown(&views), (WARNINGS + 50, first.clone(), last.clone()));

        views.set_level(A, "warn", false);
        assert_eq!(shown(&views), (50, first, Some(log_line("INFO", "49"))));

        // What is written meanwhile goes through the filter too.
        let more = [log_line("WARN", "hidden"), log_line("INFO", "late")];
        grow(&mut views, &source, &mut log, &more);
        assert_eq!(shown(&views).2, Some(log_line("INFO", "late")));
        assert_eq!(shown(&views).0, 51);
        let counts = row(&views, A);
        assert_eq!(
            (counts.info_count, counts.warn_count),
            (51, 20_001),
            "a hidden level still has its count"
        );
    }

    #[test]
    fn a_search_covers_the_whole_log_and_keeps_the_rows_until_it_has_read_some() {
        let mut written = vec![log_line("INFO", "needle at the top")];
        written.extend((0..5_000).map(|line| log_line("WARN", &line.to_string())));
        let (mut views, _, source, log) = client_log(&written);

        views.search(A, "needle");
        assert!(row(&views, A).reading);
        assert_eq!(lines(&views, A).len(), 5_001);
        assert_eq!(row(&views, A).status, "", "no match was counted yet");

        report(&mut views, &source, "needle", log.search("needle"));
        let found = row(&views, A);
        assert_eq!(lines(&views, A), [log_line("INFO", "needle at the top")]);
        assert!(!found.reading && found.narrowed);
        assert_eq!(
            found.status,
            lookup_args("gui-log-search-matches", [("count", Arg::from(1))])
        );
        assert_eq!(found.warn_count, 5_000, "the levels count the whole log");
    }

    #[test]
    fn only_records_the_pane_shows_count_as_new_lines() {
        let (mut views, _, source, mut log) = client_log(&[]);
        views.set_level(A, "info", false);
        views.set_follow(A, false);

        let next = [
            log_line("INFO", "hidden"),
            log_line("ERROR", "boom"),
            "\tat example.Main.run(Main.java:1)".to_owned(),
        ];
        grow(&mut views, &source, &mut log, &next);

        assert_eq!(lines(&views, A).len(), 2, "the error and its trace line");
        assert_eq!(row(&views, A).pending_lines, 2);
    }

    #[test]
    fn one_pane_following_does_not_change_what_another_pane_counts_as_new() {
        let (mut views, _, source, mut log) = client_log(&[]);
        let LiveLogSource::Client { instance, .. } = source else {
            unreachable!()
        };
        let host = InstalledHost::Instance(instance);
        views.sync(&[(A, host, Surface::Logs), (B, host, Surface::Logs)]);
        views.set_follow(A, false);

        grow(&mut views, &source, &mut log, &[log_line("INFO", "new")]);

        assert_eq!(row(&views, A).pending_lines, 1);
        assert_eq!(row(&views, B).pending_lines, 0);
        assert!(row(&views, B).follow);
        assert_eq!(lines(&views, A), lines(&views, B));
    }

    #[test]
    fn a_selection_above_new_records_survives_their_arrival_and_a_filter_ends_it() {
        let (mut views, _, source, mut log) =
            client_log(&[log_line("INFO", "one"), log_line("INFO", "two")]);
        views.set_follow(A, false);
        views.select_at(A, 0, 0, false);
        views.select_at(A, 1, 4, true);
        assert!(row(&views, A).has_selection);

        grow(&mut views, &source, &mut log, &[log_line("WARN", "three")]);
        assert!(
            row(&views, A).has_selection,
            "records appended below do not move the selected text"
        );
        assert_eq!(lines(&views, A).len(), 3);

        views.set_level(A, "warn", false);
        assert!(!row(&views, A).has_selection, "the rows are other ones");
    }

    #[test]
    fn a_selection_moves_up_with_its_rows_when_older_ones_go_away() {
        let mut log = TestLog::new(&["one", "two", "three"]);
        let rows = LogRows::default();
        rows.show(&log.read(), LogFilter::all());
        let selected = LogSelection::at(&rows, 1, 0, None).expect("a selection");
        let dropping = |dropped| WindowChange {
            reset: false,
            dropped,
            kept: 3 - dropped,
            rows: 3 - dropped,
        };

        let moved = selected.after(dropping(1)).expect("still there");
        assert_eq!(moved.ordered().0.row, 0);
        assert_eq!(selected.after(dropping(2)), None, "its row went away");
    }

    #[test]
    fn each_copy_button_asks_for_the_part_it_names() {
        let (mut views, commands, _, _log) =
            client_log(&[log_line("INFO", "one"), log_line("WARN", "two")]);
        views.set_level(A, "warn", false);
        views.select_at(A, 0, 0, false);
        commands.try_iter().for_each(drop);

        views.copy(A, CopiedPart::Selection);
        assert!(commands.try_recv().is_err(), "a caret selects nothing");
        views.select_at(A, 0, 10, true);
        let copied = |part| {
            views.copy(A, part);
            match commands.try_recv().expect("a copy") {
                Command::CopyLog { log, what } => log
                    .copy(what, usize::MAX, &|_| String::new())
                    .expect("text"),
                _ => unreachable!(),
            }
        };
        assert_eq!(copied(CopiedPart::Selection), "[12:00:00]");
        assert_eq!(copied(CopiedPart::Shown), log_line("INFO", "one"));
        assert_eq!(
            copied(CopiedPart::Whole),
            format!("{}\n{}", log_line("INFO", "one"), log_line("WARN", "two"))
        );
    }

    #[test]
    fn a_log_that_cannot_be_read_says_why_and_is_read_anew_when_opened_again() {
        let (mut views, commands) = views();
        let instance = InstanceId::new();
        views.sync(&[(A, InstalledHost::Instance(instance), Surface::Logs)]);
        views.show(A, LogMode::Files);
        views.open_file(A, "latest.log");
        sent(&commands);
        let source = LiveLogSource::File {
            scope: DiagnosticScope::Client(instance),
            name: "latest.log".to_owned(),
        };
        let refused = generation(&views, &source, "").expect("reader");
        deliver_report(&mut views, &source, refused, Err("gone".to_owned()));
        assert!(!row(&views, A).reading);
        assert_eq!(row(&views, A).failure, "gone");

        views.open_file(A, "latest.log");
        assert_eq!(sent(&commands), ["close", "open file"]);
        assert!(row(&views, A).reading);
        assert_eq!(row(&views, A).failure, "");
        let mut log = TestLog::new(&["there"]);
        report(&mut views, &source, "", log.read());
        assert_eq!(lines(&views, A), ["there"]);

        // A reader that finds the log readable again takes the failure back.
        let reading = generation(&views, &source, "").expect("reader");
        deliver_report(&mut views, &source, reading, Err("locked".to_owned()));
        assert_eq!(lines(&views, A), ["there"], "what was read stays");
        report(&mut views, &source, "", log.read());
        assert_eq!(row(&views, A).failure, "");
    }

    #[test]
    fn a_log_is_copied_only_once_all_of_it_was_read() {
        let (mut views, commands, source, log) = client_log(&[log_line("INFO", "needle")]);
        views.search(A, "needle");
        commands.try_iter().for_each(drop);
        views.copy(A, CopiedPart::Shown);
        assert!(commands.try_recv().is_err(), "the search found nothing yet");
        report(&mut views, &source, "needle", log.search("needle"));
        views.copy(A, CopiedPart::Shown);
        assert!(matches!(commands.try_recv(), Ok(Command::CopyLog { .. })));
    }

    #[test]
    fn a_saved_file_opened_in_two_panes_is_read_once_and_opens_at_its_end() {
        let (mut views, commands) = views();
        let instance = InstanceId::new();
        let host = InstalledHost::Instance(instance);
        views.sync(&[(A, host, Surface::Logs), (B, host, Surface::Logs)]);
        for pane in [A, B] {
            views.show(pane, LogMode::Files);
        }
        sent(&commands);

        views.open_file(A, "latest.log");
        assert!(row(&views, A).reading);
        views.open_file(B, "latest.log");
        assert_eq!(sent(&commands), ["open file"]);

        let openings = row(&views, B).openings;
        let source = LiveLogSource::File {
            scope: DiagnosticScope::Client(instance),
            name: "latest.log".to_owned(),
        };
        report(&mut views, &source, "", TestLog::new(&["saved"]).read());
        for pane in [A, B] {
            let shown = row(&views, pane);
            assert_eq!(lines(&views, pane), ["saved"]);
            assert!(!shown.follow && !shown.reading);
            assert_ne!(shown.openings, openings);
            assert_eq!(shown.pending_lines, 0, "opening a log is not news");
        }
    }

    #[test]
    fn a_console_left_empty_by_an_abandoned_start_reads_the_capture_when_the_wait_ends() {
        let (mut views, commands) = views();
        let server = ServerId::new();
        let host = InstalledHost::Server(server);
        let source = LiveLogSource::Server(server);
        views.sync(&[(A, host, Surface::Console)]);
        views.reopen(&source);
        sent(&commands);

        views.settle_start(&source);
        assert_eq!(sent(&commands), ["open server"]);

        views.sync(&[(A, host, Surface::Console), (B, host, Surface::Logs)]);
        assert!(
            sent(&commands).is_empty(),
            "the second pane takes what the first one now holds"
        );
    }

    #[test]
    fn a_pane_that_keeps_its_host_and_surface_keeps_its_viewer() {
        let (mut views, commands) = views();
        let host = InstalledHost::Instance(InstanceId::new());
        views.sync(&[(A, host, Surface::Logs)]);
        views.search(A, "kept");
        sent(&commands);

        views.sync(&[(A, host, Surface::Logs), (B, host, Surface::Overview)]);

        assert_eq!(row(&views, A).query, "kept");
        assert!(sent(&commands).is_empty(), "nothing is reopened");
    }

    fn report_for(pane: PaneId, host: InstanceId, text: &str) -> DiagnosticContent {
        DiagnosticContent {
            pane,
            scope: DiagnosticScope::Client(host),
            kind: backend::parse_diagnostic_kind("crash-report").expect("kind"),
            name: "crash.txt".to_owned(),
            title: String::new(),
            path: String::new(),
            text: text.to_owned(),
            truncated: false,
            lossy: false,
            matches: None,
        }
    }

    fn open_report_in(views: &mut LogViews, panes: &[PaneId]) {
        for &pane in panes {
            views.show(pane, LogMode::Crashes);
            views.open_file(pane, "crash.txt");
        }
    }

    #[test]
    fn a_crash_report_reaches_only_the_pane_that_asked_for_it() {
        let (mut views, _) = views();
        let (own, other) = (InstanceId::new(), InstanceId::new());
        views.sync(&[
            (A, InstalledHost::Instance(own), Surface::Logs),
            (B, InstalledHost::Instance(other), Surface::Logs),
        ]);
        open_report_in(&mut views, &[A, B]);

        views.apply_report(&report_for(A, own, "java.lang.Throwable"));

        assert_eq!(row(&views, A).report, "java.lang.Throwable");
        assert_eq!(
            row(&views, B).report,
            "",
            "the same file name on another host is another file"
        );
    }

    #[test]
    fn a_search_in_one_pane_leaves_another_pane_on_the_same_report_alone() {
        let (mut views, _) = views();
        let host = InstanceId::new();
        views.sync(&[
            (A, InstalledHost::Instance(host), Surface::Logs),
            (B, InstalledHost::Instance(host), Surface::Logs),
        ]);
        open_report_in(&mut views, &[A, B]);
        views.apply_report(&report_for(A, host, "whole report"));
        views.apply_report(&report_for(B, host, "whole report"));

        views.apply_report(&report_for(A, host, "[1 match]\n\nexcerpt"));

        assert_eq!(row(&views, A).report, "[1 match]\n\nexcerpt");
        assert_eq!(row(&views, B).report, "whole report");
    }

    #[test]
    fn opening_a_report_in_one_pane_keeps_the_search_result_in_another() {
        let (mut views, _) = views();
        let host = InstanceId::new();
        views.sync(&[
            (A, InstalledHost::Instance(host), Surface::Logs),
            (B, InstalledHost::Instance(host), Surface::Logs),
        ]);
        open_report_in(&mut views, &[A, B]);
        views.apply_report(&report_for(A, host, "[1 match]\n\nexcerpt"));

        views.apply_report(&report_for(B, host, "whole report"));

        assert_eq!(row(&views, A).report, "[1 match]\n\nexcerpt");
        assert_eq!(row(&views, B).report, "whole report");
    }

    #[test]
    fn an_unreadable_report_is_shown_only_in_the_pane_that_asked() {
        let (mut views, _) = views();
        let host = InstanceId::new();
        views.sync(&[
            (A, InstalledHost::Instance(host), Surface::Logs),
            (B, InstalledHost::Instance(host), Surface::Logs),
        ]);
        open_report_in(&mut views, &[A, B]);
        views.apply_report(&report_for(B, host, "whole report"));

        views.apply_report_unavailable(A, DiagnosticScope::Client(host), "crash.txt", "gone");

        assert_eq!(row(&views, A).report, "gone");
        assert_eq!(row(&views, B).report, "whole report");
    }

    #[test]
    fn a_reply_for_a_file_the_pane_no_longer_has_open_is_dropped() {
        let (mut views, _) = views();
        let host = InstanceId::new();
        views.sync(&[(A, InstalledHost::Instance(host), Surface::Logs)]);
        open_report_in(&mut views, &[A]);
        views.open_file(A, "other.txt");

        views.apply_report(&report_for(A, host, "late reply for crash.txt"));

        assert_eq!(row(&views, A).report, "");
    }

    #[test]
    fn a_report_search_names_the_pane_that_searched() {
        let (mut views, commands) = views();
        let host = InstanceId::new();
        views.sync(&[
            (A, InstalledHost::Instance(host), Surface::Logs),
            (B, InstalledHost::Instance(host), Surface::Logs),
        ]);
        open_report_in(&mut views, &[A, B]);
        commands.try_iter().for_each(drop);

        views.search_report(B, "needle");

        let panes: Vec<PaneId> = commands
            .try_iter()
            .filter_map(|command| match command {
                Command::SearchDiagnostic { pane, .. } => Some(pane),
                _ => None,
            })
            .collect();
        assert_eq!(panes, [B]);
    }
}
