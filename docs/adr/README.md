# Architecture Decision Records

One file per decision, numbered. The decision of an accepted ADR is not
rewritten. A decision that turns out wrong gets a new ADR that supersedes the
old one, and a narrower change is recorded as an amendment, so the reasoning
trail survives. Number 0056 is unused.

| ADR | Decision | Status |
|---|---|---|
| [0001](0001-slint-for-the-gui.md) | Slint for the GUI | Accepted |
| [0002](0002-sqlite-index-with-per-instance-metadata.md) | SQLite index with per-instance metadata | Accepted |
| [0003](0003-xdg-base-directories.md) | XDG base directories | Accepted |
| [0004](0004-keyring-for-secret-storage.md) | Keyring for secret storage, with no plaintext fallback | Accepted |
| [0005](0005-provider-abstractions.md) | Provider abstractions for loaders, mod platforms, and accounts | Accepted |
| [0006](0006-temporary-instance-lifecycle.md) | The OS owns temporary-instance cleanup | Accepted |
| [0007](0007-licensing-and-prism-reference.md) | Licensing deferred; Prism is behavioral reference only | Superseded by ADR 0018 |
| [0008](0008-first-version-scope.md) | Features excluded from the first complete version | Accepted |
| [0009](0009-session-only-login.md) | Session-only login is a second credential store, not a fallback | Accepted |
| [0010](0010-account-model.md) | Several accounts, two kinds, one default | Accepted |
| [0011](0011-shared-launch-stores.md) | Everything a launch can re-download is launcher-level, including natives | Accepted |
| [0012](0012-provider-neutral-pack-recipe.md) | Provider-neutral recipes are the pack import boundary | Accepted |
| [0013](0013-managed-mods-are-recipe-entries.md) | Mods installed through a provider are recipe entries | Accepted |
| [0014](0014-dedicated-server-authority-and-supervision.md) | Dedicated server authority and conservative supervision | Accepted (amended by ADR 0054) |
| [0015](0015-linked-client-direct-connect.md) | Linked client direct connection uses canonical lifecycle services | Accepted (amended by ADR 0054) |
| [0016](0016-diagnostics-are-bounded-read-only-windows.md) | Diagnostics are bounded, read-only windows over launcher-owned roots | Accepted |
| [0017](0017-options-compatibility-is-generated-data.md) | options.txt compatibility is generated data, distributed separately from the application | Accepted |
| [0018](0018-apache-2.0-project-license.md) | Apache-2.0 project license | Accepted |
| [0019](0019-one-mod-list-with-typed-ownership-and-identity.md) | An instance has one mod list, with ownership and identity as separate typed facts | Accepted |
| [0020](0020-mod-mutation-is-one-undoable-transaction.md) | Mod mutation is one undoable transaction, and ownership decides what may be mutated | Accepted (its pack-owned refusal amended by ADR 0032) |
| [0021](0021-linked-mod-sync-pins-the-root-and-resolves-per-target.md) | Linked mod synchronization pins the root release and resolves dependencies per target | Accepted |
| [0022](0022-curseforge-uses-a-user-supplied-key-and-persists-nothing.md) | CurseForge uses a user-supplied API key, and its responses are never persisted | Accepted (its no-embedded-key decision amended by ADR 0030, its persists-nothing decision by ADR 0034) |
| [0023](0023-appimage-is-the-linux-release-artifact.md) | AppImage is the Linux release artifact, on a declared glibc baseline | Accepted (its "No `.deb`" decision superseded by ADR 0026) |
| [0024](0024-published-server-files-are-a-complete-installation.md) | Published server files are a complete installation | Accepted |
| [0025](0025-storage-class-is-promoted-in-place.md) | An instance becomes persistent by moving, not by being copied | Accepted |
| [0026](0026-a-debian-package-alongside-the-appimage.md) | A Debian package alongside the AppImage | Accepted (its "no RPM repository" decision amended by ADR 0044) |
| [0027](0027-a-pack-address-is-a-second-trust-category.md) | A pack address the user activated is a second trust category | Accepted (its scheme-registration decision amended by ADR 0028) |
| [0028](0028-the-settings-screen-does-not-switch-the-link-handler.md) | The settings screen does not switch the link handler | Superseded by ADR 0029 |
| [0029](0029-the-allowed-sites-list-carries-its-own-context.md) | The allowed-sites list carries its own context | Accepted |
| [0030](0030-ephervex-ships-its-own-curseforge-key-as-a-fallback.md) | Ephervex ships its own CurseForge key as a fallback | Accepted |
| [0031](0031-a-project-declared-twice-resolves-to-one-file.md) | A project declared twice resolves to one file | Accepted |
| [0032](0032-pack-owned-mod-versions-can-be-changed-per-instance-opt-in.md) | Pack-owned mod versions can be changed, per instance and opt-in | Accepted |
| [0033](0033-internal-format-versions-stay-at-1-until-1.0.0.md) | Internal format versions stay at 1 until 1.0.0 | Accepted |
| [0034](0034-a-recipe-entry-records-the-dependencies-its-provider-declared.md) | A recipe entry records the relations its provider declared | Accepted |
| [0035](0035-local-snapshots-use-copy-on-write-clones.md) | Local snapshots use copy-on-write clones | Accepted |
| [0036](0036-mod-isolation-applies-recoverable-dependency-closed-rounds.md) | Mod isolation applies recoverable dependency-closed rounds | Accepted |
| [0037](0037-a-declared-relation-is-resolved-against-the-catalog-and-never-recorded.md) | A declared relation is resolved against the catalog and never recorded | Accepted |
| [0038](0038-a-diagnostic-bundle-is-a-chosen-verbatim-local-copy.md) | A diagnostic bundle is a chosen, verbatim, local copy | Accepted |
| [0039](0039-a-split-workspace-composes-host-views-and-owns-no-feature-state.md) | A split workspace composes host views and owns no feature state | Accepted |
| [0040](0040-a-linked-pair-chooses-one-linked-server-and-starts-as-one-operation.md) | A linked pair chooses one linked server and starts as one operation | Accepted |
| [0041](0041-a-theme-is-a-complete-color-palette.md) | A theme is a complete color palette | Accepted (amended by ADR 0057) |
| [0042](0042-user-themes-are-toml-files-over-a-built-in-parent.md) | User themes are TOML files over a built-in parent | Accepted (amended by ADR 0047 and ADR 0057) |
| [0043](0043-diagnostics-explains-and-changes-nothing-until-a-previewed-fix-is-applied.md) | Diagnostics explains, and changes nothing until a previewed fix is applied | Accepted |
| [0044](0044-rpm-packages-are-published-to-the-signed-package-repository.md) | RPM packages are published to the signed package repository | Accepted (amends ADR 0026) |
| [0045](0045-a-server-installs-catalog-mods-into-its-own-recipe.md) | A server installs catalog mods into its own recipe | Accepted |
| [0046](0046-a-hosts-java-runtime-is-changed-through-a-previewed-fix.md) | A host's Java runtime is changed through a previewed fix | Accepted (amended by ADR 0061) |
| [0047](0047-a-theme-folder-carries-branding-confined-to-its-own-branding-folder.md) | A theme folder carries branding confined to its own branding folder | Accepted (amends ADR 0042) |
| [0048](0048-instance-organization-is-presentation-state-outside-host-metadata.md) | Instance organization is presentation state outside host metadata | Accepted |
| [0049](0049-a-seasonal-theme-stands-in-for-a-built-in-theme-during-its-season.md) | A seasonal theme stands in for a built-in theme during its season | Accepted (amended by ADR 0057) |
| [0050](0050-server-properties-saved-while-running-wait-for-its-restart.md) | Server properties saved while running wait for its restart | Accepted |
| [0051](0051-server-property-defaults-fill-a-new-servers-file.md) | Server property defaults fill a new server's file | Accepted |
| [0052](0052-menus-are-drawn-by-the-application.md) | Menus are drawn by the application | Accepted |
| [0053](0053-storage-cleanup-removes-only-unreferenced-regenerable-entries-after-a-confirmed-preview.md) | Storage cleanup removes only unreferenced, regenerable entries after a confirmed preview | Accepted |
| [0054](0054-a-runner-process-hosts-a-client-or-server-past-the-launchers-exit.md) | A runner process hosts a client or server past the launcher's exit | Accepted (amends ADR 0014 and ADR 0015) |
| [0055](0055-resource-shader-and-data-packs-are-recognized-by-location-and-kept-out-of-the-mod-list.md) | Resource packs, shader packs, and data packs are recognized by location and kept out of the mod list | Accepted |
| [0057](0057-workbench-is-the-built-in-look-in-a-light-and-a-dark-palette.md) | Workbench is the built-in look, in a light and a dark palette | Accepted (amends ADR 0041, ADR 0042 and ADR 0049) |
| [0058](0058-a-host-keeps-a-bounded-history-under-the-state-root.md) | A host keeps a bounded history under the state root | Accepted |
| [0059](0059-a-hashed-mod-list-is-an-import-source.md) | A hashed mod list is an import source | Accepted |
| [0060](0060-an-additional-launch-runs-in-a-linked-game-directory-with-its-own-logs.md) | An additional launch runs in a linked game directory with its own logs | Accepted |
| [0061](0061-a-managed-runtime-a-security-advisory-affects-is-replaced-before-launch.md) | A managed runtime a security advisory affects is replaced before launch | Accepted (amends ADR 0046) |
