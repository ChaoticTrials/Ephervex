# Ephervex Architecture

Ephervex is a Linux-first Minecraft launcher and developer tool for disposable
bug-reproduction environments. This document describes the current workspace,
its dependency direction, the main workflows, and the invariants that keep
imports and launches reproducible. Lasting design decisions and rationale live
in [`docs/adr/`](adr/).

## Dependency direction

Frontend crates call application services in `ephervex-core`. They do not call
storage, provider, download, or launcher implementations directly.

```text
gui ─┐
     ├──> core ──> domain/provider crates ──> model
cli ─┘
```

- `ephervex-model` owns shared domain values and performs no I/O.
- Domain and provider crates depend on the model and on lower-level domains
  only when their behavior requires it.
- `ephervex-core` composes storage, authentication, Java selection, loader,
  Minecraft, options, pack, mod catalog, download, and server services into
  frontend-facing operations.
- `ephervex-cli` and `ephervex-gui` depend on `ephervex-core`; neither frontend
  depends on the other.

The frontend manifests intentionally omit provider crates from
`[dependencies]`; only test-only `[dev-dependencies]` reach below core. `App`
also keeps its
`Registry` private and exposes only the records, requests, and structured error
details a frontend needs. This makes the boundary visible in manifests and
prevents UI code from acquiring storage or provider policy accidentally.

## Crate responsibilities

| Crate | Responsibility |
|---|---|
| `ephervex-model` | Typed IDs, account and instance values, loader selections, hashes, storage classes, and operation progress |
| `ephervex-storage` | XDG paths, versioned configuration, SQLite migrations and registry, instance metadata, the favorites, groups, and icons organization file, instance case notes, reconciliation, launch locks, duplication, folder layout, and bounded diagnostic-file discovery and reading |
| `ephervex-i18n` | Fluent resources, locale selection, typed arguments, and message lookup |
| `ephervex-download` | HTTP policy, bounded concurrency, retry classification, cancellation, hash verification, atomic publication, metadata caching, and shared cache layout |
| `ephervex-minecraft` | Mojang/Piston metadata, per-release language catalogs, rule evaluation, artifact planning, Vanilla installation, command construction, process control, and log parsing |
| `ephervex-java` | Local runtime discovery, version probing, compatibility rules, runtime selection, and managed Adoptium installation |
| `ephervex-auth` | Microsoft, Xbox, and Minecraft Services authentication; offline identities; account sessions; keyring and memory-only credentials |
| `ephervex-loaders` | Vanilla, Forge, and NeoForge metadata resolution and client/server installation |
| `ephervex-options` | Line-preserving `options.txt` parsing, the generated per-release compatibility dataset and its remote feed, and version-aware application of global preferences |
| `ephervex-pack` | Format detection, hardened archive handling, provider-neutral recipes, Modrinth and CurseForge manifest parsing, Prism/MultiMC instance export reading, optional selection, materialization, and managed-mod installation |
| `ephervex-mod-platform` | Modrinth and CurseForge project/version catalogs behind one provider trait, the CurseForge third-party API transport (a user-supplied key, with nothing persisted), compatibility verdicts, and provider-neutral dependency resolution |
| `ephervex-server` | Dedicated-server properties, EULA enforcement, process identity, foreground supervision, control channel, and bounded capture |
| `ephervex-core` | Application services and error classification shared by frontends |
| `ephervex-cli` | Command-line frontend and human/JSON rendering |
| `ephervex-gui` | Slint desktop frontend for instances, servers, accounts, runtimes, mods, preferences, and diagnostics |

Provider-neutral types stay neutral. A Modrinth project ID or CurseForge file ID
belongs in an explicit provider/source field, not in a generic loader, file, or
instance identity.

## Desktop interface markup

The desktop interface is written in standalone Slint modules under
`crates/gui/ui`. `build.rs` compiles `app.slint` with `slint-build` in the
`fluent` style, and `crates/gui/src/ui.rs` includes the generated bindings, so
the markup is ordinary `.slint` source to Slint-aware editors and nothing about
the build depends on one. Debug information is kept for every profile but
release, because the headless tests find elements by it.

| Module | Holds |
|---|---|
| `app.slint` | `AppWindow`: the properties and callbacks Rust reads and invokes, the three-column shell, the settings pages, and its modals |
| `theme.slint` | The `Theme` global: the color tokens every surface reads, text sizes, and shared measurements |
| `palettes.slint` | `ThemePalette` and the built-in palettes, the one place colors are written |
| `globals.slint` | `GuiI18n` and the rule and hint globals (`PropertyRules`, `NameRules`, `ServerPackRules`, `ServerHints`, `HostIcons`), globals whose answers Rust supplies |
| `models.slint` | The row and view structs Rust fills models with |
| `components/` | Text primitives, controls, surfaces (the hard-shadow `Plate` and the `GridFloor` grid), and artwork shared by every surface |
| `workspace/` | A host workspace's chrome and its surfaces: overview, case, mods and the mod browser, packs, logs, isolation, diagnostics, snapshots, host settings, and server tools |
| `shell/` | The window frame: the grid floor and three columns, the brand bar, the account chip, and the right column's container |
| `host-list/` | The host list: its search and filter panel, the client, server, and pending cards, and the scrolling list that holds them |
| `home/` | The Home page: its running, problem, resume, and activity cards and the face they share |
| `settings/` | Application settings panels and the Minecraft defaults screen with its window size picker |

The window has three columns: the host list, the page, and a right column that
stands beside Home only; the settings and a host take its width and its gap. The
list lists every instance and server; pressing a card opens that host in the
workspace. A card's quick-view button shows the host in an overlay pane over the
page instead; the overlay can go fullscreen, be opened as the page, or be closed
with Escape or the scrim, and it is never part of a split. `AppShell` exposes the geometry: a window narrower than
`shell-list-inline-width` turns the list into a drawer, and one narrower than
`shell-side-inline-width` does the same for the right column. A drawer leaves
the row, a button on a rail beside the page opens it over a scrim, and choosing
a host, pressing the scrim, or resizing the window past the width closes it.
A host page that is not split has a column of its own beside it from
`shell-host-side-inline-width`: the servers linked to an instance with their
actions, and where the host keeps its files. Narrower, a button in the page's
header opens the same column as a drawer. A split keeps each pane's own page and
has no column.

An instance's header shows its issue link: pressing it opens the address in the
browser, and Add or Edit changes it in place (Enter saves, Escape leaves). The
link is stored and validated by `ephervex-core` as host metadata, and a stored
link that it would refuse is not shown.

The page is the settings when `settings-open` is set, otherwise the host panes
when Rust has opened a workspace, otherwise Home. `settings-open` and the
workspace are independent, so Back from the settings returns to the host that
was open. Home is what shows when neither is open (`shows-home`): it asks for
what is running each time it appears and measures the artifact cache the first
time. Any code that opens a settings page goes through `open-settings(tab)`,
which also reads what the page shows. Errors that have no row to sit on reach
the user as toasts.

The left column is the brand bar (logo, wordmark, the application's version, and
the refresh button), one row with the Home button, the search field, and the
filter toggle (a funnel with the count of choices that are set, which opens the
panel at the top of the list), the host list, and the account chip. The chip
shows the default account's initial, name, and kind, and opens a menu to choose
another default or to manage accounts; the gear opens the settings.

Home lists what is running, each problem or warning the launcher recorded or a
run of this session reported (with a way to the host and the surface that
explains it, never a fix: ADR 0043), the hosts that ran last, and the
launcher's activity. Its summary counts problems, which keep a host from
starting, apart from warnings, which a host starts with. A recorded reason opens
the host's Overview, which lists both; a failed run of an instance opens its
Diagnostics. The cards
sit in as many columns as the page's own width allows, each at least
`Theme.home-card-min-width` wide. Sections with nothing to say keep a muted line,
except the hosts to continue with, which is left out.

Beside Home, the right column holds a storage card and the tips. The card counts
temporary instances, persistent instances, and servers from the same rows Home is
built from, and shows the shared download cache as the settings measure it: the
core's cache status (used bytes, the configured budget, whether the walk was
complete) formatted once in the backend, so both screens print the same figures.
The measurement walks the cache, so it runs the first time Home appears and again
when the Storage settings ask. Until it arrives the card says it is measuring and
shows no figures; when it fails it says so (the error is a toast); an unlimited
budget has no meter; a cache over its budget fills the meter in the warning tone.

Rust sees only what `app.slint` exports: the globals and windows by name and the
row structs through `export * from "models.slint"`. A new type Rust needs is
exported there. Rust owns application and feature state; the markup renders it
and reports what the user asked for.

Tests that read the markup as text go through `test_support::UI_SOURCES`, which
`build.rs` generates from every `.slint` file under `crates/gui/ui`, so a new
module is covered without being registered.

### Theme and palettes

`Theme`'s color tokens are the contract between the markup and whatever decides
the colors (ADR 0041). Each token reads the field of the same name on
`Theme.palette`, a `ThemePalette` that sets every color token and the scheme
the shipped widgets paint in. Components read tokens and never the palette, so
none of them knows which palette is active.

The built-in palettes, Workbench and Workbench Dark, and the seasonal ones live
in the `BuiltInPalettes` global (ADR 0057). The theme preference is a separate
value: `crates/gui/src/palette.rs` resolves it to one complete palette and
writes it to `Theme`, and is the only place that chooses one. The recorded name
`light` stays valid and resolves to Workbench, and `dark` to Workbench Dark.
Adding a built-in palette is a `BuiltInPalettes` entry, a scheme that resolves to
it, and its label in the theme list.

User themes are TOML files or theme folders in the `themes` folder under the
configuration directory (ADR 0042, ADR 0047, format in `docs/themes.md`).
`crates/gui/src/theme_files.rs` reads them on the backend thread whenever the
settings snapshot is built, and the snapshot carries the usable themes, the
chosen theme folder's decoded branding images, and a localized line for every
file problem. Files inside a theme folder are opened only through
`ephervex_core::theme_package`, which walks each component with `O_NOFOLLOW`
from the directory opened before it and bounds what it decodes.
`crates/gui/src/branding.rs` shows the images, and the markup falls back to the
embedded logo whenever one is empty. `palette.rs` resolves a user theme by starting from its built-in
parent and replacing the colors the file sets, so a user theme is complete by
construction. A chosen user theme whose file is gone or unusable paints in the
default palette, and the recorded choice stays.

A seasonal theme stands in for the chosen built-in theme during its season (ADR 0049).
`ephervex_core::seasonal_theme` holds the seasons and resolves the recorded
theme, the `seasonal_themes` setting and the local date to a `ShownTheme`:
the recorded theme, or a `SeasonalTheme`, which is never recorded or offered
in the theme list. The settings snapshot carries both: the page shows and
saves the recorded theme, and the palette and branding are the shown theme's.
The controller checks the local date once a minute and asks for a new snapshot
only when the date changes the theme that should be shown, at most once per
date. The snapshot also says whether a season is on today, and the settings page
offers the `seasonal_themes` switch only then.

Text sizes, the font families, and the shared measurements stay in
`Theme` outside the palette. Several of them are layout invariants (fixed row
heights that virtualized lists and scroll arithmetic depend on, pane and tab
geometry), and a palette never changes them. The shape of the look (outline
width, corner radii, hard shadow offsets, grid size, button heights) is among
them, as are the shell measurements (column widths, shell padding and gap, the
minimum window size).

Buttons, setting cards, selected navigation items, menus, and dialogs are
`Plate` faces: a strong outline and a hard shadow that overflows the right and
bottom edges, so a container that clips, such as a scroll view, pads those sides
by `Theme.shadow-room` and the top and left by `Theme.lift-room`. A button rises
on hover, sinks on press, and is flat and faded while disabled. `Chip` (in the
fixed-width family) and `Pill` are small tags with the lighter chip outline. Short headings (`DisplayHeading`, used for page, section,
and dialog titles) are the only text set in the heading family. The parts of a
switch and a slider are placed on whole physical pixels, so a renderer that
draws at fractional positions shows no soft edge.

A theme can set colors, and a theme folder also its logo and window icon.
Token names are part of its format, so a token can be added but never renamed
or removed.

The desktop frontend bundles its fonts instead of relying on what the system
has installed: Pixelify Sans for headings (`Theme.heading-family`), Space
Grotesk for interface text (`Theme.body-family`, also the window's
`default-font-family`), and IBM Plex Mono for logs, versions, and paths
(`Theme.mono-family`). They are static TTFs under `crates/gui/ui/fonts/`,
imported by `app.slint` and embedded in the binary, so every package format
ships them with no install step; the renderer ignores variable-font axes, so
variable fonts are not used. IBM Plex Mono declares a Reserved Font Name and is
therefore kept byte-identical to upstream; the other two are modified (a
ligature feature removed, one weight instanced) and say how in
`crates/gui/ui/fonts/SOURCES.md`, which also records upstream commits and
hashes. All three are under the SIL Open Font License 1.1 and are listed with
their full texts in the third-party license inventory.

## Instance and shared-storage model

Instance directories contain mutable reproduction state: configuration, saves,
mods selected for that instance, logs, crash reports, and `.launcher` metadata.
Temporary instances live under the operating system's temporary directory;
persistent instances live under the configured data root.

Immutable or reproducible artifacts live in shared stores:

- downloads are content-addressed by verified digest;
- Minecraft libraries retain Maven-compatible paths where the game or loader
  metadata requires them;
- assets use Mojang's object layout plus an atomic launch-view copy of each
  verified index;
- client JARs are content-addressed so republished metadata cannot silently
  reuse stale bytes;
- native extractions are keyed by version and platform; and
- managed runtimes are installed in a shared runtime store.

The content-addressed download stores additionally carry a configurable byte
budget with automatic collection; see the reusable artifact cache budget below.

A file appears at a final shared-store path only after it has been completely
written and verified. Incomplete work remains in staging paths.

The registry writes instance metadata before publishing the corresponding
SQLite row. Reconciliation can therefore rebuild an index entry from an intact
instance. A missing temporary root is treated as expected operating-system
cleanup; a missing persistent root remains registered and requires attention.

Creating a client instance and finishing one are separate steps, because the
work between them -- laying down a pack, downloading mods, applying preferences
-- takes as long as it takes and can be interrupted. Creation writes no index
row; publication writes it. Every read, listing, launch, and mutation path
resolves through the index, so an unpublished instance is absent from all of
them rather than being something each caller has to remember to check for.
Reconciliation reads directories instead of the index, so it gets a second
signal: a marker written into `.launcher/` at creation and cleared at
publication. A marked root is reported and left exactly where it is, never
indexed and never deleted. The marker is cleared before the row is inserted, so
the remaining crash window leaves a fully materialized instance that
reconciliation is right to adopt.

For servers, `.launcher/server.json` is the canonical entity and SQLite is a
query index plus recovery copy. New servers are fully built in a hidden sibling
root and published with one directory rename. Existing metadata wins during
reconciliation; corrupt or missing metadata leaves the SQLite recovery copy
visible but unusable for launch or mutation. Multiple roots claiming one server
ID are a blocking conflict rather than a selection opportunity (ADR 0014).

Clients and servers follow the same rule for an indexed host whose root is
present: canonical metadata replaces a disagreeing index row, which is how a
metadata write that landed before a failed index write is repaired. Two cases
keep the index instead. An edit made while the root was missing could only be
written to the index, so a row that carries the missing-root warning and is
newer than canonical metadata is published to the root when it returns. And a
root whose snapshot restore is unresolved (recovery failed, the host's claim was
held by another process, or the incomplete marker is still present) holds the
snapshot's copy of the metadata, which is never adopted or mirrored into the
index. Canonical metadata whose storage class contradicts where the root stands
is reported as unhealthy instead of written, because the next pass would
otherwise forget the record. A server or persistent client directory the index
has lost gets the same treatment before it is indexed: a root whose claim another
process holds is skipped, its restore is recovered under the host's claim, and a
root that is still unresolved is reported and left unindexed. A client root the
index already points at is never reported as an unfinished directory, because
the pass over the index has reconciled it. Only an unindexed root, or a copy that
carries an indexed client's id, is reported as one.

Reconciliation takes a host's claim before it reads the record, so it never acts
on a record a finishing move has just changed, and a host found at its
persistent root after an interrupted promotion gets the same restore recovery,
metadata check, and interrupted-state report as one that never moved.

## Instance organization

Favorites, groups, icons and an instance's case (its reproduction steps, note
and how often the bug was seen again) are presentation state (ADR 0048). They live in
`organization.json` in the data directory, beside the `icons/` store, and not in
`instance.json` or the index, so no snapshot restore, promotion, storage move or
reconciliation can roll them back and no diagnostic bundle carries them. The
file is versioned on its own, additive, written compactly and changed under a
file lock. Each change first keeps the file as it was in
`organization.old.json`. A file that cannot be used is moved aside, never
overwritten, and that copy takes its place; the launcher starts with an empty
organization only when the copy cannot be used either.

`ephervex-storage` owns the file and the case bounds, and core owns the
services, icon handling, and the host-existence check. Setting a favorite, a group or an icon only reads
the registry to check the host exists. It takes no host claim and does not touch
`updated_at`, so it works while a host is running, restoring or moving. Entries
for hosts that no longer exist are dropped by the next change, but only when the
index could be listed.

An icon starts as an untrusted local PNG or JPEG file. It is size-limited before
it is read, decoded within dimension and pixel bounds of its own, scaled
to at most 256 pixels, re-encoded as PNG and stored under the hash of its bytes.
The organization file keeps that hash. A host with no icon, or one whose file is
missing or will not load, draws its loader symbol.

A case is text the user typed, so its bounds are enforced where it is stored and
again where the file is read: at most 100 steps of 300 characters and a note of
8000 characters, control characters dropped, repeated step ids collapsed. A
refused entry names the limit and keeps what the user typed in the field. An
instance whose case is emptied leaves no entry, and the entry of a deleted
instance is dropped with the other stale entries. The Case surface is offered
by instances after Overview and by no server.

Searching, filtering and ordering are pure functions over a small facts record
per instance, in core. The desktop list, the split workspace's host picker and
`ephervex instances list` all use them. The host list keeps its filters as
positions in option lists it writes, and its one search box narrows instances
and servers together. A card is marked open by the pane that shows its host, not
selected: there is no selection to move, so a re-sort or a filter never changes
what is open. The workspace and its picker are handed every host, whatever the
list's filters hide.

## Mutation and interruption recovery

State-changing operations use a publication boundary or leave durable evidence
that startup reconciliation can report. They do not infer success from a
free-space estimate. A write that reaches `ENOSPC` is classified as storage
exhaustion with an actionable error.

| Operation | Publication boundary | Interruption state and recovery |
|---|---|---|
| Configuration and launcher-owned JSON metadata | A sibling file is flushed, renamed over the destination, then the parent directory is flushed. | The previous file remains authoritative until rename. A temporary sibling is never read as state. |
| Client creation and pack import | The incomplete marker is cleared, then canonical metadata and the index make the host visible. | A marked, unpublished root is reported and left untouched for manual review. |
| Server installation | A fully built hidden sibling root is renamed into its final location before it is indexed. | An unpublished or incomplete root is not launched as a server. Reconciliation reports rather than guesses when canonical state is missing or conflicting. |
| Instance duplication | The complete destination is published by rename, followed by the recoverable index update. | Incomplete destinations are reported. |
| Storage promotion | One rename when both roots share a filesystem. Otherwise the tree is copied and flushed into a hidden staging sibling, renamed into place, then indexed, and only then is the source removed. | The destination only ever holds a complete host. A retry replaces the staging directory an interrupted copy left, refuses while another move or a snapshot restore of the same host runs, and refuses a host with an unrecovered snapshot restore. Reconciliation never adopts a staging directory. It removes one that holds only empty directories when it can take the host's claim, and reports any other unless a running move still holds the host. If a promoted root moved before its index update, reconciliation follows the canonical files instead of deleting the record and then reconciles them like any other present host. |
| Downloads and shared artifacts | Bytes are staged, verified against the strongest supplied hash, then renamed into the shared store. | Partial or mismatching bytes are never published as cache entries. A retry starts from verified state. |
| Managed mod install, update, and removal | Old jars move to `.launcher/retired/`; new jars land; the retained recipe is atomically published. | Pre-publication failure removes new jars, including a jar whose copy failed partway, and restores retired jars. Any failed compensation is returned as a typed recovery issue and persists `InterruptedMutation` attention. Post-publication cleanup failures are also reported. |
| Dependency-aware enable, disable, and delete | One planned batch applies ordered file changes using the same recorded dependency graph. | Failure rolls back the batch. Any launcher-owned staging or retired content left behind is reported on the next reconciliation. |
| Verification repair | Replacement bytes are verified before they replace a managed file. | A failed repair keeps or restores the prior file; leftover transaction state remains visible for reconciliation. |
| Diagnostic fix | Only the changes its preview listed are applied, each on its own: a mod rename, one runtime-settings update, or a verification repair. | Each change is reported as applied or not, so a partial fix is visible. The host is diagnosed again rather than assumed fixed. |
| Snapshot restore | A durable journal names only fixed host parts. Each live part moves into the restore transaction before its staged replacement is renamed into place. | Failure rolls every published part back. The restore holds the host's claim, shared with storage moves, until it ends. On restart, reconciliation recognizes the versioned journal and restores the complete pre-restore state, but only for a host whose claim it can take, so a restore another launcher is still running is never rolled back (a filesystem with no file locking cannot show that across processes). Unknown or ambiguous staging is left untouched and receives host attention. |
| Mod isolation round | The versioned session records the next exact configuration before the dependency-aware batch applies it. | Resume reapplies the intended configuration idempotently. Cancel restores the pre-isolation snapshot of the host and of each linked server the session kept in step, recording each server as restored so a retry never restores it twice; finish retains the snapshots and leaves the smallest tested configuration enabled. |
| Diagnostic bundle export | A caller-selected set is written to the requested local archive. | Failure is reported against the output path. Source logs are never changed or scrubbed. |
| Launch and server process control | A durable owner record and kernel-visible process identity establish control. | Stale ownership evidence is distinguished from a live process. A server orphan is reported and never adopted or signaled. A server or client game started detached is supervised by a runner process that outlives the starter, so the starter ending produces no orphan. A client game that outlived its launcher keeps its instance locked and is reported as orphaned; only the validated force stop signals it. |

Non-empty `.launcher/retired/` or `.launcher/staging/` directories are always
suspicious after restart. Reconciliation adds host attention and leaves every
entry in place. A later operation must not silently erase that evidence.

## Local safety snapshots

Clients and local servers expose the same snapshot service through core. A
snapshot captures the complete game directory, retained source state, the
copies of mods the user put aside, and canonical host metadata under
`.launcher/snapshots/`. It prefers reflinks,
falls back to independent byte copies, preserves symlinks, and never uses hard
links for mutable Minecraft data. Snapshot history and transaction state are
not captured. See ADR 0035.

The CLI exposes create, list, restore, rename, and delete as scriptable commands
with structured output. Destructive commands require explicit confirmation.
The desktop exposes the same operations on both client and server workspaces,
including actual apparent size, copy method, origin, and mod counts. Creation
and restoration run through the shared cancellable operation infrastructure.
Retention is always user-managed. The host deletion dialog includes the number
of retained snapshots that deleting its files also removes.

## Host workspaces

The desktop represents an installed client or local server with one reusable
host workspace. The workspace owns the host header, running status, launch or
process actions, data-driven surface navigation, and a small persistent area
for a long-running host workflow. Overview, Case, Mods, Packs, Isolation, Settings, Snapshots, Logs, and
Diagnostics remain independent surfaces beneath that boundary; server-only
surfaces (Console and Properties) are entries in the server's surface model rather than a separate
container. Adding another host tool means adding a surface entry and its body,
not another host header or navigation structure. More than one host workspace
can therefore be composed by a parent without teaching its surfaces about that
parent.

A host's page is a framed plate like Home. Its header band runs edge to edge in
the page color and holds the host's kind and state, its name, the actions it
offers, and a strip of chips for its Minecraft version, loader, mod count,
storage class, and linked server. The surface tabs sit below the band. Each
pane of a split is the same plate in a smaller frame with a compact header. The
page area never scrolls: the window's minimum size keeps every pane at or above
its minimum size, so the plates' hard shadows fall into the gaps and the page
margin. The surface tabs, a pane's host button, the More button, and the host
picker are Tab stops with the shared focus ring and Enter or Space activation;
the More list takes focus when it opens and is walked with the arrow keys.

A server's Mods surface carries the same catalog browser as a client's, and it
is absent for a Vanilla server and for one whose base installation is not
complete. A result whose server side the catalog never stated is marked with a
"?" and a hover and accessible label saying so. "Show incompatible mods" lists
client-only mods marked "Client only" with Install disabled and the reason
stated. Installing opens a confirmation when a mod, or one it needs, has an
unstated server side or is a client-only required dependency, and otherwise
installs at once; a running server's confirmation says the change applies at its
next start. Diagnostics offers the same install, through the same confirmation,
for a proven-missing dependency a server does not record. When the catalog
declares that dependency does not run on a server, Diagnostics does not offer
the install: it reports the mods that require it as probably client-only and
offers a previewed fix that turns them off, together with the loading mods that
need them. A server's mod opens
the same manager a client's does, for changing its version or removing it. On a
server made here, or on one from a pack whose Settings tab allows independent
mod changes, the bin removes the mod instead of putting its jar aside.

### Split workspace

The workspace can be split into two to four panes, each showing one host and
one of its surfaces. The layout is a typed model in the GUI crate whose only
values are a single pane and the 1:1, 2:1, 1:2, and 2:2 shapes: two equal
columns, each holding one pane or two equal stacked panes. A single pane offers
Split beside; a full-height pane of a split offers a pane below it; every pane
of a split can be closed, and closing settles on the next smaller shape in
reading order, down to the single pane. A new pane shows the same host's
Overview. Each pane of a split carries a compact header: the host, its state,
its Restart and primary action on one row, and the surface tabs, the host's
folder, and the layout controls on the next. A pane too narrow for the host and
its actions on one row moves the actions to a row of their own under the host.
The host opens a picker of cards like the list's own:
every client, with its linked servers on its card, and the servers the host
list shows, running hosts first. Clients rank by what runs on their card: the
client and a linked server, the client alone, a linked server alone, nothing. Surface tabs that do not fit wait under More,
and the selected surface always keeps a tab. A workflow's banner is left to the
pane showing the workflow's own surface, so a round shown in Isolation is not
repeated above the host's other panes. A pane's accessible label names its
position, host, and surface, so two panes on one host are never announced
alike. The split has one Back, above the panes, which leaves for Home. A single pane
has no Back unless it was followed from a client, in which case Back returns to
that client. The workspace is not persisted: opening a host from the list
replaces the layout with a single pane.

The layout owns composition only (see ADR 0039). The controller renders one
host view per shown host and one row per pane pointing at it, and every feature
(snapshots, runtime settings, server properties, mod lists and catalog
searches, isolation, Diagnostics and bundles, workflow status) writes by host,
so every pane on a host reads the same state. A host's lifecycle state is drawn
in the same tone wherever it is shown: changing or needing a look, running,
failed, or settled. What a single pane is looking at
stays with the pane: each Logs or Console pane has its own log viewer, and the
worker reads each log for as long as a pane shows it. Panes on the same log
share one reader: the first pane asks the worker to open it, a pane that joins
takes the index it already built, and the reader closes when the last pane
leaves. A search is a second reader of the same log, shared the same way.
Readers report an index of the log (ADR 0016), and each viewer reads the rows
it draws from disk through it. Every request for a reader carries a generation that
its updates return, so an update from a reader that was replaced or closed is
dropped. Following decides only where a pane scrolls to: new records are drawn
either way, and a pane that is not following counts the ones below its position.
The single-flight guards (the isolation change, the diagnosis or fix, a host's
restart, the host-change claim) stay in the controller and the worker,
so two panes on one host cannot start the same work twice. A pane whose host is
deleted stays in place, says so, and can be pointed at another host or closed.

Panes are framed and clipped. Below `Theme.workspace-pane-min-width` and
`Theme.workspace-pane-min-height` the pane area scrolls instead of letting panes
shrink or overlap. Surfaces laid out for the full-width workspace can be wider
than a pane at the smallest window size; they scroll or clip inside their pane.

The workspace does not interpret isolation state. The controller supplies a
workflow identifier, status copy, and action rows, and routes those actions to
the owning feature. Isolation currently uses that extension point for its
current round, common answers, undo, finish, and detailed-view navigation. The
same boundary can carry another durable developer workflow without moving its
state into the visual container.

One host-change state says which host a change is rewriting and what it is
doing. An isolation change and a diagnostic fix both claim it, so the workspace
header, the Isolation answers, and Diagnostics read one answer, and each refuses
to start while the other holds it. The worker keeps the matching guard: while an
isolation start or cancel, a diagnostic fix, or a snapshot capture or restore
rewrites a host, launching or starting it and starting another of those changes on it are
refused with a message naming the change in progress.

### Local server tooling

The server Overview opens the actual game directory containing
`server.properties`. Its folder shortcuts use core's existing folder resolver
for mod configuration, Minecraft logs, crash reports, mods, and the server root
containing Ephervex metadata. The stdout/stderr Ephervex captured has its own
core folder action because it lives in the shared state directory. Missing logs
and crash reports are reported as unavailable; opening them does not create
empty directories. Arbitrary file editing stays in the user's desktop tools.
The Properties shortcut opens the existing structured server settings.

A running server's Overview also shows live statistics: its tick rate over time,
the players online, and its operators. `ephervex-server` reads the first two from
the latest run's captured console output, so they hold whichever process runs the
server, and `ephervex-core` exposes them as `server_statistics`. Only the `list`
report (the current form and the one before 1.13), the join and leave notices,
the Forge and NeoForge `tps` overall reports (each loader's own wording, with
either a point or a comma as the decimal separator), and the vanilla `tick query`
report (1.20.3 and later) are recognized. A server version without a tick command
shows no tick rate, with a one-line explanation, and a stopped server shows none
of the console values. Every value is checked and bounded before it is kept, and
a line that is not exactly a known report is ignored, so chat or a mod's output
cannot pose as one. While an Overview is shown, the interface rereads the capture
every few seconds and asks the running server to report (`list` and the version's
tick command) about every thirty seconds, or at once through Refresh. The answers
appear in the console and the server's own log. Operators are listed from
`ops.json`, which is only read, with a size bound. They change through the `op`
and `deop` console commands, so the file is never rewritten while the server runs.

The workspace header shows a server's address and port beside its name and
state. Gameplay properties can be saved while the
server runs under Ephervex; they are written at once, kept until the next
process starts, and written again by the supervisor just before it spawns one,
so a running server that writes its own copy back cannot lose them (ADR 0050).
Saving never restarts the server. Until a new process has read them, the
header, Overview, and Properties show Restart required. Network settings stay
editable only while the server is stopped.

The Properties form edits the keys of a typed catalog in `ephervex-server`
(`property_catalog.rs`): each key's group, value kind, accepted range or
choices, and vanilla default. Core refuses a value a catalog key does not
accept, from the form and the CLI alike. Keys outside the catalog, including
remote administration such as RCON and query, are never interpreted and keep
what the file holds. A server writes every key its release knows on its first
start, so once a server has run the form lists only the keys its file holds;
before that it lists the whole catalog. A key the file does not hold shows the
value the server falls back to and is written only once the user sets it. A
choice is written as its position, which every release reads, while servers
before Minecraft 1.14 replace a name with their own default; a choice the file
already stores as a name stays a name.

Settings has a Server defaults page with the same controls, for defaults: a
sparse set of catalog values written into a new server's `server.properties`
for every key it does not already hold, at creation or first installation.
Existing servers and values a pack's server files set are left alone (ADR
0051).

The controller keeps pending starts, stops, console submissions, and observed
run failures by server ID, alongside the existing host restart state. All views
of a server share those guards and status. Snapshot values remain the baseline
for runtime ownership, and completion releases controls even when setup or a
control request fails. Failed status describes a run observed by this desktop
session; captured output and Minecraft crash reports remain available after
reopening Ephervex. Starting and Running describe process preparation and a
spawned Java child, respectively, not whether Minecraft accepts connections.
A start refused before any process exists because Minecraft EULA consent is
missing is not a failed run: the server keeps its previous state, no diagnosis
runs, and the notice offers the EULA review instead of Diagnostics. Diagnostics
reports missing consent for every server.

Console uses the existing supervisor control channel (ADR 0014). Only a
confirmed write of a single nonempty command reports delivery. Stopping and
restarting reject input, and a failed or timed-out stdin write disables further
input for that child without abandoning process supervision or output capture.
When input is unavailable, Console says whether the server is not running, still
starting, or a process Ephervex does not supervise.
The same classified failure feeds the existing quick Diagnostics path. Control
completion and final run completion can arrive in either order; only a genuine
failure triggers diagnosis. A run the user did not stop, kill, or restart fails
when its last child exits with a nonzero code or a signal, or exits cleanly
before logging vanilla's `Done (...)! For help, type "help"` line: Minecraft's
server catches a startup exception, logs it, and exits with code 0.
Results for an earlier failed run are ignored after
a new start. The server observer reports final completion separately from each
child exit, so a linked run releases its server guard independently of the
client and normal restarts do not produce failure notices.

A new child gets a new input channel. Stop, kill, and console requests run off
the GUI worker loop so another host can still be used while a server responds.
Confirmed delivery clears the submitting pane's command field; a refused or
failed send keeps it for correction. Feedback names the target server. Sending a command does not insert a synthetic log line.

Logs distinguishes launcher-captured output from files written by Minecraft.
Its folder action follows that distinction, and Overview offers direct paths
to Console and crash reports. The notice for a server's newest crash report
leads to that report, the log, and Diagnostics, unless the failed-run notice
above it already offers them. These shortcuts reuse the existing pane log
viewers and source ownership; they do not add another subscription or change
workspace composition (ADR 0039).

### Restart

A restart stops a running host, waits until that exact host is observed
stopped, and starts it once. It is never a delayed second click, and a stopped
host is started with Start or Launch, not Restart.

A local server restarts inside its own supervisor: the supervisor sends
`stop`, waits for the Java child to exit, and spawns the same command again,
reporting the move from stopping to starting as it happens. A stop or kill that
arrives while a restart waits ends it with the server stopped, a restart cannot
turn a stop already asked for into a start, and a second restart joins the
first. When the replacement cannot be spawned the server is left stopped, not
looking like one that needs recovery, and the restart reports that its start
failed.

A client restart reuses the ordinary launch path. Only an exclusive launch this
run of the desktop started can be restarted, because only for those is the
launch request known: it is kept in memory for as long as the launch runs and
holds an account reference, never a credential. A client started by another
Ephervex process or alongside another launch is not offered a restart. A
client started by Launch & Connect, including a pair start, becomes
restartable once its server is ready, and its launch request also records the
server it joined. The restart stops the game the way its Stop does, waits for
that launch to return and for nothing to hold the instance, then launches it
again as the same account, joining the same server when it did; if the game
is not seen to stop within a bound, nothing is started. Restart starts only
the client, so it never starts or restarts that server. The replacement counts as started only once the instance's
lock records its game, with the start time that proves the process, and that
game is still the one recorded a few seconds later. A JVM that prints an error
and exits, or exits before it is recorded, is a failed start, whatever it
printed. Stopping a client kills its game: Minecraft offers no request to quit
from outside the game.

Both claim the host-change state for their whole duration, so isolation,
repair, snapshots, launching, and a second restart wait for them, and they are
not cancelable once accepted. Their stages are carried on the host's own row,
so every view of the host shows the same restart. A failure after the stop
leaves the host stopped and is reported as a failed start.

## Dependency-aware mod isolation

Isolation planning uses the required-dependency graph of mod toggles with the
requirements each jar declares added to it (`crates/pack/src/mod_requirements.rs`
reads them, `crates/core/src/jar_requirements.rs` maps each required mod id to
one jar and caches what it read while a jar is unchanged). The catalog-based
relation views keep catalog relations only.
Every enabled mod outside the pinned closure is a candidate, carrying its
complete required closure, including mods that another candidate requires; a
required edge constrains which configurations are valid, not which mods can be
suspects. Shared libraries remain enabled whenever any selected candidate needs
them. Pinned mods carry their own transitive closure. Only a required cycle is
merged, under one deterministic representative.
Missing jars and incomplete dependency knowledge are shown before starting.
Either condition requires an explicit acknowledgement before the desktop can
continue, and the acknowledgement is retained in the session. A setup that has
not started carries a fingerprint of the plan it shows. Every refresh of a
host's mods reports the fingerprint of the plan the host would get now, and a
different one retires the setup; an unchanged host keeps it.
A required project with an enabled and a disabled jar resolves to the enabled
one. Starting is refused, before the safety snapshot, when a disabled jar the
session would turn on, pinned or reached by a closure, declares the mod id of
another jar it would load beside it, with the same check installs use. Two
jars the host already loaded together are left as they were.

An active session is a compact version-2 document at
`<host>/.launcher/isolation.json`. It records the pre-isolation snapshot, the
complete plan and search state, every answered round, and the exact intended
current configuration. The document is published atomically before the mod
batch, so reopening the application can show the persistent workflow state and
resume can repair an interrupted application by applying the same batch again.
The desktop reconciles the host with the session whenever it reads one: a
matching host is left alone, a differing one is reapplied through resume, and a
running host or a failed reapplication blocks round answers until a retry
succeeds. Core refuses an answer while the host lacks the round's mods.

The deterministic search tests subsets and then complements, both closed
under required dependencies: a subset also enables the suspects its group
requires, and a complement also removes every suspect requiring a removed one.
Reproduction narrows the suspects to every candidate the round enabled, not
only the ones its group selected, so testing a mod never counts as having
tested its dependencies. A configuration that would enable no candidate, every
suspect, or only files an earlier non-reproducing round enabled is skipped as
not reproducing. No reduction grows granularity until removing each remaining
candidate, with its dependents, has been tested. Each history entry retains its pre-answer
state so undo restores the precise prior round. A non-reproducing superset of a
known reproducing configuration is recorded as a contradiction instead of
silently advancing.

Start and round mutations refuse while the selected client or server is
running, but a waiting session holds no launch lock. A client session reports
its linked servers without changing them. Missing dependencies and unrecorded
knowledge require separate explicit reduced-confidence acknowledgements, and so
do mods whose requirements cannot be known: a jar that declares nothing the
loader reads and has no catalog relations, or one requiring a mod id no jar
provides. While a round waits, a candidate can be enabled for that round only or
pinned for the rest of the session, and a round can be answered as not testable,
which narrows nothing and makes the result reduced-confidence.

Finish leaves the smallest tested configuration enabled, removes the session
marker, and retains the dated safety snapshot. Its result names the remaining
candidates that no other remaining candidate requires, and keeps them separate
from the candidates and files they require, from pinned roots, and from the
files pinned roots require, neither of which was ever tested for removal. Cancel restores the snapshot through the
ordinary snapshot service and removes the marker. See
[ADR 0036](adr/0036-mod-isolation-applies-recoverable-dependency-closed-rounds.md)
and the [mod isolation guide](mod-isolation.md).

## Reusable artifact cache budget

The cache under the XDG cache root is a disposable optimization, never a source
of truth. Removing an entry costs a re-download and nothing else, because every
installed workspace owns its own files: pack files and mods are copied into the
instance or server, a managed runtime is unpacked into the data root, and a
loader installer has already run by the time its jar is cacheable.

That is what makes a byte budget expressible, and it also bounds what the budget
governs. Only the two stores addressed purely by verified content hash are in
scope: `downloads/` and `installer-cache/`. Every other store under the cache
root is excluded, for reasons of ownership rather than size - `libraries/` is
what a retained server's own `libraries` link resolves through, `assets/` is the
directory a running game is handed, `natives/` is unpacked rather than
downloaded, `metadata/` holds provider documents and their freshness envelopes,
and `artwork/` holds entries no provider publishes a hash for. The provider
metadata cache has its own addressing and its own freshness policy and is not
governed by this limit.

Loader installs and server creation build in scratch directories: processor
workspaces under `installer-cache/work/`, loader staging beside a server's
`server/` directory, and hidden `.staging-` roots beside a new server. Each is claimed by an
exclusive `flock` on a sibling `.owner` marker, taken before the directory
exists and removed after it is gone. The kernel drops the lock when the holder
exits however it exits, so a directory whose marker is unlocked is abandoned
whatever pid namespace or host shared the directory. The next install, server
creation, cache clear, or limited-budget collection pass removes abandoned ones; a
directory with no marker has no provable owner and is never removed.

Unpacking a pre-1.19 natives jar writes each file to a hidden `.<name>.<pid>.<n>.part`
sibling in the shared natives directory and renames it into place. The sibling is claimed
the same way, so the next unpack removes one an interrupted launcher left behind and never
one another unpack is still writing. A sibling with no marker, as an older version
left, is removed only once it has gone a day unmodified.

The budget is a `u64` byte count or Unlimited, defaulting to 10 GiB. A settings
screen offers presets up to 100 GiB, a custom size in mebibytes, gibibytes, or
tebibytes, and Unlimited; the stored value is always bytes, so no unit choice
changes what the file means. A size that cannot be represented is refused with a
typed error and the previous budget stays in force. Existing configuration files
that predate the setting load with the default.

Collection is high/low-water rather than a single threshold: it starts only when
measured usage is strictly above the configured limit and then removes entries
until usage is at or below approximately four fifths of it, so a cache near its
budget does not evict after every download. Unlimited runs no collection at all,
while still supporting measurement and a manual clear.

Eviction order is oldest publication first, with the path as a deterministic
tie-break. This is not LRU and is not described as one: the cache is
content-addressed, so a hit opens a file and changes nothing about it, and
`atime` is unusable on desktops that mount with `relatime` or `noatime`. An
entry's modification time is when its bytes arrived, because publication is a
rename and a rename does not touch it.

A file hard-linked under several recognized cache names is one entry. Usage
counts it once, and evicting it removes every recognized name; its bytes count as
freed only when all of them are gone, so a name that cannot be removed leaves the
bytes in the reported usage.

A file the user supplied by hand because its provider refuses to serve it
(a distribution-restricted CurseForge file found by the download watcher) is the
one entry that cannot be fetched again. Adopting it records a marker under
`supplied-downloads/`, keyed by digest and written before the file is published.
Budget collection and a manual clear neither count nor remove a marked file, and
storage cleanup never counts it as unused: it offers the ones no host names as a
separate kind that is not selected by default, and removing one also removes its
marker. Files adopted before the marker
existed carry none and are treated like any other download.

The budget is soft in both directions that matter. A required artifact is
fetched, verified, and used whatever its size, even when it is larger than the
whole budget; and an operation holds a shared lease on the cache for as long as
it may still resolve, open, copy, or launch a reusable artifact path, so
collection cannot remove one out from under it. The lease is a kernel advisory
lock on a fixed launcher-owned file at the cache root, which makes it hold
between two Ephervex processes sharing one cache as well as between two tasks in
one. Collection and a manual clear take the same lock exclusively. A lease held
by this process refuses them at once. A holder this process does not know of is
waited for a short, bounded time, because a child process forked by another
thread keeps a just-released lock held until it execs; past that, a clear reports
a busy cache instead of hanging.

Maintenance is a housekeeping policy, not an installation precondition. It runs
after a cache-changing operation has released its lease and when the budget is
lowered. If it cannot run, or cannot remove a particular entry, the operation's
own result stands, the trouble is reported through the launcher's warning path,
and the cache stays over budget - leaving files behind is always preferable to
removing ones whose status is uncertain. A pass reports what it measured, what
it freed, and what it could not, so a partial clear is never presented as an
empty cache.

## Disk usage

Core measures what Ephervex's own roots hold: the persistent and temporary
instance and server roots, and the cache, data, state, config, and temporary
roots. Measuring reads the file system and changes nothing; reclaiming space
is the separate maintenance operations below.

Every figure is the apparent size of regular files, the length each reports.
It is the one number that is exact on every filesystem, and it overstates
physical use where data is shared or sparse: a copy-on-write snapshot shares
its unchanged bytes with its host, so the Snapshots figure is what the
snapshots would take as plain copies, not what they occupy. Attributing shared
extents would need filesystem-specific extent queries and would still depend on
which owner is asked first.

Each file is counted once. It belongs to one category by where it sits, the
most specific rule winning: inside a host, `.launcher/snapshots` is Snapshots,
`.launcher/retired`, `.launcher/staging`, and `restore-*` journals are Recovery,
`.launcher/put-aside` and the game directory's `mods` are Mods, and its `logs`
and `crash-reports` are Logs;
the rest of a host is its client or server. The cache root splits into the
download cache and shared game files, the data root into Java runtimes, icons,
and the rest, and the state root into logs and the index database. A file with
several hard links is counted the first time it is met, walking hosts first; a
symbolic link is never followed; and a root that sits inside another root is
measured once, as itself.

Each file also has one retention class: persistent, temporary (a temporary
host, under the operating system's temporary directory), regenerable (caches
and managed runtimes that can be fetched or derived again), or recovery. A
download the user supplied by hand, recognized by its marker under
`supplied-downloads/`, stays in the download cache category but is persistent,
because it cannot be fetched again; the marker directory is classified the same
way. Recovery state is never regenerable: it is what makes an interrupted change reversible
or reviewable. Both breakdowns sum to the total. Directories and files that
exist and cannot be read are counted and named, and their size is missing from
every figure; a file that disappears during the walk is simply not there.

A category's folders are the directories it has of its own. One spread through
every host, such as Mods, Snapshots, or Recovery, has none, and a frontend asks
core to open a folder by category and position rather than by path.

The desktop shows it on the Storage page of Settings rather than as a host
surface, because it
measures the launcher's roots, not one host. Opening the page measures nothing;
Measure runs the walk as an ordinary cancelable operation that reports how many
files it has counted. A result is a snapshot with the time it was taken, and
Measure again takes a new one rather than anything tracking later changes. The
page shows the total, a bar and a legend splitting it by retention class, and
every category with its size in words beside its bar, largest first.

### Storage maintenance

Below the measurement, the same page maintains the shared, regenerable stores
under the cache root (ADR 0053). Inspect lists each kind of entry (downloads,
installers, files downloaded by hand, asset objects and indexes, libraries,
unpacked natives) split into
what an installed client's game version names, what nothing names, and what is
kept anyway with the reason. Nothing is judged unused from age. A Forge or
NeoForge host keeps libraries and installers, and an unreadable version record
keeps everything.

Check Integrity compares entries named by their digest, and the files an
installed version's metadata lists, with those digests, and says what it could
not cover. Fetch Damaged Files Again re-downloads only the damaged or missing
files an installed version needs, through the ordinary download path, and
checks again afterwards. Review Cleanup shows the plan: kinds, counts, sizes,
why each is disposable, and what stays. Each kind can be deselected, except that the
files downloaded by hand start deselected (`ManagedStorageKind::is_opt_in`), and
the confirmation applies the plan narrowed to the selected kinds
(`CleanupPlan::restricted_to`). Only that confirmation applies it, under
the exclusive cache lock, deciding again from the references at that moment.
Instances, servers, mods, worlds, configuration, snapshots, and recovery state
are never part of it. After a cleanup or recovery the measurement above is
marked out of date.

## Dedicated-server data flow

```text
typed standalone selection or linked client
   │
   ├── exact Minecraft and loader metadata
   ├── Java requirement + loader compatibility rules
   ├── shared verified downloads and libraries
   ▼
hidden sibling root
   ├── server/ base installation
   ├── linked recipe files from shared verified downloads
   ├── retained common overrides, then server overrides
   ├── managed network properties
   ├── retained provider-neutral recipe state
   └── .launcher/server.json
              │ atomic directory rename
              ▼
        published server ──▶ SQLite query index
```

A server may instead be given a published server archive (ADR 0024), and then
none of the reconstruction below runs. The archive is extracted over the
installed loader and the server's content is complete: nothing is resolved, no
side is planned, and no optional file is decided. Available to a standalone
server as well as a linked one. `libraries/`, the launch descriptor, `eula.txt`,
and `.launcher/` never come from the archive -- `libraries` is a link into the
shared store, and extraction containment is lexical, so an entry there would be
written into storage every instance shares. A single wrapping directory is
stripped only when the archive's shape is unambiguous. The server keeps an
ordinary recipe listing every installed jar with a digest the launcher
computed and no download address. Those jars are then identified by digest --
the linked client's retained recipe first, which costs no request, then
CurseForge by its own file fingerprint, then Modrinth by SHA-1 -- and a file
nothing recognizes keeps its digest and no provider. The answer that identifies
a jar also records what that exact file declares (ADR 0034): a catalog match
records its relations, a client record's relations are copied as they stand,
and a jar nothing answered for stays unasked. No catalog failure can fail the
installation.

A linked server reads the client's retained recipe and retained override
layers. It never scans or copies the mutable client game directory, so manually
added jars and local debugging changes remain unmanaged. Required content is
included, unsupported content is excluded, and optional content follows the
recorded choice. Entries with undeclared server applicability require explicit
confirmation for the current creation and otherwise become actionable server
attention reasons. The original pack archive is not consulted. The server's own
recipe still records the excluded content, and every reading of it keeps to
the server's side. The server's mod list and verification and repair leave out
what the server does not install. Dependency checks treat only content
unsupported on the server as absent on purpose, never a requirement to
satisfy; a deselected optional entry that an installed mod requires is still
reported missing.

Base installation, recipe files, overrides, managed network properties, source
retention, and canonical metadata all land in the same hidden sibling root.
The final rename remains the sole publication point; failure at any earlier
step removes the staged root and cannot leave an indexed complete server.

Runtime Java precedence is operation-specific path, server override, global
preferred path, then compatible discovered or managed runtime. Minimum memory,
maximum memory, and extra JVM arguments resolve independently from per-server
overrides over global defaults. The layered heap range must be positive with
the minimum no greater than the maximum: saving an override that cannot form a
valid range is refused, and planning checks again because the global settings
can change afterward. Compatibility is checked during installation
and every start, including the legacy Forge Java 8 update ceiling. A runtime
built for another processor architecture than the host, or one that did not
report its architecture, is refused for both automatic selection and a pinned
path.

A start first merges canonical typed network settings and validates global EULA
consent. Only then may it atomically merge `eula=true`. The foreground
supervisor owns the Java child's stdin and both output pipes, the runtime lock,
and a mode-0600 Unix socket in a short, mode-0700 per-user runtime directory.
The runtime record's generation selects the socket without embedding the
potentially long server root in its path. Stop is graceful and never
escalates; kill is explicit and available only through the owner channel.
Linux boot ID, PID, and start ticks identify a process; the recorded
executable is informational, so a replaced or exec'd binary never counts as an
exit. They distinguish a controlled process, an orphan, an unverifiable
process, and proven-stale state. An orphan is reported but never adopted or
signaled. The runtime lock is an exclusive `flock`, so a leftover lock file no
process holds does not block a start, and starts racing for one cannot both
take it. The record is marked while a child is being started, and each child
carries the run's generation in its environment. A supervisor that dies before
the child is recorded is resolved by looking for live processes with that tag: one
is reported as an orphan, and a machine restart proves it stale. Finding none on
two looks a short time apart is treated as stale too, assuming the start reaches
the Java image within that interval and the child keeps the tag. A candidate whose
environment cannot be read keeps the state unknown-running.

A server can be started detached, which hosts its supervisor in a runner: the
same executable run again with an internal argument, in a session of its own.
The starting process prepares the command and hands it to the runner on standard
input, then receives the supervisor's events as JSON lines on the runner's
standard output. The starter's claim on the server is released when the runner
reports that it owns the runtime lock. When the starter exits, the runner stops
writing to the closed pipe and the server keeps running under the same lock,
socket, evidence, and capture as any supervised server, so any later process
classifies it as controlled. A runner receiving SIGTERM, SIGINT, or SIGHUP
stops its server gracefully, and a second request kills it. The desktop
application starts every server detached (ADR 0054).

Launcher capture is separate from Minecraft's own `server/logs/` and
`server/crash-reports/`. Rotated JSON Lines segments hold the combined output,
and frontends read the latest run from them whole (ADR 0014). Retention and write
failures are observable events; pipe draining continues when durable capture
is unavailable. Deleting a host's files removes its captures, and so does
dropping the record of a temporary host whose files the OS cleared. Forgetting a
host while keeping its files keeps its captures.

## Linked pairs

A client is paired with one of its linked servers (ADR 0040): its first linked
server by default, however it was created, or another one the user chose. A
choice, or an unpairing, is launcher workflow state in `config.toml`, keyed by
the client. Core resolves pairs against the registry on every read, so a
deleted client or server, or a server that is no longer linked, is never a
pair; a chosen server that disappears falls back to the first linked server.
Unpairing leaves the link, and the mod sync and Launch & Connect built on it,
untouched, and keeps the client unpaired while the server it declined stays
its first.

Either side's Overview names its counterpart and pairs, unpairs, and shows it
beside, and every pane showing a paired host carries a badge beside its state
that names the counterpart's own state, restarts included, whichever surface is
shown. Show beside reveals the counterpart through the layout model rather than by
arranging panes itself:

- a pane that already shows the counterpart is reused and nothing changes;
- otherwise one pane is added in the smallest step the shapes allow: a single
  pane becomes 1:1, 1:1 gains a pane below whichever column the asking pane is
  not in, 2:1 fills its right column, and 1:2 fills its left one;
- every existing pane keeps its host, surface, column, and row; and
- a 2:2 layout has no room and is left as it is, with a message instead.

Launch & Connect shows both sides the same way as it starts them: the
workspace opens on the client when it is closed, and whichever side is missing
is added beside the other where there is room, a server on its Console.

The pair belongs to the hosts, not to panes, so closing or retargeting a pane,
leaving the workspace, and coming back never change it.

A pair can start together when its Start together option is on (off by
default). Launch or Start on either side then asks core what
a fresh start means: with the client stopped it is one Launch & Connect run
(the server is started or reused, and the client launches once the server
accepts connections), and with the client already running only the server
starts. Either way both sides are put on screen as Launch & Connect puts
them. Nothing listens for a host having started in order to start another,
so neither side's start can lead back to the other's. The controller holds one
pair start per pair, keyed by an operation number, refuses a second Launch or
Start of either side and a Restart until it settles, and stamps "starting the
pair" on both hosts' rows so every pane agrees. The worker settles it exactly
once through a drop guard: when the client is running, or when the run fails,
is refused, or is canceled. A failure names the side that failed, from whether
the server became ready, and leaves a server that started running. Restart
never consults the pair: restarting a client that came up with its pair
relaunches only the client, joining the same server.

## Linked client direct-connect flow

```text
client ID + server ID
   │ exact canonical relationship and target validation
   ├── stopped server ──▶ existing start service ──▶ foreground supervisor
   └── controlled server ─────────────────────────▶ reuse
                                      │
                         bounded TCP readiness
                                      │
                                      ▼
                         existing client launch service
                                      │
                    Quick Play or legacy game arguments
```

Core derives a client destination from typed server network settings rather
than from frontend assumptions or by rewriting `server.properties`. Localhost
and IPv4 wildcard binds use `127.0.0.1`; an IPv6 wildcard uses `::1`; a
specific custom bind remains exact. The configured nonzero port is preserved.

Only a controlled server is reusable. A stopped or proven-stale server goes
through the ordinary start service and its EULA, Java, persistence, capture,
and process-ownership rules. Readiness is a successful TCP connection within a
bounded deadline, counted only while the server's recorded Java process itself
holds every listening socket the connection can reach. Core also observes
supervisor exit or loss of a controlled runtime while it waits. Once ready,
the ordinary client launch pipeline supplies account identity, Java, exact
loader metadata, artifacts, locking, and process capture. Client failure or
exit sends no server stop action (ADR 0015).

## Minecraft settings compatibility

Global Minecraft preferences are normalized values, never a copied
`options.txt`. Turning one into a line of a particular release's file needs
proof of what that release stores, which is generated rather than written
(ADR 0017).

Two generated documents answer two different questions. The bundled product
catalog (`crates/options/data/minecraft-preferences.json`) says which settings
this build exposes and what product shape each has; it is application-owned and
has no remote form. The compatibility dataset says how one exact release
persists a canonical setting; it is bundled and may also arrive from the remote
feed. A compatibility update can extend an already-shipped preference to a new
Minecraft release, and can never make a new preference exist.

A configured preference is a stable id and one typed value. Configuration is
sparse: an absent id means Ephervex has no opinion about that setting, which is
different from managing it to a value that happens to match. Ids written by a
newer build are carried through a load and save cycle untouched and are never
presented or applied. Global preferences are defaults for instances created or
imported from here on; changing one never revisits an instance that exists, and
duplication keeps the copied instance's own file.

```text
official client JAR
   │ tools/minecraft-options/update.py, static analysis, never executed
   ▼
stable setting registry + current canonical ids + schema families + release mapping
   ├── committed at crates/options/data/minecraft-options.json, compiled in
   └── served by the documentation site as the remote options feed
              │ validated whole, then cached atomically
              ▼
   valid newer cached feed ──▶ else bundled baseline
              │
              ▼
   canonical preference + release (or the nearest earlier release the dataset names)
      ├── authoritative representation ──▶ written
      ├── unsupported ─────────────────────▶ skipped, reported
      └── unknown ─────────────────────────▶ skipped, reported
```

Releases share a schema family only when their extracted representations are
identical; a version number never establishes equivalence between two releases
the dataset names. A release it does not name yet is resolved through the
nearest earlier release it does name, ordered by Minecraft release identifier:
consecutive releases almost always store options identically, and a mismatch is
low-impact because the game ignores or resets a line it does not understand.
Every answer then comes from the borrowed release, including its value domains
and its proven absences. The borrowing is never silent: the application report
carries `borrowed_from` beside `schema`, the CLI prints a note and includes the
field in its JSON, the Minecraft defaults screen shows "Assumed from <release>"
instead of "Supported", and the log names both releases. A release older than
every dataset entry, or an identifier that is not a release such as a snapshot
or release candidate, borrows nothing and is unknown for every setting. Once the
dataset names a release, the borrowed data is no longer used, whether the
dataset is the bundled baseline or the remote feed. Values outside the resolved
release's proven domain are skipped and reported rather than clamped, and unknown
and mod-added lines always survive an edit.

A borrowed release's file is stamped with the borrowed release's data version.
The file is in that release's format, so the game runs only the options fixers
after that version. Without a marker it would run every fixer since version 0
over a file already in a current format, and those reject the key names
Ephervex writes. The new release's own data version comes from its client JAR
and is not available at creation. An existing file keeps its own marker.

A scheduled workflow keeps the dataset current: it analyzes every Mojang release
newer than the dataset's newest entry through the same hash-verified path as a
manual update and opens a pull request when the dataset changes. Merging it
publishes the feed.

The window size is also written where the loader reads it. Forge from 1.20.1
and every NeoForge release, including the 26.x line through 26.4, open their own loading window before Minecraft, at
the `earlyWindowWidth` and `earlyWindowHeight` named in `config/fml.toml`, and
the game takes that window over without consulting `options.txt`. When the size
was written to `options.txt` and the loader has such a window, the same size is
set in `fml.toml`: a missing file is created with just those two keys, and an
existing file keeps every other key and comment. A file that is not valid TOML
is left as it was and reported in the log.

Settings outside the catalog can still be put into a new instance as raw
`options.txt` lines kept in the configuration beside the preferences. They are
applied after every managed preference and after the startup preset line, so
they win over both: a line whose key exists replaces it, any other line is
appended. They are never checked against a release's settings or codecs, so
their meaning is the user's responsibility. Only the file format is enforced: a
line needs a non-empty key and a `:`, and may hold no control character. A line
that fails is reported on the Minecraft defaults screen and skipped when the
file is written, and the data-version marker is never taken from the text. Like
every other default, raw lines reach only instances created or imported
afterwards. A file created for a release the dataset does not name carries the
data version of the release whose data it borrows, and none when there is
nothing to borrow.

The set of languages a release offers is Mojang's data, resolved from that
release's own `pack.mcmeta` asset object and cached per release alongside the
version manifest. Without a catalog the managed language preference is not
applied rather than applied on an assumption. Instance creation and pack import
consult only an already-cached catalog; release/catalog browsing performs the
network refresh.

## Launch data flow

```text
CLI or GUI
   │
   ▼
ephervex-core::App
   ├── storage: instance, preferences, launch lock
   ├── auth: account session and player identity
   ├── loaders + minecraft: exact metadata and artifact plan
   ├── java: compatible local or managed runtime
   └── download: verified shared artifacts
               │
               ▼
        redacted launch command
               │
               ▼
       child process and log stream
```

The requested Minecraft and loader versions remain exact throughout this flow.
Missing metadata, unsupported loader combinations, unresolved placeholders, and
incompatible Java runtimes are failures; none causes a fallback to a nearby or
"latest" version.

Minecraft metadata shapes are preserved until the layer that understands them.
Legacy argument strings and modern argument arrays remain distinct. Rule-gated
libraries retain their rules. Forge and NeoForge child metadata must be merged
with the exact `inheritsFrom` parent before it is installable or launchable.
Installer profile and child metadata declarations that resolve to the same
library cache path must agree on both SHA-1 and size, even when their Maven
coordinates differ. Client installs also check the vanilla parent
libraries they store against the profile. Conflicts are refused before library
downloads and identify the library and the differing declarations.

`ephervex-storage` holds an instance launch lock for the full operation. The
lock records the launcher process and kernel start time to distinguish a live
owner from PID reuse, then records the game PID and start time after process
creation.

Starting a host and changing a stopped host are kept apart by the host's claim,
a lock file stored outside the host's tree. A change that needs the host stopped
(promotion, snapshot capture and restore, duplication, deletion, a loader
change, and settings or property writes) takes the claim first, checks that no
launch or server run holds the host, and keeps the claim until the change ends.
Server property writes are the one exception: they may also proceed while an
Ephervex supervisor runs the server, and wait for its restart (ADR 0050).
A client launch takes the claim only while it reads the instance record and
takes the launch lock. A server start takes it before it checks the runtime and
keeps it through start preparation until the supervisor owns the runtime lock.
After that point the launch lock or runtime lock keeps changes out. An operation
that finds the claim held is refused with a message to try again. A write that
only records a change to the host's record (a rename, an attention flag, the
launch time, a setting) takes the claim briefly as well, and is refused when the
host's files were moved after the record was read, so it never names a root a
move has left.

A launch can also be hosted by a runner (ADR 0054). The starter prepares the
launch and holds the lock, then hands the command to a runner on its standard
input; the runner takes the lock over in place, serves a mode-0600 control
socket recorded in the lock, starts the game in a process group of its own with
a run id in its environment, writes its output to a durable capture, and holds
the shared artifact-cache lease until the game is gone. A game counts as the
recorded one only with the recorded id, start time, and run id, and the socket
only when its peer is the recorded runner. Kill ends the game's whole process
group, and a graceful stop terminates it without escalating.
The runner records how the game ended, and the crash report it left, in the
instance's history once the lock is released, so a game that outlives its
starter is still accounted for and the starter never records the same end.

A launcher run that is not hosted can end while its game keeps running. The lock still holds the
instance while the recorded game is alive and still has its recorded start
time, so no second game can share its directory; the instance is shown as
orphaned rather than stopped. Nothing supervises such a game: its output and
process handle went with that run, so it is not restartable and its console is
not recovered. The force stop signals it only after proving it is that process,
and its lock stays until it has exited. A force stop never releases the lock of
a launcher run that is still alive, including one it just signaled: that run may
still be preparing a game, so the lock stays until the run has exited. A run is
signaled only when its recorded start time proves it is the process that took the
lock; a lock with no recorded start time, or one read while `/proc` is
unavailable, is kept and nothing is signaled. Recording
the game's id takes the same ownership guard and is refused when the lock file
no longer names that run, in which case the game is not left running. A recorded
id whose start time does not match, or that has no recorded start time, is not
believed, and a lock whose owner and game are both gone is cleared by the next
launch.

Authentication and Java failures are classified in `ephervex-core`, so a
frontend can offer sign-in, session-only login, or managed Java without
matching on provider-specific error trees.

## Java runtime selection

`ephervex-java` judges a runtime against a host in one evaluation: the
required major, the loader's update bounds, and the host's processor
architecture. Automatic selection, the check of a pinned path, and the
verdicts the picker shows all use it (ADR 0046).

`App::host_java_status` answers which Java a host would run and whether it
fits, through the classification Diagnostics uses. It reports the runtime's
path, version, vendor, and architecture, how it was chosen (automatically, by
the host's own override, or by the launcher preference), whether Ephervex
manages it, and what the host expects. A pin every rule accepts is valid,
customized; a rule violation or a pin that cannot be run is a problem. The
status answers a pinned path from the cached inventory when it holds that
executable, while a launch always runs it. Nothing a probe learns is written
to disk.

`App::java_choices` lists every runtime the inventory knows with the host's
verdict, compatible ones in the order selection prefers them, and what
automatic selection or the launcher preference resolves to. A path the user
types is probed and judged by `App::evaluate_java_path` before anything
changes. Choosing any of them is a `DiagnosticFix`, previewed with the runtime
before and after and applied like any other Diagnostics fix, so only the
host's Java override changes. `App::install_java_for_host` installs the
managed runtime a host expects within its loader's update ceiling, also when
automatic download is off, and never pins it.

`App::java_pin_index` maps canonical paths to the client and server overrides
and the launcher preference that name them. Removing a managed runtime lists
them before the user confirms, and a pin left naming a removed runtime shows
as an unusable pin with a fix.

`ephervex_java::advisory` holds the known security advisories against runtime
builds as data: affected ranges per release line with their fixed builds, the
architecture and processor features each flaw needs, and its mitigation
arguments. `App::java_advisories` matches a runtime against them with the
processor features detected when the `App` opens. The host's status and
Diagnostics report an affected runtime as a `JavaVulnerable` problem, and a
server start emits `ServerWarning::VulnerableJava` before the process starts.
`App::replace_managed_java_runtime` installs the current build of a managed
runtime's major, moves the overrides and the launcher preference that named
the old build, and removes it once nothing names it and no process runs from
it, judged from `/proc/<pid>/exe`. A client launch or server start whose
selected managed runtime is affected and has a fixed build does the same
first, while it holds the host, unless the launcher preference names the
build, and continues on the old build when that fails (ADR 0061).

A launch or start refused before the JVM runs carries a `JavaRefusal`: the
runtime tried, how it was chosen, what the host expects, and the mismatch or
probe failure. A run that ends because a class needs a newer Java carries a
`JavaRuntimeFailure` read from the client's early output or the end of the
server run's capture. Both frontends render these through the same core types.

## Pack-import data flow

An archive reaches this flow from the frontend's file dialog or from a drop onto
the desktop window; both hand `ephervex-core` a path and nothing else. Detection
reads the archive's contents rather than its name, so how the path was named
never changes how the pack is read.

```text
untrusted archive
   │
   ├── format detection and bounded archive inspection
   ├── provider parser and exact-version validation
   ├── provider file resolution, where a manifest names files by id alone
   ▼
provider-neutral PackRecipe
   │
   ├── optional-file selection
   ├── verified shared downloads
   ├── common overrides
   ├── client or server overrides
   └── managed client preferences
   ▼
instance plus retained source metadata
```

Parsing and analysis do not write an instance. Materialization begins only
after the recipe and optional selections are valid. The normalized recipe is
stored under `.launcher/source/recipe.json`; provider metadata and the override
layers needed to reproduce the other side are retained explicitly.

The instance stays unpublished until materialization finishes, so no entry
point can act on it before then. The desktop frontend still lets the user open
it while it imports: the frontend names the instance id in the `ImportRequest`,
shows what the analysis declared, and searches the catalogs on the pack's exact
target through `App::search_mods_for_pending_client`. Catalog installs, the
runtime settings, the issue link, and the case's steps and note are held in the
window and sent in the order they were made once the import publishes the
instance. Anything that needs the instance's files waits. A failed or canceled
import drops what was held and says how much.

Resource packs, shader packs, and data packs are not mods. A declared one is an
ordinary recipe file, and one shipped in an override layer is listed on that
layer. The mod list never includes them; `App::host_pack_content` lists them
with the world that owns each data pack, and a data pack is never moved out of
the world folder the pack placed it in (ADR 0055).

The recipe is the operational boundary shared by import formats. Provider
field names, archive conventions, and IDs remain nested provider metadata.
Common/client/server applicability and optional selection have provider-neutral
representations, preventing each importer from inventing a separate installer.

Two formats reach that boundary by different routes. A Modrinth index carries
each file's path, hashes, and download addresses, so parsing produces a complete
recipe. A CurseForge export names each file by project id and file id only, so
parsing produces a recipe plus a list of entries the provider still has to
describe; `ephervex-core` resolves each against the endpoint that answers about
that exact file and turns the result into ordinary recipe entries. Recognizing
and describing the archive stays local either way - only the resolution step
needs a credential, and analysis reports that as a blocker rather than failing
to identify the file (ADR 0022).

A recipe entry records the exact addresses, digests, and size of its artifact,
which is everything needed to identify and verify it: nothing built from retained
desired state asks a provider what an instance contains. Serving the bytes is a
separate question. Materialization probes the shared artifact cache first, and a
verified entry is installed with no credential and no request, which is why an
installed instance and its linked servers keep working with no provider
configured. Only an artifact the cache no longer holds is fetched, and only then
is a credential asked for - per file, from the provider identity that file's own
recipe entry records, so a desired state naming several catalogs offers each
secret only to its own artifacts. A refusal is attributed to the credential only
when the request actually carried one and the provider uses that status to refuse
credentials, so an ordinary `403` from a host that was never offered a secret
stays an ordinary download failure. A cache that cannot be *read* is neither: it
is a local storage failure, reported as itself rather than recovered from by
fetching.

A crash report or `latest.log` whose mod list records each jar's hashes enters
the same flow without an archive (ADR 0059). `ephervex-pack` reads the last
hashed `Mod List:` table and the exact game from the report, and its recipe
starts with no files. `ephervex-core` looks each hashed jar up in the preferred
catalog by SHA-1 or by CurseForge fingerprint, then in the other one, and turns
the matches into ordinary recipe entries; CurseForge matches go through the same
exact file resolution a CurseForge export does. The recipe is installed and
retained without an archive, and the report is copied into the instance. A pack
whose client layers carry such a list reports it at analysis, and an import
asked to apply it adds what the pack lacks, replaces superseded pack files, and
disables the pack mods the list does not name.

## Mod-installation data flow

```text
instance record
   │
   ├── exact Minecraft version + loader          (inputs, never written)
   ▼
provider catalog
   ├── search, narrowed by facets
   ├── compatibility decided per concrete version
   ▼
dependency resolution to a fixpoint             (no writes)
   ├── constraints merged per project
   ├── pin cycles and conflicts searched for a consistent plan,
   │   within fixed bounds
   ├── conflicts, unresolvable requirements, and
   │   already-installed version changes refused here
   ▼
destination pre-flight                          (no writes)
   ├── intra-plan filename collisions refused
   └── occupied destinations refused
   ▼
verified shared downloads ──▶ instance mods/ ──▶ recipe.json
```

Search facets narrow the candidate set; they do not decide compatibility. A
project satisfies a version facet and a loader facet through two different
versions, so the verdict always comes from a concrete version's own
`game_versions` and `loaders`. Showing incompatible results widens the upstream
query rather than filtering locally, because a filter would remove the rows that
need annotating. Per-search version lookups are bounded, and the page size is
clamped.

A search for a server also leaves out mods declared client-only. Modrinth is
asked to exclude projects declaring no server support, and both catalogs then
drop any hit whose newest fitting release is declared unsupported on a server,
by the release's own declaration where it has one. CurseForge has no environment
filter, so a page can come back short; the next offset follows the page the
provider returned, not the hits that survived. A hit whose server support is
undeclared stays and is reported as undeclared, never as confirmed. Showing
incompatible results widens the query instead: client-only mods are returned and
marked, and are not installable on a server.

A server is an install target in its own right (ADR 0045). Its target is the
server's own Minecraft version and loader, its installed set is what its own
recipe installs on the server, and nothing about a linked client is read or
written, so the flow works with no
client at all and a linked client's files and records are left exactly as they
were. Installing onto a server needs a confirmation naming every mod, the root or
a dependency, whose server support the catalog never stated, and records it as an
explicit choice. A required dependency declared client-only is installed anyway,
with a warning naming it and the mod that needs it, and is recorded as installed
on the server beside the declaration it keeps. A root declared client-only is
refused. A running server receives the change for its next start. The command
line names either host with `--instance` or `--server`, and
`--accept-unknown-server-support` is its form of the confirmation. A server's
mods are changed, updated, and removed through the same mutation as a client's,
resolved against the server. A server made here rather than from a pack treats
its mods as the user's, and one from a pack does once its independent mod
changes are allowed, so removing one takes it out of the recipe. That setting is
kept in the server's metadata only (ADR 0045).

Exact selections are preserved. A pinned version that does not fit is refused
rather than moved to a neighboring release, two mods pinning one project
nothing has decided yet to different versions is a conflict rather than an
arbitration, a pin on a release the user chose or the host already has is a
warning rather than a refusal (ADR 0020), and a required
dependency naming only a file fails rather than being skipped or given an
invented project identity. The instance's Minecraft version and loader are
inputs throughout; no graph is satisfied by changing them.

A planned file the host already has from the other catalog, matched by the
SHA-1 both publish, counts as already installed and is not written again
(ADR 0022). A recorded mod that stands where a different file would go is
refused by name, as the other mod it is. Any other release of the same mod is
recognized by the mod id in the jar's own metadata (`fabric.mod.json`,
`quilt.mod.json`, `META-INF/mods.toml`, `META-INF/neoforge.mods.toml`). Once
every new jar is downloaded and verified, and before anything is written, an
install or version change that would leave an enabled jar beside another one
declaring the same mod id for the same loader family is refused and names the
jar already there. The loader would refuse to start with both. That jar may be
from the other catalog, the pack, or added by hand; a disabled jar and a jar the
change replaces do not count. Only the metadata entries are read, under a small
size limit, and a jar whose metadata cannot be read declares nothing. The same
check runs before turning a disabled jar back on, restoring a put-aside or
deleted file, and repairing a host: each is refused before the rename or copy,
and a repair reports the file it left out together with the jar already
providing that mod id. Undoing a failed batch puts back a mod set the host
already had, so it is not refused. Isolation rounds apply their own
configurations without it, because starting a session already checked every
jar a round could turn on.

An install request may name dependencies, by project id, that a jar already on
the host may stand in for, such as a local build of a library or its release
from the other catalog. Such a dependency is still downloaded and verified. It
is left out only when one enabled jar beside it declares every mod id its file
does: it is then neither written nor recorded, and the installation reports
which jar stands in for it. A jar declaring only some of those ids never stands
in, nothing stands in for the mod asked for, and a dependency the request does
not name is refused, with the refusal naming that dependency and the jar that
provides it. No release is substituted without that explicit choice. The
command line's form of it is `--use-installed <PROJECT>` on `mod install`.

A version change or update takes the same choice for the new release's
dependencies, and only a dependency the host does not record yet can be stood
in for. A linked operation carries it to the client and to every selected
server, and a server whose own jar provides a dependency fails alone with a
refusal that names that jar. When installing onto a server, a dependency whose
catalog never stated server support needs no confirmation when a jar stands in
for it, because nothing new reaches the server; if nothing does, the install is
refused as unconfirmed. The desktop app asks the question when an install or version
change is refused this way, for the client and for each selected linked server
in turn, and applies the operation again to the hosts where the user lets the
jar stand in. Declining leaves the refusal as it was, and the result names
every jar that stands in.

Mods installed through a provider are entries in the same recipe (ADR 0013), so
a server built later contains them. No automatic operation overwrites or deletes
a jar the launcher did not install. Installation writes the recipe last; any failure -
including a failure to write the recipe - removes the files that operation
created and leaves everything else untouched.

A jar somebody put in `mods/` themselves is listed rather than hidden: it loads
into the game, so a list that omitted it disagreed with the folder about what
runs. It is listed as hand-placed, and that origin refuses every mutation, so
the launcher still never changes a file it did not install. The one thing
offered for such a jar is deleting it, which only an explicit request from the
user does; it removes both the enabled and disabled spellings and drops the
recipe entry identification wrote, so no record outlives the file. Jars dropped
onto the mod list are copied in on the same terms: staged inside the instance
and published by a rename, listed as hand-placed, and deliberately unrecorded,
because nothing about a file handed over says which project it is. Identifying one is
an explicit refresh rather than part of listing, because listing has to stay a
directory read. Modrinth is asked first there, by the SHA-1 the launcher
computes, and CurseForge second by fingerprint - the reverse of a server archive
(ADR 0024), which is a CurseForge problem by construction. A jar a catalog
recognizes is recorded in the recipe with its identity and the sides the
recognized release declares: the host it was found on holds the jar, so that
side is recorded as taken, and the other side takes the release's declaration.
Where the release declares nothing the other side stays undeclared, so creating
a server asks about it in the same way it asks about a CurseForge pack's own
files rather than assuming. A declaration is never invented, and one already
recorded is never replaced. A jar nothing recognizes stays listed and
unrecorded. Every recognized hand-placed jar is also kept in
`.launcher/identified-jars.json` with its SHA-1 and the size and modification
time it was hashed at, which is the only record a host without a recipe has.
The snapshot, version listing and dependency questions read the identity from
there while the file is unchanged, and a refresh does not hash or ask about
that jar again (ADR 0019).

An instance's mods are one list, and each entry carries its ownership and the
completeness of its provider identity as separate typed facts (ADR 0019). An
imported pack's mods are reconstructed from the pack's own catalog download
addresses, which is provider data rather than an inference from a file name; an
address that proves no catalog release leaves the release unknown instead of
recording a version number as an identifier. Provider titles, compatibility, and
artwork are enrichment over that state: they are served through the metadata
cache, and failing to fetch them costs a label rather than a mod. When a
catalog describes the projects but not every installed release, the listing
reports `MetadataAvailability::Partial`: those rows keep the release an earlier
answer remembered, or none, and one unanswered file never drops the versions of
the other mods. A remembered release is never erased. A recorded mod
whose jar is absent from `mods/` is marked absent rather than forgotten: the
recipe still wants it, so a repair still fetches it and a server built from the
recipe still contains it, but the mod list leaves it out, except a row for a jar the list itself
deleted, which stays so it can be put back, because a row for a file that is not
there otherwise names nothing a reader can act on. Anything built out of
an instance asks what to do with those records instead of deciding: duplicating
a client offers to keep or drop them, and keeps them unless told otherwise.
The frontends consume one snapshot from the application service and never read a
recipe, call a provider, or interpret a file name themselves.

The desktop Mods tab paints the recorded list first and the enriched list when
a lookup answers. Lookups are numbered in the order they start and a reply is
applied only when no newer lookup's reply has been, so overlapping lookups
cannot overwrite each other. A list that arrives while the tab already shows
richer rows (a refresh start, a toggle, a lookup that reached no catalog) keeps
the title, version, provider, and artwork of each jar whose path and file name
are unchanged, and takes everything about what the row can do from the new list.
A lookup that did reach a catalog is the answer and replaces the rows, so a jar
swapped for one the catalogs do not know stops showing the old name; only a
release it leaves out for the same project is kept. The tab
shows that a lookup is running, and a lookup that fails leaves the list as it
was and says so.

A pack can also be named by an address rather than by a path. That address is a
second trust category, not an addition to the download allowlists: it arrives
from a link a person activated, is shown to them with its query removed and
agreed to before anything is fetched, and buys one permission, to serve an
archive (ADR 0027). A pack's own `files[].downloads` stay on the existing list,
the archive itself is size-bounded while it streams, and the downloaded file is
a temporary input removed once the import that wanted it is finished. The
application service refuses the download unless the host is agreed to, so a
frontend cannot reach it by forgetting to ask.

Registering the scheme itself is an installation step, not a preference: the
Debian and RPM packages ship the desktop entry that claims it, the AppImage is
registered from the command line, and the desktop application offers no control
over either (ADR 0028). A desktop scheme handler starts a fresh process for every
link, so the launcher claims one name per user through a Unix socket under
`$XDG_RUNTIME_DIR`. The name carries a digest of the configuration and data
directories, with symlinks resolved, so a launcher over other directories (a
second profile or a test sandbox) claims its own name instead of handing its link
to a launcher that serves other data. When that is unusable the socket moves to a
`run-<hostname>` directory in the state directory, which only the account can
write to and which is named for the machine because a home can be shared between
machines, and then to `/tmp/evx-<uid>`. That `/tmp` name is predictable, so
another account can occupy or free it at any time, which is why it is tried
last: no action by another account changes where the running launcher is looked
for. Binding succeeds exactly when nobody else holds it, which makes claiming
the name and finding the running instance one operation that cannot disagree
with itself; a socket nobody answers is a stale name to take over rather than an
error. A second launch hands its link across and exits, and the running window
opens the same import dialog a dropped file would.

Which catalog to browse is a preference, not desired state. The settings file
records a preferred catalog under `[mods]`; the mod browser opens on it, and the
CLI reads it wherever `--provider` is left off. It decides how a future choice is
presented and nothing else: it never rewrites the catalog identity of an
installed mod, is never consulted for a retained recipe, and naming a catalog
explicitly bypasses it entirely. Nothing about reaching a catalog lives there.
A CurseForge API key a user saves stays a keyring credential and always wins;
a build-time default key is used only when none is saved (ADR 0004, ADR 0022,
ADR 0030). Preferring CurseForge is therefore answerable offline, and the key is
still checked by the request that needs it.

An explicit mod decision can be carried from a client to its linked servers
(ADR 0021). The exact release the client settles on is the release every
selected server is evaluated for; no server runs its own newest-compatible
search, and a release that does not fit one makes that target ineligible with a
typed reason rather than being substituted. Dependencies resolve per target
against that server's own Minecraft release, loader, and installed set. A synced
root is recorded in the server's own retained recipe as an explicit choice, so it
stays distinguishable from what the pack declared, and ownership is read back
from that record rather than from the directory. Each target's mutation is the
same undoable transaction; several targets are not one transaction, and the
result is per target. A running server is a valid target: the change lands in
its `mods/` directory and takes effect on the next start, and a mod operation
never starts, stops, or restarts a server.

## What a mod requires

A recipe entry records the relations its catalog declared about that file:
required, optional, incompatible, embedded (ADR 0034). What a relation names is
typed rather than optional fields: a project, with the exact release where the
catalog pinned one, or a jar, for a relation that names only that. CurseForge
states relations between projects and never pins a release; Modrinth may do
either. Nothing a catalog stated is discarded, and a relation that names neither
a project nor a jar is not representable. The direction stored is
forward, on the entry the catalog described, so installing or removing one mod
never rewrites another mod's record and an entry copied into a linked server's
recipe stays correct there. The direction a warning needs - which installed files
require a given project - is derived over the recipe rather than stored.

Relations and the fact that nobody has asked for them are different values. An
absent set means no catalog has been asked about that file; an empty set means
one answered that the file needs nothing. Anything built on this distinguishes
them, because a mod nothing has asked about is unknown rather than independent,
and a warning that treats it as independent is confidently wrong rather than
merely incomplete.

A side declared `unsupported` normally means the file is not installed there. A
file that is installed on such a side anyway keeps the declaration and also
records the side it was placed on, so that host's mod list, verification, repair,
and dependency graph count it as installed while the catalog's statement stays
visible. Nothing else reads an unsupported side as installed.

Installing a mod through a catalog records its declared relations, because the resolver already
has the release's declared dependencies in hand and used to drop them; the same
entry, and the same relations, is what a linked server's own recipe receives.
A relation the catalog states by file name alone is recorded under that name and
matched against installed jars by name. Only a relation that names neither a
project nor a jar is left out, since nothing could be matched against it. The
resolver still refuses a required dependency that names only a file rather than
skipping it.

Importing a CurseForge pack records them too. The exact-file document the import
already fetches to learn a file's name, address and digest carries its relations
in the same response, so nothing extra is requested and no credential is used
that the import did not already need. A file recovered from a manual download
because the provider refused to describe it has no such document, and stays
unasked.

A Modrinth pack index declares no relations at all - it states paths, hashes and
download addresses - so its entries stay unasked until a refresh. A jar with no
catalog identity has nothing to ask about and stays unasked.

Two refreshes record them, and both go through
`App::record_declared_relations`, so they leave the host in the same state.
`App::refresh_mod_dependencies` is the explicit one. It asks each catalog once,
in one batched request, about every mod whose recorded identity names an exact
release - a project without one has nothing to look up, since asking about the
project would answer for whichever release the catalog considers current rather
than the one installed here. A refreshed mod listing already fetches those same
exact releases for their names and versions, so it records the relations they
declare as well, and refreshing the Mods list is enough for a dependency graph
built on it. Neither runs when a mod list is merely read, which stays a
directory read. The recipe is read again after the network, so a change made
while a catalog was being asked is kept. A catalog that cannot be reached, or
that does not answer for a release, costs only those mods' answers; they keep
what they had, and a mod nothing had asked about stays unasked rather than being
recorded as needing nothing, which is the one outcome that would turn a missing
answer into a confident wrong one. The explicit refresh names such a catalog in
its report. A release a catalog refuses to describe (no longer served, no
digest, or an address outside its delivery hosts) is counted in the report's
`refused`, and that mod keeps what it had, usually nothing; it does not make
the refresh incomplete, since asking again would not change the answer.

Two questions are asked of that state, both offline and both pure. What else
stops loading if this mod does, which is the same answer for turning a mod off
and for deleting its jar, because the loader sees the same absence either way;
and what this mod needs before it can load, which is what a frontend asks before
turning one back on. Both walk transitively: a dependency's own dependencies are
needed just as much, so turning a mod on while something two steps below it
stays off would produce a set that still does not load. Neither reaches a catalog, so a frontend may ask on every
toggle.

The first keeps proven and unproven apart, in four lists rather than one. A mod
is reported as breaking only because a recorded relation says so. A mod that
declares the target optional is named and never cascaded: it keeps loading and
does less. A mod nothing has asked about is reported as unknown, with a refresh
offered where one would help, rather than being assumed independent - that
assumption is the one that would make the warning confidently wrong. Optional
relations are excluded from the closure structurally, by a relation-kind
predicate the disable path passes `Required` to, so there is no flag that widens
it.

A third question is asked of the same state and answers neither of those: what
one mod's own entry declares, and which entries name it. Direct relations, both
directions, no closure. It is what a mod's own page shows, and what
`ephervex mod dependencies` prints for one mod or for every mod of a host, and
it is what makes the two warnings checkable - a reader who wants to know why
turning one library off took three mods with it can look at each of them and see
the relation that said so. An entry nothing has asked about says that rather
than showing an empty list, and carries the refresh as its action. Asking for
every mod builds the graph once: asking per mod would re-read the recipe and
re-walk the directory once per jar.

A frontend asks the question and renders the answer; it re-derives none of it.
A mod row's switch reports a request rather than setting its own position: the
launcher may refuse it, or act on it and several other mods besides, so what the
switch shows has to come from what actually happened. The rows are written into
the model already on screen rather than replacing it, which keeps a half-finished
double click alive, and that is exactly why a switch may not decide its own
position - an element that had assigned to its own state would keep reporting a
click from minutes ago, for whichever mod later occupied that row.
The desktop application turns one mod off by asking what else that affects and
then taking one of three paths: nothing affected applies straight away, an
affected set with the confirmation wanted opens a dialog and changes nothing
yet, and an affected set with the confirmation turned off applies the whole
cascade and reports it in a toast. Deleting a jar takes the same three paths,
because the loader sees the same absence either way: the confirmation it raises
is about what else goes with the jar, so a jar nothing needs is simply deleted
rather than confirmed twice. The dialog carries the
preference's own switch, so the decision is recorded where it is made, and the
General settings page carries the same one, so it can be taken back: an answer
given inside a dialog that only ever appears while the answer is still yes
would otherwise be a one-way door.

Two global preferences decide what a change does, and they resolve into one
rule rather than being read separately at each call site, because a frontend
that derived the rule for itself is how the desktop application and the command
line would come to disagree about when a change is quiet.

`[mods] warn_on_dependency_impact`, defaulting to on, decides only whether a
frontend asks. Off does not mean the change is made blind and does not mean the
other mods are left alone: the consequence is still worked out, the cascade is
still applied, and what happened is still reported, without blocking. Somebody
who turned the confirmation off has already agreed to it, and applying the
change to the named mod alone would hand them a mod set that does not load - the
outcome the warning exists to prevent.

`[mods] follow_mod_dependencies`, also defaulting to on, decides whether a
change acts on other mods at all. Off, every switch changes exactly the mod it
belongs to: arranging a mod set by hand is one of the things this launcher is
for, and a launcher that keeps putting a library back is in the way of it. What
each mod requires stays recorded and stays on display either way - this decides
whether a change follows those relations, not whether they are known. With it
off there is nothing for a confirmation to be about, so the confirmation is not
asked and its switch says it cannot be answered from there. On the command line
the same rule holds: while the change is confirmed, a command stops whenever the
core's answer is not silent. Turning a mod off or deleting it stops for mods
that need it, mods that use it optionally, and mods whose requirements are
unrecorded; turning one on stops for required mods that are turned off or not
installed and for installed mods it is declared incompatible with. The one
exception is that `--with-dependents` and `--with-dependencies` are
instructions for that run and carry the other mods
whatever is recorded.

Deleting a jar is offered whatever owns it, and takes the jars that needed it.
It is not removal: the record survives, so the row offers to put the file back
and anything built from the recipe is still complete. The set it takes is the
one the graph proves for disabling, so the two can never disagree about
consequences.

Turning several mods on or off is one call, ordered so that any prefix of it
leaves a mod set the loader can start: disables go dependents first, enables go
dependencies first. A frontend issuing one rename per row cannot promise that,
and an operation interrupted mid-cascade would otherwise leave a dependency gone
with something that needs it still loading.

## Verifying what an instance holds

Installing decides what to do from whether a destination exists, which is right
for an install and wrong for trusting an instance: a jar truncated by a full
disk, or left half written by a machine that lost power, exists. Verification
answers the question presence cannot, from the digests the recipe already
records, so it reaches no network and writes nothing.

Each recorded file comes back intact, absent, put aside, corrupt, unreadable,
or unverifiable. A file put aside is one the user took out of `mods/` through
the mod list, whose jar is kept in `.launcher/put-aside/` under its logical path
until it is restored (ADR 0019). It is a deliberate state, not a fault, and a
restore takes the kept copy back with no network, verified against the recorded
digests when there are any. An unverifiable file is not a fault: a mod a pack shipped inside its own
override tree has no published hash and never will, so nothing about it is
proven either way, and it is reported as unproven rather than counted sound or
broken. A disabled jar is checked under the name it actually has, because
turning a mod off renames it out of the loader's way and leaves it installed.

Repairing replaces what is absent or wrong with what the recipe records. It
verifies first, so nothing sound is rewritten. A file that is present and wrong
moves into `.launcher/retired/` before its replacement is written, because
writing one refuses to overwrite - the rule that keeps an install from touching
a jar it did not put there - and because moving rather than deleting is what
makes the failure path recoverable (ADR 0020): the bytes go back when the
replacement cannot be obtained, and the outgoing copy is deleted only once the
new one is in place. A file that cannot be obtained is therefore left exactly
where it was: losing a file to a failed repair is worse than keeping a
wrong one, because a wrong one can still be looked at. One file's failure does
not abandon the rest, and the report separates what nothing could have fixed
from what a repair tried and failed at - the first says re-import the pack, the
second says try again. A repair of the whole host leaves a put-aside file aside;
only a restore that names it, such as the Diagnostics fix, brings it back.

The shared stores an instance launches from are checked separately, and only on
request. Libraries and the client JAR sit on Maven-style paths rather than under
their own digests, so nothing re-checks them once they are written; their
digests come from the release's metadata, read from the cache and never fetched,
so the check stays local and says "no metadata cached" rather than reaching for
it. An absent shared artifact is not a fault - these stores fill as a launch
needs them, and a freshly created instance is missing most of them - while bytes
that are present and wrong are, because nothing else will ever notice them. A
loader's own libraries come from that loader's documents and are reported as not
covered rather than silently omitted.

Repair is offered only where replacing the file could help, which means a fault
plus a recorded address. Telling somebody to repair an instance that repairing
cannot mend is worse than telling them nothing, so files with no address are
reported separately. Acting on a report is a separate request: "this file is
wrong" and "replace this file" are different decisions.

A repair is refused while the host runs, because it moves jars the game may
have open, and while an isolation session is active, because it would put back
files the current round turned off. A jar that was turned off stays off: its
replacement is renamed back out of the loader's way, and a failed repair puts
the broken copy back under the name it had. A canceled verification is reported
as canceled rather than as a shorter report that reads as complete.

The desktop runs verification as part of Diagnose on each host workspace's
Diagnostics surface. Diagnose is manual, cancelable, and shows its current file;
its result separates what a fix would restore, what nothing can fetch again, and
what has no checksum to prove it either way. A repair is a previewed fix: the
preview lists every file it will replace, Apply performs exactly those changes
while claiming the host-change state, and the host is diagnosed again
afterwards, so what the surface shows is what is on disk. When a failed rollback
leaves files in launcher scratch, the surface names them and the host keeps its
recorded attention. Shared launch files are checked for clients only, because
core checks them against a client's release metadata. Repair does not replace
them; the Disk usage page in Settings can fetch damaged ones again (ADR 0043).


## Diagnostic bundles

A bundle collects diagnostics into one archive somebody can attach to a bug
report (ADR 0038). It is not an upload: nothing contacts a service, no paste site is
integrated, and the archive is written to a path the user named and goes no
further than they take it.

Files go in byte for byte. A crash report that has been tidied is a crash report
missing the line somebody needed, so nothing here tidies one (ADR 0016). What is
guaranteed instead is narrower and checkable: Ephervex contributes no secret of
its own. Its own log is written under the same redaction rules as its stderr,
launch commands are redacted before reaching any log, and `config.toml` is
neither offered nor included - it is the one file whose whole job is to hold
settings, and the walk that strips credential-shaped keys from it exists because
that is where they collect.

The contents are chosen rather than fixed, because two reports are rarely about
the same thing: a crash wants the report and the game log, a failed import wants
the launcher log and the recipe. The archive carries a manifest naming what was
taken, what was declined, and what was asked for and could not be read - a log
that rotated away between choosing and writing is said out loud rather than
quietly missing. One unreadable part never abandons the rest.

The desktop builds its checklist on each host's Diagnostics surface from the
planner's own offer, so nothing can be chosen that the planner did not list.
It starts with the newest game log, the newest crash report, and the host's
recorded contents and record chosen; older logs and reports are offered and left
out until chosen. An empty choice cannot be exported. The destination comes
from the desktop's save dialog, the export runs as an ordinary operation, and
the result names the written file and what could not be read, with a way to
show its folder. A bundle holds one host's files: the launcher's own logs are
a separate scope, bundled on their own from the Diagnostics page of Settings in
the desktop (starting with the newest launcher log chosen) and with
`ephervex logs bundle --launcher` on the command line.


A client launched alongside another (`--alongside`) runs in a launcher-owned
game directory of links into the instance (ADR 0060), with `logs` linked to its
own `logs/launch-<handle>/` folder in the instance. Its `latest.log`,
`debug.log` and rotated files therefore never replace another launch's, and a
log listing names them `launch-<handle>/<file>`. The live log view, the running
list and crash analysis read the `latest.log` of the launch they are about, and
history events of an additional launch carry its handle. Crash reports stay
shared: a report belongs to the launch whose captured output says it saved it,
and one no launch's output names falls back to the newest report written since
the launch started.

## Security boundaries

### Untrusted paths and archives

Archive entry names, symlink targets, and provider paths are untrusted. The
shared path validator rejects absolute paths, prefixes, traversal, empty
normalized paths, and launcher-owned metadata destinations. Extractors also
refuse writes through links created by earlier entries and enforce entry-count
and uncompressed-size limits. The pack archive reader stops parsing the central
directory at the first header past the entry-count limit, across every
end-of-central-directory candidate the ZIP library tries, so rejecting an
oversized archive does not parse or build a record per declared entry. A ZIP64
end record that declares more entries than the limit is refused before the ZIP
library reserves room for that count. The reader enforces sizes while an entry
is inflated, not only from its declared size, and gives a manifest a much
smaller ceiling than other entries because it is held in memory to be parsed.
A manifest's declared artifact list has its own count ceiling, independent of
the entry count, enforced while the list is deserialized so a compact manifest
cannot make the importer build or look up an unbounded number of files. A
Modrinth index also has ceilings on the download addresses one file may list
and on the addresses all files list together, counted as written before the
host allowlist is applied, so the one-at-a-time fallback after a failed batch
download cannot be driven into an unbounded number of requests.

Pack analysis and server archive validation run extraction's per-entry checks
over every entry before any side effect: the entry must open (not encrypted,
not stored with a compression method the reader lacks) and its name must be one
extraction accepts, measured beneath the wrapper directory a server install
strips. An archive extraction would refuse is therefore refused before an
instance is created or Java and the loader installer run.

Imported pre-launch commands, post-exit commands, wrapper commands, and custom
Java paths are never executed. Unsupported customizations are reported or
retained as source metadata.

### Downloads

Production downloads use HTTPS, bounded redirects, timeouts, and explicit host
policy. The strongest supplied hashes are checked, and a mismatch is a hard
failure. Atomic publication ensures another operation cannot mistake partial or
unverified bytes for a cached artifact.

A download whose address came from remote input, such as a pack file, a managed
mod's artifact, a project icon, or a pack archive behind a link, carries a host
scope. The address is checked against the scope's hosts again when it is sent,
and a redirect may reach only those hosts and the short list of delivery hosts they
are known to redirect to (the storage hosts behind GitHub release assets for
Modrinth packs). Any other redirect is not followed and fails naming the host,
so a host the launcher was allowed to contact cannot send it to one it was not
(ADR 0027).

Resume is allowed only with a strong ETag and compatible range metadata. Pack
URLs must also pass the pack-download allowlist; loopback exceptions are scoped
to tests.

No cache path is derived from a name a provider or a user chose. Shared
artifacts are addressed by a published content hash. A provider metadata
document either carries a name the launcher chose itself or is addressed by the
SHA-256 digest of a canonical key describing the request, in a provider
namespace and sharded on the first two digest characters. A slug, a search
query, or an id list therefore cannot decide how long a filename is, which
matters because staging and temporary files are siblings of the entry and
filesystem name limits apply to them too.

CurseForge is the one source deliberately outside the metadata cache. Its
published third-party API terms prohibit saving or caching what the API returns,
so its client defines no cache key, no time-to-live, and no namespace under the
metadata store; responses live in memory for the operation that needed them and
are then dropped (ADR 0022).

### Secrets and diagnostics

Refresh tokens and API keys use a credential store, never `config.toml`.
Configuration loading strips secret-shaped legacy keys, and saving refuses to
serialize one. When a keyring is unavailable, Microsoft login can use an
explicit memory-only session without weakening the persistent-storage rule.

Authentication requests carry credentials in their bodies (authorization codes,
refresh tokens, identity tokens), so the authentication client refuses to follow
a redirect that leaves the origin a request was sent to. A `307` or `308` would
otherwise replay the body to the other origin. The refusal surfaces as a failed
sign-in or refresh.

The CurseForge third-party API key follows the same rule and adds two of its
own (ADR 0022). It is sent in an `x-api-key` header set per request rather than
installed as a default header, and its client refuses to follow a redirect that
leaves the CurseForge API origin, so no response can direct the launcher to hand
the key to another host. An artifact download applies the same rule to a
different boundary: the header travels only to CurseForge's own explicitly
listed delivery hosts, and the client whose redirects cannot leave that list is
owned by the credential itself rather than by the downloader. That is what lets
one operation fetch artifacts from several providers through one download
manager: the authenticated request is confined, and an unrelated provider's
download is confined to its own provider's hosts and is never offered the
header.
An operation reads the credential once and holds it for that operation's requests
and no longer. Frontends learn whether a key is configured and never what it
is.

`SecretString` redacts `Debug` output and has no `Display` implementation.
Launch commands mark token-bearing arguments when values are substituted, and
logs use redacted forms. User-facing errors are localized at the frontend;
lower layers retain technical context without including response bodies,
authorization headers, tokens, or sensitive query parameters.

The launcher's own log file records the same events stderr shows and is subject
to the same rule. Browsing a game log does not copy its contents anywhere:
diagnostic reads return text to the caller and are not themselves logged.
Diagnostic files are never uploaded, and no paste service is integrated.

## Logs, crash reports, and launcher diagnostics

Client instances, servers, and the launcher each expose their logs and, for the
first two, their crash reports through one application service. Callers name a
scope and an entry name; they never build a path (ADR 0016).

```text
scope (instance id | server id | launcher)
   │
   ├── owned directory        <instance>/minecraft/logs, <server>/server/logs,
   │                          the matching crash-reports directories, and
   │                          <state>/logs/launcher
   ├── listing                newest first, name descending as the tie-break;
   │                          crash reports carry a best-effort summary
   ▼
entry name
   ├── read a log             an index of the whole file, rows read on demand
   ├── search a log           over the whole file; never writes
   ├── open a window          bounded, tail for logs, head for reports
   ├── copy path              resolved, contained, never joined by a frontend
   └── open folder            the same folder actions instance management uses
```

The desktop log viewer shows whole files. `live_diagnostics` in `ephervex-core`
reads a log in bounded steps into an index of positions and level counts, and
gives each viewer the rows in view, keeping at most 256 KiB or 2,000 rows of
text for it. The view is positioned by row rather than by distance, because a
pixel position cannot tell rows apart in a log of millions of lines.

Every other read is a window, bounded by a byte budget and a hard ceiling. A
window reports the file's size, how much it covered, whether it was truncated,
and whether bytes had to be replaced to make text of them. A file that rotated, was truncated, or
was replaced between two reads yields a new window or a typed "no longer there",
never a stale or partial value presented as current.

Entry resolution refuses anything that is not one regular file inside the owned
directory: a name with a separator or `..`, a symbolic link, a non-file entry,
and a directory that resolves outside the root that owns it.

The launcher appends its own `tracing` events to a plain-text file per day under
the state root, bounded by segment size and retained-file count, and browsable
through the same surface. Long-running operations - launching, starting a
server, importing a pack, installing mods - carry an operation id in their span
and report it to the user, which is how a run is located in that file. A
dedicated server's captured process output remains separate (ADR 0014): it is a
live console history, not a file the server wrote.

## Configuration, localization, and errors

The configuration schema is versioned. Unknown keys are preserved so an older
binary does not destroy settings it does not understand; a newer schema version
is refused instead of guessed at. `App::mutate_config` commits an in-memory
change only after the atomic write succeeds.

Preservation covers every open table, including the per-account rows and the
sparse Minecraft preference map, and every one of them is walked for
credential-shaped keys in both directions: dropped on load, refused on save. The
walk descends through tables and through arrays of tables, so `[[section]]`, the
natural shape for a per-provider list, is not a place to hide one.
What preservation does not cover is formatting. A rewrite keeps values and loses
comments, blank lines, quoting style, and key order, and re-emits unknown keys
after the ones this build knows. Reading a configuration never rewrites it, so a
newer build's file survives an older build starting up; the first setting change
is what rewrites the whole file.

Configuration holds settings and never cache contents: what the launcher happens
to have downloaded is a fact about the filesystem, not a preference.

Where a setting names something an enumeration could hold, it is stored as text
and resolved on read, so three states stay distinguishable: nothing recorded,
which is Ephervex's own default and free to change between releases; a value the
user chose, even one that happens to match that default; and a value this build
cannot resolve, which a newer Ephervex may have written. The third is reported
as itself and written back unchanged rather than read as one of the values this
build does know, and it costs the user that one setting instead of the whole
file. The preferred mod catalog under `[mods]` is stored this way. The
interface theme under `[display]` (`color_scheme`, holding `workbench`, `dark`,
`light`, or `user:<id>` for a theme file) is stored as text for the same reason,
so a theme added later does not make an older build refuse the file. A recorded
`dark` or `light` is a valid choice that paints as Workbench, and it is written
back as read until the user picks another theme. A name this build cannot
resolve paints in the default palette and is written back unchanged until the
user picks another theme.

Errors are typed by domain and composed through `CoreError`. User-visible text
uses Fluent message IDs and typed arguments, while paths, versions, hashes, and
provider IDs remain exact technical values.

CLI JSON output is written to stdout. Logs and human progress are written to
stderr so machine-readable output remains valid.

JSON strings are UTF-8 and a Unix path is any byte string. A path in CLI JSON
output is written as its UTF-8 text, with each byte that is not valid UTF-8
replaced by U+FFFD. The text names the entry for a person or a script, but a
path that contained such bytes cannot be reopened from it. Human-readable
output is unaffected.

Instance and server metadata and the configuration file hold text, so a path
that is not valid UTF-8 is never stored. Creating, moving, or duplicating an
instance or server whose root has such a name, and saving a Java path, an
instance root, or a watched download folder that has one, fail with a message
that names the encoding before anything is written. Reconciliation does not
index such a directory found on disk; it reports it and continues with the rest.
Commands that only read keep working under such a data root.

## Third-party licenses

What Ephervex depends on, and under what terms, is generated from the real
dependency graph and committed. `cargo-about` reads `Cargo.lock` and each
crate's own license file; `tools/licenses/inventory.py` turns that into a
compact inventory at `crates/core/data/third-party-licenses.json` and the
readable `THIRD-PARTY-LICENSES.md`. Nothing in the application decides what a
dependency is licensed under, and there is no code path that could: the only
source is the compiled-in constant.

`App::third_party_licenses` parses it once per process and both frontends read
that one service, so `ephervex licenses` and the desktop application's "About &
Licenses" screen cannot disagree about what a release contains. It is an
associated function rather than a method, because compiled-in build data needs
no storage, no network, and no open application, and an about screen should
answer on a machine whose storage is broken.

Texts are deduplicated by content rather than by identifier. Forty crates under
MIT ship forty MIT files differing in their copyright line, and collapsing them
would drop the attribution the license exists to require, so a crate names the
texts that cover it and the same text is stored once.

Attribution is satisfied by the documents the artifacts carry, not by the
screen. Every artifact ships `LICENSE` and `THIRD-PARTY-LICENSES.md`; the
screen and the command are how a user finds them. Where a license has a further
condition, it is met where the condition says: Slint's royalty-free license
asks for its `AboutSlint` widget on an about screen, and that widget is on the
"About & Licenses" tab (ADR 0001).

A dependency change that is not regenerated fails CI, and `cargo deny check
licenses` refuses a license `deny.toml` does not allow, so an unexpected license
is a review question rather than something already released.

## Supported scope and known boundaries

The supported scope includes Linux, Minecraft release versions from 1.12.2
onward, Vanilla, Forge, NeoForge, Modrinth and CurseForge pack import, Prism
and MultiMC instance export import, Modrinth
and CurseForge mod browsing with dependency resolution, direct mod installation
onto a server, and linked-server reconstruction from retained recipes, plus launching a linked client directly
into a local managed server. Logs, crash reports, and launcher diagnostics are
inspectable through `ephervex-core`, the CLI, and the GUI. CurseForge pack
import and CurseForge browsing use the key saved in Settings (official release
builds fall back to a built-in key, and a build without one needs the user's
own; ADR 0022, ADR 0030) and cannot obtain a
file whose author has turned off third-party distribution. A Prism or MultiMC
export carries no provider: its mods are the jars in its game directory, and
only the instance's name and its Minecraft and Forge or NeoForge versions are
read. An export built on Fabric or Quilt, on a component other than the game
and a supported loader (a library override, a custom patch, or a jar mod), or
on a game or loader component customized with its own version file is
refused. CurseForge browsing
offers Minecraft's Mods class only, and its version lists are scoped to the
instance's exact Minecraft release and loader family because the provider pages
its file listings. Mods are updated and removed one at a time; automatic update management is
outside the supported scope (ADR 0008). Dropping a modpack
archive onto the desktop window works on X11 and XWayland only: the windowing
layer implements file drops there and not on Wayland, and Slint's own
drag-and-drop carries text and images between elements of one application rather
than a path from the desktop. The file dialog remains available everywhere, and
the same X11-only boundary already applies to the Minecraft window-size picker's
aspect hint. Forge builds for Minecraft 1.12.2 older than 14.23.5.2851 ship an
installer without `version.json`, which the installer engine does not read. They
are left out of version lists, and selecting one by exact version, through a
pack or otherwise, is refused as an unsupported installer format; no other
build is substituted. Fabric, Quilt, Minecraft snapshot releases, Windows, and macOS are
outside the supported scope recorded in ADR 0008.

## Verification

Ordinary tests use deterministic fixtures and loopback servers; they do not
contact production services. Fixture directories include `SOURCES.md` files
with capture dates, upstream locations, and reduction notes where applicable.

The workspace baseline is:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

The release gate adds the maintainer tooling's own tests, a release build, and
the packaged artifact's smoke test. Packaging, the declared Linux baseline and
how it is enforced, and the full gate are in
[`docs/release.md`](release.md) and [ADR 0023](adr/0023-appimage-is-the-linux-release-artifact.md).
