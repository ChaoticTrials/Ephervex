//! Each shown host's mod list, and the catalog browser beside it.
//!
//! Kept per host rather than per pane: two panes on one client's Mods show one
//! list, one filter, and one search. The lists themselves are the backend's; a
//! host that leaves the workspace forgets them and asks again when it returns.

use std::collections::HashMap;

use ephervex_core::InstalledHost;
use ephervex_model::ModProvider;
use slint::{Model as _, ModelRc, SharedString};

use super::workspace::reuse;
use super::{
    BrowserInstallQueue, Workspace, matching_mods, next_mod_search_request_id, request_limit, send,
    to_i32,
};
use crate::backend::{self, Command};
use crate::presentation;
use crate::ui::{HostView, ModRow, ModSearchRow};

/// One catalog search and where it has got to.
#[derive(Debug, Default)]
struct Browser {
    /// The catalog the chips show.
    provider: String,
    /// The text the search on screen was submitted with, which is not what the
    /// field says: the user may keep typing while it answers.
    submitted: String,
    /// The catalog the search on screen was sent to.
    search_provider: String,
    loading: bool,
    /// Whether a search was submitted, so an empty list can say "no results".
    ran: bool,
    notice: String,
    results: Vec<ModSearchRow>,
    /// Where the provider says its next page begins, or -1 once there is none.
    next_offset: i32,
    /// The offset a page is awaited at; a page for any other is stale.
    requested_offset: i32,
    /// The id minted for the request in flight. Instance, catalog, text, and
    /// offset can all repeat between two requests; this cannot.
    expected_request_id: String,
    /// How many rows the fill under way is aiming for.
    target: i32,
    /// Whether results the host cannot take are listed too, marked as such.
    include_incompatible: bool,
}

impl Browser {
    fn on(provider: &str) -> Self {
        Self {
            provider: provider.to_owned(),
            next_offset: -1,
            ..Self::default()
        }
    }

    /// Points the browser at one catalog and retires everything the previous
    /// one could still be answered by, in one step.
    fn switch(&mut self, provider: &str) {
        let reset = presentation::CatalogSwitchReset::for_provider(provider);
        provider.clone_into(&mut self.provider);
        self.search_provider = reset.provider;
        self.submitted = reset.submitted;
        self.expected_request_id = reset.request_id;
        self.loading = reset.loading;
        self.requested_offset = reset.requested_offset;
        self.results.clear();
        self.ran = false;
        self.notice.clear();
        self.next_offset = -1;
    }

    /// Retires the search on screen, whose results were chosen under the other
    /// setting.
    fn reset_search(&mut self) {
        self.search_provider.clear();
        self.expected_request_id.clear();
        self.loading = false;
        self.requested_offset = 0;
        self.results.clear();
        self.next_offset = -1;
    }
}

/// Where a host's provider lookups for names, artwork, and versions have got
/// to. Lookups overlap, each is numbered in the order it started, and an older
/// reply must never replace a newer one.
#[derive(Debug, Default)]
struct Lookups {
    /// The newest lookup that started.
    started: u64,
    /// The newest lookup whose list was taken. A reply at or below it is stale.
    applied: u64,
    /// The newest lookup that ended, whether it answered or failed.
    ended: u64,
    /// Refresh was pressed and the backend has not yet said it started, so a
    /// second press in that gap is not another lookup.
    requested: bool,
    /// What the newest lookup failed with, until the next one starts or answers.
    failure: String,
}

impl Lookups {
    fn running(&self) -> bool {
        self.requested || self.started > self.ended
    }
}

/// The switches pressed and not yet answered with a list. Each shows the
/// position it asked for until the launcher says where the mod really is.
#[derive(Debug, Default)]
struct Toggles {
    /// The state each pressed mod's switch asked for, by logical path.
    asked: HashMap<String, bool>,
    /// Presses the backend has not answered yet. A press ends in a recorded
    /// list, or in a dialog that asks before changing anything.
    unanswered: usize,
}

impl Toggles {
    fn press(&mut self, path: &str, enabled: bool) {
        self.asked.insert(path.to_owned(), enabled);
        self.unanswered += 1;
    }

    /// A recorded list arrived. A press it shows as done is over; the rest
    /// wait for their own list, unless no press is left to wait for.
    fn answered(&mut self, rows: &[ModRow]) {
        self.unanswered = self.unanswered.saturating_sub(1);
        if self.unanswered == 0 {
            self.asked.clear();
            return;
        }
        let states: HashMap<&str, bool> = rows
            .iter()
            .map(|row| (row.logical_path.as_str(), row.enabled))
            .collect();
        self.asked
            .retain(|path, enabled| states.get(path.as_str()).is_some_and(|now| now != enabled));
    }

    /// A dialog took over from a press, so nothing was changed for it.
    fn declined(&mut self, path: &str) {
        self.asked.remove(path);
        self.unanswered = self.unanswered.saturating_sub(1);
        if self.unanswered == 0 {
            self.asked.clear();
        }
    }

    /// No list is coming for any press.
    fn abandoned(&mut self) {
        self.asked.clear();
        self.unanswered = 0;
    }
}

/// What one host's Mods surface shows.
#[derive(Debug, Default)]
pub(super) struct HostMods {
    /// The whole list, before the filter.
    rows: Vec<ModRow>,
    query: String,
    notice: String,
    lookups: Lookups,
    toggles: Toggles,
    mods_are_the_users: bool,
    browser: Browser,
    /// The exact target searched for an instance a pack import has not
    /// published yet, which has no record to read one from.
    pending_target: Option<backend::PendingClientTarget>,
}

/// Every shown host's mods.
#[derive(Debug, Default)]
pub(super) struct ModViews {
    hosts: HashMap<InstalledHost, HostMods>,
    /// Whether every list shows enabled mods above disabled ones. One setting
    /// for the whole application, so it is kept beside the hosts, not in one.
    enabled_first: bool,
}

impl ModViews {
    /// Forgets every host the workspace no longer shows, and starts a client
    /// that just entered on `catalog`.
    pub(super) fn follow(&mut self, shown: &[InstalledHost], catalog: &str) {
        self.hosts.retain(|host, _| shown.contains(host));
        for &host in shown {
            self.hosts.entry(host).or_insert_with(|| HostMods {
                browser: Browser::on(catalog),
                ..HostMods::default()
            });
        }
    }

    /// Chooses whether lists show enabled mods first, and answers whether that
    /// changed what the lists show.
    pub(super) fn set_enabled_first(&mut self, first: bool) -> bool {
        std::mem::replace(&mut self.enabled_first, first) != first
    }

    /// Searches `host` on `target` until the import creating it publishes it.
    pub(super) fn set_pending_target(
        &mut self,
        host: InstalledHost,
        target: Option<backend::PendingClientTarget>,
    ) {
        if let Some(mods) = self.hosts.get_mut(&host) {
            mods.pending_target = target;
        }
    }

    pub(super) fn host(&self, host: InstalledHost) -> Option<&HostMods> {
        self.hosts.get(&host)
    }

    /// The title a host's list gives a mod, empty when it lists no such mod.
    pub(super) fn title(&self, host: InstalledHost, path: &str) -> SharedString {
        self.hosts
            .get(&host)
            .and_then(|mods| mods.rows.iter().find(|row| row.logical_path == path))
            .map_or_else(SharedString::default, |row| row.title.clone())
    }

    /// Takes a host's list, and answers whether the view needs writing again.
    /// The filter stays: it is about the host, and the list it filters is
    /// still that host's.
    ///
    /// `lookup` is the provider lookup the list answers, or zero for the
    /// recorded list. The recorded list lacks provider data for a jar nothing
    /// named, and a lookup that could not reach a catalog lacks it for all of
    /// them, so both keep what the previous list knew about the same jars
    /// instead of replacing their names, artwork, and versions with file names.
    /// A lookup that did reach a catalog is authoritative and replaces the
    /// rows, except that a version it left out for the same project is kept.
    /// A lookup's list that an equal or newer lookup already superseded
    /// is dropped.
    pub(super) fn apply_list(
        &mut self,
        host: InstalledHost,
        rows: Vec<ModRow>,
        notice: String,
        mods_are_the_users: bool,
        lookup: u64,
    ) -> bool {
        self.apply_lookup_list(host, rows, notice, false, mods_are_the_users, lookup)
    }

    /// [`Self::apply_list`] for a list that may be a lookup's partial answer.
    ///
    /// A partial lookup reached a catalog, so it replaces everything it
    /// described and keeps only a version it left out for the same project,
    /// even though its notice is not empty.
    pub(super) fn apply_lookup_list(
        &mut self,
        host: InstalledHost,
        rows: Vec<ModRow>,
        notice: String,
        partial: bool,
        mods_are_the_users: bool,
        lookup: u64,
    ) -> bool {
        let Some(mods) = self.hosts.get_mut(&host) else {
            return false;
        };
        let lookups = &mut mods.lookups;
        if lookup != 0 {
            if lookup <= lookups.applied {
                return false;
            }
            lookups.applied = lookup;
            lookups.started = lookups.started.max(lookup);
            lookups.ended = lookups.ended.max(lookup);
            if lookup == lookups.started {
                lookups.failure.clear();
            }
        }
        // The recorded list and a lookup that reached no catalog (it says so in
        // its notice) did not ask about the jar's bytes, so they keep what was
        // known. A lookup that did reach one, even a partial one, is the
        // answer, including that a jar is no longer what it was.
        let rows = if lookup == 0 || (!notice.is_empty() && !partial) {
            carry_over_known(rows, &mods.rows)
        } else {
            keep_known_versions(rows, &mods.rows)
        };
        // Every change to a host's mods answers with its recorded list.
        if lookup == 0 {
            mods.toggles.answered(&rows);
        }
        mods.rows = rows;
        mods.notice = notice;
        mods.mods_are_the_users = mods_are_the_users;
        mark_installed(mods);
        true
    }

    /// Records that a mod's switch was pressed, and answers whether to send
    /// the change. A switch already waiting for an answer sends nothing more.
    pub(super) fn toggle_requested(
        &mut self,
        host: InstalledHost,
        path: &str,
        enabled: bool,
    ) -> bool {
        let Some(mods) = self.hosts.get_mut(&host) else {
            return true;
        };
        if mods.toggles.asked.contains_key(path) {
            return false;
        }
        mods.toggles.press(path, enabled);
        true
    }

    /// Notes that the change for `path` is waiting on a dialog instead of
    /// being applied, which ends the switch's wait.
    pub(super) fn toggle_declined(&mut self, host: InstalledHost, path: &str) -> bool {
        let Some(mods) = self.hosts.get_mut(&host) else {
            return false;
        };
        mods.toggles.declined(path);
        true
    }

    /// Records that Refresh was pressed. False when a lookup is already running
    /// or about to be, so one host never has two started by the button.
    pub(super) fn request_refresh(&mut self, host: InstalledHost) -> bool {
        let Some(mods) = self.hosts.get_mut(&host) else {
            return false;
        };
        if mods.lookups.running() {
            return false;
        }
        mods.lookups.requested = true;
        mods.lookups.failure.clear();
        true
    }

    /// Notes that the backend started lookup `sequence`.
    pub(super) fn lookup_started(&mut self, host: InstalledHost, sequence: u64) -> bool {
        let Some(mods) = self.hosts.get_mut(&host) else {
            return false;
        };
        let lookups = &mut mods.lookups;
        lookups.requested = false;
        lookups.started = lookups.started.max(sequence);
        lookups.failure.clear();
        true
    }

    /// Notes that lookup `sequence` ended without a list. The list on screen
    /// stays; only a failure of the newest lookup is worth saying, because an
    /// older one is already replaced by it.
    pub(super) fn lookup_failed(
        &mut self,
        host: InstalledHost,
        sequence: u64,
        message: String,
    ) -> bool {
        let Some(mods) = self.hosts.get_mut(&host) else {
            return false;
        };
        let lookups = &mut mods.lookups;
        lookups.requested = false;
        lookups.ended = lookups.ended.max(sequence);
        if sequence >= lookups.started {
            lookups.started = sequence;
            lookups.failure = message;
        }
        true
    }

    /// Notes that no list will answer the switches pressed so far, so none of
    /// them keeps waiting.
    pub(super) fn toggles_abandoned(&mut self, host: InstalledHost) -> bool {
        let Some(mods) = self.hosts.get_mut(&host) else {
            return false;
        };
        mods.toggles.abandoned();
        true
    }

    pub(super) fn filter(&mut self, host: InstalledHost, query: &str) -> bool {
        let Some(mods) = self.hosts.get_mut(&host) else {
            return false;
        };
        query.clone_into(&mut mods.query);
        true
    }

    /// Widens or narrows what the browser lists, and answers whether the change
    /// retired a search that has to be asked again.
    pub(super) fn set_include_incompatible(&mut self, host: InstalledHost, on: bool) -> bool {
        let Some(mods) = self.hosts.get_mut(&host) else {
            return false;
        };
        if mods.browser.include_incompatible == on {
            return false;
        }
        mods.browser.include_incompatible = on;
        let asked = mods.browser.ran;
        if asked {
            mods.browser.reset_search();
        }
        asked
    }

    /// The search that was on screen, asked again after a setting changed.
    pub(super) fn repeat_search(
        &mut self,
        host: InstalledHost,
        counter: &std::cell::Cell<u64>,
        page_size: i32,
    ) -> Option<Command> {
        let browser = &self.hosts.get(&host)?.browser;
        let (provider, query) = (browser.provider.clone(), browser.submitted.clone());
        self.search(host, &provider, &query, counter, page_size)
    }

    pub(super) fn switch_catalog(&mut self, host: InstalledHost, provider: &str) -> bool {
        let Some(mods) = self.hosts.get_mut(&host) else {
            return false;
        };
        mods.browser.switch(provider);
        true
    }

    /// Starts a search, answering the command to send, or nothing when the
    /// host is not shown or no request id can be minted.
    pub(super) fn search(
        &mut self,
        host: InstalledHost,
        provider: &str,
        query: &str,
        counter: &std::cell::Cell<u64>,
        page_size: i32,
    ) -> Option<Command> {
        let catalog = ModProvider::parse(provider)?;
        let mods = self.hosts.get_mut(&host)?;
        // Minted before anything about the browser changes, so an id that
        // could not be allocated leaves it exactly as it was.
        let request_id = next_mod_search_request_id(counter)?;
        let browser = &mut mods.browser;
        query.clone_into(&mut browser.submitted);
        provider.clone_into(&mut browser.search_provider);
        browser.ran = true;
        browser.loading = true;
        browser.notice.clear();
        // A new search replaces the list, so the rows on screen always belong
        // to one question, and it always starts at zero.
        browser.results.clear();
        browser.next_offset = -1;
        browser.requested_offset = 0;
        browser.target = page_size;
        browser.expected_request_id = request_id.to_string();
        Some(Command::SearchMods {
            host,
            provider: catalog,
            query: query.to_owned(),
            offset: 0,
            limit: request_limit(),
            include_incompatible: browser.include_incompatible,
            pending_target: mods.pending_target.clone(),
            request_id,
        })
    }

    /// Asks for the page the provider named as the continuation.
    pub(super) fn load_more(
        &mut self,
        host: InstalledHost,
        provider: &str,
        query: &str,
        offset: i32,
        counter: &std::cell::Cell<u64>,
        page_size: i32,
    ) -> Option<Command> {
        let catalog = ModProvider::parse(provider)?;
        let mods = self.hosts.get_mut(&host)?;
        let request_id = next_mod_search_request_id(counter)?;
        let browser = &mut mods.browser;
        browser.loading = true;
        browser.requested_offset = offset;
        // One more page on top of what is shown, not a target long passed.
        browser.target = to_i32(browser.results.len()).saturating_add(page_size);
        browser.expected_request_id = request_id.to_string();
        Some(Command::SearchMods {
            host,
            provider: catalog,
            query: query.to_owned(),
            offset: offset.try_into().unwrap_or(0),
            limit: request_limit(),
            include_incompatible: browser.include_incompatible,
            pending_target: mods.pending_target.clone(),
            request_id,
        })
    }

    /// Takes a page of results if it answers the search its host is waiting
    /// on, and answers the request that continues the fill, if one is needed.
    ///
    /// A page is discarded when it is for another catalog, a superseded query,
    /// an offset not awaited, or a request id other than the one minted for
    /// it; see [`presentation::search_page_belongs`].
    pub(super) fn apply_results(
        &mut self,
        results: backend::ModResultsData,
        queue: &BrowserInstallQueue,
        counter: &std::cell::Cell<u64>,
    ) -> Option<Command> {
        let host = results.host;
        let mods = self.hosts.get_mut(&host)?;
        let host_id = host.id();
        let browser = &mut mods.browser;
        let expected_offset = u32::try_from(browser.requested_offset).unwrap_or(0);
        if !presentation::search_page_belongs(
            presentation::BrowserQuestion {
                instance: &host_id,
                provider: &browser.search_provider,
                reference: &browser.submitted,
            },
            presentation::BrowserQuestion {
                instance: &host_id,
                provider: &results.provider,
                reference: &results.query,
            },
            results.offset,
            expected_offset,
            &results.request_id.to_string(),
            &browser.expected_request_id,
        ) {
            return None;
        }
        results.notice.clone_into(&mut browser.notice);
        if !results.notice.is_empty() {
            browser.loading = false;
            return None;
        }
        browser.results.extend(super::mod_search_rows(results.rows));
        // The provider's own continuation, never how many rows are shown: a
        // page can consume results this launcher declined to show.
        browser.next_offset = results.next_offset.map_or(-1, |offset| {
            to_i32(usize::try_from(offset).unwrap_or(usize::MAX))
        });
        mark_installed(mods);
        mark_queued(host, mods, queue);
        let browser = &mut mods.browser;
        let target = usize::try_from(browser.target)
            .unwrap_or(usize::from(ephervex_core::DEFAULT_SEARCH_LIMIT))
            .clamp(1, presentation::MAX_RESULT_PAGE_SIZE.saturating_mul(100));
        // A page size larger than one provider request is filled by asking
        // again, each continuation an ordinary request with its own id.
        if browser.results.len() < target
            && browser.next_offset >= 0
            && let Some(catalog) = ModProvider::parse(&results.provider)
            && let Some(request_id) = next_mod_search_request_id(counter)
        {
            browser.requested_offset = browser.next_offset;
            browser.expected_request_id = request_id.to_string();
            return Some(Command::SearchMods {
                host,
                provider: catalog,
                query: results.query,
                offset: u32::try_from(browser.next_offset).unwrap_or(0),
                limit: request_limit(),
                include_incompatible: browser.include_incompatible,
                pending_target: mods.pending_target.clone(),
                request_id,
            });
        }
        browser.loading = false;
        None
    }

    /// Marks every host's results whose install is queued or under way.
    pub(super) fn mark_queued(&mut self, queue: &BrowserInstallQueue) -> Vec<InstalledHost> {
        let mut marked = Vec::new();
        for (&host, mods) in &mut self.hosts {
            mark_queued(host, mods, queue);
            marked.push(host);
        }
        marked
    }
}

/// The jar's own file name, which is the title when nothing names the mod.
fn jar_name(row: &ModRow) -> &SharedString {
    if row.file_name.is_empty() {
        &row.title
    } else {
        &row.file_name
    }
}

/// Fills what `rows` do not know from `previous`, for the jars both name alike.
///
/// A jar is the same one when its path and its file name match. Only what the
/// new row lacks is taken, so a row that already has a title, a version, or
/// artwork keeps its own, and everything about what the row can do comes from
/// the new list.
fn carry_over_known(rows: Vec<ModRow>, previous: &[ModRow]) -> Vec<ModRow> {
    if previous.is_empty() {
        return rows;
    }
    let known: HashMap<&str, &ModRow> = previous
        .iter()
        .map(|row| (row.logical_path.as_str(), row))
        .collect();
    rows.into_iter()
        .map(|mut row| {
            if let Some(old) = known.get(row.logical_path.as_str())
                && jar_name(old) == jar_name(&row)
            {
                keep_known(&mut row, old);
            }
            row
        })
        .collect()
}

/// Keeps the version a jar showed when the lookup answered for the same
/// project but gave no release for it, which is how a version request that
/// failed inside an otherwise successful lookup looks. Only the release is
/// kept; a jar the lookup no longer ties to that project keeps nothing.
fn keep_known_versions(rows: Vec<ModRow>, previous: &[ModRow]) -> Vec<ModRow> {
    if previous.is_empty() {
        return rows;
    }
    let known: HashMap<&str, &ModRow> = previous
        .iter()
        .map(|row| (row.logical_path.as_str(), row))
        .collect();
    rows.into_iter()
        .map(|mut row| {
            if !row.version_known
                && !row.project_id.is_empty()
                && let Some(old) = known.get(row.logical_path.as_str())
                && old.version_known
                && old.project_id == row.project_id
                && jar_name(old) == jar_name(&row)
            {
                row.version.clone_from(&old.version);
                row.version_known = true;
                if row.compatibility.is_empty() {
                    row.compatibility.clone_from(&old.compatibility);
                }
            }
            row
        })
        .collect()
}

fn keep_known(row: &mut ModRow, old: &ModRow) {
    if row.file_name.is_empty() && !old.file_name.is_empty() {
        row.title.clone_from(&old.title);
        row.file_name.clone_from(&old.file_name);
    }
    if !row.version_known && old.version_known {
        row.version.clone_from(&old.version);
        row.version_known = true;
    }
    if row.provider_kind.is_empty() && !old.provider_kind.is_empty() {
        row.provider.clone_from(&old.provider);
        row.provider_kind.clone_from(&old.provider_kind);
        row.project_id.clone_from(&old.project_id);
    }
    // What describes a project is only borrowed from a row of the same one.
    if row.project_id != old.project_id {
        return;
    }
    if row.author.is_empty() {
        row.author.clone_from(&old.author);
    }
    if row.compatibility.is_empty() {
        row.compatibility.clone_from(&old.compatibility);
    }
    if row.icon.size().width == 0 {
        row.icon = old.icon.clone();
    }
}

/// Whether the list on screen has the same mods in the same order as `rows`.
fn lists_same_mods_in_order(shown: &ModelRc<ModRow>, rows: &[ModRow]) -> bool {
    shown.row_count() == rows.len()
        && rows.iter().enumerate().all(|(index, row)| {
            shown
                .row_data(index)
                .is_some_and(|old| old.logical_path == row.logical_path)
        })
}

/// The 1-based position of the row for the mod at `path`, or 0 for none.
///
/// The markup keeps a scrolled list on the same mod when rows move, and asks
/// for the mod's new place with this.
pub(super) fn row_number(rows: &ModelRc<ModRow>, path: &str) -> i32 {
    (0..rows.row_count())
        .find(|&index| {
            rows.row_data(index)
                .is_some_and(|row| row.logical_path == path)
        })
        .map_or(0, |index| to_i32(index + 1))
}

/// Marks the results a host already has.
fn mark_installed(mods: &mut HostMods) {
    let managed = mods
        .rows
        .iter()
        .map(|row| row.project_id.clone())
        .filter(|project| !project.is_empty())
        .collect::<std::collections::HashSet<_>>();
    for row in &mut mods.browser.results {
        row.installed = managed.contains(&row.project_id);
    }
}

fn mark_queued(host: InstalledHost, mods: &mut HostMods, queue: &BrowserInstallQueue) {
    let instance = host.id();
    let outstanding = queue
        .outstanding(&instance, &mods.browser.provider)
        .into_iter()
        .map(str::to_owned)
        .collect::<std::collections::HashSet<_>>();
    for row in &mut mods.browser.results {
        row.queued = outstanding.contains(row.project_id.as_str());
    }
}

/// Writes one host's mods into its view, in every pane showing it.
pub(super) fn publish(workspace: &Workspace, views: &ModViews, host: InstalledHost) {
    let Some(mods) = views.host(host) else {
        return;
    };
    workspace.update(host, |view| write_view(view, mods, views.enabled_first));
}

fn write_view(view: &mut HostView, mods: &HostMods, enabled_first: bool) {
    let mut rows = matching_mods(&mods.rows, &mods.query);
    if enabled_first {
        // A stable sort, so each group keeps the order the list came in.
        rows.sort_by_key(|row| !row.enabled);
    }
    for row in &mut rows {
        row.pending = mods.toggles.asked.contains_key(row.logical_path.as_str());
    }
    if !lists_same_mods_in_order(&view.mods, &rows) {
        view.mods_order = view.mods_order.wrapping_add(1);
    }
    view.mods = reuse(&view.mods, rows);
    // Counted over the whole list, so a filter that hides them does not hide
    // the way to delete them.
    view.disabled_mods = i32::try_from(
        mods.rows
            .iter()
            .filter(|row| !row.enabled && !row.deleted)
            .count(),
    )
    .unwrap_or(i32::MAX);
    view.mods_query = mods.query.as_str().into();
    // A failed refresh is said until another starts, unless the list has
    // something of its own to say.
    view.mods_notice = if mods.notice.is_empty() {
        mods.lookups.failure.as_str().into()
    } else {
        mods.notice.as_str().into()
    };
    view.mods_refreshing = mods.lookups.running();
    view.mods_are_the_users = mods.mods_are_the_users;
    let browser = &mods.browser;
    view.browser_provider = browser.provider.as_str().into();
    view.browser_submitted = browser.submitted.as_str().into();
    view.browser_search_provider = browser.search_provider.as_str().into();
    view.browser_loading = browser.loading;
    view.browser_ran = browser.ran;
    view.browser_notice = browser.notice.as_str().into();
    view.browser_results = reuse(&view.browser_results, browser.results.clone());
    view.browser_next_offset = browser.next_offset;
    view.browser_include_incompatible = browser.include_incompatible;
}

/// Sends a command when there is one.
pub(super) fn send_if(commands: &std::sync::mpsc::Sender<Command>, command: Option<Command>) {
    if let Some(command) = command {
        send(commands, command);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::panic)]

    use std::cell::Cell;

    use ephervex_model::InstanceId;

    use super::*;
    use crate::backend::ModSearchData;

    fn request_id(command: Option<Command>) -> u64 {
        match command.expect("a search is sent") {
            Command::SearchMods { request_id, .. } => request_id,
            _ => panic!("not a search"),
        }
    }

    fn page(
        instance: InstanceId,
        query: &str,
        request_id: u64,
        title: &str,
    ) -> backend::ModResultsData {
        backend::ModResultsData {
            host: InstalledHost::Instance(instance),
            provider: "modrinth".to_owned(),
            query: query.to_owned(),
            offset: 0,
            rows: vec![ModSearchData {
                project_id: title.to_lowercase(),
                title: title.to_owned(),
                description: String::new(),
                author: String::new(),
                icon: String::new(),
                note: String::new(),
                downloads: String::new(),
                server_support: String::new(),
                blocked_reason: String::new(),
            }],
            total: 1,
            next_offset: None,
            request_id,
            notice: String::new(),
        }
    }

    fn titles(views: &ModViews, host: InstalledHost) -> Vec<String> {
        views
            .host(host)
            .expect("shown")
            .browser
            .results
            .iter()
            .map(|row| row.title.to_string())
            .collect()
    }

    #[test]
    fn a_page_lands_only_in_the_browser_that_asked_for_it() {
        let (first, second) = (InstanceId::new(), InstanceId::new());
        let hosts = [
            InstalledHost::Instance(first),
            InstalledHost::Instance(second),
        ];
        let mut views = ModViews::default();
        views.follow(&hosts, "modrinth");
        let counter = Cell::new(0);
        let queue = BrowserInstallQueue::default();

        let asked = request_id(views.search(hosts[0], "modrinth", "jei", &counter, 10));
        views.search(hosts[1], "modrinth", "jei", &counter, 10);

        // The same question and id, but answered for the other client.
        views.apply_results(page(second, "jei", asked, "Wrong"), &queue, &counter);
        views.apply_results(page(first, "jei", asked, "Jei"), &queue, &counter);

        assert_eq!(titles(&views, hosts[0]), ["Jei"]);
        assert!(titles(&views, hosts[1]).is_empty());
        assert!(
            views.host(hosts[1]).expect("shown").browser.loading,
            "still waiting"
        );
    }

    #[test]
    fn a_newer_search_retires_the_answer_to_an_older_one() {
        let instance = InstanceId::new();
        let host = InstalledHost::Instance(instance);
        let mut views = ModViews::default();
        views.follow(&[host], "modrinth");
        let counter = Cell::new(0);
        let queue = BrowserInstallQueue::default();

        let older = request_id(views.search(host, "modrinth", "jei", &counter, 10));
        let newer = request_id(views.search(host, "modrinth", "jei", &counter, 10));
        views.apply_results(page(instance, "jei", older, "Old"), &queue, &counter);
        assert!(
            titles(&views, host).is_empty(),
            "the same words, an older request"
        );
        views.apply_results(page(instance, "jei", newer, "New"), &queue, &counter);
        assert_eq!(titles(&views, host), ["New"]);
    }

    #[test]
    fn a_late_answer_for_the_catalog_just_left_is_ignored_after_switching_there_and_back() {
        let instance = InstanceId::new();
        let host = InstalledHost::Instance(instance);
        let mut views = ModViews::default();
        views.follow(&[host], "modrinth");
        let counter = Cell::new(0);
        let queue = BrowserInstallQueue::default();

        let asked = request_id(views.search(host, "modrinth", "libx", &counter, 10));
        assert!(views.switch_catalog(host, "curseforge"));
        assert!(views.switch_catalog(host, "modrinth"));

        views.apply_results(page(instance, "libx", asked, "Late"), &queue, &counter);
        assert!(titles(&views, host).is_empty());
        let browser = &views.host(host).expect("shown").browser;
        assert!(browser.submitted.is_empty());
        assert!(browser.expected_request_id.is_empty());
        assert!(!browser.loading);
    }

    #[test]
    fn a_host_leaving_the_workspace_forgets_its_list_and_search() {
        let host = InstalledHost::Instance(InstanceId::new());
        let mut views = ModViews::default();
        views.follow(&[host], "curseforge");
        assert_eq!(
            views.host(host).expect("shown").browser.provider,
            "curseforge"
        );
        views.filter(host, "sodium");

        views.follow(&[], "curseforge");
        assert!(views.host(host).is_none());
        assert!(
            !views.filter(host, "late"),
            "a host no pane shows keeps nothing"
        );
    }

    fn jar(path: &str, title: &str, file_name: &str) -> ModRow {
        ModRow {
            logical_path: path.into(),
            title: title.into(),
            file_name: file_name.into(),
            ..ModRow::default()
        }
    }

    /// A row as a provider lookup leaves it: named, with a project and a version.
    fn named(path: &str, title: &str, file_name: &str) -> ModRow {
        ModRow {
            project_id: format!("project-{title}").into(),
            provider: "Modrinth".into(),
            provider_kind: "modrinth".into(),
            version: "4.0.2".into(),
            version_known: true,
            author: "someone".into(),
            enabled: true,
            ..jar(path, title, file_name)
        }
    }

    /// A row as the recorded list has it for a jar nothing named: the file name
    /// for a title, no version, no provider.
    fn recorded(path: &str, file_name: &str) -> ModRow {
        ModRow {
            version: "Version not recorded".into(),
            provider: "No provider".into(),
            enabled: true,
            ..jar(path, file_name, "")
        }
    }

    fn shown_titles(views: &ModViews, host: InstalledHost) -> Vec<String> {
        views
            .host(host)
            .expect("shown")
            .rows
            .iter()
            .map(|row| row.title.to_string())
            .collect()
    }

    fn shown_host() -> (ModViews, InstalledHost) {
        let host = InstalledHost::Instance(InstanceId::new());
        let mut views = ModViews::default();
        views.follow(&[host], "modrinth");
        (views, host)
    }

    #[test]
    fn a_recorded_list_keeps_what_a_lookup_named_for_the_same_jars() {
        let (mut views, host) = shown_host();
        views.lookup_started(host, 1);
        views.apply_list(
            host,
            vec![named("mods/chipped.jar", "Chipped", "chipped.jar")],
            String::new(),
            true,
            1,
        );

        let mut switched = recorded("mods/chipped.jar", "chipped.jar");
        switched.enabled = false;
        views.apply_list(
            host,
            vec![switched, recorded("mods/new.jar", "new.jar")],
            String::new(),
            true,
            0,
        );

        let mods = views.host(host).expect("shown");
        assert_eq!(shown_titles(&views, host), ["Chipped", "new.jar"]);
        assert_eq!(mods.rows[0].file_name, "chipped.jar");
        assert_eq!(mods.rows[0].version, "4.0.2");
        assert!(mods.rows[0].version_known);
        assert_eq!(mods.rows[0].provider_kind, "modrinth");
        assert_eq!(mods.rows[0].author, "someone");
        assert!(
            !mods.rows[0].enabled,
            "what the row can do is the new list's"
        );
        assert_eq!(mods.rows[1].version, "Version not recorded");
    }

    #[test]
    fn a_recorded_list_does_not_lend_a_name_to_a_different_jar_at_the_same_path() {
        let (mut views, host) = shown_host();
        views.apply_list(
            host,
            vec![named("mods/a.jar", "Chipped", "chipped-1.jar")],
            String::new(),
            true,
            1,
        );

        views.apply_list(
            host,
            vec![recorded("mods/a.jar", "other.jar")],
            String::new(),
            true,
            0,
        );

        assert_eq!(shown_titles(&views, host), ["other.jar"]);
    }

    #[test]
    fn a_lookup_reply_older_than_one_already_taken_is_dropped() {
        let (mut views, host) = shown_host();
        views.lookup_started(host, 1);
        views.lookup_started(host, 2);

        assert!(views.apply_list(
            host,
            vec![named("mods/a.jar", "Newer", "a.jar")],
            String::new(),
            true,
            2,
        ));
        assert!(
            !views.apply_list(
                host,
                vec![named("mods/a.jar", "Older", "a.jar")],
                String::new(),
                true,
                1,
            ),
            "the lookup that started first finished last"
        );

        assert_eq!(shown_titles(&views, host), ["Newer"]);
    }

    #[test]
    fn refresh_is_not_startable_again_until_its_lookup_ends() {
        let (mut views, host) = shown_host();
        assert!(views.request_refresh(host));
        assert!(
            !views.request_refresh(host),
            "pressed again before the backend answered"
        );
        views.lookup_started(host, 1);
        assert!(!views.request_refresh(host), "while the lookup runs");

        views.apply_list(host, Vec::new(), String::new(), true, 1);

        assert!(!views.host(host).expect("shown").lookups.running());
        assert!(views.request_refresh(host));
    }

    #[test]
    fn a_lookup_still_running_after_an_older_one_answers_keeps_the_view_refreshing() {
        let (mut views, host) = shown_host();
        views.lookup_started(host, 1);
        views.lookup_started(host, 2);

        views.apply_list(host, Vec::new(), String::new(), true, 1);

        assert!(views.host(host).expect("shown").lookups.running());
    }

    #[test]
    fn a_failed_refresh_keeps_the_list_and_tells_the_user() {
        let (mut views, host) = shown_host();
        views.apply_list(
            host,
            vec![named("mods/a.jar", "Chipped", "a.jar")],
            String::new(),
            true,
            1,
        );
        assert!(views.request_refresh(host));
        views.lookup_started(host, 2);
        views.apply_list(
            host,
            vec![recorded("mods/a.jar", "a.jar")],
            String::new(),
            true,
            0,
        );

        views.lookup_failed(host, 2, "could not refresh".to_owned());

        let mut view = HostView::default();
        write_view(
            &mut view,
            views.host(host).expect("shown"),
            views.enabled_first,
        );
        assert_eq!(shown_titles(&views, host), ["Chipped"]);
        assert_eq!(view.mods_notice, "could not refresh");
        assert!(!view.mods_refreshing);

        views.lookup_started(host, 3);
        write_view(
            &mut view,
            views.host(host).expect("shown"),
            views.enabled_first,
        );
        assert_eq!(view.mods_notice, "", "a new lookup clears the old failure");
        assert!(view.mods_refreshing);
    }

    #[test]
    fn the_turned_off_count_covers_the_whole_list_and_skips_jars_already_put_aside() {
        let (mut views, host) = shown_host();
        let off = |path: &str, file: &str| ModRow {
            enabled: false,
            ..named(path, file, file)
        };
        let gone = ModRow {
            deleted: true,
            ..off("mods/gone.jar", "gone.jar")
        };
        views.apply_list(
            host,
            vec![
                named("mods/zeta.jar", "Zeta", "zeta.jar"),
                off("mods/a.jar", "a.jar"),
                off("mods/b.jar", "b.jar"),
                gone,
            ],
            String::new(),
            true,
            0,
        );
        views.filter(host, "zeta");

        let mut view = HostView::default();
        write_view(
            &mut view,
            views.host(host).expect("shown"),
            views.enabled_first,
        );

        assert_eq!(view.mods.row_count(), 1, "the filter hides the others");
        assert_eq!(view.disabled_mods, 2, "the count is not filtered");
    }

    #[test]
    fn a_refresh_that_could_not_start_ends_instead_of_staying_busy() {
        let (mut views, host) = shown_host();
        assert!(views.request_refresh(host));

        views.lookup_failed(host, 7, "could not refresh".to_owned());

        assert!(!views.host(host).expect("shown").lookups.running());
    }

    #[test]
    fn an_offline_lookup_reply_does_not_downgrade_the_rows_on_screen() {
        let (mut views, host) = shown_host();
        views.apply_list(
            host,
            vec![named("mods/chipped.jar", "Chipped", "chipped.jar")],
            String::new(),
            true,
            1,
        );
        assert!(views.request_refresh(host));
        views.lookup_started(host, 2);

        views.apply_list(
            host,
            vec![recorded("mods/chipped.jar", "chipped.jar")],
            "offline".to_owned(),
            true,
            2,
        );

        let mut view = HostView::default();
        write_view(
            &mut view,
            views.host(host).expect("shown"),
            views.enabled_first,
        );
        assert_eq!(shown_titles(&views, host), ["Chipped"]);
        assert_eq!(view.mods_notice, "offline");
        assert!(!view.mods_refreshing);
    }

    #[test]
    fn a_lookup_that_reached_a_catalog_clears_what_it_no_longer_finds() {
        let (mut views, host) = shown_host();
        views.apply_list(
            host,
            vec![named("mods/mymod.jar", "My Mod", "mymod.jar")],
            String::new(),
            true,
            1,
        );
        views.lookup_started(host, 2);

        // A different jar under the same name: the catalogs know nothing of it.
        views.apply_list(
            host,
            vec![recorded("mods/mymod.jar", "mymod.jar")],
            String::new(),
            true,
            2,
        );

        let mods = views.host(host).expect("shown");
        assert_eq!(shown_titles(&views, host), ["mymod.jar"]);
        assert!(mods.rows[0].provider_kind.is_empty());
        assert!(!mods.rows[0].version_known);
    }

    #[test]
    fn a_lookup_that_names_the_project_but_not_its_release_keeps_the_version() {
        let (mut views, host) = shown_host();
        views.apply_list(
            host,
            vec![named("mods/chipped.jar", "Chipped", "chipped.jar")],
            String::new(),
            true,
            1,
        );
        views.lookup_started(host, 2);

        // The project was answered, the version request was not.
        let mut partial = named("mods/chipped.jar", "Chipped", "chipped.jar");
        partial.version = "Version not recorded".into();
        partial.version_known = false;
        views.apply_list(host, vec![partial], String::new(), true, 2);

        let mods = views.host(host).expect("shown");
        assert_eq!(mods.rows[0].version, "4.0.2");
        assert!(mods.rows[0].version_known);
    }

    /// What a pane shows for `host`, written the way publishing writes it.
    fn written(views: &ModViews, host: InstalledHost, view: &mut HostView) {
        write_view(view, views.host(host).expect("shown"), views.enabled_first);
    }

    fn pending_paths(view: &HostView) -> Vec<String> {
        view.mods
            .iter()
            .filter(|row| row.pending)
            .map(|row| row.logical_path.to_string())
            .collect()
    }

    fn on(path: &str) -> ModRow {
        ModRow {
            enabled: true,
            ..recorded(path, path)
        }
    }

    fn off(path: &str) -> ModRow {
        ModRow {
            enabled: false,
            ..recorded(path, path)
        }
    }

    #[test]
    fn a_pressed_switch_is_pending_until_the_list_with_its_change_arrives() {
        let (mut views, host) = shown_host();
        views.apply_list(host, vec![on("mods/a.jar")], String::new(), true, 0);
        let mut view = HostView::default();

        assert!(views.toggle_requested(host, "mods/a.jar", false));
        written(&views, host, &mut view);
        assert_eq!(pending_paths(&view), ["mods/a.jar"]);
        assert!(
            view.mods.row_data(0).expect("row").enabled,
            "the row still says what the list said"
        );

        views.apply_list(host, vec![off("mods/a.jar")], String::new(), true, 0);
        written(&views, host, &mut view);
        assert!(pending_paths(&view).is_empty());
        assert!(!view.mods.row_data(0).expect("row").enabled);
    }

    #[test]
    fn a_lookup_reply_does_not_end_a_pending_switch() {
        let (mut views, host) = shown_host();
        views.apply_list(host, vec![on("mods/a.jar")], String::new(), true, 0);
        views.toggle_requested(host, "mods/a.jar", false);
        views.lookup_started(host, 1);

        views.apply_list(host, vec![on("mods/a.jar")], String::new(), true, 1);

        let mut view = HostView::default();
        written(&views, host, &mut view);
        assert_eq!(pending_paths(&view), ["mods/a.jar"]);
    }

    #[test]
    fn a_switch_pressed_while_pending_sends_nothing_more() {
        let (mut views, host) = shown_host();
        views.apply_list(host, vec![on("mods/a.jar")], String::new(), true, 0);

        assert!(views.toggle_requested(host, "mods/a.jar", false));
        assert!(!views.toggle_requested(host, "mods/a.jar", true));
    }

    #[test]
    fn each_pressed_switch_waits_for_its_own_list() {
        let (mut views, host) = shown_host();
        views.apply_list(
            host,
            vec![on("mods/a.jar"), on("mods/b.jar")],
            String::new(),
            true,
            0,
        );
        views.toggle_requested(host, "mods/a.jar", false);
        views.toggle_requested(host, "mods/b.jar", false);
        let mut view = HostView::default();

        // The first change is on disk; the second has not been made yet.
        views.apply_list(
            host,
            vec![off("mods/a.jar"), on("mods/b.jar")],
            String::new(),
            true,
            0,
        );
        written(&views, host, &mut view);
        assert_eq!(pending_paths(&view), ["mods/b.jar"]);

        views.apply_list(
            host,
            vec![off("mods/a.jar"), off("mods/b.jar")],
            String::new(),
            true,
            0,
        );
        written(&views, host, &mut view);
        assert!(pending_paths(&view).is_empty());
    }

    #[test]
    fn a_refused_change_leaves_the_switch_where_the_list_says() {
        let (mut views, host) = shown_host();
        views.apply_list(host, vec![on("mods/a.jar")], String::new(), true, 0);
        views.toggle_requested(host, "mods/a.jar", false);

        // The launcher refused: the recorded list is the same as before.
        views.apply_list(host, vec![on("mods/a.jar")], String::new(), true, 0);

        let mut view = HostView::default();
        written(&views, host, &mut view);
        assert!(pending_paths(&view).is_empty());
        assert!(view.mods.row_data(0).expect("row").enabled);
    }

    #[test]
    fn a_dialog_that_asks_first_ends_the_wait_of_the_switch() {
        let (mut views, host) = shown_host();
        views.apply_list(host, vec![on("mods/a.jar")], String::new(), true, 0);
        views.toggle_requested(host, "mods/a.jar", false);

        assert!(views.toggle_declined(host, "mods/a.jar"));

        let mut view = HostView::default();
        written(&views, host, &mut view);
        assert!(pending_paths(&view).is_empty());
        assert!(
            views.toggle_requested(host, "mods/a.jar", false),
            "the switch can be pressed again"
        );
    }

    #[test]
    fn a_dialog_ending_the_last_wait_releases_a_switch_whose_change_did_not_happen() {
        let (mut views, host) = shown_host();
        views.apply_list(
            host,
            vec![on("mods/a.jar"), on("mods/b.jar")],
            String::new(),
            true,
            0,
        );
        views.toggle_requested(host, "mods/a.jar", false);
        views.toggle_requested(host, "mods/b.jar", false);
        // The first change failed: its list shows the mod as it was.
        views.apply_list(
            host,
            vec![on("mods/a.jar"), on("mods/b.jar")],
            String::new(),
            true,
            0,
        );
        views.toggle_declined(host, "mods/b.jar");

        let mut view = HostView::default();
        written(&views, host, &mut view);
        assert!(pending_paths(&view).is_empty());
    }

    #[test]
    fn a_list_that_cannot_be_read_releases_every_waiting_switch() {
        let (mut views, host) = shown_host();
        views.apply_list(host, vec![on("mods/a.jar")], String::new(), true, 0);
        views.toggle_requested(host, "mods/a.jar", false);

        assert!(views.toggles_abandoned(host));

        let mut view = HostView::default();
        written(&views, host, &mut view);
        assert!(pending_paths(&view).is_empty());
        assert!(views.toggle_requested(host, "mods/a.jar", false));
    }

    #[test]
    fn the_order_counter_moves_only_when_the_mods_shown_or_their_order_change() {
        let (mut views, host) = shown_host();
        let mut view = HostView::default();
        views.apply_list(
            host,
            vec![on("mods/a.jar"), on("mods/b.jar")],
            String::new(),
            true,
            0,
        );
        written(&views, host, &mut view);
        let first = view.mods_order;

        // A switch changing state and a title arriving leave the order alone.
        let mut renamed = off("mods/a.jar");
        renamed.title = "Alpha".into();
        views.apply_list(
            host,
            vec![renamed, on("mods/b.jar")],
            String::new(),
            true,
            0,
        );
        written(&views, host, &mut view);
        assert_eq!(view.mods_order, first);

        views.apply_list(
            host,
            vec![on("mods/b.jar"), on("mods/a.jar")],
            String::new(),
            true,
            0,
        );
        written(&views, host, &mut view);
        assert_ne!(view.mods_order, first, "a re-sort");
        let sorted = view.mods_order;

        views.filter(host, "b.jar");
        written(&views, host, &mut view);
        assert_ne!(view.mods_order, sorted, "a mod leaving the list");
    }

    #[test]
    fn a_mods_place_in_a_list_is_found_by_its_path() {
        let (mut views, host) = shown_host();
        let mut view = HostView::default();
        views.apply_list(
            host,
            vec![on("mods/a.jar"), on("mods/b.jar")],
            String::new(),
            true,
            0,
        );
        written(&views, host, &mut view);

        assert_eq!(row_number(&view.mods, "mods/b.jar"), 2);
        assert_eq!(row_number(&view.mods, "mods/missing.jar"), 0);
    }

    fn shown_paths(view: &HostView) -> Vec<String> {
        view.mods
            .iter()
            .map(|row| row.logical_path.to_string())
            .collect()
    }

    #[test]
    fn enabled_mods_are_listed_above_disabled_ones_with_each_group_in_list_order() {
        let (mut views, host) = shown_host();
        let mut view = HostView::default();
        views.apply_list(
            host,
            vec![
                off("mods/a.jar"),
                on("mods/b.jar"),
                off("mods/c.jar"),
                on("mods/d.jar"),
            ],
            String::new(),
            true,
            0,
        );

        written(&views, host, &mut view);
        assert_eq!(
            shown_paths(&view),
            ["mods/a.jar", "mods/b.jar", "mods/c.jar", "mods/d.jar"],
            "the list stays in its own order until the setting is on"
        );

        assert!(views.set_enabled_first(true));
        assert!(!views.set_enabled_first(true), "nothing changed");
        written(&views, host, &mut view);
        assert_eq!(
            shown_paths(&view),
            ["mods/b.jar", "mods/d.jar", "mods/a.jar", "mods/c.jar"]
        );

        views.filter(host, "c.jar");
        written(&views, host, &mut view);
        assert_eq!(
            shown_paths(&view),
            ["mods/c.jar"],
            "the filter still applies"
        );

        assert!(views.set_enabled_first(false));
        views.filter(host, "");
        written(&views, host, &mut view);
        assert_eq!(
            shown_paths(&view),
            ["mods/a.jar", "mods/b.jar", "mods/c.jar", "mods/d.jar"]
        );
    }

    #[test]
    fn switching_a_mod_moves_it_between_the_groups_and_tells_the_list_it_moved() {
        let (mut views, host) = shown_host();
        let mut view = HostView::default();
        views.set_enabled_first(true);
        views.apply_list(
            host,
            vec![on("mods/a.jar"), off("mods/b.jar"), off("mods/c.jar")],
            String::new(),
            true,
            0,
        );
        written(&views, host, &mut view);
        assert_eq!(
            shown_paths(&view),
            ["mods/a.jar", "mods/b.jar", "mods/c.jar"]
        );
        let before = view.mods_order;

        // The change is pending, and the row stays where it is until the
        // recorded list answers.
        views.toggle_requested(host, "mods/c.jar", true);
        written(&views, host, &mut view);
        assert_eq!(
            shown_paths(&view),
            ["mods/a.jar", "mods/b.jar", "mods/c.jar"]
        );
        assert_eq!(view.mods_order, before);

        views.apply_list(
            host,
            vec![on("mods/a.jar"), off("mods/b.jar"), on("mods/c.jar")],
            String::new(),
            true,
            0,
        );
        written(&views, host, &mut view);
        assert_eq!(
            shown_paths(&view),
            ["mods/a.jar", "mods/c.jar", "mods/b.jar"]
        );
        assert_ne!(view.mods_order, before, "the list keeps its place by this");
        assert_eq!(row_number(&view.mods, "mods/c.jar"), 2);
    }

    #[test]
    fn a_partial_lookup_still_clears_what_it_no_longer_finds() {
        let (mut views, host) = shown_host();
        views.apply_list(
            host,
            vec![named("mods/mymod.jar", "My Mod", "mymod.jar")],
            String::new(),
            true,
            1,
        );
        views.lookup_started(host, 2);

        // A different jar under the same name that no catalog knows, in a
        // lookup that could not read some other mod's release.
        views.apply_lookup_list(
            host,
            vec![recorded("mods/mymod.jar", "mymod.jar")],
            "some releases could not be read".to_owned(),
            true,
            true,
            2,
        );

        let mods = views.host(host).expect("shown");
        assert_eq!(shown_titles(&views, host), ["mymod.jar"]);
        assert!(mods.rows[0].provider_kind.is_empty());
        assert!(mods.rows[0].project_id.is_empty());
        assert!(!mods.rows[0].version_known);
    }

    #[test]
    fn a_partial_lookup_keeps_the_version_it_left_out_for_the_same_project() {
        let (mut views, host) = shown_host();
        views.apply_list(
            host,
            vec![named("mods/chipped.jar", "Chipped", "chipped.jar")],
            String::new(),
            true,
            1,
        );
        views.lookup_started(host, 2);

        let mut partial = named("mods/chipped.jar", "Chipped", "chipped.jar");
        partial.version = "Version not recorded".into();
        partial.version_known = false;
        views.apply_lookup_list(
            host,
            vec![partial],
            "some releases could not be read".to_owned(),
            true,
            true,
            2,
        );

        let mods = views.host(host).expect("shown");
        assert_eq!(mods.rows[0].version, "4.0.2");
        assert!(mods.rows[0].version_known);
    }
}
