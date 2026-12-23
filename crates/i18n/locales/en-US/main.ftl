# Ephervex - English (United States) source resource.
#
# This file is the fallback language: every message id used anywhere in the
# application must exist here, and `fl!()` checks that at compile time.
#
# Rules for anything added below:
#   * Provider names (Modrinth, CurseForge, Forge, NeoForge), technical
#     ids, filesystem paths, version strings, and Minecraft log text stay
#     untranslated. They are passed in as arguments, never baked into a message.
#   * Message ids are stable. Rewording English is free; renaming an id breaks
#     every other locale, so treat renames as deletions plus additions.
#   * Errors get a concise summary and, where one exists, an actionable next
#     step as a `.action` attribute.

## Application identity

app-name = Ephervex
app-tagline = Disposable Minecraft instances for mod development and bug reproduction

## Languages
#
# Language names are written in their own language so a user who cannot read
# the current interface language can still find their own.

language-en-US = English (United States)

## Storage classes 

storage-class-temporary = Temporary
storage-class-persistent = Persistent
storage-class-temporary-description = Lives under the system temporary directory. The operating system decides when it is cleaned up; Ephervex never deletes it on its own.
storage-class-persistent-description = Lives under the configured instance directory and survives reboots until you delete it.

## Instance and server listings

instances-list-empty = No instances yet.
instances-list-none-match = No instances match.
servers-list-empty = No servers yet.

instances-list-count = { $count ->
        [one] { $count } instance
       *[other] { $count } instances
    }

servers-list-count = { $count ->
        [one] { $count } server
       *[other] { $count } servers
    }

instances-list-favorite-marker = [favorite]

# $group is the user's own group name.
instances-list-group-marker = [group: { $group }]

groups-list-empty = No groups yet. Create one with `ephervex groups create`.

groups-list-members = { $count ->
        [one] { $count } instance
       *[other] { $count } instances
    }

# $name is the user's own group name.
# $path is where the unreadable file was kept.
organization-set-aside = The favorites, groups and icons file could not be read, so they start empty. The unreadable file was kept as { $path }.
organization-restored = The favorites, groups and icons file could not be read, so its copy from before the last change was restored. The unreadable file was kept as { $path }.

group-deleted = Deleted the group { $name }. Its instances are now ungrouped.

# $name is user-authored and $version is a Minecraft version string; neither is
# translated.
instance-summary = { $name } - Minecraft { $version }, { $loader }

## Startup reconciliation (ADR 0006)
#
# A vanished temporary root is the expected result of the operating system
# clearing its temporary directory. It is reported as information, never as an
# error. A vanished persistent root is the opposite and keeps a warning.

reconcile-removed-stale-temporary = { $count ->
        [one] Removed { $count } temporary instance whose directory no longer exists.
       *[other] Removed { $count } temporary instances whose directories no longer exist.
    }

reconcile-missing-persistent = { $count ->
        [one] { $count } persistent instance is missing its directory.
       *[other] { $count } persistent instances are missing their directories.
    }
.action = Ephervex kept the record so you can restore the directory from a backup. Delete the instance explicitly if it is gone for good.

reconcile-reindexed = { $count ->
        [one] Recovered { $count } instance found on disk but missing from the index.
       *[other] Recovered { $count } instances found on disk but missing from the index.
    }

reconcile-unfinished-instances = { $count ->
        [one] { $count } instance directory was left unfinished by an interrupted creation or import.
       *[other] { $count } instance directories were left unfinished by interrupted creations or imports.
    }
.action = Ephervex did not add them to the instance list, because their files are incomplete. Delete the directories when you no longer need what they hold.

# An instance whose files were found already standing at the persistent root
# they were being moved to. Good news, not a warning: the record followed them
# rather than being forgotten (ADR 0025).
reconcile-relocated = { $count ->
        [one] Finished moving { $count } instance into your persistent instance folder.
       *[other] Finished moving { $count } instances into your persistent instance folder.
    }

reconcile-index-repaired = { $count ->
        [one] Corrected { $count } index entry from the metadata stored with its files.
       *[other] Corrected { $count } index entries from the metadata stored with their files.
    }

reconcile-restores-rolled-back = { $count ->
        [one] Rolled back { $count } interrupted snapshot restore to the state it had before the restore.
       *[other] Rolled back { $count } interrupted snapshot restores to the state they had before the restores.
    }

reconcile-interrupted-hosts = { $count ->
        [one] { $count } instance or server has unfinished changes left in its directory.
       *[other] { $count } instances or servers have unfinished changes left in their directories.
    }
.action = Ephervex left those files untouched. Check what they hold and remove them once you are sure you no longer need them.

reconcile-persistence-unhealthy = { $count ->
        [one] { $count } instance or server has metadata that cannot be read.
       *[other] { $count } instances or servers have metadata that cannot be read.
    }
.action = Ephervex kept the record from its index, but will not launch or change it until its metadata is readable again. Restore it from a backup, or delete the instance or server if it is gone for good.

reconcile-client-conflicts = { $count ->
        [one] { $count } instance is claimed by more than one directory.
       *[other] { $count } instances are claimed by more than one directory.
    }
.action = Ephervex did not choose between the directories. Move or delete the copies you do not want, then run reconcile again.

reconcile-server-conflicts = { $count ->
        [one] { $count } server is claimed by more than one directory.
       *[other] { $count } servers are claimed by more than one directory.
    }
.action = Ephervex did not choose between the directories. Move or delete the copies you do not want, then run reconcile again.

reconcile-non-utf8-roots = { $count ->
        [one] { $count } directory was not added because its name is not valid UTF-8.
       *[other] { $count } directories were not added because their names are not valid UTF-8.
    }
.action = Ephervex refuses rather than indexing them under a different path. Rename the directories to use valid UTF-8 names, then run reconcile again.

reconcile-nothing-to-do = Everything in the index matches what is on disk.

# $name is user-authored, $path is a filesystem path. Untranslated.
reconcile-persistent-root-missing-detail = { $name } expected its files at { $path }.

# $name is user-authored, $path is a filesystem path. Untranslated.
reconcile-unfinished-instance-detail = { $name } was never finished at { $path }.

# $name is user-authored, $path is a filesystem path. Untranslated.
reconcile-non-utf8-root-detail = { $name } is at { $path }.

# $name is user-authored, $path is a filesystem path. Untranslated.
reconcile-attention-detail = { $name } at { $path }

# $id is an instance or server identifier, $paths is a comma-separated list of
# filesystem paths. Untranslated.
reconcile-conflict-detail = { $id } is claimed by { $paths }.

## Attention reasons 
#
# Ephervex never presents an instance as faithfully runnable when it is not.

attention-missing-root = The instance directory is missing.
attention-unsupported-loader = { $loader } is not a supported mod loader.
attention-unsupported-launch-customization = The source used launch settings Ephervex cannot reproduce: { $detail }
attention-ignored-unsafe-customization = An imported command or hook was found and deliberately not run: { $detail }
attention-best-effort-server-conversion = This server was generated from a client instance and may still contain client-only mods.
attention-manual-download-required = Some files must be downloaded manually: { $detail }
attention-unknown-server-applicability = Server applicability is undeclared for { $path }, and this server was created without it.

error-pack-recipe-missing = The client no longer has the retained recipe needed to create its server.
.action = Restore the client's launcher metadata. The original pack archive is not used as a fallback.
error-pack-retained-layer-unavailable = The retained { $scope } override layer is unavailable.
.action = Restore { $path } from the client instance's retained launcher source.
error-pack-unknown-server-selection = The confirmed path is not an unknown-server entry in the retained recipe.
.action = Inspect the retained recipe and pass an exact logical path shown as unknown for the server.
error-pack-recipe-target-mismatch = The retained recipe does not match the linked client's exact Minecraft or loader version.
.action = Restore matching client metadata and recipe data. Ephervex will not substitute versions.
error-pack-recipe-destination-collision = Two selected recipe files use the same server path.
.action = Fix the retained desired state; Ephervex will not choose one file to overwrite the other.
error-pack-override-shadows-declared-file = The pack's override files replace { $path } on only some sides.
.action = The pack ships different bytes for one mod path depending on the side. Ephervex will not pick one; ask the pack author to fix the pack.
error-pack-override-layers-disagree = The pack's override folders ship different files at { $path }.
.action = One mod path holds different bytes depending on the side. Ephervex will not pick one; ask the pack author to fix the pack.
error-pack-recipe-destination-occupied = A selected recipe file would overwrite part of the installed server.
.action = Fix the retained recipe path collision; Ephervex will not overwrite the base server silently.

## Configuration errors 

error-config-unreadable = The configuration file could not be read.
.action = Check that { $path } exists and is readable, or delete it to start from defaults.

error-config-invalid = The configuration file is not valid TOML.
.action = Fix the syntax at { $path }, or delete the file to start from defaults.

error-config-unwritable = The configuration file could not be saved.
.action = Check that { $path } is writable and that the filesystem is not full.

error-config-busy = Another Ephervex window or command is saving settings right now.
.action = Try again in a moment. If it keeps happening, check which process holds { $path }.

error-config-unsupported-schema = This configuration was written by a newer version of { app-name }.
.action = Update { app-name }, or move { $path } aside to start from defaults. Ephervex will not guess at a schema it does not know.

# ADR 0004: secrets belong in the desktop keyring, never in a file that users
# routinely attach to bug reports.
error-config-secret-rejected = Refusing to save a credential into the configuration file.
.action = The key { $key } looks like a secret. Secrets are stored in the system keyring instead, and configuration only records that one exists.

## Organization errors

error-organization-unreadable = The favorites, groups and icons file could not be read.
.action = Check that { $path } exists and is readable. Favorites, groups and icons are not applied until it is.

error-organization-unwritable = Favorites, groups and icons could not be saved.
.action = Check that { $path } is writable and that the filesystem is not full.

error-organization-busy = Another Ephervex window or command is saving favorites, groups or icons right now.
.action = Try again in a moment. If it keeps happening, check which process holds { $path }.

## Group and icon errors

error-group-name-taken = A group named { $name } already exists.
.action = Group names are compared without regard to case. Choose a different name.

error-group-not-found = That group does not exist.
.action = List the groups to see their names. It may have been deleted already.

error-icon-unreadable = The icon file could not be read.
.action = Check that the file exists and that you can read it.

error-icon-not-a-file = The icon path is not a file.
.action = Pick a PNG or JPEG image file.

error-icon-too-large = The icon file is too large.
.action = Pick an image smaller than { $limit_mib } MiB.

error-icon-unsupported-format = Only PNG and JPEG images can be used as icons.
.action = Convert the image to PNG or JPEG and pick it again.

error-icon-not-an-image = The icon file is not a readable image.
.action = Pick a PNG or JPEG image that opens in an image viewer.

error-icon-too-many-pixels = The icon image is too large.
.action = Pick a smaller image. An icon picture can be at most { $limit } pixels on a side and { $megapixels } megapixels in total.

## Artifact cache errors

# The cache holds re-downloadable copies, so every one of these leaves the cache
# larger than its budget rather than risking a file something is still using.
error-artifact-cache-busy = The reusable artifact cache is in use right now.
.action = Wait for the current download or installation to finish, then try again.

error-artifact-cache-lock-unusable = Ephervex could not claim the artifact cache for maintenance.
.action = Check permissions on { $path }.

error-artifact-cache-scan-failed = The reusable artifact cache could not be read.
.action = Check permissions on { $path }. Nothing was removed.

error-artifact-cache-limit-too-large = That cache limit is larger than Ephervex can store.
.action = Choose at most { $maximum }. The limit you had is unchanged.

error-artifact-cache-limit-too-small = That cache limit is too small to be useful.
.action = Choose at least { $minimum }. The limit you had is unchanged.

error-artifact-cache-limit-malformed = That cache limit is not a whole number.
.action = Enter a whole number and pick a unit. The limit you had is unchanged.

## Path resolution errors (ADR 0003)

error-paths-no-home-directory = Ephervex could not work out where your home directory is.
.action = Set HOME, or set the XDG base directory variables explicitly.

error-paths-directory-creation = A required directory could not be created.
.action = Check permissions on { $path }.

error-paths-launch-directory-refused = A folder this launch needs is a link or a file where Ephervex needs a folder.
.action = Move or remove { $path }, then launch again.

error-paths-not-utf8 = A path Ephervex has to store is not valid UTF-8.
.action = Ephervex refuses rather than saving a different path. Use a location whose names are valid UTF-8, or correct the XDG and TMPDIR variables if this is one of Ephervex's own directories: { $path }.

## Index and migration errors 

error-index-unopenable = The launcher index database could not be opened.
.action = Check permissions on { $path }. Instances are recoverable without it: their own metadata files are the source of truth.

error-index-query-failed = The launcher index database reported an error.

error-index-migration-failed = The launcher index database could not be upgraded to the current schema.
.action = Move { $path } aside and restart. Ephervex rebuilds the index by scanning your persistent instances.

error-index-schema-from-future = The launcher index database was written by a newer version of { app-name }.
.action = Update { app-name }. Ephervex will not downgrade a schema it does not understand.

## Registry errors 

error-registry-instance-unknown = No such instance.
error-registry-server-unknown = No such server.

# The record is listed, but its directory holds another record's metadata.
error-registry-instance-metadata-foreign = The metadata at { $path } belongs to a different instance.
.action = The directory was probably copied from another instance, so this one cannot be changed or moved. Delete the instance and keep its files to remove the record without using that metadata.

error-registry-server-metadata-foreign = The metadata at { $path } belongs to a different server.
.action = The directory was probably copied from another server, so this one cannot be changed or moved. Delete the server and keep its files to remove the record without using that metadata.

error-registry-metadata-unwritable = The instance metadata file could not be written.
.action = Check that { $path } is writable. Ephervex writes this file before touching the index so a crash leaves a recoverable instance rather than a dangling record.

error-registry-metadata-unreadable = The instance metadata file could not be read.

error-registry-metadata-invalid = The instance metadata file is not valid Ephervex metadata.

error-registry-metadata-unsupported-version = The instance metadata at { $path } was written by a newer version of { app-name }.

error-registry-metadata-written-by-newer = The instance metadata at { $path } names a value only a newer version of { app-name } knows.
.action = Open the instance with the version that created it.

error-registry-index-row-written-by-newer = "{ $name }" names a value only a newer version of { app-name } knows, so it is not listed.
.action = Open it with the version that created it.

error-registry-index-row-invalid = The saved entry for "{ $name }" could not be read, so it is not listed.

error-registry-root-occupied = That instance directory already contains files.
.action = Choose a different name, or remove { $path } first.
error-registry-instance-id-taken = An instance with that id already exists.
.action = Start the import again.

error-registry-host-busy = That instance or server is being started or changed by another operation, such as a snapshot restore, a move to another storage location, or a deletion.
.action = Wait for the other operation to finish, then try again.

error-registry-host-not-claimed = That change was not reserved for this instance or server.

error-registry-recipe-busy = Another { app-name } window or command is still changing the mods of that instance or server.
.action = Wait for it to finish, then try again.

error-registry-restore-unfinished = That instance has an interrupted snapshot restore that has not been recovered yet.
.action = Restart { app-name } so it can recover the restore, then try again.

error-registry-host-guard-unusable = The lock that keeps changes to one instance or server apart could not be used.
.action = Check that { $path } can be written, then try again.

# Moving an instance or server to another storage location (ADR 0025). The
# cause picks the sentence, and { $reason } is the operating system's own text.
error-move-name-too-long = A file or folder name is too long for the location the files are moving to.
.action = Shorten the name of { $path }, or delete it, then try again. Some filesystems, such as an encrypted home directory, allow shorter names than others. The system reported: { $reason }.

error-move-permission-denied = Ephervex is not allowed to move one of the files.
.action = Check the permissions on { $path } and on the location the files are moving to, then try again. The system reported: { $reason }.

error-move-read-only = The move reached a read-only filesystem.
.action = Make the location holding { $path } writable, or choose another storage location, then try again. The system reported: { $reason }.

error-move-failed = The files could not be moved to the new storage location.
.action = The failure was at { $path }. The system reported: { $reason }.

# A persistent instance whose directory vanished keeps its record rather than
# being deleted, so "the files are gone" has to read differently
# from "no such instance".
error-registry-root-missing = That instance's files are no longer on disk.
.action = Ephervex expected them at { $path } and has kept the record. Restore the directory, or delete the instance to remove the record too.

# The destination filesystem caps a file name's length in bytes, so a tree with
# longer names cannot be moved there. $limit and $count are numbers, $examples
# is a few paths, one per line, and $path is the destination.
error-registry-name-limit-exceeded =
    Nothing was moved. The destination allows file names of at most { $limit } bytes, and { $count } of its files or folders have longer names, for example:
    { $examples }
.action = Nothing was changed. Shorten or remove those files, or store { app-name } data on a filesystem that allows longer names. The destination is { $path }.

## Instance duplication, storage, and folders 

instance-duplicated = Duplicated as { $name }.

# $value is a URL with its query and fragment removed.
import-downloaded-pack = Downloaded the pack from { $value }.

# $name is user-authored, $path is a filesystem path. Untranslated.
# Moving preserves the instance, so there is no counterpart to
# instance-duplicate-skipped-links below: a move keeps a linked folder as a
# link rather than copying what it points at.
instance-made-persistent = { $name } is now stored permanently at { $path }.
# $lines is how many of a server's output lines were not shown because they
# arrived faster than they could be read.
server-output-dropped = { $lines ->
        [one] 1 line of server output was skipped.
       *[other] { $lines } lines of server output were skipped.
    }
# $detail is the technical reason the server's captured output cannot be read.
server-output-capture-unavailable = Captured output is unavailable: { $detail }
# $lines is how many captured lines the retention limits removed. The output
# listed starts after them.
server-output-pruned = { $lines ->
        [one] 1 older line of captured output was removed to stay within the retention limits.
       *[other] { $lines } older lines of captured output were removed to stay within the retention limits.
    }
# $since is the timestamp of the oldest captured line that is still kept.
server-output-pruned-since = { $lines ->
        [one] 1 older line of captured output was removed to stay within the retention limits. The earliest line kept is from { $since }.
       *[other] { $lines } older lines of captured output were removed to stay within the retention limits. The earliest line kept is from { $since }.
    }
server-output-pruned-while-reading = Part of the captured output was removed while it was being read, so some lines are missing.
server-made-persistent = { $name } moved with it, to { $path }.
server-not-made-persistent = { $name } could not be moved and is still temporary: { $value }
# Following a symlinked folder could copy a shared mods directory, or walk out
# of the instance entirely, so the copy skips it and says so.
instance-duplicate-skipped-links = { $count ->
        [one] { $count } linked folder was not copied.
       *[other] { $count } linked folders were not copied.
    }
.action = The copy points at nothing where the original had a link. Recreate it by hand if the instance needs it.

# Used for both a client instance and a server, so it names neither.
instance-folder-unavailable = That folder does not exist yet.
.action = { $folder } appears once the game has written it, and Ephervex will not create an empty one that suggests otherwise.

# A change to an instance that was saved while syncing its metadata directory
# to disk failed. $detail is the operating system's description of the failure.
instance-change-not-durable = The change was saved, but its metadata directory could not be synced to disk, so it may be lost if the machine loses power: { $detail }

# A change to an instance that was saved while updating the instance index
# failed. $detail describes the failure.
instance-change-index-out-of-sync = The change was saved, but the instance index could not be updated, so lists may show the old value until the next reconciliation: { $detail }

# $name is a server name, $warning is the sentence of server-change-not-durable
# or server-change-index-out-of-sync.
server-made-persistent-warning = { $name }: { $warning }

## Logs and crash reports
#
# File names, paths, byte counts, and the text of a log or crash report are
# shown exactly as written and are never translated.

diagnostics-nothing-recorded = Nothing has been written here yet.

# $returned and $total are byte counts.
diagnostics-window-truncated = Showing { $returned } of { $total } bytes.
diagnostics-window-lossy = Some bytes are not text and were replaced so the rest stays readable.

diagnostics-search-no-matches = Nothing in this part of the file matches.
# $matches is how many matches were shown before the limit stopped the search.
diagnostics-search-truncated = Stopped after { $matches } matches. Narrow the search or raise the limit to see more.

error-diagnostics-directory-unreadable = That log folder could not be read.
.action = Check the folder and its permissions.
error-diagnostics-file-missing = That file is no longer there.
.action = Logs rotate and crash reports can be deleted. Refresh the list and try again.
error-diagnostics-file-unreadable = That file could not be read.
.action = Check the file and its permissions.
error-diagnostics-file-refused = Ephervex will not open that file.
.action = Only regular files inside the instance's, the server's, or the launcher's own log and crash-report folders can be opened.

## Global Minecraft preferences 

preferences-none-managed = No global Minecraft preferences are applied to new instances.
preferences-managed-count = { $count ->
        [one] { $count } preference is applied to new instances.
       *[other] { $count } preferences are applied to new instances.
    }
preference-set = { $preference } is now applied to new instances, as { $value }.
preference-unmanaged = { $preference } is no longer applied to new instances. Its value is remembered.
# Applied once, when the instance is created; never synchronized afterwards.
preferences-applied = Applied { $count ->
        [one] { $count } global preference
       *[other] { $count } global preferences
    } to the new instance.
preferences-unsupported-for-version = Minecraft { $version } has no setting for { $preference }, so it was not applied.
# $version is the new release and $from the earlier release whose data was used.
preferences-borrowed-for-version = Ephervex has no data for Minecraft { $version } yet, so the preferences were written the way Minecraft { $from } stores them.
# "Unknown" is not "unsupported": nothing established how this release stores
# the setting.
preferences-unverified-for-version = How Minecraft { $version } stores { $preference } has not been verified, so it was not applied.
preferences-value-not-applied = Minecraft { $version } cannot store the configured { $preference }, so it was not applied.
preferences-language-unverified = The languages Minecraft { $version } offers could not be checked, so { $preference } was not applied.
preferences-language-absent = Minecraft { $version } does not offer that language, so { $preference } was not applied.

# $line is the 1-based line number in the text the user typed.
preferences-raw-line-missing-separator = Line { $line } has no ":" between the key and the value, so it was not written.
preferences-raw-line-empty-key = Line { $line } has no key before the ":", so it was not written.
preferences-raw-line-control-character = Line { $line } contains a control character, so it was not written.
preferences-raw-line-data-version = Line { $line } sets the data version. Ephervex writes that itself for the Minecraft release, so the line was not written.

error-options-compatibility-invalid = The Minecraft settings compatibility data could not be used.
.action = Ephervex is using the data it shipped with. No settings file was changed.

error-options-feed-unavailable = The published Minecraft settings compatibility data could not be updated.
.action = Ephervex is using the data it already has. Newly released Minecraft versions may not receive managed settings until this succeeds.

error-options-unreadable = The instance's Minecraft settings file could not be read.
.action = Check that { $path } is readable. Ephervex will not replace a settings file it could not read first.

error-options-unwritable = The instance's Minecraft settings file could not be written.
.action = Check that { $path } is writable.

# $syntax is a literal input format, not prose to translate.
error-options-preference-value-invalid = That is not a usable value for this setting.
.action = Expected { $syntax }.

# $preference is a stable setting id and is never translated.
error-options-preference-value-unusable = The configured value for { $preference } cannot be used for this setting.
.action = Choose a value this setting accepts and save again.

error-options-preference-unrecognized = That is not a Minecraft setting this version of Ephervex offers.
.action = Check the setting name, or update Ephervex.

error-options-preference-catalog-invalid = The Minecraft settings this version of Ephervex offers could not be read.
.action = No settings file was changed. Reinstall Ephervex if this persists.

## Minecraft version metadata 
#
# Version ids, release channels, and file paths are never translated; they are
# passed in as arguments.

minecraft-versions-list-empty = No supported Minecraft releases were found.

minecraft-versions-list-count = { $count ->
        [one] { $count } supported release
       *[other] { $count } supported releases
    }

# Shown alongside a version list that could not be refreshed, so the user knows
# what they are looking at rather than watching a spinner.
minecraft-versions-stale = Showing the last version list Ephervex was able to fetch. Mojang could not be reached.

minecraft-version-id-unrecognized = { $version } uses a version-numbering scheme this build does not know. It is listed because Mojang published it after { $minimum }.

## Minecraft metadata errors 

error-minecraft-manifest-unavailable = The Minecraft version list could not be fetched, and no cached copy is available.
.action = Check your network connection and try again. Instances that are already installed can still be launched.

error-minecraft-manifest-invalid = Mojang returned something that is not a Minecraft version manifest.
.action = This is usually a captive portal or a proxy answering instead of Mojang. Try again once you have real internet access.

error-minecraft-version-unknown = That Minecraft version is not in Mojang's version list.
.action = Check the version id. Only released versions appear in the list.

error-minecraft-version-unsupported = That Minecraft version is older than Ephervex supports.
.action = Ephervex supports Minecraft releases from 1.12.2 onward.

error-minecraft-version-not-a-release = That is a snapshot, pre-release, or release candidate rather than a Minecraft release.
.action = Ephervex deliberately offers only released versions, so that a reproduction can be repeated later against the same build.

error-minecraft-version-metadata-unavailable = The metadata for that Minecraft version could not be fetched.
.action = Check your network connection and try again.

# Verifying the SHA-1 Mojang publishes for each version document is a release
# blocker, not a nicety.
error-minecraft-version-metadata-corrupt = The metadata Mojang served for that version did not match the checksum Mojang published for it.
.action = Ephervex refused the file rather than using it. If this repeats, something between you and Mojang is rewriting the response.

error-minecraft-cached-version-metadata-damaged = The copy of that Minecraft version's metadata saved on this computer is damaged.
.action = Nothing was downloaded to cause this. Launch the version or create an instance with it again so Ephervex fetches a fresh copy, or delete the file from the metadata cache.

error-minecraft-version-metadata-invalid = The metadata for that Minecraft version could not be understood.

error-minecraft-version-metadata-unreadable = The cached metadata for that Minecraft version could not be read.
.action = Check permissions on { $path }, or delete the file so Ephervex fetches it again.

error-minecraft-language-catalog-unavailable = The list of languages that Minecraft version offers could not be resolved.
.action = The instance is unaffected. Ephervex leaves the managed language setting alone rather than claiming a language the release may not have.

error-minecraft-asset-index-invalid = That version's asset index could not be understood.

error-minecraft-metadata-incomplete = That version's metadata is missing something a launch needs.
.action = Mod-loader version files extend an exact vanilla parent rather than standing alone. Ephervex refuses a raw or mismatched child document.

error-minecraft-metadata-url-invalid = Mojang's metadata contains a download address Ephervex will not use.
.action = Ephervex only downloads over HTTPS and never from an address that embeds credentials.

error-minecraft-cache-key-invalid = A download could not be given a safe location in the cache.

## Java runtime errors 

# the missing-compatible-Java case: the next step is a compatible runtime or a
# managed download, never a near-miss the launcher picked on the user's behalf.
error-java-no-compatible-runtime = None of the Java runtimes on this computer can run that Minecraft version.
.action = Let Ephervex download a compatible Java runtime, or install one yourself and refresh the list.

error-java-pinned-incompatible = The Java runtime chosen for this instance cannot run that Minecraft version.
.action = Clear the Java override so Ephervex picks a compatible runtime, or point it at one that matches.

error-java-explicit-incompatible = The Java runtime given for this run cannot run that Minecraft version.
.action = Leave out the Java path so Ephervex picks a compatible runtime, or give one that matches.

error-java-plan-version-mismatch = This host runs Minecraft { $version }, not { $requested }.
.action = Leave out the Minecraft version to plan for { $version }, or leave out the host to plan for { $requested } alone.

error-java-plan-version-missing = No Minecraft version was given to plan Java for.
.action = Name a Minecraft version, an instance, or a server.

error-java-runtime-unusable = That path is not a usable Java runtime.
.action = Point Ephervex at the `java` program itself, usually inside a `bin` folder.

error-java-auto-detect-disabled = Automatic Java detection is turned off and no Java path is set.
.action = Turn automatic detection back on in Settings, or set a preferred Java path.

error-java-managed-download-disabled = No installed Java runtime is compatible, and automatic Java downloads are turned off.
.action = Turn on "Auto-download compatible Java" in Settings, or install a matching Java runtime yourself.

error-java-managed-arch-unsupported = No Java runtime is published for this computer's processor architecture.
.action = Install a Java runtime through your distribution's package manager instead.

error-java-managed-api-unusable = The Java download service address is not usable.

error-java-managed-index-unavailable = The list of downloadable Java runtimes could not be fetched.
.action = Check your network connection and try again. Java runtimes already installed still work.

error-java-managed-index-invalid = The Java download service returned something Ephervex could not understand.

error-java-managed-release-missing = The Java download service publishes no build of that Java version for this computer.

error-java-managed-release-malformed = The published Java build is missing a download address or a checksum.
.action = Ephervex refuses to install a Java runtime it cannot verify.

error-java-managed-download-failed = The Java runtime could not be downloaded.
.action = Check your network connection and try again.

# Extraction limits and traversal checks are security boundaries, and
# a refusal has to say that something was actually wrong with the archive.
error-java-archive-unsafe = The downloaded Java archive tried to write files outside its own folder.
.action = Ephervex refused the archive and installed nothing. If this repeats, something between you and the download service is altering it.

error-java-archive-too-large = The downloaded Java archive is larger than Ephervex is willing to unpack.

error-java-archive-unreadable = The downloaded Java archive could not be read.

error-java-archive-unwritable = A file could not be written while unpacking the Java runtime.
.action = Check free space and permissions on { $path }.

error-java-archive-empty = The downloaded Java archive contained nothing Ephervex could install.

error-java-managed-extraction-failed = Unpacking the Java runtime did not finish.
error-java-managed-canceled = Installing the Java runtime was canceled.

error-java-managed-runtime-unusable = The downloaded Java runtime could not be started.
.action = Ephervex did not use it. Try again, or install a Java runtime through your distribution's package manager.

error-java-managed-install-blocked = Something Ephervex cannot safely replace is in the way of this Java runtime.
    .action = Delete { $path } and try again.

error-java-managed-cache-key-invalid = The Java runtime could not be given a safe location in the cache.

error-java-not-managed = That Java runtime is not one Ephervex installed, so it cannot be removed here.
    .action = Remove it the way it was installed: through your distribution's package manager, SDKMAN, or whatever placed it.

error-java-io = A file needed for the Java runtime could not be written.
    .action = Check free space and permissions on { $path }.

error-java-settings-invalid = Java memory settings are invalid: minimum { $minimum } MiB ({ $minimum_layer ->
        [override] set by the override
       *[global] from the global settings
    }), maximum { $maximum } MiB ({ $maximum_layer ->
        [override] set by the override
       *[global] from the global settings
    }).
    .action = Use positive values and make the maximum at least the minimum. When an override is involved, change it or the global settings it combines with.

error-java-probe-not-executable = That Java program could not be started.

error-java-probe-unintelligible = That program did not report a Java version.

error-java-probe-timed-out = That Java program did not respond in time.

## Java runtime output 

java-runtimes-list-empty = No Java runtimes were found on this computer.

java-runtimes-list-count = { $count ->
        [one] { $count } Java runtime
       *[other] { $count } Java runtimes
    }

java-runtime-probe-failed = { $path } could not be identified as a Java runtime.

## Authentication errors 
#
# The refusals here are shaped around what the user has to go and do, because
# that is what actually differs between them. "Authentication failed" would be
# accurate for all of these and useful for none.

error-auth-client-id-missing = Ephervex has no Microsoft application ID to sign in with.
.action = Set a Microsoft Client ID in Settings → APIs, or reinstall a build that ships one.

error-auth-client-id-invalid = That is not a valid Microsoft application ID.
.action = A Client ID looks like 00001111-aaaa-2222-bbbb-3333cccc4444. Copy it from the Overview page of your Azure app registration.

error-auth-endpoint-unusable = A Microsoft sign-in address could not be built.

error-auth-unreachable = Ephervex could not reach the Microsoft sign-in service.
.action = Check your network connection and try again. Instances you already have still work offline.

error-auth-unexpected-response = The sign-in service returned something Ephervex could not understand.
.action = If it keeps happening, the sign-in process has probably changed and Ephervex needs an update.

# Split from the message above on purpose: only one of the two is fixed by
# waiting, and promising that it is when it is not sends the user into a retry
# loop that can never succeed.
error-auth-service-unavailable = A sign-in service is temporarily unavailable.
.action = Try again in a few minutes.

error-auth-microsoft-rejected = Microsoft refused the sign-in request.

error-auth-declined = The sign-in was canceled.
.action = Start the sign-in again and approve the permission request to continue.

error-auth-device-code-expired = The sign-in code expired before it was used.
.action = Start the sign-in again. A code is only valid for about fifteen minutes.

error-auth-timed-out = Nobody finished signing in.
.action = Start the sign-in again and finish it before the time limit runs out.

error-auth-state-mismatch = That sign-in response did not belong to this request.
.action = Close any leftover sign-in tabs and start again.

error-auth-redirect-listener = Ephervex could not open a local port to receive the sign-in.
.action = Sign in with a device code instead, which needs no local port.

error-auth-canceled = The sign-in was stopped.

error-auth-xbox-authentication-failed = Xbox Live would not accept this Microsoft account.
.action = Check that you signed in with the account that owns Minecraft, and try again.

# The XSTS refusals. Each one sends the user somewhere different, which is the
# entire reason they are not one message.
error-auth-xbox-no-account = This Microsoft account has no Xbox profile.
.action = Create an Xbox profile for this account at xbox.com, then sign in again.

error-auth-xbox-account-banned = This account is banned from Xbox Live.
.action = Minecraft sign-in goes through Xbox Live, so this has to be resolved with Xbox support.

error-auth-xbox-country-unavailable = Xbox Live is not available in this account's country or region.

error-auth-xbox-adult-verification = This account needs to complete age verification before it can use Xbox Live.
.action = Finish the verification at xbox.com, then sign in again.

error-auth-xbox-child-account = This is a child account and must be added to a Microsoft Family before it can sign in.
.action = Ask the family organiser to add this account to their Family group.

error-auth-xbox-denied = Xbox Live refused to authorize this account for Minecraft.

error-auth-xbox-user-hash-missing = Xbox Live's response was missing information Ephervex needs to continue.

error-auth-minecraft-login-rejected = Minecraft would not accept the Xbox sign-in.
.action = Sign in again. If it keeps happening, check that this account can play Minecraft: Java Edition at minecraft.net.

error-auth-minecraft-unavailable = Minecraft's sign-in service is temporarily unavailable.
.action = Try again in a few minutes.

# Not a problem with the user, the account, or the sign-in - a property of the
# Azure application registration. No amount of signing in again changes it, so
# the next step is the approval form and nothing else. $url and $client_id are
# technical values shown verbatim.
error-auth-minecraft-api-not-approved = Minecraft has not approved this copy of Ephervex to sign you in.
.action = Microsoft must approve an application before it may use the Minecraft API. Apply at { $url } using Client ID { $client_id }. Signing in again will not help until it is approved.

error-auth-game-not-owned = This Microsoft account does not own Minecraft: Java Edition.
.action = Sign in with the account that owns the game, or buy it at minecraft.net.

# Not the same refusal, and telling this user they do not own the game would be
# false: they do, through Game Pass. They just have no Java Edition profile yet.
error-auth-game-pass-setup-required = This account reaches Minecraft through Game Pass but has no Java Edition profile yet.
.action = Open the official Minecraft Launcher once and start Java Edition to create the profile, then sign in here again.

# No Java Edition profile was found and the entitlement store did not answer, so
# nothing is known about ownership. This must not advise buying the game.
error-auth-game-ownership-unconfirmed = Ephervex could not confirm whether this account owns Minecraft: Java Edition.
.action = The Minecraft entitlement service did not respond. Try again in a few minutes.

error-auth-profile-unavailable = Your Minecraft profile could not be read.
.action = Check your network connection and try again.

error-auth-profile-malformed = Minecraft returned a profile Ephervex could not read.

error-auth-secret-storage-unavailable = Ephervex cannot reach secure storage for your sign-in on this computer.
.action = Install and unlock a keyring such as GNOME Keyring or KWallet and try again, or sign in for this session only. Ephervex will never write your credentials to a file.

error-auth-credential-change-busy = Another Ephervex window or command is changing sign-in credentials right now.
.action = Try again in a moment. If it keeps happening, check which process holds { $path }.

error-auth-credential-change-unavailable = Ephervex cannot safely change your sign-in right now.
.action = Check that { $path } can be created and written, then try again.

error-auth-credential-store-failed = The system keyring could not be used.
.action = Check that your keyring is unlocked, then try again.

error-auth-credential-blank = No value was entered.
.action = Paste the credential and try again. Nothing was changed.

error-auth-not-signed-in = No Microsoft account is signed in.
.action = Sign in with your Microsoft account before launching Minecraft.

error-auth-account-mismatch = The saved Microsoft sign-in belongs to a different account.
.action = Sign in again to replace it.

error-auth-reauthentication-required = Your saved Microsoft sign-in is no longer valid.
.action = Sign in again. This happens when a sign-in expires or is revoked.

## Authentication progress and status 

auth-stage-microsoft = Signing in with Microsoft
auth-stage-xbox-live = Authenticating with Xbox Live
auth-stage-xsts = Authorizing for Minecraft
auth-stage-minecraft-login = Signing in to Minecraft
auth-stage-entitlements = Checking your Minecraft entitlements
auth-stage-profile = Reading your Minecraft profile

auth-storage-keyring = Saved in the system keyring
auth-storage-session-only = This session only

auth-signed-out = Not signed in.
# $name is the account's Minecraft profile name and is never translated.
auth-signed-in = Signed in as { $name }.
auth-session-only-warning = This sign-in is not saved and will be forgotten when Ephervex closes.

# $url is an address to open; shown verbatim.
auth-open-browser = Open this address to sign in: { $url }
# $code is Microsoft's short device code and $url is where to enter it.
auth-device-code-prompt = Go to { $url } and enter the code { $code }.
auth-logged-out-credential-deleted = Signed out and deleted the saved credential.
# Shown when the keyring could not be reached: the credential may still be there.
auth-logged-out-credential-pending = Signed out. The keyring could not be reached, so any saved credential will be deleted once it is available.
auth-logged-out-no-credential = Signed out. There was no saved credential to delete.
auth-nothing-to-log-out-of = No account was signed in.

## Accounts 
#
# Several accounts may exist at once, and exactly one of them is the default a
# launch uses. Which kind an account is has to be visible everywhere it is
# shown: an offline account cannot join an online-mode server, and a user who
# cannot tell them apart will not understand why.

account-kind-microsoft = Microsoft
account-kind-offline = Offline

accounts-list-empty = No accounts yet.

accounts-list-count = { $count ->
        [one] { $count } account
       *[other] { $count } accounts
    }

# $name is a Minecraft player name and is never translated.
account-added-offline = Added the offline account { $name }.
account-default-set = { $name } is now the default account.

# An offline account is not "signed in" to anything, and saying so would imply
# it can do things it cannot - such as join an online-mode server.
account-active-offline = Using the offline account { $name }.
account-removed = Removed the account { $name }.
account-removed-with-credential = Removed the account { $name } and deleted its saved credential.
# Shown when the keyring could not be reached: the credential may still be there.
account-removed-credential-pending = Removed the account { $name }. The keyring could not be reached, so any saved credential will be deleted once it is available.

# An offline account has no credential at all - this is not a missing or
# degraded one. Offline accounts have no credential material to store.
auth-storage-none-needed = No credential needed
auth-storage-not-saved = Not saved
auth-storage-unknown = Unknown, secret storage is unavailable

error-auth-offline-name-invalid = That is not a usable Minecraft player name.
.action = Use 3 to 16 characters: letters, digits, or underscores. Minecraft does not accept spaces or punctuation.

error-auth-offline-account-exists = An offline account with that name already exists.
.action = An offline account's identity is derived from its name, so a second one would be the same player. Pick a different name.

error-auth-account-unknown = No account matches that name or ID.
.action = Run `ephervex account list` to see the accounts this installation has.

error-auth-account-ambiguous = More than one account has that name.
.action = Use the account's UUID instead. `ephervex account list` shows it.

## Launching 
#
# Minecraft's own log output, version ids, paths, and Java flags are never
# translated; they reach the user verbatim.

# Deliberately unparameterized: `LaunchEvent::Preparing` and `Starting` are
# emitted before and after the version has been resolved respectively, and a
# message that asks for an argument its event cannot supply renders the
# placeholder in the user's face.
launch-preparing = Preparing the launch...
launch-starting = Starting Minecraft...
launch-stopping = Stopping Minecraft...

# $name is a Minecraft player name and is never translated.
launch-account-offline = Launching as { $name } (offline). This account cannot join online-mode servers.
launch-account-microsoft = Launching as { $name }.

# $lines is how many of Minecraft's output lines were not shown because they
# arrived faster than they could be read.
launch-output-dropped = { $lines ->
        [one] 1 line of Minecraft output was skipped.
       *[other] { $lines } lines of Minecraft output were skipped.
    }

launch-exited-cleanly = Minecraft exited normally.
# $code is the process exit status.
launch-exited-with-code = Minecraft exited with code { $code }.
# $signal is a POSIX signal number.
launch-exited-with-signal = Minecraft was stopped by signal { $signal }.

launch-dry-run = Prepared the launch without starting Minecraft.
# $pid is the Minecraft process id.
launch-detached = Minecraft is running in the background as process { $pid }. End it with `ephervex instance stop`.

# The command line is shown with the access token replaced, always
launch-command-redacted = The access token is not shown.
launch-connect-starting-server = Starting linked server { $server }...
launch-connect-reusing-server = Reusing linked server { $server }.
launch-connect-waiting = Waiting for the server at { $target }...
launch-connect-ready = The server is ready at { $target }.
launch-connect-stopping-server = Stopping linked server { $server }. Press Ctrl-C to kill it.
launch-connect-server-stopped = Linked server { $server } stopped.
launch-connect-killing-server = Killing linked server { $server }...

operation-launching-minecraft = Launching Minecraft
operation-starting-server = Starting the server
# The phases a long operation moves through, named so a waiting user can see
# which one is running.
operation-stage-reading-archive = Reading the archive
operation-stage-resolving-files = Resolving files with the provider
operation-stage-downloading-files = Downloading files
operation-stage-extracting-overrides = Extracting the pack's own files
operation-stage-retaining-source = Keeping the pack's source
operation-stage-applying-settings = Applying settings
operation-stage-publishing = Finishing up
operation-stage-installing-server = Installing the linked server
operation-stage-installing-server-pack = Installing the server files
operation-stage-relocating-files = Moving the files
operation-stage-preparing-environment = Preparing exact environment
operation-importing-pack = Importing modpack
operation-installing-mods = Installing mods
operation-installing-java = Installing Java
operation-replacing-java = Updating Java
operation-creating-server = Creating server
operation-promoting-instance = Making the instance persistent
operation-downloading-pack = Downloading the pack
operation-restoring-mod = Putting the mod back
operation-creating-instance = Creating instance

# $operation identifies one background task. It is shown so a user can find the
# same task in the launcher log, and is never translated.
operation-identifier = Operation { $operation }

## Launch errors 

error-launch-already-running = That instance is already being launched.
.action = Close the running copy first. Two Minecraft processes in one instance directory overwrite each other's saves and options.

error-launch-lock-busy = That instance is already being started or stopped.
.action = Try again in a moment. If it keeps happening, check which process holds { $path }.

error-launch-lock-lost = This launch no longer holds its instance.
.action = Another launch or a force stop took over the instance while this one was preparing, so the game was not started. Launch again.

error-launch-lock-unusable = Ephervex could not claim the instance for launching.
.action = Check permissions on { $path }.

error-launch-id-invalid = That launch handle cannot be used.
.action = A handle must be one or more letters, digits, "-" or "_".

error-launch-id-numeric = A launch handle cannot be only digits.
.action = The handle is a name you pick for the new launch, not the process id of the launch it runs beside. Use letters too, for example "second".

error-launch-id-reserved = The launch handle "first" names the instance's first launch.
.action = Pick another name for the new launch, for example "second".

error-launch-invalid-version-metadata = That version's metadata does not describe something Ephervex can launch.
.action = The loader metadata may not match its declared Minecraft parent. Ephervex refuses rather than constructing an approximate launch.

# $loader is a product name and stays untranslated.
error-launch-loader-not-supported = This build does not support the { $loader } loader.
.action = Ephervex refuses to substitute Vanilla or another loader because that would not reproduce the selected instance.

error-launch-incompatible-native-library = This version selects native libraries that do not support your Linux CPU architecture.
.action = Run this instance on a compatible machine. Ephervex keeps the selected versions and does not substitute native downloads.

error-launch-missing-native-artifact = A required native library is missing from this version's download information.
.action = Report the incomplete download information to the version's provider.

error-launch-download-failed = A file Minecraft needs could not be downloaded.
.action = Check your network connection and try again. Nothing partial or unverified is kept, so a retry starts clean.

error-launch-artifact-mismatched = A file Minecraft needs arrived with the wrong contents.
.action = Ephervex refused it rather than launching with a file it cannot vouch for. Nothing unverified was kept. If it happens again the source is serving the wrong file, and retrying will not change that.

error-loader-metadata-unavailable = Loader version information is unavailable.
.action = Check the network connection. Ephervex will use a cached copy when one exists.
error-loader-metadata-invalid = Loader version information could not be understood.
.action = The provider may have changed its format. Ephervex refused to guess.
error-loader-version-unavailable = The requested loader version is unavailable.
.action = Choose an available exact build. Stable is not replaced with Latest automatically.
# $since is the oldest Minecraft release the loader was ever published for.
error-loader-never-published = { $loader } has no builds for Minecraft { $minecraft }.
.action = { $loader } was first published for Minecraft { $since }. Choose that release or a newer one, or choose a different loader.
error-loader-identity-mismatch = The downloaded loader installer does not match the requested Minecraft or loader version.
.action = Ephervex refused the installer instead of installing different software.
error-loader-installer-invalid = The loader installer uses an unsupported or unsafe format.
.action = Check for an Ephervex update before trying this installer again.
# $version is the exact loader build whose installer uses the unsupported format.
error-loader-installer-format-unsupported = { $loader } { $version } for Minecraft { $minecraft } uses an older installer format that Ephervex does not support.
.action = Choose a newer { $loader } build for this Minecraft version. Ephervex does not substitute a different build.
error-loader-installer-library-conflict = The loader installer declares two different files for library { $library }.
.action = Ephervex refused the installer instead of choosing one. Choose a different loader build.
error-loader-download-failed = A file required by the loader could not be downloaded or verified.
.action = Check the network connection and retry. Partial or unverified files are not kept.
error-loader-version-metadata-invalid = The loader's launch metadata could not be merged with Minecraft.
.action = Ephervex refused to launch with incomplete or conflicting metadata.
error-loader-io = The loader installation could not be written.
.action = Check permissions and free disk space at { $path }.
error-loader-processor-failed = A loader installation processor failed.
.action = Review the technical details. Ephervex removed the incomplete staging directory.
error-loader-server-target-occupied = The server installation target is not empty.
.action = Choose an empty directory so existing server data cannot be overwritten.

error-launch-asset-index-invalid = The asset index for that version could not be understood.
.action = Ephervex refused it rather than launching a game with no sounds or textures and no reason on screen.

error-launch-natives-unreadable = One of the native library archives could not be read.
.action = Delete { $path } so Ephervex fetches it again.

error-launch-natives-unsafe-path = A native library archive contained a file that would be written outside the launcher's own directories.
.action = Ephervex refused the archive. This should never happen with Mojang's own files; please report it.

error-launch-natives-too-large = A native library archive is larger than Ephervex will unpack.
.action = Ephervex refused it rather than filling the disk.

error-launch-natives-write = The native libraries could not be written.
.action = Check permissions and free space at { $path }.

# $placeholder is the unresolved token, verbatim from Mojang's metadata.
error-launch-unresolved-placeholder = Minecraft's launch arguments contain a value this build of Ephervex does not know how to fill in.
.action = This means Mojang added something new. Ephervex refuses rather than passing { $placeholder } to the game unchanged. Please report it.

error-launch-path-not-utf8 = A path Minecraft needs contains bytes that are not valid UTF-8.
.action = Ephervex refuses rather than giving the game a different path. Move the instance or the Ephervex data directory to a path with valid UTF-8 names: { $path }.

error-launch-game-directory = The instance's game directory could not be prepared.
.action = Check permissions and free space at { $path }.

error-launch-process-start = Minecraft could not be started.
.action = Check that { $path } is a working Java runtime. `ephervex java list` shows the ones Ephervex found.

error-launch-hosted-run = The process supervising Minecraft failed: { $detail }
.action = Minecraft may still be running. Check your process list before launching again.
error-launch-process-lost = Ephervex lost track of the Minecraft process.
.action = Minecraft may still be running. Check your process list before launching again.

error-launch-canceled = The launch was canceled.

## Pack import 
#
# Pack names, file paths inside a pack, loader ids, and provider names are all
# untranslated technical text passed in as arguments.

pack-analysis-summary = { $name } - Minecraft { $version }, { $loader }, from { $provider }.
pack-analysis-file-count = { $count ->
        [one] { $count } file is installed automatically.
       *[other] { $count } files are installed automatically.
    }
pack-analysis-optional-count = { $count ->
        [one] { $count } optional file can be selected.
       *[other] { $count } optional files can be selected.
    }
# a client import keeps the server side of the pack rather than
# installing it, so a server can be created from the same recipe later.
pack-analysis-server-preserved = The pack's server files are recorded for later rather than installed.
pack-import-completed = Imported { $name } as { $instance }.
pack-import-files-preserved = { $count ->
        [one] { $count } file was recorded but not installed for this side.
       *[other] { $count } files were recorded but not installed for this side.
    }
# a refused address is reported rather than silently dropped.
pack-import-rejected-addresses = { $count ->
        [one] { $count } download address was refused by the download policy.
       *[other] { $count } download addresses were refused by the download policy.
    }
.action = Ephervex only downloads pack files from the hosts Modrinth's own pack validation accepts.
pack-import-missing-logged-files = { $count ->
        [one] { $count } mod in the mod list could not be downloaded automatically and was left out:
       *[other] { $count } mods in the mod list could not be downloaded automatically and were left out:
    }
pack-analysis-carries-logged-mods = The pack carries a crash report or log with mod hashes. Import with `--logged-mods` to make the instance match it.
pack-import-no-logged-mods = The pack carries no crash report or log with mod hashes for its Minecraft version and loader, so it was imported as published.
pack-import-disabled-unlisted = { $count ->
        [one] { $count } pack mod is not in the mod list and was disabled:
       *[other] { $count } pack mods are not in the mod list and were disabled:
    }
pack-import-unlisted-left-enabled = { $count ->
        [one] { $count } pack mod is not in the mod list but stayed enabled, because it could not be disabled:
       *[other] { $count } pack mods are not in the mod list but stayed enabled, because they could not be disabled:
    }
pack-import-curseforge-not-asked = CurseForge was not searched for them because no API key is set. Set one with `ephervex api set-curseforge-key` and import again to search it too.
pack-recipe-missing = This instance was not imported from a pack, so it has no pack recipe.
pack-recipe-layer-missing = One of the pack's file layers was not kept, so a server made from this recipe would be missing it.

pack-requirement-required = Required
pack-requirement-optional = Optional
pack-requirement-unsupported = Not supported
# Distinct from "Optional": the mod's author declared nothing for this side, so
# Ephervex has nothing to go on and does not guess on their behalf.
pack-requirement-unknown = Not stated

# Why a mod cannot be changed or removed. Each names a different situation, and
# the difference is what tells a user whether to expect this to change.
mod-restriction-pack-owned = The imported pack declares this mod. Turn on Independent mod changes in Settings to change it on its own.
mod-restriction-dependency = Another mod requires this one, so it stays until the mods that need it are removed.
mod-restriction-hand-placed = This jar was added by hand, so Ephervex leaves it alone. Remove it from the mods folder yourself.
mod-restriction-identity-unresolved = Ephervex cannot tell which project this file is, so it has nothing to look up.
mod-restriction-version-unknown = Ephervex cannot tell which release is installed, so it will not guess what to replace.

# What carrying one mod decision to a linked server would do, and why it
# cannot. The exact release the client ends up with is the release every
# selected server is evaluated for, so "a newer release fits this server" is
# never one of these answers.
linked-target-will-install = Will install
linked-target-will-change-version = Will change version
linked-target-will-repair = Will restore its recorded release
linked-target-will-remove = Will remove
linked-target-already-current = Already at this release
linked-target-not-present = Does not have this mod

linked-target-server-unsupported = This mod does not support servers.
linked-target-incompatible-minecraft = This release does not support the server's Minecraft version.
linked-target-incompatible-loader = This release does not support the server's loader.
linked-target-exact-release-unavailable = This exact release cannot be installed on this server.
linked-target-server-not-installed = This server has no installation yet.
linked-target-no-longer-linked = This server is no longer linked to this instance.
linked-target-provider-unavailable = The mod catalog could not be reached, so this server could not be checked.
linked-target-state-unavailable = This server's recorded mods could not be read.
linked-target-isolation-active = This server has an isolation session in progress, so its mods cannot change.
linked-target-pack-owned = This server's pack declares this mod.
linked-target-server-dependency = Another mod on this server requires this one.
linked-target-moves-another-mod = This release would also move another mod on this server that its pack declares or that was chosen directly.

error-artwork-unusable = A mod's icon could not be shown.
.action = The mod itself is unaffected; a generic icon is used instead.
error-loader-family-fixed = { $loader } instances have no loader build to change.
.action = Changing the loader itself is not supported; create an instance with the loader you want.
error-loader-change-blocked-by-mods = { $count ->
    [one] 1 installed mod does not fit the selected loader build.
   *[other] { $count } installed mods do not fit the selected loader build.
}
.action = Change those mods first, or choose to install the build with them left as they are.

error-mod-not-managed = That mod is no longer part of this instance.
.action = Reopen the instance to see its current mods.
error-mod-identity-incomplete = One of this instance's mods has no provider identity, so its dependencies cannot be worked out.
.action = Mods with no identity have to be managed by hand.
error-mod-dependency-not-movable = That change would also move a mod that the pack declared or that you chose. Change that mod's version first.
error-single-instance-unavailable = Ephervex could not reach the launcher that is already running.
.action = The link was not handed over. Close the other Ephervex window and try again.
error-url-handler-unavailable = Ephervex could not change which application opens its links.
.action = Check that your home directory is writable.
error-launcher-url-not-one = That is not an Ephervex link.
error-launcher-url-too-long = That link is far longer than any address Ephervex reads.
error-launcher-url-unknown-action = That link asks for something this version of Ephervex does not do.
.action = Updating Ephervex may add it.
error-launcher-url-no-single-pack = That link does not name exactly one pack to import.
error-pack-url-invalid = That link does not name a pack Ephervex can download.
.action = A pack address has to be an absolute https address with no username or password in it.
error-pack-host-not-trusted = Ephervex has not been told it may download packs from that address.
.action = Open the link again and confirm the address, or import it once with `ephervex import <address> --trust always`.
error-pack-archive-download-failed = The pack could not be downloaded.
.action = Check that the address is still valid and that the machine serving it is reachable.
# $name is the linked server's name.
error-linked-server-running = The linked server { $name } is running.
.action = Nothing was removed. Stop it first, or delete with the option to stop linked servers.
# $name is the linked server's name.
error-linked-server-unstoppable = The linked server { $name } may still be running, and Ephervex cannot stop it.
.action = Nothing was removed. Check it on its server page, then try again.
# $name is the linked server's name.
error-linked-server-not-stopped = Ephervex could not stop the linked server { $name }.
.action = Nothing was removed. Check the server on its server page, then try again.
# $pid is the process that holds the instance.
error-instance-running = That instance is launching or running (process { $pid }).
.action = Wait for the launch to finish and close the game, then try again.
error-instance-already-persistent = That instance is already stored permanently.
.action = Only a temporary instance can be made persistent. Delete it when you no longer need it.
error-server-not-linked = That server does not belong to this instance.
# Server files whose names say they need a different selection. $archive is what
# the files name and $selected what was chosen: loader names, loader builds, or
# Minecraft releases, which stay untranslated.
error-server-archive-needs-loader = These server files carry mods, and a { $selected } server cannot load them. Choose the loader and build the pack was made for.
error-server-archive-loader-differs = These server files were made for { $archive }, not { $selected }. Choose the loader and build the pack was made for, or server files that match this selection.
error-server-archive-loader-version-differs = These server files were made for loader build { $archive }, not { $selected }. Choose that build, or server files that match this selection.
error-server-archive-minecraft-differs = These server files were made for Minecraft { $archive }, not { $selected }. Choose that release, or server files that match this selection.
error-mod-file-missing = That mod's file is not installed, so it cannot be enabled or disabled. Repair the instance to fetch it again.
error-mod-file-not-toggled = That mod's file could not be renamed. Check that the mods folder is writable.
error-mod-spelling-occupied = That mod has both an enabled and a disabled file, so switching it would replace one of them. Neither file was changed.
.action = Delete or rename the file you do not want in the mods folder, then try again.
error-mod-not-hand-placed = Ephervex installed that mod, so it is removed rather than deleted.
.action = Open the mod and use Remove, which also takes care of what it depended on.
error-mod-file-not-deleted = That mod's file could not be deleted. Check that the mods folder is writable.
error-diagnostic-bundle-not-written = The diagnostic bundle could not be written.
    .action = Check that there is room and that you can write to { $path }.
error-diagnostic-bundle-overwrites-source = The bundle cannot be written over one of the diagnostic files it collects.
    .action = Choose a different file for the bundle than { $path }.
error-mod-file-not-added = That file could not be copied into the mods folder. Check that there is room and that the folder is writable.

error-repair-host-running = This host cannot be repaired while it is running.
.action = Stop it first. A repair moves jars the game may have open.
error-repair-isolation-active = This host cannot be repaired while an isolation session is active.
.action = Finish or cancel the isolation session first. A repair would put back mods the current round turned off.
error-change-host-running = This host cannot be changed while it is running.
.action = Stop it first, then apply the change again.
error-change-isolation-active = This host's mods cannot be changed while an isolation session is active.
.action = Finish or cancel the isolation session first.
error-name-empty = A name cannot be blank.
error-name-too-long = That name is too long. Use at most { $limit } characters.
error-name-control-characters = A name cannot contain control characters.
error-issue-link-too-long = That issue link is too long. Use at most { $limit } bytes.
error-issue-link-invalid-characters = An issue link cannot contain spaces, control characters, or invisible characters.
error-issue-link-not-an-address = An issue link must be a full web address starting with http:// or https://.
error-issue-link-unsupported-scheme = An issue link must start with http:// or https://.
error-issue-link-missing-host = That issue link names no website. Include a host such as github.com.
error-issue-link-credentials = An issue link cannot contain a user name or password.
error-case-step-empty = A step needs some text.
error-case-step-too-long = That step is too long. Use at most { $limit } characters.
error-case-too-many-steps = This instance already has { $limit } steps. Remove one before adding another.
error-case-note-too-long = That note is too long. Use at most { $limit } characters.

error-mod-catalog-preference-unrecognized = "{ $catalog }" is not a mod catalog this version of Ephervex knows.
.action = Choose a catalog in Settings, or name one for this command. The stored value is left alone.

# Why one file the user chose cannot go into a mods folder. Each names
# something the user can act on rather than describing an internal check.
local-mod-not-a-file = Not a file.
local-mod-not-a-jar = Not a JAR. Minecraft mods are .jar files.
local-mod-unusable-name = Its name cannot be used for a file in the mods folder.
local-mod-not-an-archive = Not a readable JAR. It may be incomplete or corrupt.
local-mod-too-large = Too large to be a mod.
local-mod-recorded-by-pack = The imported pack declares a mod with this file name, so a JAR cannot replace it. Turn on Independent mod changes in Settings to move the mod to another release.

# Why a mod belongs to an instance. Kept distinct because they are different
# things to look at and, later, different things to change.
mod-origin-pack-declared = From pack
# A jar the pack ships inside itself rather than pointing at a catalog for.
# Named apart from a declared one because the two behave differently: this one
# has no published release behind it and reappears when the pack is reapplied.
mod-origin-pack-override = Override
mod-origin-user-selected = Added
mod-origin-required-dependency = Dependency
mod-origin-selected-optional-dependency = Optional dependency
# A jar somebody copied into mods/ themselves. Ephervex lists it so the folder
# and the list agree, and does not manage it.
mod-origin-hand-placed = Added by hand

error-pack-archive-unreadable = The pack file could not be read.
.action = Check that { $path } exists and is readable.

error-pack-archive-invalid = That file is not a readable archive.
.action = A pack is a ZIP file. Check that { $path } downloaded completely.

error-pack-format-unrecognized = Ephervex does not recognize that file as a modpack.
.action = Choose a Modrinth `.mrpack` file, a CurseForge modpack export, a Prism or MultiMC instance export, or a crash report or `latest.log` with mod hashes.

error-pack-mod-list-hashes-missing = { $path } has no mod list with file hashes.
.action = Ephervex rebuilds a pack from a crash report or `latest.log` only when its mod list records a SHA1 and Murmur2 hash for each mod, as LibX writes it.

error-pack-mod-list-minecraft-missing = { $path } does not say which Minecraft version the game ran.
.action = Ephervex reproduces exact versions and will not guess one.

error-pack-mod-list-loader-missing = { $path } does not say which Forge or NeoForge build the game ran.
.action = Ephervex reproduces exact versions and will not guess one.

# A recognized but unsupported format is said out loud rather than reported as
# a broken file.
error-pack-format-unsupported = This build of Ephervex cannot import { $format } packs.
.action = Use a Modrinth `.mrpack` file, a CurseForge modpack export, or a Prism instance export, which this build supports.

error-pack-manifest-missing = The pack is missing the file that describes it.
.action = Ephervex expected { $entry } inside the archive.

error-pack-manifest-invalid = The pack's description file could not be understood.
.action = Ephervex refuses a pack it cannot read completely rather than importing part of one.

error-pack-manifest-unsupported-version = That pack uses a newer pack format than this build of Ephervex understands.
.action = Update Ephervex. Guessing at a format revision would risk importing the wrong files.

error-pack-manifest-type-unsupported = That pack is not a Minecraft modpack.
.action = Its description file says it is { $found }. Ephervex imports Minecraft modpacks only.

error-pack-game-unsupported = That pack is not a Minecraft pack.

error-pack-minecraft-missing = The pack does not say which Minecraft version it is for.
.action = Ephervex reproduces exact versions and will not guess one.

# an unsupported-loader error: named, not silently downgraded to vanilla.
error-pack-loader-unsupported = { $loader } is not a mod loader Ephervex supports.
.action = Ephervex supports Vanilla, Forge, and NeoForge. The pack was not imported rather than being imported as something it is not.

error-pack-loader-ambiguous = The pack declares two different mod loaders.
.action = { $first } and { $second } cannot both apply. Ephervex will not pick one on the pack author's behalf.

error-pack-component-unsupported = The instance selects { $component }, which Ephervex does not reproduce.
.action = Ephervex imports the Minecraft version and the Forge or NeoForge build an instance pins. Library overrides, custom patches, and jar mods are not imported.

error-pack-component-customized = The instance customizes { $component }.
.action = Ephervex installs the version an instance pins and does not reproduce a customized version file. Revert the customization in the launcher the instance came from, then export it again.

error-pack-component-duplicated = The instance lists { $component } more than once.
.action = Ephervex cannot tell which version is meant. Remove the extra entry in the launcher the instance came from.

error-pack-entry-unsafe = The pack contains a file path that would write outside the instance.
.action = Ephervex refused the whole pack. Please report this to whoever produced it.

error-pack-entry-reserved = The pack contains a file that would overwrite Ephervex's own instance metadata.
.action = Ephervex refused the whole pack. Pack contents may never write into the.launcher folder.

error-pack-entry-type-unsupported = The pack contains an archive entry Ephervex will not extract.
.action = Ephervex extracts ordinary files and folders only.

error-pack-limit-exceeded = The pack is larger than Ephervex is willing to unpack, or lists more files or download addresses than it will fetch.
.action = Ephervex stopped before the pack could fill the disk or memory, or trigger an unreasonable number of downloads. The limits are deliberately generous.

error-pack-entry-id-invalid = The pack names a mod by an id that identifies nothing.
.action = { $field } is { $value }, which no project or file can have. Ephervex refused the whole pack rather than guessing which mod was meant.

error-pack-entry-inclusion-conflict = The pack lists the same file as both required and optional.
.action = File { $file_id } of project { $project } appears twice with different answers, so what the pack wants installed is not clear.

error-pack-provider-content-unsupported = This { $provider } modpack contains provider-managed content Ephervex cannot import.
.action = Project { $reference } has type "{ $project_type }".

error-pack-provider-files-unresolved = { $remaining } of the pack's files have not been looked up yet.
.action = Ephervex stopped rather than installing a pack with those files missing.

error-pack-provider-files-blocked = { $remaining } of the pack's files are not available for automatic download.
.action = Find each one in the import screen's blocked-downloads list, then download it manually or skip it, and try importing again.

error-pack-file-hashes-missing = One of the pack's files is missing a checksum Ephervex requires.
.action = Ephervex will not download a file it cannot verify.

error-pack-file-downloads-missing = One of the pack's files has no download address.

error-pack-download-url-rejected = One of the pack's files is hosted somewhere Ephervex will not download from.
.action = Ephervex only downloads pack files over HTTPS, and only from the hosts the pack's own provider publishes them on.

# a hash mismatch is a hard failure, and the bad file is deleted.
error-pack-file-unmeasurable = An installed file could not be read back to be recorded.
.action = Check that { $path } is readable, then create the server again.

error-pack-download-failed = A file from the pack could not be downloaded or did not match its checksum.
.action = Ephervex deleted the bad file rather than installing it. Check the network connection and try again.

# The verified copy is no longer in the shared cache, so the file has to be
# fetched again from a provider that only serves it to an authenticated request.
error-pack-artifact-credential-unavailable = { $file } has to be downloaded again, and the API key its provider requires is not available.
.action = Add the provider's API key under Providers & APIs, then try again.

error-pack-write-failed = A file from the pack could not be written.
.action = Check permissions and free space at { $path }.

error-storage-full = The storage device is full.
.action = Free space on the device that holds the instance or Ephervex data, then try again.

error-snapshot-host-running = { $host } is running, so its state cannot be captured or restored safely.
.action = Stop the client or server, then try again.
error-snapshot-host-busy = That instance or server is being started or changed by another operation, such as a snapshot restore, a move to another storage location, or a deletion.
.action = Wait for the other change to finish, then try again.
error-snapshot-isolation-active = A snapshot cannot be restored while an isolation session is active.
.action = Finish or cancel the isolation session first. A restore would replace the mods the session is testing.
error-snapshot-not-found = Snapshot { $snapshot } no longer exists.
error-snapshot-host-mismatch = Snapshot { $snapshot } belongs to { $found }, not { $expected }.
.action = Restore it only from the host that created it.
error-snapshot-label-invalid = The snapshot label is empty, too long, or contains a control character.
error-snapshot-unreadable = Snapshot state could not be read.
.action = Check permissions at { $path }.
error-snapshot-unwritable = Snapshot state could not be written.
.action = Check permissions and free space at { $path }.
error-snapshot-invalid = Snapshot metadata is invalid.
.action = Review { $path }. Ephervex left the snapshot untouched.
error-snapshot-version-newer = This snapshot was written by a newer Ephervex format ({ $found }, supported { $supported }).
.action = Update Ephervex before using { $path }.
error-snapshot-canceled = The snapshot operation was canceled.
gui-packs-tab = Packs
gui-packs = Resource packs, shader packs, and data packs
gui-packs-detail = What the imported pack placed in this game folder. These are not mods and are not listed with them.
gui-packs-none = No packs placed
gui-packs-none-detail = This pack placed no resource packs, shader packs, or data packs. An instance imported before this list existed shows only the files its pack named until it is imported again.
gui-snapshots = Snapshots
gui-snapshots-detail = Local safety copies of the complete development state. Snapshots are not pack exports.
gui-snapshot-create = Create snapshot
gui-snapshot-restore = Restore snapshot
gui-snapshot-rename = Rename snapshot
gui-snapshot-delete = Delete snapshot
gui-snapshot-label = Label
gui-snapshot-create-detail = Capture the game directory, retained source, and exact host metadata as they are now.
gui-snapshot-local-note = The snapshot stays inside this client or server and is retained until you delete it.
gui-snapshot-restore-detail = Restore "{ $value }"?
gui-snapshot-replacement-note = Files created since this snapshot will be removed. Restore replaces the captured state; it does not merge files.
gui-snapshot-safety-copy = Capture the current state first
gui-snapshot-rename-detail = Change the label shown for this snapshot. Its contents and identity do not change.
gui-snapshot-delete-detail = Permanently delete "{ $value }"?
gui-snapshot-delete-note = This removes the retained safety copy and cannot be undone.
gui-snapshot-none = No snapshots yet
gui-snapshot-none-detail = Capture this host before changing a reproduction or testing a risky fix.
gui-snapshot-total = { $value } apparent total
gui-snapshot-copy-note = At least one snapshot used a full byte copy because this filesystem did not support reflinks.
gui-snapshot-copy = Full copy
gui-snapshot-reflink = Reflink
gui-snapshot-origin-manual = Manual
gui-snapshot-origin-before-restore = Before restore
gui-snapshot-origin-before-isolation = Before isolation

# Dependency-aware mod isolation.
error-isolation-host-running = { $host } is running. Stop it before changing an isolation round.
error-isolation-already-active = { $host } already has an isolation session. Resume or cancel it first.
error-isolation-not-active = { $host } has no isolation session to resume.
error-isolation-unrecorded = { $count } mods have refreshable dependency information that has not been recorded. Refresh dependencies or explicitly accept reduced confidence.
error-isolation-missing-dependencies = { $count } required dependencies are missing. Repair or install them before isolation.
error-isolation-unknown-requirements = What { $count } mods require cannot be known. Explicitly accept reduced confidence to test them anyway.
error-isolation-not-a-candidate = { $path } is not a mod this isolation session tests.
error-isolation-not-awaiting-answer = This isolation session is not waiting for a round answer.
error-isolation-not-applied = The mods of { $host } no longer match the current isolation round. Resume the session to reapply the round, then test it again.
error-isolation-not-finished = The isolation search has not reached a result yet.
error-isolation-result-needs-instance = Only the result of a client's isolation session can become a new instance.
error-isolation-result-not-created = No new instance was made, and { $host } was not changed: its isolation session is still waiting at its result. { $cause }
error-isolation-result-incomplete = The new instance { $instance } was made but still holds mods the result left out, and it could not be removed. { $host } was not changed and its isolation session is still waiting at its result. Delete { $instance } yourself, then try again. { $cause }
error-isolation-original-not-restored = The new instance { $instance } was made, but { $host } was not restored: it still has the isolation result applied and its session is still active. Use Cancel isolation to try the restore again. { $cause }
error-isolation-snapshot-in-use = Snapshot { $snapshot } is the safety snapshot of an active isolation session. Finish or cancel the session before deleting it.
error-isolation-host-mismatch = This isolation session belongs to { $found }, not { $expected }.
error-isolation-owned-elsewhere = { $host } already belongs to an isolation session. Finish or cancel that session first.
error-isolation-owned-by-client = { $server } is kept in step by the isolation session of { $client }. Finish or cancel that session first.
error-isolation-server-not-linked = { $server } is not an installed server linked to this client, so this session cannot keep it in step.
error-isolation-unreadable = Isolation state could not be read.
error-isolation-unwritable = Isolation state could not be written.
error-isolation-invalid = Isolation state is invalid.
error-isolation-version-newer = This isolation session uses format { $found }, but this Ephervex supports through { $supported }.
operation-starting-isolation = Starting mod isolation
operation-stage-planning-isolation = Calculating the first test configuration
operation-stage-snapshot-isolation = Creating the safety snapshot
operation-stage-applying-isolation = Applying the first mod setup
operation-canceling-isolation = Restoring the pre-isolation state
operation-keeping-isolation-result = Making a new instance from the isolation result
gui-isolation-title = Isolate Mods
gui-isolation-tab = Isolation
gui-isolation-active = Mod isolation is active
gui-isolation-detailed-view = Detailed view
gui-isolation-start = Start isolation
gui-isolation-start-setup = Set up isolation
gui-isolation-finish = Finish
gui-isolation-keep-as-instance = Keep as new instance
gui-isolation-cancel = Cancel isolation
gui-isolation-undo = Undo answer
gui-isolation-empty-detail = Set up a dependency-aware isolation session for this host.
gui-isolation-setup = Isolation setup
gui-isolation-candidates = Candidate mods
gui-isolation-search = Search candidate mods
gui-isolation-no-candidates = No candidates match
gui-isolation-no-candidates-detail = Clear the search to see the complete candidate list.
gui-isolation-setup-summary = { $count } candidate roots can be tested.
gui-isolation-pinned-detail = Pin mods that must remain enabled in every test. Their required dependencies stay enabled too.
gui-isolation-missing = These mods require something no mod here provides:
gui-isolation-unrecorded = { $count } mods have incomplete dependency information that Ephervex can refresh:
gui-isolation-unrecorded-detail = Ephervex can still run the search, but it cannot account for relationships it does not know about. The result may leave related mods out.
gui-isolation-start-blocked-running = Start is unavailable while this host is running. Stop it first.
gui-modal-host-running = Stop to Continue
gui-host-running-client = Instance { $value } is running.
gui-host-running-server = Server { $value } is running.
gui-host-running-detail = Stop it to continue. What you asked for runs again once it has stopped.
gui-host-running-stop = Stop and continue
gui-host-running-stopping = Stopping...
gui-hint-host-stopping = The host is being stopped. What you asked for runs again once it has stopped.
gui-host-running-not-stopped = { $value } did not stop. Stop it yourself, then try again.
gui-isolation-start-blocked-gaps = Start is unavailable until you choose to continue with the dependency information above. Refreshing it from the Mods tab, or installing what is missing, can make it complete.
gui-isolation-accept-gaps = Continue with incomplete dependency information (the result will be unproven)
gui-isolation-unknown = What { $count } mods require cannot be known:
gui-isolation-unknown-detail = Requirements are read from each jar's own metadata. A round may leave something these mods need disabled, so the game may not start in it. Test them anyway only if you accept a result that may leave related mods out.
gui-isolation-unknown-no-metadata = { $mod }: its jar declares nothing this loader reads
gui-isolation-unknown-unprovided = { $mod }: requires { $ids }, which no mod here provides
gui-isolation-linked-unknown = What { $count } mods on linked servers require cannot be known:
gui-isolation-linked-servers = { $count } linked servers can be kept in step with this session.
gui-isolation-sync-linked = Keep linked servers in step with each round
gui-isolation-sync-linked-detail = A linked server enables a mod exactly when the client round enables the same project, so one round tests the same mods on both sides. The server gets its own safety snapshot. Until the session ends its mods cannot be changed and it cannot have a session of its own, but you can start it to test each round. Mods the client does not test stay as they are on the server.
gui-isolation-linked-missing = Required dependencies are missing on a linked server. Continuing will make the result unproven.
gui-isolation-linked-unrecorded = { $count } mods on linked servers have incomplete dependency information that Ephervex can refresh:
gui-isolation-followed-servers = Linked servers set to follow this configuration:
gui-isolation-server-not-restored = { $name } could not be reached, so it was not restored. Its safety snapshot keeps its state from before isolation.
gui-isolation-server-not-finished = { $name } could not be reached, so its mods were not set to the result. Its safety snapshot keeps its state from before isolation.
gui-isolation-untested-server-mods = These server mods stayed as they were, because no round tested them:
gui-isolation-followed-server = { $name }: { $enabled } enabled, { $disabled } disabled
gui-isolation-led-by = This server is part of the isolation session of { $value }. Finish or cancel that session to change it.
gui-isolation-linked-unchanged = Other linked servers are not changed. Run a separate isolation session on a server when needed.
gui-isolation-round-summary = Waiting for an answer to round { $round }.
gui-isolation-round = Round { $value }
gui-isolation-granularity = Testing { $value } groups in this pass
gui-isolation-test-instruction = This is the exact configuration to launch and test. Launching is allowed while the session waits for your answer. If the game does not start because a mod is missing, enable that mod below, or answer Could not test.
gui-isolation-enabled = { $count } enabled
gui-isolation-disabled = { $count } disabled
gui-isolation-issue-present = Still failing
gui-isolation-issue-gone = Issue gone
gui-isolation-could-not-test = Could not test
gui-isolation-disabled-detail = If the game stops because one of these is missing, enable it for this round only, or keep it enabled in every remaining round. A mod kept in every round is no longer tested.
gui-isolation-enable-this-round = Enable this round
gui-isolation-keep-every-round = Keep in every round
gui-isolation-keep-every-round-for = Keep { $value } enabled in every remaining round
gui-isolation-enable-this-round-for = Enable { $value } for this round
gui-isolation-kept-this-round = { $count } mods are enabled for this round only:
gui-isolation-history = Answer history
gui-isolation-history-entry = Round { $round }, { $answer }, { $kind }, { $count } enabled
gui-isolation-reduced-confidence = Some dependency relationships were unknown during this search, or a round could not be tested. The remaining set is useful for testing, but it does not prove that other related mods are uninvolved.
gui-isolation-contradiction = An earlier answer and this one cannot both be right.
gui-isolation-contradiction-starting-configuration = This answer contradicts the starting configuration, which had the issue.
gui-isolation-contradiction-detail = Undo the latest answer, test the restored configuration again, and then continue.
gui-isolation-ready = Result ready
gui-isolation-ready-summary = The smallest tested candidate set is ready to review and finish.
gui-isolation-one-minimal = Removing any one remaining candidate stopped the issue. This result is one-minimal, but another set with fewer mods may also reproduce it.
gui-isolation-smallest = The search reached the smallest candidate set it could test. If a round could not be tested, a smaller set may still reproduce the issue.
gui-isolation-remaining-candidates = Remaining testable candidates
gui-isolation-remaining-candidates-detail = These are the candidate roots left in the smallest configuration Ephervex tested while the issue was still present.
gui-isolation-no-remaining-candidates = No removable candidate roots remain in this tested configuration.
gui-isolation-pinned-result = Pinned
gui-isolation-pinned-result-detail = These mods, and the mods they require, stayed enabled in every round from the moment they were pinned and were never tested for removal after that. They may still be involved.
gui-isolation-pinned-dependency = { $path }, required by a pinned mod
gui-isolation-result-dependencies = Required by the remaining candidates
gui-isolation-result-dependencies-detail = These stay enabled only because a remaining candidate requires them. Where they could be tested without it, the issue did not reproduce.
gui-isolation-finish-snapshot = Finishing keeps this configuration enabled and retains the pre-isolation safety snapshot.
gui-isolation-keep-as-instance-detail = Keep as new instance makes a new instance with only these mods, the same Minecraft and loader versions, and the current configuration. It then restores this instance from its safety snapshot and ends the session.
gui-isolation-finished = Isolation finished
gui-isolation-result-summary = { $count } testable candidate roots remain in the smallest tested set.
gui-isolation-finished-detail = The tested configuration remains enabled. The retained safety snapshot is available from the Snapshots tab.
gui-isolation-canceled = Isolation canceled. The pre-isolation state was restored.
gui-isolation-instance-created = Created "{ $instance }" from the isolation result. { $host } was restored to its state before isolation.
gui-isolation-busy-answer = Recording the answer and applying the next mod setup
gui-isolation-busy-undo = Restoring the previous round's mod setup
gui-isolation-busy-finish = Finishing isolation and keeping the tested setup
gui-isolation-busy = Isolation is still changing this host's mods. Try again once that finishes.
gui-snapshot-busy = A snapshot of this host is still being taken or restored. Try again once that finishes.
gui-repair-busy = A repair is still replacing this host's files. Try again once it finishes.
gui-fix-busy = A fix is still changing this host. Try again once it finishes.
gui-mod-change-busy = Another change to this host's mods is still running. Try again once it finishes.
gui-loader-change-busy = This instance's loader is still being changed. Try again once that finishes.
gui-isolation-busy-recover = Reapplying the current round's mod setup
gui-isolation-busy-adjust = Applying the changed mod setup for this round
gui-isolation-reapplied = This host's mods did not match the current isolation round, so Ephervex reapplied the round's mod setup. Test the round before answering.
gui-isolation-recovery-summary = The current round's mod setup must be reapplied before it can be answered.
gui-isolation-recovery-running = This host is running, so Ephervex cannot reapply the current round's mod setup. Stop it, then try again. Answers are unavailable until the setup is reapplied.
gui-isolation-recovery-failed = Ephervex could not reapply the current round's mod setup. Answers are unavailable until it is reapplied. Correct the problem, then try again.
gui-isolation-recovery-retry = Try again
gui-snapshot-mod-counts = { $enabled } enabled, { $disabled } disabled mods
gui-snapshot-created = Snapshot created.
gui-snapshot-restored = Snapshot restored.
gui-snapshot-renamed = Snapshot renamed.
gui-snapshot-deleted = Snapshot deleted.
## Diagnostics: file integrity and bundles

gui-diagnostics-tab = Diagnostics
operation-verifying-host = Verifying files
operation-stage-checking-shared-files = Checking shared launch files
operation-stage-diagnosing-again = Diagnosing again
operation-stage-checking-java = Checking Java
operation-stage-checking-mods = Checking mod requirements
operation-stage-asking-catalogs = Asking mod catalogs about requirements
gui-integrity-open-logs = Open logs
gui-integrity-nothing-recorded = Nothing is recorded for this host, so there is nothing to check.
gui-integrity-absent = Missing
gui-integrity-put-aside = Put aside
gui-integrity-corrupt = Damaged
gui-integrity-unreadable = Unreadable
gui-integrity-unverifiable = No checksum
gui-integrity-repaired = { $count ->
    [0] Nothing needed replacing.
    [one] Repaired one file.
   *[other] Repaired { $count } files.
}
gui-integrity-repair-stopped = { $count ->
    [0] Repair stopped before replacing anything.
    [one] Repair stopped after replacing one file.
   *[other] Repair stopped after replacing { $count } files.
}
gui-integrity-repair-failed = { $count ->
    [one] One file could not be replaced. Check the network connection and try again.
   *[other] { $count } files could not be replaced. Check the network connection and try again.
}
# A recorded file a repair or restore left out because another enabled jar
# already provides its mod. Mod ids and paths are technical values.
gui-integrity-repair-second-copies = { $count ->
    [one] One file was not put back, because another enabled jar already provides its mod and the game does not start with two copies of one mod. Remove or disable one of them first.
   *[other] { $count } files were not put back, because other enabled jars already provide their mods and the game does not start with two copies of one mod. Remove or disable one of each pair first.
}
gui-integrity-repair-second-copy = { $path }: { $existing } already provides mod id { $mod_id }
gui-integrity-recovery = A broken file could not be put back after its repair failed. What was moved aside is kept here for review, and this host needs attention before it is changed again:
gui-integrity-shared-title = Shared launch files
gui-integrity-shared-detail = The Minecraft client JAR and libraries every instance of this release shares, shown with where each is stored. Repair does not replace these. Disk usage in Settings can check them and fetch damaged ones again.
gui-integrity-shared-not-cached = Not checked: this Minecraft release has not been launched yet, so there is nothing cached to check against.
gui-integrity-shared-sound = { $count ->
    [one] One shared file checked, and it is intact.
   *[other] { $count } shared files checked, none damaged.
}
gui-integrity-shared-faults = { $count ->
    [one] One shared file is damaged or unreadable. Removing it from the shared library store makes the next launch download it again.
   *[other] { $count } shared files are damaged or unreadable. Removing them from the shared library store makes the next launch download them again.
}
gui-integrity-shared-waiting = { $count ->
    [one] One is not downloaded yet. Launching downloads it, so this is not damage.
   *[other] { $count } are not downloaded yet. Launching downloads them, so this is not damage.
}
gui-integrity-shared-damaged = Damaged: { $error }
gui-integrity-shared-loader = The loader's own libraries are not part of this check.
operation-exporting-diagnostic-bundle = Writing the diagnostic bundle
gui-bundle-detail = Collects the files you choose into one zip file saved on this computer, to attach to a bug report yourself. Nothing is uploaded.
gui-bundle-privacy = Files are copied exactly as they are. Logs and crash reports contain whatever the game and its mods wrote, which can include server addresses, player names, or file paths, so choose only what you are willing to share. Ephervex never offers its configuration file, credentials, or tokens.
gui-bundle-empty = This host has no logs, crash reports, or recorded state to bundle yet.
gui-bundle-selection = { $count ->
    [0] Nothing chosen
    [one] One file chosen, { $size }
   *[other] { $count } files chosen, { $size }
}
gui-bundle-select-all = Choose all
gui-bundle-select-none = Choose none
gui-bundle-choose-one = Choose at least one file to export.
gui-bundle-export = Export bundle
gui-bundle-save-title = Save diagnostic bundle
gui-bundle-archives = Zip archives
gui-bundle-show-folder = Show in folder
gui-bundle-exported = { $count ->
    [one] Saved one file, { $size }, to { $path }.
   *[other] Saved { $count } files, { $size }, to { $path }.
}
gui-bundle-unreadable = These were chosen and could not be read, and the bundle's manifest says so: { $value }
gui-bundle-kind-game-log = Game log
gui-bundle-kind-crash-report = Crash report
gui-bundle-kind-launcher-log = Ephervex log
gui-bundle-kind-recipe = Recorded contents
gui-bundle-kind-record = Host record
gui-host-change-wait = Another host's files are still being changed. Try again once that finishes.
## Diagnostics: configuration and failure analysis

operation-diagnosing-host = Diagnosing
operation-applying-fix = Applying a fix
gui-diagnosis-diagnose = Diagnose
gui-diagnosis-diagnose-again = Diagnose again
gui-diagnosis-stop = Stop
gui-diagnosis-unchecked-title = Not diagnosed yet
gui-diagnosis-unchecked = Diagnose checks Java, JVM settings, mod requirements, the last start's log and crash reports, and every recorded file. Hashing files can take a while on a large pack.
gui-diagnosis-working = Diagnosing...
gui-diagnosis-healthy = No problems found
gui-diagnosis-problems = { $count ->
    [one] 1 problem found
   *[other] { $count } problems found
}
gui-diagnosis-incomplete = Java could not be checked
gui-diagnosis-summary = Checked at { $time }. { $count ->
    [0] No customizations.
    [one] 1 valid customization.
   *[other] { $count } valid customizations.
}
gui-diagnosis-summary-quick = Checked at { $time } after the last run failed. Recorded files were not hashed.
gui-diagnosis-failed = Diagnosis could not finish
gui-diagnosis-canceled = Diagnosis stopped before it finished. Nothing was changed.
gui-diagnosis-stale = The host changed. The last result stays on screen until it is checked again.
gui-diagnosis-customized-detail = Differs from what Ephervex would choose and still works. Not a problem.
gui-diagnosis-other-findings = Other findings ({ $count })
gui-diagnosis-show = Show
gui-diagnosis-copy-report-hint = Diagnose this host first. The report summarizes what a diagnosis found.
gui-diagnosis-hide = Hide
gui-diagnosis-badge-problem = Problem
gui-diagnosis-badge-likely-cause = likely cause
gui-diagnosis-customized-title = Valid, customized
gui-diagnosis-badge-customized = Customized
gui-diagnosis-checked-title = What was checked
gui-diagnosis-check-ok = OK
gui-diagnosis-check-problem = Problem
gui-diagnosis-check-customized = Customized
gui-diagnosis-check-skipped = Not checked
gui-diagnosis-failure-context = Opened after a failed run: { $value }
gui-diagnosis-support-title = Report a problem
gui-diagnosis-support-detail = A readable summary to paste into a bug report or support thread. Paths in your home folder are shortened and JVM argument values are left out.
gui-diagnosis-copy-report = Copy technical report
gui-diagnosis-bundle-show = Prepare diagnostic bundle
gui-diagnosis-bundle-hide = Hide diagnostic bundle
gui-diagnosis-more-files = { $count } more
gui-diagnosis-wait = Another diagnosis or fix is still running. Stop it or wait for it to finish.
gui-diagnosis-open-mods = Open Mods
gui-diagnosis-open-settings = Open settings
gui-diagnosis-open-java-settings = Open Java settings
gui-diagnosis-open-log = Open log
gui-diagnosis-open-crash-report = Open crash report
gui-diagnosis-open-eula = Review Minecraft EULA
gui-diagnosis-review-fix = Review fix
gui-diagnosis-use-recommended-java = Use recommended Java
gui-diagnosis-java-pinned-host = Chosen in this host's settings.
gui-diagnosis-java-pinned-launcher = Chosen by the preferred Java path in Settings.
gui-diagnosis-java-major = This runtime is Java { $found }.
gui-diagnosis-java-too-old = It is { $found }, older than the { $minimum } the loader needs.
gui-diagnosis-java-too-new = It is { $found }, newer than the { $maximum } the loader accepts.
gui-diagnosis-java-architecture = It is built for { $found }, and this host needs { $expected }.
gui-diagnosis-java-requires = Minecraft { $minecraft } requires Java { $major }.
gui-diagnosis-java-incompatible = The selected Java cannot run this host
gui-diagnosis-java-unusable = The selected Java path is not a usable runtime
gui-diagnosis-java-detection-off = No Java runtime to use
gui-diagnosis-java-none-installed = No compatible Java is installed
gui-diagnosis-java-detection-off-detail = Java detection is off in Settings and no Java path is set.
gui-diagnosis-java-download-off-detail = Automatic Java download is off in Settings.
gui-diagnosis-java-custom = Custom Java { $version }
gui-java-vulnerable-title = Affected by { $advisory }
gui-java-vulnerable-fixed = Fixed in Java { $fixed }.
gui-java-vulnerable-unfixed = This Java release gets no fixed build. Use another Java version, or add { $mitigation } to the JVM arguments.
gui-java-vulnerable-replaced = Ephervex replaces it with the current build before the next launch.
gui-java-vulnerable-update = Update this Java, or add { $mitigation } to the JVM arguments until you can.
gui-diagnosis-java-satisfies = It satisfies what Minecraft { $minecraft } requires (Java { $major }). Ephervex would otherwise choose a runtime automatically.
gui-diagnosis-required-by = Required by { $name }.
gui-diagnosis-required-by-others = Required by { $name } and { $count ->
    [one] 1 other mod.
   *[other] { $count } other mods.
}
gui-diagnosis-dependency-disabled = { $name } is turned off
gui-diagnosis-dependency-missing = { $name } is not installed
gui-diagnosis-dependency-missing-detail = Install it from the Mods page. Diagnostics does not choose a version for you.
gui-diagnosis-dependency-restore-detail = This host records it, so restoring puts back the exact release it recorded.
gui-diagnosis-dependency-install-detail = Installing takes the newest release for this host's Minecraft version and loader, and shows it before anything changes.
gui-diagnosis-dependent-client-only = { $count ->
    [one] { $dependent } is probably client-only
   *[other] { $dependent } are probably client-only
}
gui-diagnosis-dependent-client-only-detail = { $name } runs only on a client, so it is not installed on a server. { $count ->
    [one] { $dependent } needs it, so it most likely belongs only on a client too.
   *[other] { $dependent } need it, so they most likely belong only on a client too.
} Reviewing the fix shows which mods would be turned off on this server.
gui-diagnosis-restore-mod = Restore { $name }
gui-diagnosis-install-latest = Install latest compatible version
gui-diagnosis-conflict = { $name } does not work with { $other }
gui-diagnosis-conflict-detail = Its recorded relations say so. Turn one of them off to test without it.
gui-diagnosis-loader-missing = The loader requires { $dependency }
gui-diagnosis-loader-version = The loader requires another version of { $dependency } (found { $actual })
gui-diagnosis-loader-range = Accepted versions: { $range }
gui-diagnosis-loader-asked-by = Asked for by { $mods }
gui-diagnosis-loader-ranges = The mods asking for it accept different versions:
gui-diagnosis-loader-range-by = { $range } for { $mods }
gui-diagnosis-loader-detail = Reported by the loader when this host last started.
gui-diagnosis-hand-placed = { $count ->
    [one] 1 hand-placed mod
   *[other] { $count } hand-placed mods
}
gui-diagnosis-hand-placed-detail = Jars in the mods folder that Ephervex did not install.
gui-diagnosis-put-aside = { $count ->
    [one] 1 mod put aside
   *[other] { $count } mods put aside
}
gui-diagnosis-put-aside-detail = Taken out of the mods folder on purpose. Ephervex keeps a copy of each so it can be restored.
gui-diagnosis-eula-not-accepted = Minecraft EULA not accepted
gui-diagnosis-eula-malformed = Recorded Minecraft EULA consent is invalid
gui-diagnosis-eula-detail = Ephervex refuses to start a server until the Minecraft EULA is reviewed and accepted.
gui-diagnosis-crash = The last run crashed
gui-diagnosis-crash-names = The crash report names: { $names }
gui-diagnosis-files-damaged = { $count ->
    [one] 1 recorded file is missing or damaged
   *[other] { $count } recorded files are missing or damaged
}
gui-diagnosis-files-restorable = { $count ->
    [one] 1 can be restored from its recorded source.
   *[other] { $count } can be restored from their recorded sources.
}
gui-diagnosis-files-unrestorable = { $count ->
    [one] 1 has no recorded source. Import the pack again to restore it.
   *[other] { $count } have no recorded source. Import the pack again to restore them.
}
gui-diagnosis-files-unrestorable-server = { $count ->
    [one] 1 has no recorded source. Put the file back in the server folder by hand to restore it.
   *[other] { $count } have no recorded source. Put the files back in the server folder by hand to restore them.
}
gui-diagnosis-shared-damaged = { $count ->
    [one] 1 shared launch file is damaged
   *[other] { $count } shared launch files are damaged
}
gui-diagnosis-jvm-args-host = Custom JVM arguments
gui-diagnosis-jvm-args-launcher = Launcher-wide JVM arguments
gui-diagnosis-jvm-args-host-detail = { $count ->
    [one] This host sets 1 JVM argument of its own.
   *[other] This host sets { $count } JVM arguments of its own.
}
gui-diagnosis-jvm-args-launcher-detail = { $count ->
    [one] 1 JVM argument from Settings applies to every host.
   *[other] { $count } JVM arguments from Settings apply to every host.
}
gui-diagnosis-memory = Custom memory settings
gui-diagnosis-memory-default = default
gui-diagnosis-memory-detail = Minimum { $min }, maximum { $max }.
gui-java-runtime-line = Java { $version }, { $vendor }, { $arch }
gui-java-vendor-unknown = vendor not reported
gui-java-arch-unknown = architecture not reported
gui-java-origin-automatic = chosen automatically
gui-java-origin-automatic-managed = chosen automatically, managed by Ephervex
gui-java-origin-host = pinned by this host
gui-java-origin-host-managed = pinned by this host, managed by Ephervex
gui-java-origin-launcher = pinned by the launcher preference
gui-java-origin-launcher-managed = pinned by the launcher preference, managed by Ephervex
gui-java-origin-given = given for this run
gui-java-expected = Java { $major }
gui-java-expected-at-most = Java { $major }, update { $update } or older ({ $loader })
gui-java-expected-at-least = Java { $major }, update { $update } or newer ({ $loader })
gui-java-expected-between = Java { $major }, update { $minimum } to { $maximum } ({ $loader })
gui-java-resolved-unusable = Not a Java runtime that can be run
gui-java-refused-detail = { $path }. { $reason }
gui-java-resolved-detection-off = No runtime, because Java detection is off
gui-java-resolved-nothing = No compatible runtime is installed, and automatic download is off
gui-java-tone-healthy = Healthy
gui-java-tone-customized = Valid, customized
gui-java-tone-problem = Problem
gui-java-tone-unchecked = Not checked
gui-java-status-unchecked = The Java check could not run
gui-java-summary = Java { $version } ({ $vendor })
gui-java-summary-plain = Java { $version }
gui-java-refused-tried = It tried { $runtime } ({ $origin }).
gui-java-refused-nothing = No runtime could be chosen automatically.
gui-java-refused-unusable = The runtime { $origin } could not be run.
gui-java-refused-expected = This host expects { $expected }.
gui-java-refused-next = Choose another runtime in this host's runtime settings.
gui-java-class-version = { $class } needs Java { $needed }, and the runtime only runs Java { $supported } or older.
gui-java-class-version-legacy = { $class } needs Java { $needed }, which is newer than the runtime.
gui-java-class-version-runtime = It ran on { $runtime }.
gui-java-summary-download = Java { $major }, downloaded at launch
gui-java-pill = Java runtime: { $first }. { $second } Opens this host's runtime settings.
gui-java-pill-note = Chosen: { $first }. Status: { $second }.
gui-java-pill-status = Status: { $value }.
gui-java-install-for-host = Install Java { $major }
gui-java-choice-automatic = Automatic
gui-java-choice-launcher = Launcher preference
gui-java-choice-managed = { $path }, managed by Ephervex
gui-java-installed = Installed Java { $version }.
gui-java-change-title = Change this host's Java runtime
gui-java-use-installed = Use the Java runtime that was just installed
gui-java-section = Java runtime
gui-java-section-detail = The Java this host runs and the Java it needs. Changes are shown for review first.
gui-java-loading = Reading this host's Java...
gui-java-fact-path = Path
gui-java-fact-chosen = How it is chosen
gui-java-fact-expected = Expected
gui-java-install-detail = Installs a Temurin build into Ephervex's own Java folder. This host's Java setting stays as it is.
gui-java-installing = Java is being installed for this host.
gui-java-choices = Available runtimes
gui-java-choices-detail = Automatic follows the best compatible runtime.
gui-java-choice-current = In use
gui-java-choice-wont-run = won't run
gui-java-choice-requires = This host requires Java { $required }.
gui-java-choice-use = Use
gui-java-choice-use-named = Use { $value }
gui-java-custom-path = Another Java executable
gui-java-custom-path-placeholder = /path/to/bin/java
gui-java-custom-check = Check
gui-java-custom-checking = Checking this Java executable...
gui-java-custom-path-empty = Enter the path of a Java executable to check it.
gui-diagnosis-check-java = Java
gui-diagnosis-check-java-runtime = { $runtime } ({ $origin }). Requires Java { $major }.
gui-diagnosis-check-java-download = Java { $major } is downloaded at the next launch.
gui-diagnosis-check-java-refused = No usable runtime.
gui-diagnosis-check-java-refused-runtime = No usable runtime. Refused { $runtime }.
gui-diagnosis-check-failed = Could not be checked: { $error }
gui-diagnosis-check-mods = Mod requirements
gui-diagnosis-check-mods-value = { $enabled } enabled, { $disabled } turned off. Requirements recorded for { $answered }, unknown for { $unanswered }.
gui-diagnosis-check-mods-unconfirmed = { $count ->
    [one] 1 required project could not be confirmed missing, because a jar here may be it under another catalog. Diagnose asks the catalogs.
   *[other] { $count } required projects could not be confirmed missing, because a jar here may be them under another catalog. Diagnose asks the catalogs.
}
gui-diagnosis-check-log = Last start's log
gui-diagnosis-check-log-none = No log from a previous start.
gui-diagnosis-check-log-refused = The loader refused to start.
gui-diagnosis-check-log-clean = No loader refusal.
gui-diagnosis-check-eula = Minecraft EULA
gui-diagnosis-check-eula-accepted = Accepted.
gui-diagnosis-check-eula-refused = Not accepted. Server starts are refused.
gui-diagnosis-check-crash = Crash reports
gui-diagnosis-check-crash-none = No crash since the last start.
gui-diagnosis-check-crash-found = Crashed after the last start: { $report }
gui-diagnosis-check-files = Recorded files
gui-diagnosis-check-files-skipped = Not checked in this pass. Diagnose hashes them.
gui-diagnosis-check-files-value = { $count } checked: { $intact } intact, { $aside } put aside, { $problems } missing or damaged, { $unverifiable } without a checksum.
gui-fix-title = Proposed changes
gui-fix-loading = Working out what would change...
gui-fix-cancel = Cancel
gui-fix-apply = Apply
gui-fix-applying = Applying...
gui-fix-preview-failed = The change could not be previewed: { $error }
gui-fix-enable = Enable
gui-fix-disable = Turn off
gui-fix-restore = Restore
gui-fix-current = Current
gui-fix-java-download = Ephervex managed Java { $major }, downloaded at the next launch
gui-fix-proposed = After
gui-fix-java-expected = This host expects { $expected }.
gui-fix-enable-note = No files will be removed.
gui-fix-disable-note = No files will be removed. Each mod can be turned on again from the Mods page.
gui-fix-java-note = This changes only this host's Java selection. Its memory and JVM arguments stay as they are.
gui-fix-restore-note = Each file is fetched from its recorded source and checked before it replaces the broken copy. No other files change.
gui-fix-restore-put-aside-note = Each mod comes back from the copy Ephervex kept when it was put aside. No other files change.
gui-fix-restored-put-aside = { $count ->
    [0] Nothing needed restoring.
    [one] Restored one mod.
   *[other] Restored { $count } mods.
}
gui-fix-restore-put-aside-failed = { $count ->
    [one] One mod could not be restored, because its kept copy no longer holds the recorded file and nothing records where to download it.
   *[other] { $count } mods could not be restored, because their kept copies no longer hold the recorded files and nothing records where to download them.
}
gui-fix-nothing-left = Nothing needs to change anymore. Diagnose again to see the current state.
gui-fix-blocked-running = Stop this host to apply this change.
gui-fix-blocked-isolation = Finish or cancel mod isolation to apply this change.
gui-fix-enabled = { $count ->
    [one] Enabled 1 mod.
   *[other] Enabled { $count } mods.
}
gui-fix-enabled-partly = Enabled { $count } of { $total } mods. These did not change:
gui-fix-enable-stopped = Stopped after enabling { $count } of { $total } mods. These did not change:
gui-fix-disabled = { $count ->
    [one] Turned off 1 mod.
   *[other] Turned off { $count } mods.
}
gui-fix-disable-failed = No mod was turned off, because one of them could not be:
gui-fix-disable-stopped = { $total ->
    [one] Stopped before turning off 1 mod. It did not change:
   *[other] Stopped before turning off { $total } mods. These did not change:
}
gui-fix-java-applied = This host no longer pins its own Java runtime.
gui-fix-java-not-applied = The Java selection did not change:
gui-fix-java-pinned = This host now uses the selected Java runtime.
gui-run-failed-client = The last launch failed
gui-run-crashed = Minecraft crashed
gui-run-failed-server = The server stopped with an error
gui-run-refused-server = The server was not started
gui-run-exited-with-error = Minecraft exited with an error.
gui-run-server-exited-with-error = The server exited with an error.
gui-run-server-stopped-before-ready = The server stopped before it finished starting.
gui-run-likely-cause = Likely cause: { $cause }
gui-run-no-cause = Diagnostics found no configuration problem. The crash report or log has the details.
gui-run-open-diagnostics = Open Diagnostics
gui-run-verify-host = Verify files
gui-run-dismiss = Dismiss

operation-creating-snapshot = Creating snapshot
operation-restoring-snapshot = Restoring snapshot
operation-renaming-snapshot = Renaming snapshot
operation-deleting-snapshot = Deleting snapshot

error-pack-recipe-unreadable = This instance's retained pack recipe could not be read.
.action = Check that { $path } is readable. Without it, a server cannot be created from this instance's pack.

error-pack-recipe-invalid = This instance's retained pack recipe is not valid.

error-pack-recipe-unsupported-version = This instance's pack recipe was written by a newer version of { app-name }.
.action = Update Ephervex rather than letting this build read part of it.

error-pack-worker-failed = A pack operation stopped unexpectedly.
.action = Try again. If it keeps happening, report it with the diagnostics log.

error-pack-canceled = The import was canceled.

## Mods installed through a provider
#
# Project ids, version ids, file names, and provider names are technical values
# and are passed in as arguments rather than translated.

# A jar Ephervex did not install is never overwritten. It is very often the
# local build the instance exists to reproduce a bug against.
error-mod-destination-occupied = A file Ephervex did not install is already in the way.
.action = { $path } was not installed by Ephervex, so it was left alone. Move or rename it if you want this mod installed there.

# The file in the way is a different mod Ephervex installed, most often the same
# jar installed from the other catalog.
error-mod-destination-recorded = A mod Ephervex installed from { $provider } is already in the way.
.action = { $path } is recorded as a different mod from { $provider }, so it was left alone. Remove that mod first if you want this one installed in its place.

error-mod-destination-recorded-by-pack = A mod Ephervex installed is already in the way.
.action = { $path } is recorded as a different mod of this pack, so it was left alone. Remove that mod first if you want this one installed in its place.

# Two jars declaring one mod id stop the game from starting. Shown when an
# install, version change, enable or restore would load a second one. The jar
# already there is most often the same mod installed from the other catalog at
# another release. Mod ids and file names are technical values.
error-mod-duplicate-mod-id-recorded = { $incoming } is another copy of a mod installed from { $provider }.
.action = { $path } already provides mod id { $mod_id }, and the game does not start with two copies of one mod, so nothing was changed. Remove that mod first if you want this release instead.

error-mod-duplicate-mod-id = { $incoming } is another copy of a mod already in this folder.
.action = { $path } already provides mod id { $mod_id }, and the game does not start with two copies of one mod, so nothing was changed. Remove or disable that file first if you want this release instead.

error-mod-duplicate-mod-id-in-change = Two of these mods are copies of the same mod.
.action = { $first } and { $second } both provide mod id { $mod_id }, and the game does not start with two copies of one mod, so nothing was written.

error-mod-stand-in-unavailable = No installed jar provides { $incoming }, so it would have to be installed.
.action = It was allowed only in place of a jar already there, so nothing was written.

# A dependency of the chosen mod is already provided by a jar on the host, such
# as a local build or the same mod from the other catalog. Mod ids and paths are
# technical values.
error-mod-dependency-already-provided = { $path } already provides { $dependency }, which this mod needs.
.action = It declares mod id { $mod_id } too, and the game does not start with two copies of one mod, so nothing was written. Remove or disable that file first if you want this release of { $dependency } instead.

error-mod-path-unsafe = That mod would be written outside its place in the game directory.
.action = { $path } is not a valid location for a mod file, so nothing was written.

# A link at or above a mod's destination would send the write wherever the link
# points, which can be outside the instance.
error-mod-destination-linked = A link is in the way of that mod's file.
.action = { $path } is a link or inside one, so nothing was written there. Replace the link with a regular file or folder if you want this mod installed there.

error-mod-destination-collision = Two of these mods install under the same file name.
.action = { $name } is claimed twice, so installing them would leave only one. Install them separately, or leave one out.

error-mod-duplicate-project = A mod is listed more than once.
.action = { $project } from { $provider } appears more than once in this change or in the instance's mod list, so it cannot be changed safely. Nothing was changed.

error-mod-rollback-incomplete = The mod change failed and the previous files could not be fully restored.
.action = Review the recovery files at { $path } before changing this instance again.

# An install never moves a mod that is already there: replacing the file would
# delete a jar the user did not ask about. Changing its version is its own action.
error-mod-already-installed = That mod is already installed at a different version.
.action = { $project } is installed from { $provider } at { $installed }, not { $requested }. Installing does not move a mod that is already there; change its version with ephervex mod set-version instead.
.desktop-action = { $project } is installed from { $provider } at { $installed }, not { $requested }. Installing does not move a mod that is already there; use Change Version on that mod instead.

error-mod-managed-identity-missing = That file cannot be recorded as an installed mod.
.action = Ephervex only records mods it can look up again by project and version, so nothing was invented for { $path }.
error-mod-hand-placed-not-mutable = That jar was added by hand, so Ephervex does not replace or remove it.
.action = Delete it from the mods list if you no longer want it.

## Browsing and resolving mods
#
# Almost every message here is a refusal. Each one is a case where guessing
# would produce an instance that reproduces something other than the bug being
# chased, so the launcher says what it will not do and why.

mod-search-empty = No mods matched.
.action = Try a different search, or add --include-incompatible to also list the mods that do not fit.
mod-search-count = { $count ->
        [one] { $count } mod
       *[other] { $count } mods
    }
mod-search-next-page = More may follow. Add --offset { $offset } to see the next page.
mod-list-empty = No mods have been installed into this instance through a provider.
mod-installed-count = { $count ->
        [one] { $count } installed mod
       *[other] { $count } installed mods
    }
# A host's whole mod list, hand-placed jars included, counted by whether each
# jar loads, is turned off, or is not there.
mod-host-list-empty = This instance has no mods.
mod-host-list-empty-server = This server has no mods.
mod-host-count = { $installed } installed, { $disabled } disabled, { $missing } missing
pack-content-empty = This instance's pack placed no resource packs, shader packs, or data packs.
pack-content-empty-server = This server's pack placed no resource packs, shader packs, or data packs.
pack-content-line = { $kind }: { $path } ({ $presence })
pack-content-kind-resource-pack = Resource pack
pack-content-kind-shader-pack = Shader pack
pack-content-kind-data-pack = Data pack
pack-content-presence-present = installed
pack-content-presence-absent = missing from the game folder
pack-content-presence-not-selected = optional, not selected
pack-content-owner-saved-world = Data pack for the world "{ $world }"
pack-content-owner-server-world = Data pack for the server's world folder
pack-content-owner-no-world = Data pack in the game folder's datapacks folder, which belongs to no world and is not applied by Minecraft itself
pack-content-origin-declared = Named by the pack
pack-content-origin-declared-provider = Named by the pack: { $provider } project { $project }
pack-content-origin-shipped = Shipped inside the pack
mod-install-completed = Installed { $name }.

# What a crash report says about which mods to try without. "Confidence" is the
# report's own directness: a mod it named outranks one it merely showed frames
# from, which outranks one that was only inferred to be involved.
crash-none = This server has no crash reports.
running-nothing = Nothing is running.
gui-nothing-running = Nothing is running.
gui-nothing-running-detail = Launch an instance or start a server and it will appear here.
gui-uptime-seconds = { $count ->
        [one] { $count }s
       *[other] { $count }s
    }
gui-uptime-minutes = { $count ->
        [one] { $count }m
       *[other] { $count }m
    }
gui-uptime-hours = { $hours }h { $minutes }m
# How long ago a host last ran, lowercase because it ends a sentence or a card line.
gui-last-run-just-now = just now
gui-last-run-minutes = { $count ->
    [one] 1 minute ago
   *[other] { $count } minutes ago
}
gui-last-run-hours = { $count ->
    [one] 1 hour ago
   *[other] { $count } hours ago
}
gui-last-run-days = { $count ->
    [one] 1 day ago
   *[other] { $count } days ago
}
gui-last-run-on = on { $date }
# The single state line of a host card.
gui-state-line-needs-fix = Needs fix
gui-state-line-not-yet = Not yet
gui-state-line-last-run = Last run { $when }
gui-state-line-idle = Ready
gui-state-line-server = { $state } | { $address }
# Why a record says a host needs attention, one message per recorded reason.
gui-attention-unsupported-loader = The source uses a loader Ephervex does not support: { $detail }
gui-attention-unsupported-launch-customization = The source uses launch settings that cannot be reproduced: { $detail }
gui-attention-ignored-unsafe-customization = A { $detail } from the source was not run
gui-attention-missing-root = The instance folder is missing
gui-attention-best-effort-server-conversion = This server was converted on a best-effort basis and may contain client-only mods
gui-attention-manual-download-required = { $detail } must be downloaded manually
gui-attention-unknown-server-applicability = { $detail } declares no server side and was left out
gui-attention-interrupted-mutation = An interrupted change left files that need review
gui-attention-missing-logged-file = { $detail } is in the imported mod list, but could not be downloaded automatically
gui-attention-unknown = A newer Ephervex recorded a warning this version cannot describe
# The Home page's greeting by time of day, and the same without an account name.
gui-home-greeting-morning = Good morning
    .named = Good morning, { $name }
gui-home-greeting-afternoon = Good afternoon
    .named = Good afternoon, { $name }
gui-home-greeting-evening = Good evening
    .named = Good evening, { $name }
# The Home page's sections and the names its buttons carry for assistive technology.
gui-home-running-now = Running now
gui-home-attention = Needs your attention
gui-home-attention-empty = Nothing needs your attention.
gui-home-attention-mark = Needs attention
gui-home-attention-open = Open { $value }
gui-home-continue = Continue where you left off
gui-home-launch-host = Launch { $value }
gui-home-open-host = Open { $value }
gui-home-stop-host = Stop { $value }
gui-home-more-host = More actions for { $value }
gui-home-cancel-operation = Cancel { $value }

# The Home page's right column: how many hosts there are, how full the shared download cache is, and two tips.
gui-home-storage = Storage
gui-home-storage-temporary = Temporary
gui-home-storage-persistent = Persistent
gui-home-storage-servers = Servers
gui-home-cache-title = Shared download cache
gui-home-cache-usage = { $first } / { $second }
gui-home-cache-usage-approximate = at least { $first } / { $second }
gui-home-cache-unlimited = { $value } used, no limit
gui-home-cache-unlimited-approximate = at least { $value } used, no limit
gui-home-cache-unreadable = Size could not be read.
gui-home-cache-note = Temporary instances remain until the system clears its temporary storage. Removing cached downloads only costs a re-download.
gui-home-tips = Tips
gui-home-tip-open = Press a card in the list to open it.
gui-home-tip-pair = Use { $value } on an instance with a linked server to see both side by side.

gui-home-summary-running = { $count } running
gui-home-summary-problems = { $count ->
    [one] 1 problem
   *[other] { $count } problems
}
gui-home-summary-warnings = { $count ->
    [one] 1 warning
   *[other] { $count } warnings
}
gui-home-summary-building = { $count } building
gui-home-summary-separator = { " | " }
gui-process-usage = { $cpu }% CPU | { $memory }
gui-stop-game = Stop Game
gui-force-stop = Force Stop
gui-force-stop-signaled = Asked the launch to stop. The instance stays locked until its game has exited.
gui-force-stop-released = The launch was already gone. The instance is released.
gui-force-stop-owner-running = The launcher run that owns this launch is still running. The instance stays locked until it has exited.
gui-force-stop-owner-unproven = Nothing was stopped. The launcher run that owns this launch could not be confirmed, so it was not signaled. The instance stays locked.
gui-force-stop-nothing = Nothing was stopped. This launch no longer exists.
gui-open-log = Open Log
gui-open-console = Console
crash-no-suspects = The crash report does not point at any mod.
crash-client-code-on-server = A missing class means client-only code ran on a server.
crash-reason-named = named as the mod that failed
crash-reason-in-failing-frames = appears in the failing stack
crash-reason-compat-trigger = { $mod } ran its compatibility code for this mod
crash-not-in-mod-list = Not in this server's mods list, so it cannot be switched off here.
gui-crash-title = This server failed to start.
gui-crash-review-mods = Review mods
gui-crash-disable-suggested = { $count ->
        [one] Disable { $count } mod
       *[other] Disable { $count } mods
    }
gui-crash-nothing-to-disable = The mods this crash points at are already switched off.
gui-crash-disabled-count = { $count ->
        [one] Disabled { $count } mod. Start the server again to see whether it gets further.
       *[other] Disabled { $count } mods. Start the server again to see whether it gets further.
    }

mod-install-nothing-to-do = Everything requested is already installed at the requested version.
mod-install-kept-modified = Kept { $path }: its contents differ from the recorded file, so it was left as it is.
mod-install-record-updated = Updated the record for { $path }. No file was written.

# Shown next to an incompatible result rather than hiding it, so a user can see
# why the mod they are looking at is not offered.
mod-incompatible-minecraft-version = Does not support Minecraft { $required }.
mod-incompatible-loader = Does not support { $required }.
mod-incompatible-client-only = Declared client-only, so it does not run on a server.

mod-warning-client-side-unsupported = { $project } says it does not run on the client.
.action = It was installed because you asked for it by name. Remove it if this instance is not meant to have it.
mod-search-server-support-unstated = Server support is not stated by the catalog.
mod-search-client-only = Client only. It cannot be installed on a server.
mod-plan-server-support-unstated = { $name } does not state whether it runs on a server.
mod-install-server-support-unconfirmed = The catalog does not state whether { $mods } runs on a server.
.action = Add --accept-unknown-server-support to install it anyway.

mod-install-dependency-already-provided = { $path } already provides { $dependency }, which this mod needs.
.action = Add --use-installed { $project } to install without it, or remove or disable that file first if you want this release of { $dependency } instead.

# `ephervex mod set-version`: what a version change did, or would do.
mod-set-version-changed = Changed { $name } from { $from } to { $to }.
mod-set-version-would-change = Would change { $name } from { $from } to { $to }.
mod-set-version-repaired = Put { $name } { $to } back in place.
mod-set-version-would-repair = Would put { $name } { $to } back in place.
mod-set-version-current = { $name } is already at { $to }. Nothing changed.
mod-set-version-installs = installs { $name } { $version }
mod-set-version-moves = moves { $name } from { $from } to { $to }
mod-set-version-removes = removes { $name }, which nothing needs any more
mod-set-version-dependencies-kept = The catalog could not confirm which dependencies are still needed, so none were removed.
mod-set-version-not-found = No mod on { $host } matches { $mod }.
.action = Name it by its path inside the game directory, such as mods/example.jar, or by its project id.
mod-set-version-ambiguous = { $mod } matches more than one mod: { $paths }.
.action = Name the one to change by its path.

# Printed after an install, for a dependency a jar already on the host provides.
mod-install-stood-in = { $planned } was not installed: { $installed } provides mod id { $mod_ids }.

mod-warning-server-side-unsupported = { $project } says it does not run on a server, but { $required_by } needs it.
.action = It was installed because the mod that needs it cannot load without it.
mod-warning-uncheckable-conflict = { $declared_by } says it conflicts with the file { $file_name }, which Ephervex cannot check automatically.
.action = Check your mods folder for that file.
mod-warning-optional-not-offered = { $project } was selected as an optional dependency, but nothing in this graph offers it.
# A catalog's exact-release pin is advice: the release the user chose or the
# host already has is kept, and the pin is named so nothing is hidden.
mod-warning-pin-not-followed = { $pinned_by } lists { $project } at release { $pinned }, but { $used } is used.
.action = The mod may not work with this release. Change { $project }'s version if it does not.

mod-optional-unavailable = { $project } could not be checked because usable information about it could not be obtained from the provider.
mod-optional-unknown-identity = { $project } could not be checked because the provider does not know the project or release it names.
mod-optional-conflicting-identity = { $project } could not be checked because the release it names belongs to { $owner } instead.
mod-optional-release-unverified = The optional dependency release { $release } could not be checked because the provider could not say which project it belongs to.

error-mod-provider-unreachable = { $provider } could not be reached.
.action = Check the network connection and try again.

error-mod-provider-response-invalid = { $provider } returned something Ephervex could not read.
.action = This is usually temporary. If it persists, Ephervex may need updating for a changed API.

error-mod-download-address-rejected = { $provider } published a download address Ephervex will not use.
.action = Ephervex only downloads over HTTPS, and only from the hosts { $provider } delivers files from. Trying again will not change this.

error-mod-provider-http-status = { $provider } answered with HTTP { $status }.
.action = This is usually temporary. Try again in a few minutes.

error-mod-credential-missing = { $provider } needs an API key, and none is configured.
.action = Add your { $provider } API key in Settings, under Providers & APIs.

error-mod-credential-unreadable = Ephervex could not read your { $provider } API key.
.action = The key is kept in the system keyring. Check that your keyring is unlocked, then try again.

error-mod-credential-rejected = { $provider } refused your API key (HTTP { $status }).
.action = The key may be invalid or no longer authorized. Check it on { $provider }, then set it again in Settings, under Providers & APIs.

error-mod-provider-not-browsable = Ephervex cannot browse { $provider }.
.action = This build records mods from { $provider } but has no browser for it.

error-mod-project-unknown = No such mod.
.action = Check the project id or slug. Ephervex looked for { $reference }.

error-mod-file-listing-incomplete = { $provider } has more files for that mod than Ephervex can list.
.action = Ephervex will not show a partial list of versions for { $project }. Pick an exact version by its file id instead.

error-mod-project-type-unsupported = That is not a mod.
.action = { $reference } has type "{ $project_type }". Modpacks are imported rather than installed into an existing instance.

error-mod-version-unknown = No such version.

error-mod-file-unknown = { $provider } has no such file for that mod.
.action = The pack asks for file { $file_id } of project { $project }, which { $provider } no longer lists. Ephervex will not install a different file in its place.

error-mod-file-unavailable = { $provider } is not serving that file.
.action = File { $file_id } of project { $project } exists but cannot be downloaded right now.

# The author's decision, not a fault. Ephervex has no other way to obtain the
# file and does not go looking for one.
error-mod-file-distribution-restricted = That mod's author does not allow other launchers to download it.
.action = Project { $project } has third-party downloads turned off, so Ephervex cannot fetch file { $file_id }. Download the pack through CurseForge's own app, or ask the pack author to replace the mod.

error-mod-acquisition-restricted = That mod's author does not allow other launchers to download this release.
.action = Open { $file } on CurseForge and save it to a watched download folder. Ephervex verifies the copy and finishes the change for you.

error-mod-client-only = { $project } is declared client-only, so it is not installed on a server.
.action = Install it on a client instead.
error-mod-server-support-unconfirmed = The catalog does not state whether { $mods } runs on a server.
.action = Confirm that you want it on this server and try again.

error-mod-change-server-support-unconfirmed = The catalog does not state whether { $mods } runs on a server. Install it on this server from the catalog first, which asks you to confirm it.

error-mod-file-identity-mismatch = { $provider } answered about a different file than the one requested.
.action = Ephervex asked for { $requested } and was told about { $returned }, so nothing was installed.

# At most one file per version may be marked primary, so two is a malformed
# version rather than a choice to make.
error-mod-primary-file-ambiguous = That version does not name exactly one file to install.
.action = Ephervex will not pick between { $found } candidate files. Choose a different version.

error-mod-hashes-missing = That version published no checksum Ephervex can verify.
.action = Every downloaded file is verified before it is installed, so this one is refused.

error-mod-loader-cannot-host-mods = { $loader } cannot load mods.
.action = Mods need Forge or NeoForge. Create an instance or a server on one of them to install mods.

# Never resolved by substituting a nearby release.
error-mod-version-incompatible = That exact version does not fit this instance.
.action = { $version_id } does not support Minecraft { $minecraft } with { $loader }. Choose a version that does; Ephervex will not substitute another.

error-mod-no-compatible-version = No version of that mod fits this instance.
.action = Nothing published for { $project } supports Minecraft { $minecraft } with { $loader }.

# Two mods listing different exact releases of a dependency nothing has decided
# yet is a genuine question. Picking one would be the launcher inventing an
# answer, so the user installs the release they want first.
error-mod-conflicting-pins = Two mods list different exact releases of the same dependency.
.action = { $project } is listed at { $first } by { $first_source } and at { $second } by { $second_source }. Install { $project } at the release you want first, or change it to that release, then try again.

error-mod-dependency-incompatible = These mods cannot be installed together.
.action = { $declared_by } declares that it is incompatible with { $conflicting }.

error-mod-dependency-unresolvable = A required dependency could not be identified.
.action = { $declared_by } requires the file { $file_name }, which names no project Ephervex can look up. Install that file yourself, then try again.

error-mod-dependency-inconsistent = A dependency of { $declared_by } contradicts itself.
.action = It names the project { $project_id } and a version belonging to { $version_project_id }.

error-mod-selected-version-inconsistent = The selected version does not belong to the selected mod.
.action = The version chosen for { $project_id } belongs to { $version_project_id }. Choose a version of { $project_id }.

error-mod-dependency-malformed = A dependency of { $declared_by } identifies nothing to install.

error-mod-resolution-did-not-converge = Ephervex could not settle this mod's dependencies.
.action = This is a defect in Ephervex rather than a problem with the mod. Please report it.

error-mod-versions-inconsistent = No combination of versions satisfies these mods.
.action = Choosing the release a mod pins removes the mod that pins it, so the choice flips back and forth between { $projects }. Each pin is shown as project = release (the mods that pin it): { $pins }. Install a specific version of one of them or leave out one of the mods involved.

error-mod-canceled = The operation was canceled.

## Dedicated servers

# A change to a server that was saved while syncing its metadata directory to
# disk failed. $detail is the operating system's description of the failure.
server-change-not-durable = The change was saved, but the server's metadata directory could not be synced to disk, so it may be lost if the machine loses power: { $detail }

# A change to a server that was saved while updating the server index failed.
# $detail describes the failure.
server-change-index-out-of-sync = The change was saved, but the server index could not be updated, so lists may show the old value until the next reconciliation: { $detail }

error-server-property-invalid = That server property value is invalid.
.action = Correct the value and try again.
error-server-property-protected = That property has a dedicated server setting.
.action = Use the typed network or EULA command instead.
error-server-pending-properties-unreadable = Properties saved while this server was running could not be read, so they were not applied.
.action = Remove .launcher/server-properties-pending.json from the server folder, then save the properties you want again.
error-server-properties-change-unavailable = Server properties can be changed while the server is stopped or running under Ephervex, not while it is starting or out of Ephervex's control.
.action = Wait until the server has started or stopped, then save again.
error-server-network-change-while-running = Network settings can be changed only while the server is stopped.
.action = Stop the server, change the network settings, then start it again.
error-server-properties-escape-malformed = Line { $line } of { $path } has a malformed \u escape, so Minecraft cannot read the file.
.action = Give the escape exactly four hexadecimal digits or remove it, then try again.
error-server-eula-not-accepted = Minecraft EULA consent has not been accepted.
.action = Review the Minecraft EULA, then accept it interactively with the server EULA command.
.desktop-action = Review and accept the Minecraft EULA in the server's Properties, under Minecraft Server EULA.
error-server-eula-consent-malformed = The recorded Minecraft EULA consent is incomplete or invalid.
.action = Revoke it, review the current EULA, and accept again interactively.
.desktop-action = Review the Minecraft EULA in the server's Properties, under Minecraft Server EULA, and accept it again.
error-server-runtime-state = The server runtime evidence could not be read or written.
.action = Inspect the server's .launcher directory and its permissions.
error-server-file-io = A server file could not be read or written.
.action = Check the path, available disk space, and permissions.
error-server-runtime-may-be-alive = Ephervex cannot prove that the recorded server process is gone.
.action = Check the reported PID and executable with operating-system tools. Runtime evidence can be cleared only after the process is proven dead.
error-server-control-unavailable = The live server owner could not be reached.
.action = Check server status. An abrupt supervisor termination may leave an orphaned Java process that Ephervex will not adopt or signal.
error-server-process-start = The server Java process could not be started.
.action = Check the selected Java executable and the server installation.
error-server-restart-replacement-failed = The server stopped for a restart and could not be started again.
.action = Check the selected Java executable and the server installation, then start the server again.
error-server-already-running = This server is already running or may still be running.
.action = Check server recovery status before trying to start, delete, install, or change it.
error-server-hosted-run = The process supervising the server failed: { $detail }
.action = Check server status. If the server is still running, stop it from its recovery options before starting it again.
error-server-console-invalid = A console command must be exactly one line.
error-server-process-io = Communication with the server process failed.
error-server-control-response-invalid = The server control channel returned an invalid response.
error-server-not-installed = This server's base installation is not complete.
.action = Install the exact selected Minecraft and loader versions before starting it.
error-server-readiness-timeout = The server did not accept connections at { $target } within { $timeout_seconds } seconds.
.action = Inspect the server output and network settings, then try again when the server can finish starting.
error-server-readiness-foreign-listener = The server was not ready at { $target } within { $timeout_seconds } seconds because another program is also listening there.
.action = Stop the other program or give the server a different port, then try again.
error-server-readiness-canceled = Waiting for the server was canceled.
.action = Start the operation again when you are ready.
error-server-start-canceled = Starting the server was canceled before it began.
.action = Start the server again when you are ready.
error-server-persistence-unhealthy = This server's canonical metadata is unhealthy or conflicted.
.action = Inspect server status and resolve missing, corrupt, unsupported, or duplicate metadata before changing or starting it.

error-connect-server-not-linked = Server { $server } is not linked to a client.
.action = Choose a server created from the client you want to launch.
error-connect-relationship-mismatch = Server { $server } is linked to client { $linked_client }, not { $requested_client }.
.action = Launch the exact client recorded by the server link.
error-connect-target-mismatch = The client uses Minecraft { $client_minecraft } with { $client_loader }; the server uses Minecraft { $server_minecraft } with { $server_loader }.
.action = Restore matching canonical metadata. Ephervex will not substitute versions or loaders.
error-connect-runtime-uncertain = Ephervex cannot safely reuse or replace the recorded process for server { $server }.
.action = Inspect server status and resolve the unknown or orphaned runtime before connecting.
error-connect-server-stopped-before-ready = Server { $server } stopped before it accepted connections.
.action = Inspect the server output and correct the startup failure before launching the client.
error-connect-supervisor-lost = Supervision for server { $server } ended unexpectedly.
.action = Inspect server status before trying again.

## Desktop interface

gui-import-modpack = Import Modpack
gui-refresh = Refresh
gui-instances = Instances
gui-servers = Servers
gui-activity = Activity
gui-settings = Settings
gui-creation-already-running = This creation request is already in progress.
gui-reset = Reset
gui-state-creating = Creating
# The row's own line before the work reports anything more specific. Kept
# to one short line, because it stands where the instance's source line does.
gui-creating-linked-server = Preparing the linked server
gui-state-ready = Ready
gui-state-starting = Starting
gui-state-starting-detail = Preparing the runtime process
gui-tagline = Disposable Minecraft environments for reproducing bugs.
gui-all = All
gui-temporary = Temporary
gui-persistent = Persistent
gui-loading-instances = Loading instances...
gui-no-client-instances = No client instances yet
gui-no-client-instances-detail = Create an exact Vanilla, Forge, or NeoForge environment, or import a supported modpack.
gui-favorites = Favorites
gui-favorites-only = Show only favorites
gui-more-filters = Filters
gui-more-filters-active = Filters ({ $value })
gui-no-matching-instances = No instances match
gui-no-matching-instances-detail = The search and filters hide every instance. Clear them to see them all.
gui-clear-filters = Clear filters
gui-filter-minecraft-version = Filter by Minecraft version
gui-filter-loader = Filter by loader
gui-filter-run-state = Filter by running state
gui-filter-linking = Filter by linked servers
gui-filter-group = Filter by group
gui-sort-by = Sort instances by
gui-sort-caption = Sort by
gui-minecraft-version = Minecraft version
gui-running-state = Running state
gui-filter-any-version = Any Minecraft version
gui-filter-any-loader = Any loader
gui-loader-vanilla = Vanilla
gui-loader-forge = Forge
gui-loader-neoforge = NeoForge
gui-filter-any-run-state = Running or stopped
gui-filter-running = Running
gui-filter-stopped = Stopped
gui-filter-any-linking = Any linked servers
gui-filter-linking-paired = Paired with a server
gui-filter-linking-servers = Linked servers, not paired
gui-filter-linking-none = No linked servers
gui-filter-any-group = Any group
gui-filter-ungrouped = Ungrouped
gui-sort-favorites = Favorites first
gui-sort-name = Name
gui-sort-minecraft = Minecraft version
gui-sort-loader = Loader
gui-filter-hosts = Filter instances and servers...
gui-search-hosts = Search...
# The chip on a client card that has linked servers.
gui-host-card-servers = { $count ->
    [one] server
   *[other] { $count } servers
}
# The star on the card of an instance made just now.
gui-host-card-new = New instance
# The state line of a host that is still being created.
gui-host-card-building = Building
gui-host-card-building-percent = Building { $value }%
# The empty section lines of the host list.
gui-host-list-no-instances = No instances to show
gui-host-list-no-servers = No servers to show
gui-favorite-host = Mark { $value } as a favorite
gui-unfavorite-host = Remove { $value } from favorites
gui-add-favorite = Add to favorites
gui-remove-favorite = Remove from favorites
gui-group = Group
gui-remove-from-group = Remove from group
gui-set-group = Set group
gui-new-group = New group
gui-new-group-ellipsis = New group...
gui-create-group = Create
gui-delete-group = Delete
gui-groups = Groups
gui-modal-groups = Groups
gui-modal-new-group = New group
gui-groups-detail = Groups are labels for finding instances. Putting an instance in a group never moves its files or changes its identity. Deleting a group leaves its instances ungrouped.
gui-new-group-detail = Name the group. Names are compared without regard to case.
gui-groups-none = No groups yet.
gui-group-members-count = { $count ->
    [one] 1 instance
   *[other] { $count } instances
}
gui-organization-set-aside = Favorites, groups and icons could not be read, so they start empty. The unreadable file was kept as { $value }.
gui-organization-restored = Favorites, groups and icons could not be read, so their copy from before the last change was restored. The unreadable file was kept as { $value }.
gui-group-created = Created the group { $value }.
gui-group-deleted = Deleted the group { $value }. Its instances are now ungrouped.
gui-choose-icon = Choose icon
gui-choose-icon-ellipsis = Choose icon...
gui-remove-icon = Remove icon
gui-icon-images = PNG and JPEG images
gui-launch = Launch
gui-launching = Launching...
# Shown on hover over a Launch that is waiting for the game to start.
gui-hint-launch-pending = A launch of this instance is under way. Launch is available again when it ends.
gui-launch-as = Launch as
gui-add-account = Add account...
gui-launch-unavailable = Launch unavailable
gui-start = Start
gui-stop = Stop
gui-unavailable = Unavailable
gui-open = Open
gui-minecraft = Minecraft
gui-loader = Loader
gui-storage = Storage
gui-ready-to-launch = Ready to launch
gui-busy = Busy
gui-open-workspace = Open Workspace
gui-create-linked-server = Create Linked Server
gui-open-folder = Open Folder
gui-open-instance-folder = Open Instance Folder
gui-duplicate-instance = Duplicate
# Shown in place of the action while the game is running. A copy taken then
# would mix files the game is still writing.
gui-duplicate-instance-while-running = Duplicate (stop the game first)
gui-make-persistent = Make Persistent
# Shown in place of the action while the game is running, and as the hover
# explanation on the button. Moving an instance underneath a running game would
# pull the directory out from under it.
gui-make-persistent-while-running = Make Persistent (stop the game first)
gui-takes-no-arguments = The Ephervex desktop application takes no arguments. Use the ephervex command for the command line.
gui-trusted-pack-hosts = Sites allowed to serve modpacks
gui-trusted-pack-hosts-detail = Ephervex may download a modpack archive from these without asking again. It does not change where a pack's own files may come from.
gui-no-trusted-pack-hosts = None yet. The first time a link points at a site, Ephervex asks, and your answer appears here.
gui-forget-pack-host = Forget
gui-open-pack-link = Open a modpack
# The address follows on its own line, with its query and fragment removed so a
# link's identifiers and tokens are not printed in a prompt.
gui-open-pack-link-detail = A link asked Ephervex to download a modpack from:
# The download of an agreed link was redirected to another site. The address
# shown has its query and fragment removed.
gui-open-pack-link-redirected-detail = The download was redirected to another site. Ephervex would download the modpack from:
gui-open-pack-link-remember = Do not ask again for this site
gui-open-pack-link-confirm = Download it
gui-downloading-pack = Downloading the modpack...
gui-make-persistent-confirm = Move it
# $value is the instance name, user-authored.
gui-make-persistent-detail = { $value } lives in temporary storage, which the operating system clears whenever it likes. Moving it keeps everything it has, including its mods, saves, logs and linked servers.
gui-make-persistent-servers = { $count ->
        [one] { $count } linked server is temporary too. Bring it along:
       *[other] { $count } linked servers are temporary too. Bring them along:
    }
# $value is a filesystem path.
gui-made-persistent = Moved to { $value }.
# $first is a server name, $second is the reason it did not move.
gui-server-not-made-persistent = { $first } could not be moved and is still temporary: { $second }
gui-delete-instance = Delete Instance...
# Shown in place of the action while the game is launching or running.
gui-delete-instance-while-running = Delete Instance (stop the game first)
gui-delete-server = Delete Server...
gui-delete-instance-detail = Remove "{ $value }" from Ephervex?
gui-delete-server-detail = Remove "{ $value }" from Ephervex?
gui-delete-keep-title = Keep files
gui-delete-keep-detail = Removes it from Ephervex. Its folder stays on disk.
gui-delete-files-title = Delete files
gui-delete-files-detail = Deletes its folder, including worlds, mods, and logs. This cannot be undone.
gui-delete-host-snapshots =
    { $count ->
        [one] Deleting files also deletes 1 retained snapshot.
       *[other] Deleting files also deletes { $count } retained snapshots.
    }
gui-delete-host-snapshots-unreadable = Deleting files also deletes all retained snapshots. Their count could not be read.
# $count is how many servers were created from this instance.
gui-delete-instance-linked = { $count ->
    [one] Its linked server is deleted with it, the same way.
   *[other] Its { $count } linked servers are deleted with it, the same way.
}
# Shown in the delete dialog while linked servers are running.
gui-delete-instance-stops-servers = { $count ->
    [one] Its linked server is running. It is stopped first: shut down cleanly if you keep files, or killed if you delete them.
   *[other] { $count } of its linked servers are running. They are stopped first: shut down cleanly if you keep files, or killed if you delete them.
}
# Shown in the delete dialog. Deleting is refused while this applies.
gui-delete-instance-unstoppable-servers = { $count ->
    [one] Its linked server may still be running, and Ephervex cannot stop it. Check it on its server page, then try again.
   *[other] { $count } of its linked servers may still be running, and Ephervex cannot stop them. Check them on their server pages, then try again.
}
gui-remove-from-ephervex = Keep Files
gui-delete-files = Delete Files
gui-stop-and-keep-files = Stop and Keep Files
gui-stop-and-delete-files = Stop and Delete Files
gui-instance-stopping-servers = Stopping linked servers before removing the instance...
gui-instance-deleting = This instance and its linked servers are being removed. Wait until that finishes.
gui-linked-server-deleting = This server is being removed with its instance. Wait until that finishes.
# $first is the linked server's name, $second is why it is busy.
gui-delete-instance-linked-server-busy = Its linked server { $first } is busy: { $second }
gui-instance-deleted = Instance removed.
gui-server-deleted = Server removed.
gui-notification-error = Action Needed
gui-notification-complete = Complete
# How many times the same notification arrived, shown on it as x2, x3 and so on.
gui-notification-repeat = x{ $count }
gui-fov-normal = Normal
gui-fov-quake-pro = Quake Pro
gui-select-all = Select All
# Leaving a split of panes for the start page.
gui-back-home = Back to Home
gui-home = Home
# Leaving the settings for the page they were opened over.
gui-settings-back = Back
gui-account-switch = Choose the default account
gui-account-current = Default account { $value }. Choose another
gui-account-manage = Manage accounts
# A workspace pane whose client or server was deleted while it was shown.
gui-workspace-host-gone = No longer installed
gui-workspace-host-gone-detail = This client or server was removed. Choose another host for this pane or close it.
# An instance a pack import is still creating, opened before the import
# finishes. Changes made to it wait for the import.
gui-state-importing = Importing
gui-stamp-importing = Importing
gui-stamp-importing-detail = changes wait for the import
gui-open-importing-instance = Open { $value } while it imports
gui-importing-title = This pack is still importing
gui-importing-detail = You can prepare the instance now. Your changes are applied when the import finishes.
gui-importing-held = Available now: mods from the catalogs, memory and JVM arguments, the issue link, and reproduction steps and notes. Everything else needs the instance's files.
gui-importing-open-mods = Add mods
gui-importing-open-settings = Settings
gui-importing-open-case = Reproduction steps
gui-available-after-import-title = Not available yet
gui-available-after-import = Available when the import finishes.
gui-held-until-imported = Saved. It is applied when the import finishes.
gui-runtime-held-until-imported = A save is applied when the import finishes.
gui-java-after-import = Java can be chosen when the import finishes.
gui-importing-mods-notice = These mods come with the pack and are still downloading. Mods you install from the catalogs are queued and installed when the import finishes.
gui-mod-importing = Comes with the pack
gui-mods-shown-importing = { $count ->
    [one] 1 mod in the pack
   *[other] { $count } mods in the pack
}
gui-import-held-changes-discarded = { $count ->
    [one] The import did not finish, so 1 change made while it ran was discarded.
   *[other] The import did not finish, so { $count } changes made while it ran were discarded.
}
# Splitting the host workspace into panes that each show one host and one view.
gui-workspace-split = Split view
gui-workspace-split-title = Split view
gui-modal-pane-host = Show in this pane
gui-pane-host-no-clients = No client instances yet.
gui-pane-host-no-servers = No servers to list here. A linked server is listed under its client.
gui-host-choice-client = Client: { $value }
gui-host-choice-server = Server: { $value }
# What assistive technology calls a pane: where it is, its host, and its view.
gui-pane-label = { $position } pane: { $host }, { $surface }
gui-pane-label-single = { $host }, { $surface }
gui-pane-label-quick-view = Quick view: { $host }, { $surface }
gui-quick-view = Quick view
gui-quick-view-for = Quick view of { $value }
gui-quick-view-open-as-page = Open as page
gui-quick-view-fullscreen = Fullscreen
gui-quick-view-exit-fullscreen = Exit fullscreen
gui-quick-view-close = Close quick view
gui-pane-left = Left
gui-pane-right = Right
gui-pane-top-left = Top left
gui-pane-bottom-left = Bottom left
gui-pane-top-right = Top right
gui-pane-bottom-right = Bottom right
gui-pane-host = Host shown in { $value }

# The Case tab of an instance: the steps that reproduce a bug, how often it
# happened, and a note.
gui-instance-tab-case = Case
gui-case-steps = Steps
gui-case-progress = { $first } of { $second } done
gui-case-no-steps = No steps yet. Write down what it takes to make the bug happen.
gui-case-add-step = Add a step
gui-case-add-step-placeholder = Add a step...
gui-case-add = Add
gui-case-add-step-hint = Type what to do before adding a step.
gui-case-remove-step = Remove the step "{ $value }"
gui-case-remove-step-tooltip = Remove this step
gui-case-reproduced = Reproduced
gui-case-not-reproduced = Not seen again yet
gui-case-reproduced-count = { $count ->
    [one] Seen again once
   *[other] Seen again { $count } times
}
gui-case-reproduced-it = Reproduced it
gui-case-reset-count = Reset
gui-case-note = Note
gui-case-note-placeholder = What happens, what you expected, anything that helps to reproduce it...
gui-case-save-note = Save note
gui-case-note-saved = The note has no unsaved changes.

# A host's mod count on its page header.
gui-host-chip-mods = { $count ->
    [one] 1 mod
   *[other] { $count } mods
}

gui-workspace-more-surfaces = More
gui-pane-split-below = Add a pane below { $value }
gui-pane-close = Close { $value }
gui-pane-split-below-tooltip = Add a pane below
gui-pane-close-tooltip = Close pane
# A host action inside one pane, named with the pane: (action, pane).
gui-pane-action = { $first } ({ $second })
gui-instance-tab-overview = Overview
gui-instance-tab-mods = Mods
gui-instance-tab-settings = Settings
gui-instance-tab-logs = Logs
gui-target-summary = Minecraft { $first } | { $second }
gui-open-diagnostics = View Diagnostics
gui-temporary-lifecycle = Temporary instances remain until the operating system clears its temporary storage. Make Persistent moves this one out of it, keeping its name, its mods and its linked servers.
gui-persistent-lifecycle = This instance is stored under the persistent instance root.
# Filters the list of mods an instance or server already has, by name.
gui-filter-mods = Filter mods...
gui-no-mods-match-title = No matches
gui-no-mods-match = No mod in this list matches "{ $value }".
gui-refresh-mod-details = Refresh mod names, artwork, and dependencies
gui-no-managed-mods = No managed mods
gui-no-managed-mods-detail = Drop JAR files here to add them.
gui-mod-disabled = Disabled, so the loader skips it
# The jar was deleted here, and the pack still declares it, so it can come back.
gui-mod-file-deleted = Deleted. The pack still lists it, so it can be put back.
gui-restore-mod = Restore
gui-mod-restored = Put the mod back.
gui-mod-loads = Load { $value }
gui-server-mods = Server mods
gui-no-server-mods-detail = This server was not built from a pack, so nothing here is recorded as belonging to it.
# Shown when the mod's exact release cannot be proven from what Ephervex
# recorded. The file is installed; only its version is unknown.
gui-mod-version-unknown = Version not recorded
gui-mod-provider-unknown = No provider
gui-mod-metadata-offline = Ephervex could not load live mod metadata. Recorded mod information is still shown.
gui-mod-metadata-partial = Ephervex could not look up every installed release. Those mods show the version recorded earlier, if any.
# Shown under the toolbar while a lookup of mod names, artwork, and versions runs.
gui-mods-refreshing = Refreshing mod names, artwork, and versions. The list keeps what it already shows until they arrive.
gui-hint-mods-refreshing = A refresh is already running.
gui-mod-lookup-failed = Mod names, artwork, and versions could not be refreshed. The list still shows what was known before. Check the connection and press Refresh to try again.
gui-modal-change-loader = Change Loader Build
gui-loader-change-open = Change Build
gui-loader-change-summary = Running { $value }
gui-loader-change-detail = Move this instance to a different build of the loader it already has. The loader itself does not change.
gui-loader-change-current = Current
gui-loader-change-target = Move to
gui-loader-change-unavailable = No builds are offered for this Minecraft release.
gui-loader-change-unverifiable = { $count ->
    [one] 1 installed mod could not be checked against the new build.
   *[other] { $count } installed mods could not be checked against the new build.
}
gui-loader-change-mods-untouched = Installed mods are left exactly as they are.
gui-loader-change-blocked = { $count ->
    [one] 1 installed mod does not fit the selected build:
   *[other] { $count } installed mods do not fit the selected build:
}
gui-loader-change-blocked-mod = { $name }: { $reasons }
gui-loader-change-blocked-explanation = Their catalog does not list these mods for this instance's loader and Minecraft release, which a different build of the same loader does not change. Installing anyway leaves them as they are.
gui-loader-change-action = Install and Switch
gui-loader-change-action-anyway = Install Anyway
gui-loader-changed = This instance now runs { $value }.
gui-modal-manage-mod = Manage Mod
gui-modal-remove-mod = Remove Mod
gui-modal-mod-acquire = Download This Release Yourself
gui-mod-compatible-versions = Releases that fit this Minecraft version and loader
gui-mod-versions-loading = Loading releases...
gui-mod-no-compatible-versions = No release of this mod fits this exact Minecraft version and loader.
gui-mod-installed-version = Installed
gui-mod-newest-version = Newest
gui-mod-browser-download = Browser download
gui-mod-acquire-detail = The author of { $value } does not allow other launchers to download this release. Open it in your browser and save it to a watched folder.
gui-mod-acquire-watching = Ephervex is watching those folders. As soon as the file's contents match, it verifies the copy and continues the operation for you.
# Asked when a dependency of the chosen mod is already provided by a jar on the
# host, such as a local build or the same mod from the other catalog. Paths are
# technical values.
gui-modal-mod-stand-in = Use an Installed Jar?
gui-mod-stand-in-detail = { $path } already provides { $dependency }, which this mod needs.
gui-mod-stand-in-detail-on-server = On { $server }, { $path } already provides { $dependency }, which this mod needs.
gui-mod-stand-in-note = If you use that jar, { $dependency } is not installed or recorded here. Otherwise nothing is written, because the game does not start with two copies of one mod. To install this release of { $dependency } instead, remove or disable that file first.
gui-mod-stand-in-accept = Use Installed Jar
gui-mod-up-to-date = Up to date
gui-mod-change-version = Change Version
gui-mod-update = Update
gui-mod-open-project-page = View Project Page
# Shown on hover over the mod's name in Manage Mod, which opens the mod's
# project page in the browser.
gui-mod-open-project-page-hint = Open project page
gui-mod-reset-to-pack-version = Reset to Pack's Version
gui-mod-project-page-opened = Opened the project's page in your browser.
gui-mod-project-page-open-failed = Could not open a browser.
gui-mod-project-page-unknown = The catalog did not say where this project's page is.
gui-mod-version-changed = { $value } now runs the release you selected.
gui-mod-already-current = { $value } is already the newest release that fits this Minecraft version and loader.
gui-mod-repaired = { $value } was put back at its recorded release.
gui-mod-removed = { $count ->
    [one] Removed 1 mod.
   *[other] Removed { $count } mods.
}
gui-mod-remove-detail = { $value } will be deleted from its mods folder.
gui-mod-remove-dependencies = { $count ->
    [one] 1 mod was installed only for it and will go too:
   *[other] { $count } mods were installed only for it and will go too:
}
gui-mod-remove-no-dependencies = Nothing else was installed only for it.
gui-mod-remove-dependencies-unprovable = Ephervex could not confirm which mods are still needed, so none will be collected.
gui-mod-remove-action = Remove Mod
gui-add-mods = Add Mods
gui-modal-add-mods-for = Add mods for { $value }
gui-mods-shown = { $count ->
    [one] 1 mod shown | drop .jar files on the window to add your own
   *[other] { $count } mods shown | drop .jar files on the window to add your own
}
gui-catalog-compatibility = Search results are constrained to this instance's exact Minecraft version and loader.
gui-mod-catalog = Catalog
gui-provider-modrinth = Modrinth
gui-provider-curseforge = CurseForge
gui-search-compatible-mods = Search compatible mods...
gui-mod-search-running = Searching...
gui-no-mod-results = No matching mods
gui-no-mod-results-detail = Nothing in this catalog matches that search for this instance's Minecraft version and loader.
gui-server-catalog-compatibility = Search results are constrained to this server's exact Minecraft version and loader. Mods that only run on a client are left out.
gui-no-server-mod-results-detail = Nothing in this catalog matches that search for this server's Minecraft version and loader.
gui-show-incompatible-mods = Show incompatible mods
gui-mod-server-support-unstated = Server support not stated
gui-mod-client-only = Client only
gui-hint-mod-client-only = A mod that only runs on a client is never installed on a server.
gui-load-more = Load More
gui-open-providers-settings = Open Providers & APIs
gui-search = Search
gui-mod-result-meta = by { $first } | { $second }
gui-mod-result-installed = Installed
gui-mod-results-per-page = Results
gui-mod-result-queued = Queued
gui-instance-runtime = Java and memory
gui-instance-runtime-detail = What this instance runs with. Anything left empty follows the global setting.
gui-instance-runtime-inherited = Global setting
gui-java-auto-selected = whichever runtime is selected
gui-instance-jvm-args = Extra JVM arguments
gui-instance-jvm-args-placeholder = Separated by spaces, for example -XX:+UseZGC "-Dname=a b"
gui-instance-jvm-args-unclosed-quote = The extra JVM arguments have a double quote that is never closed. To use a quote inside an argument, put the whole argument in double quotes and write \" for the quote.
gui-instance-jvm-args-unsupported-escape = In the extra JVM arguments, a backslash inside double quotes must be followed by a double quote or another backslash. Write \\ for a single backslash.
gui-instance-runtime-save = Save Runtime Settings
gui-instance-runtime-clear = Follow Global Settings
gui-instance-runtime-saved = Saved this instance's runtime settings.
gui-server-runtime-detail = What this server runs with. Anything left empty follows the global setting.
gui-server-runtime-saved = Saved this server's runtime settings.
# $first is the global heap range, $second the globally selected Java.
gui-instance-runtime-global = Globally: { $first }, { $second }.
gui-allow-pack-mod-changes = Independent mod changes
gui-allow-pack-mod-changes-detail = An instance you created here starts with this on, because it declared nothing to preserve. An imported one starts with it off: the pack's declaration is treated as a historical record, so a mod it declares can only be inspected, and the bin puts a jar aside so you can put it back. Turning this on lets you update or change the version of a pack-declared mod for this instance only, and makes the bin take a mod out of the instance for good, along with the dependencies nothing else needs. "Reset to Pack's Version" always remains available to undo a version change, and turning a mod off is still how you put one aside to find which one crashes.
gui-allow-pack-mod-changes-toggle = Let me change and remove this instance's mods
gui-allow-pack-mod-changes-server-detail = A server you created here always treats its mods as yours, because it declared nothing to preserve. One built from a pack or from published server files starts with this off: the pack's declaration is treated as a historical record, so a mod it declares can only be inspected. Turning this on lets you update, change the version of, or remove a pack-declared mod on this server only.
gui-allow-pack-mod-changes-server-toggle = Let me change and remove this server's mods
gui-instance-settings-unavailable = Instance-owned Minecraft settings
gui-instance-settings-unavailable-detail = The current core safely applies known Vanilla defaults when an instance is created, but does not expose a typed editor for an existing instance. Unknown and mod-added options remain untouched.
gui-open-global-defaults = Open Global Defaults
gui-no-servers-detail = Create a standalone exact server or create one linked to a client reproduction environment.
gui-linked-server = Linked Server
gui-paired = Paired
gui-paired-with = Paired with
gui-paired-with-host = Paired with { $value }
gui-paired-server-state = Paired server: { $value }
gui-paired-client-state = Paired client: { $value }
gui-not-paired = Not paired
gui-pair-this-server = Pair with client
gui-pair-with-client = Pair with its client
gui-unpair = Unpair
gui-pair-start-together = Start together
gui-pair-starting = Starting the pair...
gui-pair-start-busy = This pair is already starting.
gui-pair-start-server-busy = Server { $server } is busy starting, stopping, or running a command. Try again when it finishes.
gui-pair-start-server-restarting = Server { $server } is restarting. Try again when it has finished.
gui-pair-start-server-unavailable = Server { $server } cannot be started or joined. State: { $state }
gui-pair-start-server-not-installed = Not installed
gui-pair-start-server-unknown = Not listed
gui-pair-start-server-failed = Server { $server } did not start, so { $client } was not launched: { $error }
gui-pair-start-client-failed = Server { $server } is running, but { $client } did not launch: { $error }
gui-pair-show-beside = Show beside
gui-pair-no-room = The workspace has no room for another pane. Close a pane to show both sides.
gui-pair-already-shown = { $value } is already shown.
gui-pair-no-room-for = No room to show { $value }. Close a pane first; no open pane is replaced.
gui-no-linked-server-detail = Add a linked server when this reproduction environment needs a matching dedicated server.
gui-repair-server = Repair
gui-server-repaired = Cleared the stale runtime state. The server can be started again.
gui-server-needs-attention = This server needs attention before it can be started reliably.
gui-back-instance = Back to Instance
gui-state = State
gui-open-server-workspace = Open Server Workspace
gui-launch-client-connect = Launch Client & Connect
gui-force-kill = Force Kill...
gui-server = Server
gui-restart = Restart
gui-server-tab-console = Console
gui-server-tab-properties = Properties
gui-server-run-detail = Runtime state, exact target, network endpoint, and linked client relationship.
gui-dedicated-server = Dedicated Server
gui-exact-target = Exact target
gui-runtime = Runtime
gui-network = Network
gui-relationship = Relationship
gui-view-logs = View Logs
gui-kill = Kill...
gui-server-console = Server Console
gui-enter-server-command = Enter server command...
gui-start-server-command = Start the server to send commands
gui-send = Send
gui-server-properties = server.properties
gui-server-properties-detail = Typed settings are saved explicitly. Unknown properties and comments are preserved by core.
gui-network-detail = Changes are validated and saved explicitly. A custom bind accepts an IP address, not a hostname.
gui-network-detail-running = The running server keeps the network settings it started with. Stop it to change them.
gui-access = Access
gui-access-localhost = Localhost
gui-access-lan = LAN
gui-access-custom = Custom
gui-port = Port
gui-custom-bind-address = Custom bind address
gui-network-safety = Offline-mode servers exposed beyond localhost are flagged by core as a security risk.
gui-network-warning = Warning: Offline-mode access beyond localhost is unsafe.
## Server properties: one label and one short description per server.properties key.
gui-property-group-world = World
gui-property-group-gameplay = Gameplay
gui-property-group-players = Players
gui-property-group-performance = Performance
gui-property-group-advanced = Advanced
gui-server-settings = Server settings
gui-server-settings-detail = Typed settings from server.properties. Other entries in the file are kept as they are. Open Server Folder to edit the rest.
gui-server-settings-advanced = Show advanced
gui-settings-server-properties = Server defaults
gui-server-defaults-intro = Defaults for the server.properties of new servers.
gui-server-defaults-detail = A value set here is written into every new server's server.properties that does not already have one, including servers built from a pack's server files. Servers that exist are not changed. Without a value, a new server uses Minecraft's own default.
gui-server-defaults-saved = Saved the server.properties defaults.
# $value is the value the server uses instead.
gui-property-not-set = Not in server.properties. The server uses { $value }.
gui-property-not-set-empty = Not in server.properties. The server leaves it empty.
# $value is the value a new server gets without a default.
gui-property-default-unset = No default. A new server gets { $value }.
gui-property-default-unset-empty = No default. A new server leaves it empty.
gui-property-reset = Reset
# $value names the setting.
gui-property-reset-named = Reset { $value }
# $value is the value the server uses instead.
gui-property-unset-choice = Not set ({ $value })
gui-property-changed = Changed
gui-property-restart = Restart required
gui-property-toggle-invalid = Use true or false.
gui-property-whole-number = Enter a whole number.
gui-property-choice-invalid = Choose one of the listed values.
# $minimum and $maximum bound the accepted numbers.
gui-property-range = Enter a number from { $minimum } to { $maximum }.
# $minimum is the smallest accepted number.
gui-property-minimum = Enter { $minimum } or more.
# $count is how many settings have unsaved edits.
gui-property-unsaved-count = { $count ->
    [one] 1 unsaved change
   *[other] { $count } unsaved changes
}
gui-property-no-unsaved = No unsaved changes
gui-hint-fix-property-values = A highlighted value is not one the server accepts. Correct it to save.
gui-property-level-name = World folder
gui-property-level-name-detail = The folder the world is saved in. A new name starts a new world on the next start.
gui-property-level-seed = Seed
gui-property-level-seed-detail = Used when a new world is generated. Empty picks a random seed.
gui-property-level-type = World type
gui-property-level-type-detail = The generator for a new world, as the server reads it, for example minecraft:normal, minecraft:flat or minecraft:amplified.
gui-property-generate-structures = Generate structures
gui-property-generate-structures-detail = Villages, strongholds and other structures in newly generated chunks.
gui-property-allow-nether = Allow the Nether
gui-property-allow-nether-detail = Whether players can travel to the Nether.
gui-property-hardcore = Hardcore
gui-property-hardcore-detail = Players are set to spectator when they die, and difficulty is locked to hard.
gui-property-spawn-protection = Spawn protection
gui-property-spawn-protection-detail = Radius in blocks around spawn that only operators can change. 0 turns it off.
gui-property-max-world-size = World border radius
gui-property-max-world-size-detail = The largest distance from the world center, in blocks, that the world border can reach.
gui-property-gamemode = Game mode
gui-property-gamemode-detail = The game mode new players start in.
gui-property-force-gamemode = Force game mode
gui-property-force-gamemode-detail = Puts every player back into the game mode above whenever they join.
gui-property-difficulty = Difficulty
gui-property-difficulty-detail = How dangerous the world is.
gui-property-pvp = Player versus player
gui-property-pvp-detail = Whether players can damage each other.
gui-property-allow-flight = Allow flight
gui-property-allow-flight-detail = Lets survival players fly with mods without being kicked for it.
gui-property-enable-command-block = Command blocks
gui-property-enable-command-block-detail = Whether command blocks run their commands.
gui-property-spawn-monsters = Spawn monsters
gui-property-spawn-monsters-detail = Whether hostile mobs spawn.
gui-property-spawn-animals = Spawn animals
gui-property-spawn-animals-detail = Whether animals spawn.
gui-property-spawn-npcs = Spawn villagers
gui-property-spawn-npcs-detail = Whether villagers spawn.
gui-property-motd = Message of the day
gui-property-motd-detail = The text shown under the server's name in the multiplayer list.
gui-property-max-players = Maximum players
gui-property-max-players-detail = How many players can be online at once.
gui-property-white-list = Allowlist
gui-property-white-list-detail = Only players on the allowlist can join.
gui-property-enforce-whitelist = Enforce allowlist
gui-property-enforce-whitelist-detail = Kicks online players who are not on the allowlist when it is turned on or reloaded.
gui-property-player-idle-timeout = Idle kick
gui-property-player-idle-timeout-detail = Minutes a player can be idle before being kicked. 0 never kicks.
gui-property-op-permission-level = Operator level
gui-property-op-permission-level-detail = The permission level operators get by default, from 0 to 4.
gui-property-function-permission-level = Function permission level
gui-property-function-permission-level-detail = The permission level datapack functions run with, from 1 to 4.
gui-property-view-distance = View distance
gui-property-view-distance-detail = How many chunks around each player are sent to clients.
gui-property-simulation-distance = Simulation distance
gui-property-simulation-distance-detail = How many chunks around each player are ticked: mobs move and crops grow.
gui-property-max-tick-time = Watchdog timeout
gui-property-max-tick-time-detail = Milliseconds a single tick may take before the server stops itself. -1 turns the watchdog off, which helps while a debugger is paused.
gui-property-pause-when-empty-seconds = Pause when empty
gui-property-pause-when-empty-seconds-detail = Seconds without players before the server stops ticking. 0 keeps it ticking.
gui-property-entity-broadcast-range-percentage = Entity send range
gui-property-entity-broadcast-range-percentage-detail = How far away entities are sent to players, as a percentage of the default distance.
gui-property-sync-chunk-writes = Synchronous chunk writes
gui-property-sync-chunk-writes-detail = Saves chunks synchronously. Safer if the server crashes, slower on disk.
gui-property-generator-settings = Generator settings
gui-property-generator-settings-detail = JSON options for the world type, such as the layers of a flat world.
gui-property-initial-enabled-packs = Initial datapacks
gui-property-initial-enabled-packs-detail = Comma-separated datapacks enabled when a new world is created.
gui-property-initial-disabled-packs = Initially disabled datapacks
gui-property-initial-disabled-packs-detail = Comma-separated datapacks left off when a new world is created.
gui-property-enable-status = Show as online
gui-property-enable-status-detail = Whether the multiplayer list shows the server as online, with its message and player count.
gui-property-hide-online-players = Hide online players
gui-property-hide-online-players-detail = Leaves the player list out of the multiplayer list's status.
gui-property-enforce-secure-profile = Require signed chat
gui-property-enforce-secure-profile-detail = Players need Mojang-signed chat keys. With online mode off this mostly gets in the way.
gui-property-accepts-transfers = Accept transfers
gui-property-accepts-transfers-detail = Lets another server send players here with the /transfer command.
gui-property-broadcast-console-to-ops = Show console commands to operators
gui-property-broadcast-console-to-ops-detail = Commands run in the server console appear in the chat of online operators.
gui-property-log-ips = Log IP addresses
gui-property-log-ips-detail = Whether player IP addresses are written to the log.
gui-property-network-compression-threshold = Compression threshold
gui-property-network-compression-threshold-detail = Packets larger than this many bytes are compressed. -1 turns compression off.
gui-property-rate-limit = Packet rate limit
gui-property-rate-limit-detail = Kicks clients that send more than this many packets per second. 0 turns it off.
gui-property-max-chained-neighbor-updates = Chained update limit
gui-property-max-chained-neighbor-updates-detail = The most block updates one chain of updates may cause. A negative number removes the limit.
gui-online-mode = Online mode
gui-save-changes = Save Changes
gui-server-eula = Minecraft Server EULA
gui-eula-review = Review
gui-eula-review-accept = Review & Accept
gui-logs-crash-reports = Logs & Crash Reports
gui-client = Client
gui-server-source = Server
gui-launcher = Launcher
gui-diagnostic-files-count = { $count ->
    [one] 1 diagnostic file
   *[other] { $count } diagnostic files
}
gui-no-diagnostics = No diagnostics
gui-no-diagnostics-detail = This source has not written any matching files.
gui-crash-name = Crash: { $value }
gui-log-name = Log: { $value }
gui-select-diagnostic = Select a diagnostic file
gui-search-open-report = Search the open report...
gui-search-open-log = Search the open log...
gui-find = Find
gui-copy = Copy
gui-folder = Folder
gui-overview-issue = Issue
gui-overview-java = Java
gui-overview-memory = Memory
# The label beside each recorded reason on a client's Overview: one that keeps
# it from launching, and one it launches without.
gui-overview-problem = Needs fix
gui-overview-warning = Warning
gui-no-file-open = No file open
gui-no-file-open-detail = Choose a log or crash report. A log opens at its end.
gui-copy-path = Copy Path
gui-filter-all-levels = Show all log levels
gui-filter-info = Show INFO records
gui-filter-warn = Show WARN records
gui-filter-error = Show ERROR records
gui-filter-debug = Show DEBUG records
gui-filter-trace = Show TRACE records
gui-filter-fatal = Show FATAL records
gui-filter-other = Show unclassified records
gui-log-level-other = Other
gui-wrap-lines = Wrap Lines
gui-following = Following
gui-pause-following = Pause following new output
gui-jump-latest = Jump to Latest
# Copies every line of the log, whatever the filters and the search show.
gui-copy-whole-log = Copy Whole Log
# Copies the lines that the level filters and the search leave.
gui-copy-shown-lines = Copy Shown Lines
gui-copy-selection = Copy Selection
gui-search-log = Search the whole log...
gui-new-log-lines = { $count ->
    [one] 1 new line
   *[other] { $count } new lines
}
gui-log-output-removed = Some output of this run is missing. It was deleted to limit disk use, or could not be saved.
# Shown while a large log is being read or searched; $percent is how much of it was read.
gui-log-reading = Reading the log... { $percent }%
gui-log-unreadable = This log could not be read
gui-log-nothing-shown = No matching lines
gui-log-nothing-shown-detail = The log has lines, but none match the chosen levels and search.
gui-no-log-output = No output yet
gui-no-log-output-detail = Ephervex will show new output here as it is written.
gui-log-output-block = Read-only log output
gui-log-bytes-omitted = [... { $count } bytes omitted]
gui-log-records = { $count ->
    [one] 1 record
   *[other] { $count } records
}
gui-log-search-matches = { $count ->
    [one] 1 match
   *[other] { $count } matches
}
error-log-copy-too-large = There is too much text to copy at once. Narrow the log with the level filters or a search, or select fewer lines, to stay under { $limit } MiB.
error-log-copy-unreadable = The log could not be read, so nothing was copied. Its file may have been moved or deleted.
gui-live-latest-log = Live / Latest Log
# The live log choice for a client's first launch, shown while it runs more than one.
gui-log-first-launch = First launch
# The live log choice for a client launch run alongside the first; $launch is its handle.
gui-log-launch = Launch "{ $launch }"
gui-crash-reports = Crash Reports
gui-log-files = Log Files
gui-no-recent-activity-detail = Creation, imports, installations, launches, and server work will appear here.
gui-cancel = Cancel
gui-open-in-browser = Open in Browser
gui-skip = Skip
gui-settings-heading = Settings
gui-settings-escape-hint = Esc to go back
gui-settings-general = General
gui-settings-minecraft = Minecraft
gui-settings-java = Java
gui-settings-accounts = Accounts
gui-settings-providers = Providers & APIs
gui-settings-storage = Storage
gui-settings-about = About & Licenses
gui-application-behavior = Application behavior
gui-application-display = Application display
gui-application-display-detail = how Ephervex itself looks
gui-application-text-size = Interface text size
gui-application-text-size-detail = Scales the whole interface.
gui-application-color-scheme = Interface theme
gui-application-color-scheme-detail = Themes are read from the themes folder.
gui-show-theme-problems = Show problems
gui-modal-theme-problems = Theme problems
gui-theme-problems-detail = What could not be used in { $value }. A skipped theme is not offered in the theme menu, and anything else that was ignored falls back to its default. Fix the file and press Refresh to read the themes again.
gui-theme-problem = { $file }: { $value }
gui-theme-problem-folder = The themes folder could not be read.
gui-theme-problem-too-many = Only the first { $count } themes are read. { $value } more were skipped.
gui-theme-problem-file-name = Skipped. Name theme files and folders with lowercase letters, digits, "-" and "_" only.
gui-theme-problem-unreadable = Skipped. The file could not be read as UTF-8 text.
gui-theme-problem-too-large = Skipped. The file is larger than a theme can be.
gui-theme-problem-syntax = Skipped. Line { $line }: { $value }
gui-theme-problem-newer-format = Skipped. The file uses theme format { $count }, which this version of Ephervex cannot read.
gui-theme-problem-invalid-field = Skipped. "{ $value }" has the wrong type.
gui-theme-problem-unknown-parent = Skipped. "{ $value }" is not a built-in theme. Use "workbench", "dark", or "light".
gui-theme-problem-invalid-color = Skipped. The color for "{ $value }" is not written as "#rrggbb" or "#rrggbbaa".
gui-theme-problem-unknown-color = "{ $value }" is not a theme color and was ignored.
gui-theme-problem-unknown-key = "{ $value }" is not a theme setting and was ignored.
gui-theme-problem-package-link = Skipped. A theme folder and its theme.toml cannot be symbolic links.
gui-theme-problem-shadowed = Skipped. A theme folder with the same name is used instead.
gui-theme-problem-branding-without-folder = [branding] was ignored. Only a theme folder can carry branding images.
gui-theme-problem-unknown-branding = "{ $value }" is not a branding setting and was ignored.
gui-theme-problem-branding-outside = "{ $value }" was ignored. Name a file inside the theme's branding folder, without "..", a leading "/", "\" or ":".
gui-theme-problem-branding-format = "{ $value }" was ignored. Use a .png, .jpg, .jpeg or .webp file.
gui-theme-problem-branding-empty = An empty branding value was ignored. Name an image file in the theme's branding folder.
gui-theme-problem-branding-too-long = "{ $value }" was ignored. Branding names can be at most { $count } bytes long.
gui-theme-problem-branding-too-deep = "{ $value }" was ignored. Branding images can be at most { $count } folders deep inside the branding folder.
gui-theme-problem-branding-empty-component = "{ $value }" was ignored. Remove the doubled "/" or the "/" at the end.
gui-theme-problem-branding-control = "{ $value }" was ignored because it contains a control character, such as a line break or tab.
gui-theme-branding-missing = Not found. The default is shown instead.
gui-theme-branding-link = Not used, because symbolic links are not followed in a theme folder. The default is shown instead.
gui-theme-branding-not-file = Not a file. The default is shown instead.
gui-theme-branding-too-large = Larger than { $count } MiB. The default is shown instead.
gui-theme-branding-too-many-pixels = Larger than { $count } by { $count } pixels. The default is shown instead.
gui-theme-branding-format-mismatch = The contents are not the image type the file name says. The default is shown instead.
gui-theme-branding-malformed = Not a valid image. The default is shown instead.
gui-theme-branding-decode-limit = Needs more memory to decode than a branding image may use. The default is shown instead.
gui-theme-branding-unreadable = Could not be read. The default is shown instead.
gui-color-scheme-light = Light
gui-color-scheme-dark = Dark
gui-seasonal-themes = Seasonal themes
gui-seasonal-themes-detail = Dress Ephervex up for special days. Your own themes are never replaced, and your chosen theme comes back afterward.
gui-seasonal-theme-shown = The { $season } theme is shown right now. Turn this off to see { $value } again.
gui-seasonal-theme-halloween = Halloween
gui-seasonal-theme-christmas = Christmas
gui-seasonal-theme-pride = Pride Month
gui-seasonal-theme-april-fools = April Fools
gui-technical-text-size = Diagnostics and console text
gui-technical-text-size-detail = Logs, consoles and crash reports.
gui-text-scale-90 = 90%
gui-text-scale-100 = 100% · Default
gui-text-scale-110 = 110%
gui-text-scale-125 = 125%
gui-technical-size-11 = Compact · 11 px
gui-technical-size-12 = Default · 12 px
gui-technical-size-14 = Comfortable · 14 px
gui-technical-size-16 = Large · 16 px
# $value is a Minecraft release id and is never translated.
gui-favorite-version = Offer Minecraft { $value } first
gui-unfavorite-version = Stop offering Minecraft { $value } first
gui-favorite-versions = Favorite Minecraft versions
gui-favorite-versions-detail = pinned first in every version list
gui-no-favorite-versions = No favorites yet.
gui-linked-server-defaults = Linked server defaults
gui-linked-server-defaults-detail = for servers created from an instance
gui-show-linked-servers = Show linked servers in Servers
gui-show-linked-servers-detail = When off, linked servers only appear on their instance.
gui-default-account-operator = Make the default account an operator
gui-default-account-operator-detail = Adds the account you launch with to the operator list.
gui-default-operator-level = Default operator permission level
gui-operator-level-1 = 1 - Basic commands
gui-operator-level-2 = 2 - Game management
gui-operator-level-3 = 3 - Player management
gui-operator-level-4 = 4 - Full server control
gui-operator-level-invalid = Choose an operator permission level from 1 through 4.
gui-port-automatic = Automatic port
gui-port-automatic-detail = Starts at 25565 and uses the next locally available port when needed.
gui-port-custom = Custom port
gui-port-custom-detail = New servers are offered this port.
gui-display-settings-invalid = Select one of the available display sizes.
gui-minecraft-defaults-title = Minecraft defaults
gui-minecraft-defaults-detail = Applied to new client instances and imports. Existing instances are unchanged. Only overridden settings are written to options.txt.
gui-minecraft-forget = Reset
gui-minecraft-forget-nothing = This setting is not overridden, so there is nothing to reset.
gui-minecraft-advanced = Advanced
gui-minecraft-unsaved = Unsaved
gui-minecraft-unsaved-count = { $count ->
    [one] 1 unsaved change
   *[other] { $count } unsaved changes
}
gui-minecraft-total-count = { $count ->
    [one] 1 Minecraft setting
   *[other] { $count } Minecraft settings
}
gui-minecraft-filter = Filter settings...
gui-minecraft-show-advanced = Show advanced
gui-minecraft-only-overridden = Only overridden
gui-minecraft-preview = Compatibility preview
gui-minecraft-no-matches = Nothing matches
gui-minecraft-no-matches-detail = No setting in this category matches the filter. Clear it, turn on advanced settings, or try another category.
gui-minecraft-category-gameplay = Gameplay
gui-minecraft-category-video = Video
gui-minecraft-category-sound = Sound & Music
gui-minecraft-category-controls = Controls
gui-minecraft-category-language = Language & Accessibility
gui-minecraft-category-onboarding = Onboarding
gui-minecraft-section-general = General
gui-minecraft-section-volume = Volume
gui-minecraft-section-skin-parts = Skin parts
gui-minecraft-section-movement = Movement
gui-minecraft-section-gameplay = Gameplay
gui-minecraft-section-inventory = Inventory
gui-minecraft-section-multiplayer = Multiplayer
gui-minecraft-section-creative = Creative
gui-minecraft-section-spectator = Spectator
gui-minecraft-section-misc = Miscellaneous
gui-minecraft-section-debug = Debug
gui-minecraft-state-overridden = Overridden
gui-minecraft-state-not-overridden = Not overridden
gui-minecraft-state-default = { $state } · default { $value }
gui-minecraft-value-on = On
gui-minecraft-nothing-to-forget = Nothing is overridden for this setting.
gui-minecraft-value-off = Off
gui-minecraft-compat-supported = Supported
# $from is the earlier Minecraft release whose data is used.
gui-minecraft-compat-assumed = Assumed from { $from }
gui-minecraft-compat-unavailable = Unavailable
gui-minecraft-compat-unverified = Unverified
gui-minecraft-compat-unrepresentable = Not representable
gui-minecraft-compat-unavailable-detail = Minecraft { $value } does not have this setting.
gui-minecraft-compat-assumed-detail = Ephervex has no data for Minecraft { $value } yet, so this setting is written the way Minecraft { $from } stores it.
# $from is the earlier Minecraft release whose data answered.
gui-minecraft-compat-borrowed-answer = That answer comes from Minecraft { $from }, the nearest earlier release Ephervex has data for.
gui-minecraft-compat-unverified-detail = Nothing is established about how Minecraft { $value } stores this setting, so Ephervex will not write it.
gui-minecraft-compat-unrepresentable-detail = Minecraft { $value } cannot express the chosen value, so Ephervex will not write it there.
gui-minecraft-value-unreadable = That is not a value this setting can take.
gui-minecraft-value-out-of-domain = That value is outside the range this setting allows.
gui-minecraft-value-unset = Not set
gui-minecraft-scale-automatic = Auto
gui-minecraft-percent = { $value }%
gui-minecraft-degrees = { $value } deg
gui-minecraft-readout-named = { $first } ({ $second })
gui-minecraft-width = Width
gui-minecraft-height = Height
gui-minecraft-aspect = Aspect ratio
gui-minecraft-aspect-free = Free
gui-minecraft-aspect-ratio = { $first }:{ $second }
gui-minecraft-aspect-lock = Keep ratio
gui-minecraft-window-open = Show window
gui-minecraft-window-preview-title = Minecraft window size
gui-minecraft-window-preview-readout = { $width } x { $height }
gui-minecraft-window-preview-hint = Resize this window. Width and Height follow its exact size.
gui-minecraft-window-preview-hint-ratio = Resize this window from any edge or corner. It keeps the chosen ratio.
gui-minecraft-window-preview-close = Done
gui-minecraft-preference-fov = Field of view
gui-minecraft-preference-tutorial-step = Tutorial step
gui-minecraft-preference-joined-first-server = Has joined a multiplayer server
gui-minecraft-preference-onboard-accessibility = Show accessibility onboarding
gui-minecraft-preference-skip-multiplayer-warning = Skip the multiplayer warning
gui-minecraft-description-tutorial-step = Where the tutorial hints start. None turns them off.
gui-minecraft-description-joined-first-server = Off: the first multiplayer join shows the social interactions hint. On: it never does.
gui-minecraft-description-onboard-accessibility = On: Minecraft opens its accessibility setup screen at the next start. Off: it counts as already seen.
gui-minecraft-description-skip-multiplayer-warning = On: Multiplayer opens without the online safety warning screen.
gui-minecraft-binding-unset = Not set
gui-minecraft-binding-unbound = Unbound
gui-minecraft-mouse-left = Left mouse button
gui-minecraft-mouse-right = Right mouse button
gui-minecraft-mouse-middle = Middle mouse button
gui-minecraft-mouse-numbered = Mouse { $value }
gui-minecraft-binding-conflict = Also bound to { $value }. Minecraft allows this and shows the clash in game.
gui-minecraft-press-input = Press a key or mouse button...
gui-minecraft-capture-refused = Ephervex cannot tell exactly which key that was, so nothing was bound. Try a function key, a modifier, or a mouse button.
gui-minecraft-language-label = { $first } ({ $second })
gui-minecraft-language-label-region = { $first } - { $second } ({ $third })
gui-minecraft-language-absent = Minecraft { $second } does not list { $first }.
gui-minecraft-language-loading = Loading the language list...
gui-minecraft-language-unavailable = The language list could not be resolved. Every other setting stays editable.
gui-minecraft-language-retry = Retry
gui-minecraft-preserved-notice = { $count ->
    [one] 1 saved Minecraft default is not offered by this version and is kept unchanged, not applied.
   *[other] { $count } saved Minecraft defaults are not offered by this version and are kept unchanged, not applied.
}
gui-minecraft-unusable-notice = { $count ->
    [one] 1 configured Minecraft default could not be read and is not applied.
   *[other] { $count } configured Minecraft defaults could not be read and are not applied.
}
gui-minecraft-raw-tab = Custom lines
gui-minecraft-raw-detail = Raw options.txt lines, one key:value per line. Each is applied after the settings in the other tabs: a line whose key already exists replaces it, and any other line is added. Ephervex does not check them against any Minecraft version, so you are responsible for their being correct.
gui-minecraft-raw-placeholder = key_key.modmenu.open:key.keyboard.m
gui-minecraft-raw-label = Custom options.txt lines
gui-minecraft-raw-problems = These lines will not be written:
gui-minecraft-raw-problems-more = { $count ->
    [one] ...and 1 more line that cannot be written.
   *[other] ...and { $count } more lines that cannot be written.
}
gui-minecraft-defaults-saved = Saved the Minecraft defaults.
gui-minecraft-defaults-discarded = Discarded the unsaved Minecraft defaults.
gui-discard-changes = Discard Changes
gui-clear = Clear
gui-java-detect = Detect installed Java runtimes
gui-java-detect-detail = Looks on PATH, in JAVA_HOME, in the system folders and in SDKMAN.
gui-java-download = Download a managed runtime when needed
gui-java-download-detail = When no installed runtime fits, Ephervex downloads one and keeps it in its own folder.
gui-java-memory = Memory per instance
gui-java-memory-detail = Instances that set their own memory keep it.
gui-java-memory-min = Minimum memory (MiB)
gui-java-memory-max = Maximum memory (MiB)
gui-java-memory-unit = MiB
gui-java-preferred = Preferred Java executable
gui-java-preferred-detail = Leave empty to let Ephervex choose.
gui-java-runtimes = Installed runtimes
gui-java-no-runtimes = No runtimes found yet.
gui-java-no-runtimes-detail = Refresh Runtimes scans PATH, JAVA_HOME, the system JVM directories, and SDKMAN again.
gui-java-refresh = Refresh Runtimes
gui-java-remove-runtime = Remove { $value }
gui-java-replace = Update
gui-java-replace-runtime = Update { $value } to the current build
gui-java-remove-runtime-title = Remove Java Runtime
gui-java-remove-runtime-detail = Delete the downloaded Java runtime { $value }?
gui-java-remove-runtime-note = Ephervex downloads a runtime again when an instance needs one, so this is not permanent. A game already running keeps the files it opened.
gui-java-remove-runtime-pinned = Still pinned by { $value }. Those settings will name a runtime that is gone, and Diagnostics reports each host that uses one until it runs another runtime.
gui-java-pinned-by = Pinned by { $hosts }
gui-java-pinned-instance = instance { $name }
gui-java-pinned-server = server { $name }
gui-java-pinned-launcher = the launcher preference
gui-java-pins-unknown = Could not check which settings pin this runtime
gui-java-remove-runtime-pins-unknown = Ephervex could not read every instance and server, so it cannot say which of them pin this runtime. Any that do will name a runtime that is gone.
gui-accounts-detail = Tokens stay in the system keyring and are never shown.
gui-offline-account-placeholder = Player name
gui-add-offline-account = Add Offline Account
gui-microsoft-sign-in = Sign in with Microsoft
gui-no-accounts = No accounts
gui-no-accounts-detail = Add an offline identity for local testing or sign in to launch authenticated Minecraft.
gui-default = DEFAULT
gui-make-default = Make Default
gui-rename = Rename
gui-modal-rename = Rename
gui-rename-detail = Only the name changes. Nothing on disk is named after it, so files, logs and links all stay where they are.
gui-renamed = Renamed to { $value }.
gui-delete = Delete
gui-delete-mod = Delete { $value }
gui-remove-mod = Remove { $value }
gui-mod-impact-disable-title = { $value } is needed by other mods
gui-mod-impact-enable-title = { $value } needs other mods
gui-mod-impact-breaks = { $count ->
    [one] One mod requires it and will stop loading:
   *[other] { $count } mods require it and will stop loading:
}
gui-mod-impact-needs = { $count ->
    [one] It needs one mod that is turned off:
   *[other] It needs { $count } mods that are turned off:
}
gui-mod-impact-absent = { $count ->
    [one] One mod it needs is not installed here. Add it from the mod browser:
   *[other] { $count } mods it needs are not installed here. Add them from the mod browser:
}
gui-mod-impact-incompatible = { $count ->
    [one] It says it does not work alongside one mod that is loading:
   *[other] It says it does not work alongside { $count } mods that are loading:
}
gui-mod-impact-degrades = { $count ->
    [one] One mod lists it as optional and will keep loading with less:
   *[other] { $count } mods list it as optional and will keep loading with less:
}
gui-mod-impact-unknown = { $count ->
    [one] Ephervex has not recorded what one other mod requires, so it cannot tell:
   *[other] Ephervex has not recorded what { $count } other mods require, so it cannot tell:
}
gui-mod-impact-unidentifiable = { $count ->
    [one] Ephervex cannot tell what one other jar is:
   *[other] Ephervex cannot tell what { $count } other jars are:
}
gui-mod-impact-through = { $first } (through { $second } mods)
gui-mod-impact-refresh = Refresh Dependencies
gui-mod-impact-cascade-off = Turn those off too
gui-mod-impact-cascade-on = Turn those on too
gui-mod-impact-remember = Do not ask again
gui-mod-impact-turn-off = Turn Off
gui-mod-impact-turn-on = Turn On
gui-mod-disabled-with-dependents = { $count ->
    [one] Turned off one mod that required it as well.
   *[other] Turned off { $count } mods that required it as well.
}
gui-mod-enabled-with-dependencies = { $count ->
    [one] Turned on one mod it needs as well.
   *[other] Turned on { $count } mods it needs as well.
}
gui-mod-disabled-alone = { $count ->
    [one] Turned off only { $value }. One mod that requires it is still on.
   *[other] Turned off only { $value }. { $count } mods that require it are still on.
}
gui-mod-enabled-alone = { $count ->
    [one] Turned on only { $value }. One mod it needs is still off.
   *[other] Turned on only { $value }. { $count } mods it needs are still off.
}
gui-mod-requirement-provided = { $count ->
    [one] { $required } is provided by { $provider }, which is already on, so its turned-off copy stays off.
   *[other] { $count } mods it needs are already provided by { $provider }, so their turned-off copies stay off.
}
gui-mod-turn-off-alone = Turn Off Only This Mod
gui-mod-turn-on-alone = Turn On Only This Mod
gui-mod-delete-alone = Delete Only This JAR...
gui-mod-switch-alone-tooltip = Shift+click changes only this mod and leaves the mods that need it, or that it needs, as they are. The right-click menu offers the same.
gui-mod-switch-pending-tooltip = Applying the change...
gui-mod-bin-alone-tooltip = Shift+click deletes only this JAR and leaves the mods that need it as they are.
gui-mod-requires = Requires
gui-mod-required-by = Required by
gui-mod-requires-nothing = Its catalog says it needs nothing else.
gui-mod-requires-unrecorded = Nothing has asked its catalog what it needs.
gui-mod-requires-unanswerable = Ephervex cannot tell what this JAR is, so no catalog can be asked what it needs.
gui-mod-required-by-nothing = No other mod here names it.
gui-mod-relation-required = Required
gui-mod-relation-optional = Optional
gui-mod-relation-incompatible = Incompatible
gui-mod-relation-embedded = Bundled
# The accessible name of a relation row, which opens that mod's project page.
gui-mod-relation-open-project = Open the project page of { $value }
gui-mod-relation-installed = installed
gui-mod-relation-disabled = turned off
gui-mod-relation-absent = not installed here
gui-mod-relation-no-release = no release fits here
gui-mod-relation-unknown-project = not in this catalog
gui-mod-relation-file-only = names a file, not a project
gui-mod-relation-unchecked = not here, not looked up
gui-mod-dependencies-refreshed = { $count ->
    [one] Recorded what one mod requires.
   *[other] Recorded what { $count } mods require.
}
gui-modal-delete-mod = Delete Mod
gui-delete-mod-detail = Delete { $value } from the mods folder?
gui-delete-mod-note = You added this JAR yourself, so Ephervex cannot fetch it again. The file is removed from disk.
gui-delete-restorable-mod-detail = Put { $value } aside?
gui-delete-restorable-mod-note = The JAR is removed from the mods folder, but the mod stays in this list so you can restore it.
gui-mod-deleted = Deleted { $value }.
gui-delete-disabled-mods = Delete Disabled...
gui-modal-delete-disabled-mods = Delete Disabled Mods
gui-hint-delete-disabled-mods-isolation = Mods cannot be deleted while an isolation session is active.
gui-delete-disabled-mods-detail = { $count ->
    [one] Delete the one mod that is turned off?
   *[other] Delete the { $count } mods that are turned off?
}
gui-delete-disabled-mods-note = JARs the pack or a catalog supplied are removed from the mods folder but stay in the list, so you can restore them. JARs you added yourself are removed from disk.
gui-delete-disabled-mods-needed-by = { $count ->
    [one] One mod that is turned on requires one of them. It cannot load without it, and is not deleted:
   *[other] { $count } mods that are turned on require one of them. They cannot load without it, and are not deleted:
}
gui-delete-disabled-mods-degrades = { $count ->
    [one] One mod lists one of them as optional and keeps loading with less:
   *[other] { $count } mods list one of them as optional and keep loading with less:
}
gui-delete-disabled-mods-none = No mods are turned off.
gui-disabled-mods-deleted = { $count ->
    [one] Deleted one mod that was turned off.
   *[other] Deleted { $count } mods that were turned off.
}
gui-mod-deleted-with-dependents = { $count ->
    [one] Deleted { $value } and one mod that required it.
   *[other] Deleted { $value } and { $count } mods that required it.
}
gui-mod-deleted-alone = { $count ->
    [one] Deleted only { $value }. One mod that requires it is still installed.
   *[other] Deleted only { $value }. { $count } mods that require it are still installed.
}
gui-mod-deleted-undo-restores-some = { $count ->
    [one] Undo puts back one of them. The rest were added by hand and are gone.
   *[other] Undo puts back { $count } of them. The rest were added by hand and are gone.
}
gui-delete-mod-alone-note = Only this JAR is deleted. Mods that need it stay as they are.
gui-modal-mod-clash = Name Already Taken
gui-mod-clash-detail = The mods folder already has a file called { $value }.
gui-mod-clash-disabled = The one already there is turned off. Replacing it turns the mod back on.
gui-mod-clash-recorded = The instance keeps a record of the one already there. Replacing it drops that record, so repair and new servers no longer restore the old release.
gui-mod-clash-progress = { $first } of { $second }
gui-overwrite = Overwrite
gui-overwrite-all = Overwrite All
gui-skip-all = Skip All
gui-add-local-mods = Add JARs...
gui-choose-mods = Choose mods to add
gui-mod-jars = Minecraft mods
gui-drop-to-add-mods = Drop to add mods
gui-drop-to-add-mods-detail = The JAR files land in this mods folder and the list reloads. Anything that is not a JAR is left alone.
gui-modal-duplicate-instance = Duplicate Instance
gui-duplicate-temporary-note = The copy is a temporary instance. It stays until the operating system clears its temporary storage, and Make Persistent can keep it.
gui-duplicate-persistent-note = The copy is stored under the persistent instance root, like the original.
gui-absent-mods-note = Keeping them means the copy can fetch them again. Leaving them out makes the copy describe only what it actually has.
gui-copy-with-them = Keep Them
gui-copy-without-them = Leave Them Out
gui-mods-added = { $count ->
    [0] No mods added.
    [one] 1 mod added.
   *[other] { $count } mods added.
}
gui-mods-skipped = { $count ->
    [one] 1 skipped.
   *[other] { $count } skipped.
}
gui-mods-refused = { $count ->
    [one] 1 could not be added.
   *[other] { $count } could not be added.
}
gui-absent-mods-detail = { $count ->
    [one] This instance records 1 mod whose JAR is not in its mods folder. Should the copy record it too?
   *[other] This instance records { $count } mods whose JARs are not in its mods folder. Should the copy record them too?
}
gui-remove = Remove...
gui-provider-detail = Provider configuration remains scoped. Stored secrets are reported only as present or absent.
gui-mods-list = Mods list
gui-mods-list-detail = How the Mods tab orders mods.
gui-enabled-mods-first = Show enabled mods first
gui-enabled-mods-first-detail = Lists enabled mods above disabled ones in every instance's and server's Mods tab. Each group stays sorted by name.
gui-mod-changes = Mod changes
gui-mod-changes-detail = What a mod's switch does to the mods that need it.
gui-follow-dependencies = Change the mods that need it too
gui-follow-dependencies-detail = Turning a mod off takes the mods that require it with it, and turning one on brings back what it needs. Off, every switch changes only the mod it belongs to. Shift+click, or a mod's right-click menu, always changes only that mod. What each mod requires stays recorded either way.
gui-dependency-warning-unused = Nothing else is being changed, so there is nothing to confirm.
gui-dependency-warning = Ask before changing other mods
gui-dependency-warning-detail = Say what else a change affects and wait for an answer. Off, the change is made and reported in a message afterwards, whose Undo puts the other mods back.
gui-preferred-mod-catalog = Mod catalog
gui-preferred-mod-catalog-detail = Which catalog the mod browser opens on, and which one is searched first when a pack is rebuilt from a crash report or log. Individual searches and installs can still name either one.
gui-preferred-mod-catalog-heading = Preferred catalog
gui-preferred-mod-catalog-note = Applies to browsing from here on. Mods already installed keep the catalog they came from.
gui-preferred-mod-catalog-unrecognized = "{ $value }" is not a catalog this version knows. It is kept as it is; choose one above to browse.
gui-preferred-mod-catalog-saved = Preferred mod catalog saved.
gui-provider-identifiers = Provider identity
gui-provider-identifiers-detail = Overrides are advanced settings. Empty fields use the effective defaults shown below.
gui-microsoft-client-id = Microsoft application Client ID
gui-user-agent = Custom HTTP User-Agent
gui-no-override = No override configured
gui-override = OVERRIDE
gui-effective-default = Effective default: { $value }
gui-effective-value = Effective value: { $value }
gui-reset-default = Reset to Default
gui-client-id-reset = Restored the Ephervex Client ID default.
gui-user-agent-reset = Restored the Ephervex User-Agent default.
gui-save-api-settings = Save API Settings
gui-saving = Saving...
gui-save-in-progress-hint = A save is already running. This is available again when it finishes.
# Shown on hover over a disabled control, saying what has to change first.
gui-hint-busy = Another change is already running. This is available again when it finishes.
gui-hint-state-changing = A start or stop is already under way. Wait for it to finish.
gui-hint-server-uncontrolled-start = A process for this server may still be running that Ephervex does not control. Stop it outside Ephervex first.
gui-hint-server-needs-recovery = The recorded processes for this server have exited. Use Repair on its card first.
gui-hint-server-not-installed = This server is not installed.
gui-hint-restart-server-stopped = Restart is available while the server is running.
# Why Launch is unavailable: the first problem that keeps the instance from
# starting, and how many more its Overview lists.
gui-hint-launch-blocked = { $more ->
    [0] Fix this before it can launch: { $reason }
   *[other] Fix this before it can launch: { $reason } ({ $more } more on the Overview)
}
gui-hint-stop-host-first = This is available only while the host is stopped. Stop it first.
gui-hint-force-kill-server = Force kill is available while the server is running.
gui-hint-restart-client-stopped = Restart is available while the game is running.
gui-hint-restart-server-unavailable = Restart is available while the server is running and no start, stop, or command is under way.
gui-hint-stop-server-uncontrolled = Ephervex has no live control channel to this server, so it cannot stop it from here.
gui-hint-stop-client-unsupervised = Another run of the launcher started this game, so it cannot be stopped the ordinary way. Use Force Stop.
gui-hint-save-server-starting = The server is starting. Properties can be saved once it is running or stopped.
gui-hint-save-server-restarting = The server is restarting. Properties can be saved once it is running again.
gui-hint-save-server-stopping = The server is still stopping. Settings can be saved once it has stopped.
gui-hint-save-server-uncontrolled = A process for this server may still be running that Ephervex does not control, so settings cannot be saved. Stop it outside Ephervex first.
gui-hint-search-running = A search is already running. This is available again when it finishes.
gui-hint-results-loading = Results are still loading.
gui-hint-mod-already-installed = This mod is already installed.
gui-hint-mod-already-queued = This mod is already queued for installation.
gui-hint-no-project-page = This mod has no project page to open.
gui-hint-nothing-to-install = Every required mod is already installed.
gui-hint-mod-action-pending = Another change to this mod is already running. This is available again when it finishes.
gui-hint-choose-version = Choose a version first.
gui-hint-version-already-installed = That version is already installed.
gui-hint-choose-build = Choose a build first.
gui-hint-build-already-current = That build is already in use.
gui-hint-choose-log-file = Choose a log file first.
gui-hint-copy-selection = Select some text first.
gui-hint-copy-whole-log = There is nothing to copy yet.
gui-hint-copy-shown-lines = No lines are shown.
gui-hint-copy-log-reading = Wait until the whole log was read.
gui-hint-copy-log-unreadable = The log could not be read.
gui-hint-no-suggested-mods = No mods are suggested for disabling.
gui-hint-no-unsaved-changes = There are no unsaved changes.
gui-hint-nothing-to-save = There are no changes to save, or a value has to be corrected first.
gui-hint-enter-api-key = Enter an API key first.
gui-hint-measure-running = Measuring is already running.
gui-hint-minecraft-list-unavailable = The Minecraft version list has not loaded yet.
gui-hint-choose-minecraft-release = Choose a Minecraft release first.
gui-hint-choose-loader-version = Choose a loader version first.
gui-hint-enter-name = Enter a name first.
gui-hint-import-choose = Choose a modpack archive or link first.
gui-hint-import-reading = The modpack is still being read.
gui-hint-import-running = The import is already running.
gui-hint-import-failed = The modpack could not be read. Choose another one.
gui-hint-import-blocked = Some files have to be downloaded manually first. Download them or skip them above.
gui-hint-export-running = An export is already running.
gui-hint-select-export-item = Select at least one item to export.
gui-hint-diagnosis-running = A diagnosis is already running.
gui-hint-fix-applying = The fix is being applied and cannot be canceled now.
gui-hint-nothing-to-apply = There are no changes to apply.
gui-hint-enter-command = Type a command first.
gui-hint-isolation-recovery = Restore the round's mod setup first with Try again.
gui-hint-nothing-to-undo = There is nothing to undo.
# Shown where this build carries a key of its own, so CurseForge works
# without the user doing anything.
gui-curseforge-detail-default = Set your own CurseForge API key to override the existing Ephervex key.
# Shown where it does not, and CurseForge therefore waits on the user.
gui-curseforge-detail-required = To use the CurseForge part of Ephervex, you need to set your own API key, none is provided by Ephervex itself.
gui-curseforge-api-key = CurseForge API key
gui-curseforge-key-configured = CONFIGURED
gui-curseforge-key-not-configured = NOT CONFIGURED
gui-curseforge-key-default-in-use = DEFAULT
# Shown where nothing is configured and the build ships nothing either.
gui-curseforge-key-missing-detail = Set a key to import CurseForge packs and to fetch CurseForge files. Everything else, Modrinth included, works without one.
gui-curseforge-key-placeholder = Paste your API key
gui-curseforge-key-save = Save Key
gui-curseforge-key-replace = Replace Key
gui-curseforge-key-storage = The key is stored in your system keyring, never in Ephervex's configuration file. A stored key cannot be shown again; replacing it means entering the new one.
gui-curseforge-key-help = Get a CurseForge API key
gui-curseforge-key-saved = Stored the CurseForge API key in the system keyring.
gui-curseforge-key-removed = Removed the CurseForge API key from the system keyring.
gui-curseforge-key-help-opened = Opened the CurseForge API key page in your browser.
gui-curseforge-key-help-failed = Could not open a browser. Visit the CurseForge support site to apply for an API key.
gui-choose-folder = Choose Folder
gui-choose-persistent-root = Choose the persistent instance root
gui-default-location-path = Default location: { $value }
gui-watched-download-folders = Watched download folders
gui-watched-download-folders-detail = checked for mods you download by hand
gui-watched-download-folders-empty = No folders configured. Ephervex watches your Downloads folder by default.
gui-add-watched-folder = Add Folder
gui-choose-watched-folder = Choose a folder to watch
gui-artifact-cache = Shared download cache
gui-artifact-cache-detail = downloaded packs, mods and installers kept so they are not fetched twice
gui-artifact-cache-usage = { $first } of { $second } used
gui-artifact-cache-usage-approximate = at least { $first } of { $second } used
gui-artifact-cache-limit = Limit
gui-artifact-cache-measuring = Measuring cache size...
gui-artifact-cache-unlimited = Unlimited
gui-artifact-cache-custom = Custom
gui-artifact-cache-custom-value = Size
gui-artifact-cache-over-budget = OVER BUDGET
gui-artifact-cache-limit-saved = Saved the reusable artifact cache limit.
gui-logo-accessible = Ephervex application logo
gui-view-ephervex-license = License
gui-third-party-software = Open-source licenses
# How far through a stage that counts in whole things rather than bytes.
gui-operation-item-count = { $current } of { $total }
gui-activity-minecraft-running = Minecraft is running
gui-kill-instance = Kill Instance
gui-kill-instance-requested = Stopping Minecraft.
gui-kill-instance-unavailable = Nothing this launcher started is running for that instance.
gui-undo = Undo
gui-mods-restored = { $count ->
    [one] Put one mod back.
   *[other] Put { $count } mods back.
}
gui-dismiss-notification = Dismiss notification
gui-modal-new-instance = New Instance
gui-modal-import = Import Modpack
gui-modal-new-server = New Server
gui-modal-install-mod = Install Mod
gui-modal-force-kill = Force Kill Server
gui-modal-apache-license = Apache License 2.0
gui-name = Name
gui-minecraft-release = Minecraft release
gui-loader-version-placeholder = Exact loader version
gui-store-persistently = Store persistently
gui-create-instance = Create Instance
gui-import-detail = Supported archives are inspected and imported through Ephervex application services. Imported commands and unsafe paths are never executed. A crash report or latest.log whose mod list records each mod's hashes is rebuilt from the mod catalogs.
gui-modpack-archive = Modpack archive
gui-modpack-placeholder = Choose a .mrpack, a supported .zip, or a crash report or log
gui-import-supported-files = Modpacks, crash reports and logs
gui-crash-reports-and-logs = Crash reports and logs
gui-import-mod-list = Mod list: { $source }, { $hashed } of { $count } mods hashed
gui-import-mod-list-title = Import the logged mods?
gui-import-mod-list-prompt = Hashes detected in { $source }. Should the mods it lists be imported as well? Pack mods the list does not name are then disabled.
gui-answer-yes = Yes
gui-answer-no = No
gui-hint-import-mod-list = Answer whether to import the logged mods first.
gui-import-missing-detail = { $count ->
        [one] { $count } mod in the mod list cannot be downloaded automatically and will be left out:
       *[other] { $count } mods in the mod list cannot be downloaded automatically and will be left out:
    }
gui-import-curseforge-not-asked = CurseForge was not searched for them, because no CurseForge API key is set.
gui-drop-to-import = Drop to import
gui-drop-to-import-detail = The archive is inspected by its contents, not by its name.
gui-browse = Browse...
gui-instance-name-optional = Instance name (optional)
gui-import-create-server = Also create a linked server
gui-import-create-server-detail = Built from the same pack once the instance is in place. It is not started.
gui-detected-pack-name = Use the detected pack name
gui-eula-create-warning = EULA consent is not implied. Starting is blocked until you explicitly review and accept it.
gui-create-server = Create Server
gui-mod-plan-compatible = Ephervex core checked compatibility with the selected instance.
gui-server-mod-plan-compatible = Ephervex checked compatibility with the selected server.
gui-server-mod-plan-unstated = The catalog does not state whether these run on a server. Installing them is your choice:
gui-server-mod-plan-client-only = These required mods are marked as not running on a server. They are installed because the mod that needs them cannot load without them:
gui-server-mod-plan-restart = This server is running. The change takes effect the next time it starts.
gui-mod-plan-install = { $count ->
    [one] 1 file will be installed
   *[other] { $count } files will be installed
}
gui-mod-plan-required = { $count ->
    [one] 1 required dependency
   *[other] { $count } required dependencies
}
gui-mod-plan-existing = { $count ->
    [one] 1 matching managed mod is already installed
   *[other] { $count } matching managed mods are already installed
}
gui-mod-plan-optional = { $count ->
    [one] 1 optional dependency is available but not selected
   *[other] { $count } optional dependencies are available but not selected
}
gui-mod-plan-warnings = { $count ->
    [one] Warning: the plan has 1 compatibility note.
   *[other] Warning: the plan has { $count } compatibility notes.
}
gui-install = Install
gui-mod-already-present = That mod and everything it requires are already installed.
gui-mod-install-not-shown = { $name } was not installed because another dialog was open. Press Install to try again.
gui-dialog-not-shown = That dialog was not opened because a download is waiting for you. Finish or cancel the download, then try again.
gui-dialog-not-shown-open-dialog = That dialog was not opened because another dialog was open. Close it, then try again.
gui-install-required = Install Required Set
gui-eula-detail = Minecraft's server EULA is a legal agreement. Ephervex records global consent only after this explicit action; starting a server never accepts it for you.
gui-open-minecraft-eula = Open Minecraft EULA
gui-eula-confirm = By choosing Accept, you confirm that you have reviewed and agree to the Minecraft EULA.
gui-revoke-consent = Revoke Consent...
gui-accept-eula = Accept EULA
gui-force-kill-detail = Force killing "{ $value }" may lose unsaved world data. Use normal Stop whenever the server responds.
gui-this-server = this server
gui-force-kill-action = Force Kill
# The list is generated from this build's own dependency graph, so it describes
# exactly what this copy contains.
gui-third-party-summary = { $crates ->
    [one] 1 package
   *[other] { $crates } packages
}
gui-third-party-note = Every license here also ships beside Ephervex in full, as THIRD-PARTY-LICENSES.md.
gui-third-party-select = Select a package to read the license it is under.
# Shown only when this build's own bundled list cannot be read, which means a
# damaged build rather than a missing report.
gui-third-party-broken = This build's third-party license list could not be read. Reinstall Ephervex, or download the release again.
gui-third-party-back = Back to the list
gui-close = Close
gui-clipboard-copied = Copied to the clipboard.
gui-clipboard-unavailable = The desktop clipboard is unavailable.
gui-java-memory-digits-only = Java memory values must contain digits only.
gui-java-memory-range-invalid = Java memory must be greater than zero, and the minimum cannot exceed the maximum.
gui-diagnostic-unavailable = Diagnostic unavailable
gui-diagnostic-disappeared = The selected diagnostic disappeared or is unavailable.
gui-available = Available
gui-diagnostic-search-matches = { $count ->
    [one] Search found 1 match in the loaded window.
   *[other] Search found { $count } matches in the loaded window.
}
gui-diagnostic-window-lossy = Loaded a bounded window; invalid bytes were replaced.
gui-diagnostic-window-bounded = Loaded a bounded window of a larger file.
gui-diagnostic-file-lossy = Loaded the file; invalid bytes were replaced.
gui-diagnostic-loaded = Diagnostic loaded.
gui-diagnostic-search-window-matches = { $count ->
    [one] Search found 1 match in this window.
   *[other] Search found { $count } matches in this window.
}
gui-client-already-running = The client is already running.
gui-linked-client-missing = The linked client no longer exists.
gui-port-required = Enter a port from 1 to 65535.
gui-port-digits-only = Ports contain digits only.
gui-port-range = Port must be from 1 to 65535.
gui-ip-required = Enter an IPv4 or IPv6 address.
gui-ip-invalid = Enter a valid IPv4 or IPv6 address.
gui-network-access-required = Choose a network access mode.
gui-background-service-failed = The background service could not start: { $value }
gui-background-runtime-failed = The background runtime could not start: { $value }
gui-background-service-stopped = The background service stopped unexpectedly.
gui-background-unavailable = The background service is not running. Nothing in this window will take effect until Ephervex is restarted.
gui-choose-modpack-archive = Choose a modpack archive
gui-modpack-archives = Modpack archives
gui-choose-server-pack = Choose server files
gui-clear-server-pack = Clear the chosen server files
gui-server-pack-archives = Server file archives
gui-server-pack = Server files (optional)
# Shown under the file picker in the create-server dialog. Says what the archive
# decides and what Ephervex installs regardless, because both halves are
# surprising if you only know one of them.
gui-server-pack-detail = If the pack publishes its own server files, choose that archive and it becomes the server's content as it is. Ephervex still installs the loader and its libraries, and never runs the archive's installer or start script.
# Under the chosen server files, when their names say what they were made for
# and the dialog filled that in.
gui-server-pack-selection-read = Minecraft { $minecraft } with { $loader } { $version }, as named by the server files.
gui-server-pack-selection-unknown = These server files do not name the exact Minecraft release and loader build they were made for. Choose the ones the pack was made for.
gui-server-pack-unreadable = The server files could not be read: { $value }
gui-import-pack-header = { $first } - { $second }
gui-import-author = by { $value }
gui-minecraft-version-label = Minecraft { $value }
gui-import-required-count = { $count ->
    [one] 1 required file
   *[other] { $count } required files
}
gui-import-optional-count = { $count ->
    [one] 1 optional file
   *[other] { $count } optional files
}
gui-import-analyzing = Reading the archive...
gui-import-resolving = Resolving files from the provider...
gui-import-resolution-unavailable = The import worker could not start to resolve provider files.
gui-import-open-providers = Open Providers & APIs
gui-import-blocked-detail = These files' authors do not allow automatic downloads. Download each one manually and place it in a watched folder, then Skip or wait for it to be found.
gui-import-open-watched-folders = Manage Watched Folders
gui-import-blocked-opened = Opened the file's download page in your browser.
gui-import-blocked-open-failed = Could not open a browser.
gui-import-duplicate-detail = This pack lists some mods more than once. Ephervex kept the file that fits and left the other one out automatically.
gui-import-duplicate-kept = Kept { $first } over { $second }
gui-import-duplicate-matches-version = Matches this pack's Minecraft version; the other file does not.
gui-import-duplicate-newer = Neither file names this pack's Minecraft version, so the more recently published one was kept.
gui-created-entity = Created "{ $value }".
gui-imported-pack = Imported "{ $value }".
gui-created-with-server = Created "{ $value }" and its linked server.
gui-created-server-failed = Created "{ $first }", but its linked server could not be created: { $second }
gui-created-server-canceled = Created "{ $value }". Creating its linked server was canceled.
gui-imported-pack-server-failed = Imported "{ $first }", but its linked server could not be created: { $second }
gui-imported-pack-server-canceled = Imported "{ $value }". Creating its linked server was canceled.
gui-folder-unavailable = Folder unavailable.
gui-opened-path = Opened { $value }.
gui-unknown-author = Unknown author
gui-compatible = Compatible
gui-incompatible = Does not fit this server
gui-installed-managed-mods = { $count ->
    [one] Installed 1 managed mod with required dependencies.
   *[other] Installed { $count } managed mods with required dependencies.
}
gui-mod-records-updated = { $count ->
    [one] Updated the record of 1 mod to match the jar already in place.
   *[other] Updated the records of { $count } mods to match the jars already in place.
}
gui-mod-kept-modified = { $count ->
    [one] Kept { $names }: its contents differ from the recorded file, so it was left as it is.
   *[other] Kept { $names }: their contents differ from the recorded files, so they were left as they are.
}
# A dependency left out because a jar already on the host provides it. Paths
# are technical values.
gui-mod-stood-in = { $installed } is used in place of { $planned }.
gui-stop-requested = Stop requested.
gui-state-restarting = Restarting
gui-settings-disk-usage = Disk usage
gui-settings-diagnostics = Diagnostics
gui-launcher-bundle-title = Launcher log
gui-launcher-bundle-detail = what Ephervex itself did: downloads, launches, errors
gui-launcher-bundle-empty = Ephervex has not written a log yet.
gui-disk-usage-title = Disk usage
gui-disk-usage-measure = Measure
gui-disk-usage-refresh = Measure again
gui-disk-usage-stop = Stop
operation-measuring-disk-usage = Measuring disk usage
gui-disk-usage-measuring = Measuring...
gui-disk-usage-progress = { $count ->
    [one] One file counted so far
   *[other] { $count } files counted so far
}
gui-disk-usage-idle = Not measured yet. Measuring reads every folder Ephervex manages; nothing is changed.
gui-disk-usage-total = { $value } in total
gui-disk-usage-measured-at = Measured at { $value }
gui-disk-usage-incomplete = { $count ->
    [one] One place could not be read, so its size is missing from every figure:
   *[other] { $count } places could not be read, so their size is missing from every figure:
}
gui-disk-usage-retention-bar = Storage by whether it can be recreated
gui-disk-usage-open = Open { $value }
gui-disk-usage-retention-persistent = Kept until you remove it
gui-disk-usage-retention-persistent-detail = Persistent instances and servers, their snapshots and logs, Ephervex's own records, and downloads you supplied by hand because their provider does not let Ephervex download them.
gui-disk-usage-retention-temporary = Temporary hosts
gui-disk-usage-retention-temporary-detail = Temporary instances and servers, in the system's temporary directory. They go when it is cleared.
gui-disk-usage-retention-regenerable = Can be downloaded or rebuilt
gui-disk-usage-retention-regenerable-detail = Caches and Java runtimes. A cached file can still be the only copy of a download its author has since withdrawn.
gui-disk-usage-retention-recovery = Recovery state
gui-disk-usage-retention-recovery-detail = Files an interrupted change left behind. They are what lets that change be reviewed or undone, so they are not disposable.
gui-disk-usage-client-instances = Client instances
gui-disk-usage-client-instances-detail = Game directories and their records, apart from the mods, logs, and snapshots listed on their own.
gui-disk-usage-local-servers = Local servers
gui-disk-usage-local-servers-detail = Server directories and their records, apart from the mods, logs, and snapshots listed on their own.
gui-disk-usage-mods = Mods
gui-disk-usage-mods-detail = The mods folder of every instance and server. Each one is inside its host, so there is no single folder to open.
gui-disk-usage-snapshots = Snapshots
gui-disk-usage-snapshots-detail = Safety snapshots inside each instance and server. A copy-on-write snapshot shares unchanged data with its host, so it usually takes up much less space than this.
gui-disk-usage-logs = Logs and crash reports
gui-disk-usage-logs-detail = Game logs and crash reports inside each host, Ephervex's own log, and the output it captured from servers.
gui-disk-usage-download-cache = Download cache
gui-disk-usage-download-cache-detail = Verified downloads, loader installers, provider metadata, and artwork. Downloads you supplied by hand are kept until you remove them.
gui-disk-usage-shared-game-files = Shared game files
gui-disk-usage-shared-game-files-detail = Minecraft assets, libraries, and natives, shared by every host on the same release.
gui-disk-usage-java-runtimes = Java runtimes
gui-disk-usage-java-runtimes-detail = Java runtimes Ephervex downloaded.
gui-disk-usage-launcher-state = Ephervex settings and records
gui-disk-usage-launcher-state-detail = Configuration, the instance index, and icons.
gui-disk-usage-recovery = Recovery state
gui-disk-usage-recovery-detail = Files moved aside, files still arriving, and snapshot-restore journals that interrupted changes left inside hosts. Kept for review.
gui-disk-usage-other = Other
gui-disk-usage-other-detail = Anything else in Ephervex's directories.
gui-disk-usage-stale = Storage changed since it was last measured. Measure again to see current sizes.
operation-inspecting-storage = Inspecting reclaimable storage
operation-verifying-storage = Checking shared files
operation-recovering-storage = Fetching damaged files again
operation-planning-storage-cleanup = Planning a storage cleanup
operation-cleaning-storage = Cleaning up storage
gui-storage-maintenance-title = Storage cleanup
gui-storage-inspect = Inspect
gui-storage-inspect-again = Inspect Again
gui-storage-verify = Check Integrity
gui-storage-recover = Fetch Damaged Files Again
gui-storage-preview-cleanup = Review Cleanup...
gui-storage-stop = Stop
gui-storage-working = Working...
gui-storage-busy-hint = Another maintenance step is running. Wait for it to finish, or stop it.
gui-storage-recover-hint = No damaged files that an instance needs were found. Check integrity first.
gui-storage-reclaimable = { $value } can be reclaimed
gui-storage-nothing-reclaimable = Nothing can be reclaimed right now
gui-storage-hosts = Based on { $clients ->
    [one] 1 instance
   *[other] { $clients } instances
} and { $servers ->
    [one] 1 server
   *[other] { $servers } servers
}, inspected at { $value }.
gui-storage-incomplete = Some folders could not be read, so these sizes are lower bounds.
gui-storage-kind-downloaded-files = Downloaded files
gui-storage-kind-downloaded-files-detail = Game jars and logging settings, pack files, and runtime archives. Shared by every instance and server.
gui-storage-kind-installer-files = Loader installers
gui-storage-kind-installer-files-detail = The installers Forge and NeoForge are set up with. Shared by every instance and server.
gui-storage-kind-hand-supplied = Downloaded by hand
gui-storage-kind-hand-supplied-detail = Files you downloaded yourself because their provider does not let Ephervex download them. Shared by every instance and server.
gui-storage-kind-asset-objects = Game assets
gui-storage-kind-asset-objects-detail = Sounds, textures, and language files Minecraft loads by hash. Shared by every instance.
gui-storage-kind-asset-indexes = Asset indexes
gui-storage-kind-asset-indexes-detail = The lists that tell each game version which assets it uses. Shared by every instance.
gui-storage-kind-libraries = Libraries
gui-storage-kind-libraries-detail = The jars the game and its loaders run with. Shared by every instance and server.
gui-storage-kind-unpacked-natives = Unpacked natives
gui-storage-kind-unpacked-natives-detail = Native code unpacked for older game versions. Shared by every instance.
gui-storage-line-required = In use by an instance: { $value }
gui-storage-line-unused = Not needed by any instance or server: { $value }
gui-storage-line-withheld = Kept: { $value }, because { $reason }
gui-storage-withheld-loader = a Forge or NeoForge instance or server needs libraries and installers that Ephervex does not list per host
gui-storage-withheld-unknown = what an instance needs could not be read, so nothing is judged unused
# Names the instances and servers whose own record could not be read, which is
# why nothing is judged unused.
gui-storage-unreadable-hosts = { $count ->
    [one] The record of { $names } could not be read, so nothing is judged unused until it can be read or is deleted.
   *[other] The records of { $names } could not be read, so nothing is judged unused until they can be read or are deleted.
}
gui-storage-withheld-linked = the file is also linked inside an instance or server, so removing it frees no space
gui-storage-withheld-supplied = the file was downloaded by hand, so a cleanup removes it only when you choose that group
gui-storage-integrity-sound = { $count ->
    [one] 1 file checked, and it is intact.
   *[other] { $count } files checked, and all are intact.
}
gui-storage-integrity-faults = { $count ->
    [one] 1 file is damaged or missing.
   *[other] { $count } files are damaged or missing.
}
gui-storage-fault-corrupt = damaged
gui-storage-fault-missing = missing
gui-storage-fault-unreadable = unreadable
gui-storage-fault-needed = { $path } ({ $state }), needed by an installed game version
gui-storage-fault-unneeded = { $path } ({ $state }), not needed by anything; a cleanup removes it
gui-storage-fault-kept = { $path } ({ $state }), kept by a cleanup because { $reason }
gui-storage-faults-more = { $count ->
    [one] And 1 more.
   *[other] And { $count } more.
}
gui-storage-unchecked-natives = Unpacked natives were not checked: nothing records what their files should contain.
gui-storage-unchecked-loader = Loader libraries were not checked: Ephervex does not read a loader's own file lists. Installer files check themselves.
gui-storage-unchecked-version = Not checked: no version information for { $version } has been downloaded yet, so what it needs is not listed.
gui-storage-unchecked-libraries = { $count ->
    [one] 1 library file was not checked: no installed game version lists it, so no digest is recorded for it.
   *[other] { $count } library files were not checked: no installed game version lists them, so no digests are recorded for them.
}
gui-storage-recovery-recovered = { $count ->
    [one] 1 file was fetched again and verified.
   *[other] { $count } files were fetched again and verified.
}
gui-storage-recovery-nothing = No damaged file that an installed game version needs was found.
gui-storage-recovery-still-damaged = { $count ->
    [one] 1 file is still damaged or missing.
   *[other] { $count } files are still damaged or missing.
}
gui-storage-recovery-failure = Minecraft { $version }: { $detail }
gui-storage-recovery-leftover = { $count ->
    [one] 1 damaged file that nothing needs was left for a cleanup to remove.
   *[other] { $count } damaged files that nothing needs were left for a cleanup to remove.
}
gui-storage-recovery-kept = { $count ->
    [one] 1 damaged file that a cleanup keeps was left in place.
   *[other] { $count } damaged files that a cleanup keeps were left in place.
}
gui-storage-recovery-canceled = Stopped before every game version was handled.
gui-storage-cleanup-title = Review Storage Cleanup
gui-storage-cleanup-summary = { $count ->
    [one] 1 item would be removed, freeing up to { $value }.
   *[other] { $count } items would be removed, freeing up to { $value }.
}
gui-storage-cleanup-empty = Nothing can be removed. Everything in the shared folders is either needed by an instance or server, or kept for a reason listed below.
gui-storage-cleanup-nothing-selected = Select at least one group to remove.
gui-storage-cleanup-item = { $count ->
    [one] 1 item
   *[other] { $count } items
}, { $value }
gui-storage-cleanup-largest = Largest: { $value }
gui-storage-why-downloaded-files = No instance's game version needs it. It is downloaded again when something asks for it.
gui-storage-why-hand-supplied = No instance's game version names it, and it is not selected unless you choose it. Removing it frees the space, but a repair, import, or install that needs it may ask you to download it by hand again.
gui-storage-why-installer-files = No instance or server runs a loader, so no installer is needed. It is downloaded again when one is.
gui-storage-why-asset-objects = No instance's game version lists it. It is downloaded again when a version that does is launched.
gui-storage-why-asset-indexes = No instance's game version uses it. It is copied again when needed.
gui-storage-why-libraries = No instance's game version lists it, and no instance or server runs a loader. It is downloaded again when needed.
gui-storage-why-unpacked-natives = No instance's game version uses it. It is unpacked again when needed.
gui-storage-cleanup-kept = Kept
gui-storage-kept-required = { $kind }: { $value } in use by an instance
gui-storage-kept-withheld = { $kind }: { $value }, because { $reason }
gui-storage-cleanup-protected = Instances, servers, worlds, mods, configuration, snapshots, and recovery files are never part of this cleanup.
gui-storage-cleanup-incomplete = Some folders could not be read, so more may be removable than is listed.
gui-storage-cleanup-confirm = Remove { $value }
gui-storage-cleanup-removed = Removed { $count ->
    [one] 1 item
   *[other] { $count } items
} and freed { $value }.
gui-storage-cleanup-partial = Removed { $count ->
    [one] 1 item
   *[other] { $count } items
} and freed { $value } of the { $planned } planned.
gui-storage-cleanup-nothing-removed = Nothing was removed.
gui-storage-cleanup-failed = { $count ->
    [one] 1 item could not be removed and is still on disk.
   *[other] { $count } items could not be removed and are still on disk.
}
gui-storage-cleanup-failure-line = { $path }: { $cause }
gui-storage-cleanup-skipped = { $count ->
    [one] 1 item was no longer unused when the cleanup ran, so it was kept.
   *[other] { $count } items were no longer unused when the cleanup ran, so they were kept.
}
gui-storage-cleanup-gone = { $count ->
    [one] 1 item was already gone.
   *[other] { $count } items were already gone.
}
gui-storage-cleanup-not-reached = { $count ->
    [one] 1 item was not reached because the cleanup was stopped.
   *[other] { $count } items were not reached because the cleanup was stopped.
}
gui-storage-cleanup-retry = Reviewing the cleanup again is safe: it plans from what is on disk and in use at that moment.
gui-storage-cleanup-outdated = That review is out of date. Review the cleanup again.
gui-activity-restarting = Restarting
gui-restart-stage-stopping = Stopping, to start it again once it has stopped
gui-restart-stage-starting = Stopped. Starting it again
gui-restart-done = { $value } restarted.
gui-restart-not-stopped = { $value } did not stop, so Ephervex did not start another copy.
# $detail is the reason the new start failed, already localized.
gui-restart-start-failed = { $value } stopped, but starting it again failed: { $detail }
gui-restart-interrupted = { $value } was not restarted: { $detail }
gui-restart-stopped-instead = it was stopped while the restart waited for it.
gui-restart-unexpected-answer = the server answered in a way a restart does not expect.
gui-restart-launch-lost = the new launch ended without saying whether it started.
gui-restart-exited-at-once = the new game exited right after it started.
gui-restart-game-failed = the new game exited with an error.
gui-restart-client-unavailable = Ephervex can restart a client it launched in this session, but not one launched alongside another. Stop this one and launch it again.
gui-restart-server-unavailable = That server is not running under Ephervex, so there is nothing to restart. Start it instead.
gui-restart-busy = This host is restarting. Try again once that finishes.
gui-force-kill-requested = Force kill requested.
gui-command-sent = Command sent.
gui-server-properties-saved = Saved server properties.
gui-server-properties-saved-restart = Saved server properties. The running server uses them once it restarts.
gui-server-properties-running = This server is running. Saved changes take effect when it restarts, and saving does not restart it.
gui-server-restart-required = Restart required
gui-server-restart-required-detail = Properties were saved while this server was running. They take effect when it restarts.
gui-eula-consent-recorded = Minecraft Server EULA consent recorded.
gui-eula-consent-revoked = Minecraft Server EULA consent revoked.
gui-eula-browser-opened = Opened the Minecraft EULA in your browser.
gui-eula-browser-failed = The browser could not be opened. Visit https://aka.ms/MinecraftEULA.
gui-offline-account-added = Added offline account "{ $value }".
gui-default-account-set = "{ $value }" is now the default account.
gui-account-removed = Removed account.
gui-account-removed-credential-deleted = Removed account and deleted its saved credential.
gui-account-removed-credential-pending = Removed account. The keyring could not be reached, so any saved credential will be deleted once it is available.
gui-provider-settings-saved = Saved provider settings.
gui-storage-root-saved = Saved the persistent instance root.
gui-java-settings-saved = Saved Java settings.
gui-java-runtime-removed = Removed the Java runtime.
gui-java-replaced = Updated Java { $previous } to { $version }.
gui-java-replaced-kept = Installed Java { $version }. Java { $previous } was kept for { $hosts }.
gui-java-replaced-in-use = Installed Java { $version }. Java { $previous } was kept because a running game or server uses it; update it again once it has stopped.
gui-java-replace-gone = That Java runtime was already replaced. The list shows the runtimes installed now.
gui-java-replace-no-newer = No newer build of Java { $version } is available yet.
gui-java-replaced-still-affected = Java { $version } is still affected by { $advisory }.
gui-operation-canceled = Operation canceled.
gui-cancellation-requested = Cancellation requested.
gui-operation-not-cancellable = That operation has already finished or cannot be canceled.
gui-background-operation-failed = A background operation could not start: { $value }
gui-modal-microsoft-sign-in = Sign in with Microsoft
gui-microsoft-sign-in-detail = Open the page below in any browser, enter this code, and sign in with your Microsoft account.
gui-microsoft-sign-in-code-label = Sign-in code
gui-microsoft-sign-in-copy-code = Copy code
gui-microsoft-sign-in-open-page = Open page
gui-microsoft-sign-in-open-page-unavailable = The sign-in address is not a secure web address, so Ephervex will not open it. Enter it in a browser yourself.
gui-microsoft-sign-in-open-page-failed = Could not open a browser. Enter the address in one yourself.
gui-microsoft-sign-in-waiting = Waiting for you to finish in the browser...
gui-microsoft-sign-in-running = A Microsoft sign-in is already waiting for you.
gui-signin-stage = Sign-in: { $value }
gui-signed-in = Signed in as "{ $value }".
gui-starting-minecraft = Starting Minecraft for "{ $value }".
gui-server-running = "{ $value }" is running.
gui-credential-stored = Credential stored securely
gui-signin-required = Sign-in required
gui-credential-unknown = Unknown, secret storage is unavailable
gui-no-credential = No credential
gui-unknown-time = Unknown time
gui-just-now = Just now
gui-minutes-ago = { $count } min ago
gui-hours-ago = { $count } h ago
gui-eula-not-accepted = Not accepted. Server starts remain blocked.
gui-eula-accepted-at = Accepted explicitly on { $value }.
gui-eula-malformed = The recorded consent is invalid and must be reviewed again.
gui-warning-offline-exposed = This offline-mode server is exposed beyond localhost. Authentication is not enforced.
gui-warning-port-unavailable = The configured address { $first }:{ $second } is already in use or unavailable. Stop the conflicting service or choose another port.
gui-warning-server-generic = The server reported a warning. Review its console and logs before continuing.
gui-warning-vulnerable-java = Java { $version } is affected by { $advisory }. It is fixed in Java { $fixed }; update it, or add { $mitigation } to the server's JVM arguments.
gui-warning-vulnerable-java-unfixed = Java { $version } is affected by { $advisory }, and this Java release gets no fixed build. Use another Java version, or add { $mitigation } to the server's JVM arguments.
gui-state-stopped = Stopped
gui-state-running = Running
gui-state-unknown = Unknown
gui-state-orphaned = Orphaned
gui-state-needs-recovery = Needs recovery
gui-state-queued = Queued
gui-state-canceled = Canceled
gui-state-completed = Completed
gui-state-failed = Failed
gui-state-ready-to-start = Ready to start
gui-state-controlled = Controlled by Ephervex
gui-state-process-may-run = A process may still be running
gui-state-orphaned-detail = Java is running without its supervisor
gui-state-needs-recovery-detail = Recorded processes have exited
gui-standalone = Standalone
gui-linked-client = Linked client
gui-log = Log
gui-crash-report = Crash report
gui-activity-launch-minecraft = Launch Minecraft
gui-activity-launching-minecraft = Launching Minecraft
gui-activity-exited-cleanly = Exited cleanly
gui-activity-game-error = Game exited with an error
gui-activity-preparing-environment = Preparing exact environment
gui-activity-starting-server = Starting server
gui-activity-validating-server = Validating runtime, EULA, and network
gui-activity-server-run = Server run
gui-activity-server-running = Server running
gui-activity-server-exited = Server exited
gui-activity-connected-to = Connected to { $value }
gui-launch-and-connect = Launch & Connect

# Linked servers, shown inside the mod flows they belong to rather than on a
# page of their own.
gui-linked-servers = Linked servers
gui-linked-exact-release = Every selected server receives { $value }.
gui-linked-support-required = This mod requires a server-side install.
gui-linked-support-optional = Server support is optional for this mod.
# "Not stated" is not "not needed": the author declared nothing, and Ephervex
# says so instead of deciding for them.
gui-linked-support-unknown = This mod does not state whether it supports servers.
# A warning about one linked server, under that server's name.
gui-linked-target-note = { $server }: { $note }
gui-linked-support-unsupported = This mod is client-only, so no server is offered it.
gui-linked-installs = { $count ->
    [one] 1 mod
   *[other] { $count } mods
}
gui-linked-removes = { $count ->
    [one] 1 mod removed
   *[other] { $count } mods removed
}
gui-linked-recorded = { $count ->
    [one] 1 record updated
   *[other] { $count } records updated
}
gui-linked-kept-modified = { $count ->
    [one] 1 changed jar kept
   *[other] { $count } changed jars kept
}
gui-linked-stood-in = { $installed } used in place of { $planned }
gui-linked-nothing-changed = Nothing needed changing.
gui-linked-dependencies-unprovable = Dependencies could not be confirmed, so none will be collected.
# One word for every reason a server cannot take part. The reason itself is the
# sentence beside it, so the row reads as one state plus one explanation.
gui-linked-unavailable = Unavailable
gui-modal-apply-mod = Apply Mod Change
gui-linked-apply = Apply
gui-modal-mod-result = Result
gui-linked-result-client = This instance
gui-linked-applied = Done
gui-linked-skipped = Skipped
gui-linked-failed = Failed
gui-linked-partial = Some targets were not changed. Each one is listed with its own result.
gui-linked-all-applied = Every selected target was changed.

# Local development server shortcuts and control feedback.
gui-open-server-folder = Open Server Folder
gui-server-properties-shortcut = Server Properties
gui-server-folder-location = Server folder location
gui-server-config-folder = Mod configuration
gui-server-game-logs = Minecraft logs
gui-server-capture-folder = Ephervex captured output
gui-server-managed-folder = Server root and Ephervex metadata
gui-server-files-detail = Edit server.properties and arbitrary server files with your usual tools. Mod configuration is in config when the mod uses that folder.
gui-server-log-locations-detail = Minecraft logs and crash reports are available after the server writes them. Ephervex captured output is stored separately.
gui-server-captured-output = Captured output
gui-server-console-busy = Console input is busy. Wait for the current server operation to finish.
gui-server-console-unsupervised = Console input requires a running server with a live Ephervex control channel. Ephervex cannot take control of an orphaned process. Its captured output is still available.
gui-server-console-starting = Console input becomes available once the server is running.
gui-server-console-stopped = The server is not running. Console input is available while it runs.
gui-state-stopping = Stopping
gui-server-stopping-detail = Waiting for this server to stop. This affects every view of the server.
gui-server-restarting-detail = Restarting this server. This affects every view of the server.
gui-server-failed-detail = The server failed to start or exited unexpectedly. Open Console for captured output or Logs for server files and crash reports.
gui-server-control-refused = Server control was refused: { $value }
gui-server-control-unconfirmed = The server did not confirm the request. Check its status and output before retrying.
gui-server-control-result = { $first }: { $second }
gui-server-console-channel-lost = Server input is unavailable. Check the output and server status. Stop the server, or use Kill if it cannot stop, then start it again.
gui-server-statistics = LIVE STATISTICS
gui-server-statistics-refresh-hint = Ask the server for its players and tick rate now. The server prints its answers in the console.
gui-server-statistics-stopped = Shown while the server runs.
gui-tick-rate = Tick rate
gui-tick-rate-value = { $value } TPS
gui-tick-rate-waiting = The server has not reported its tick rate yet.
gui-tick-rate-unsupported = This server version has no console command that reports its tick rate.
gui-players-online = Players online
gui-players-count = { $online } of { $max } online
gui-players-count-unlimited = { $online } online
gui-players-waiting = The server has not reported its players yet.
gui-players-none = No players are online.
gui-more-entries = and { $count } more
gui-operators = Operators
gui-operator-level = Level { $level }
gui-operators-none = ops.json lists no operators.
gui-operators-unreadable = ops.json could not be read.
gui-operators-edit-hint = Change operators with the op and deop console commands. Ephervex does not rewrite ops.json while the server runs.

gui-shell-show-list = Show instances and servers
gui-shell-show-side = Show storage and tips
gui-shell-hide-list = Hide instances and servers
gui-shell-hide-side = Hide storage and tips
gui-workspace-show-column = Show linked servers and storage
gui-workspace-show-storage = Show storage
gui-linked-server-attention = Needs attention
gui-linked-servers-title = Linked servers
gui-linked-server-start = Start { $value }
gui-linked-server-being-built = A linked server is being built. Wait until it is ready.

gui-issue-link = Issue link
gui-issue-link-add = Add issue link
gui-issue-link-edit = Edit
gui-issue-link-save = Save
gui-issue-link-placeholder = https://github.com/owner/repo/issues/42
gui-issue-link-open = Open the issue link { $value }
gui-issue-link-open-failed = The issue link could not be opened in the browser.

gui-report-title = Copy summary for the issue
gui-report-detail = Exactly this text is copied. Paste it into the bug report.
gui-report-copy = Copy summary
gui-report-loading = Reading the instance...

gui-issue-link-optional = Issue link (optional)
gui-create-with-server = Also create a linked server
gui-linked-server-name = Linked server name

gui-mod-downloads = { $value } downloads

gui-java-settings-heading = Runtimes
gui-java-runtimes-found =
    { $count ->
        [one] { $count } found
       *[other] { $count } found
    }
gui-java-managed = managed by Ephervex
gui-java-origin-system = installed by the system
gui-java-origin-sdkman = installed with SDKMAN
gui-accounts-count =
    { $count ->
        [one] { $count } account
       *[other] { $count } accounts
    }
gui-accounts-add-heading = Add an account
gui-microsoft-account-detail = Needed for online-mode servers and to play with your own skin.
gui-offline-account-detail = Any name. Offline accounts can join offline-mode servers only.
gui-providers-catalogs-heading = Mod catalogs
gui-minecraft-defaults-heading = Minecraft defaults
gui-server-defaults-heading = Server defaults
gui-java-origin-java-home = found through JAVA_HOME
gui-java-origin-path = found on PATH
gui-java-origin-user = chosen by you
gui-java-origin-detected = detected on this machine
gui-storage-locations = Locations
gui-storage-instances = Instances
gui-artifact-cache-budget = Budget
gui-storage-shared-files = Shared files
gui-storage-shared-files-detail = What instances and servers use from the shared folders.
gui-storage-integrity = Integrity
gui-storage-integrity-detail = Compares downloaded files with their hashes.
gui-storage-unreferenced = Unreferenced files
gui-storage-unreferenced-detail = Only entries no instance or server uses and that can be downloaded again.
gui-launcher-bundle-privacy = Copied as-is and never uploaded.
gui-launcher-bundle-save = Save launcher log bundle...
gui-launcher-bundle-save-title = Save launcher log bundle
gui-third-party-licenses = Third-Party Licenses
gui-slint-attribution = Slint attribution is available directly in About & Licenses through Slint's official AboutSlint widget.
gui-show-file = Show file
gui-show-file-named = Show { $value }
gui-source = Source
gui-source-page-unavailable = Could not open a browser. The source is at the project's page on GitHub.
gui-file-unavailable = Could not open the file with the desktop.
gui-open-slint-page = Open the Slint website
gui-slint-page-unavailable = Could not open a browser. The Slint website is slint.dev.
gui-stamp-running = Running
gui-stamp-starting = Starting
gui-stamp-stopping = Stopping
gui-stamp-stopped = Stopped
gui-stamp-needs-fix = Needs fix
gui-stamp-in-game = in game
gui-stamp-problems = { $count ->
    [one] 1 problem before it can start
   *[other] { $count } problems before it can start
}
gui-stamp-reproduced = Reproduced ×{ $count }
gui-stamp-reproduced-detail = seen again
gui-stamp-not-yet = Not yet
gui-stamp-not-yet-detail = not reproduced yet
gui-run-title = Run
gui-run-log = Log
gui-run-server-beside = Server beside
gui-run-client-beside = Client beside
gui-storage-keep = Keep it
gui-storage-delete = Delete...
gui-storage-temporary-note = Temporary folders can be cleared by the system at any time. Keep it moves the folder somewhere permanent.
gui-bundle-card-title = Diagnostic bundle (.zip)
gui-bundle-card-save = Save zip...
gui-bundle-card-note = Files are copied as-is and never uploaded. Logs may contain server addresses and player names.
gui-create-basics = Basics
gui-create-name-note = what you are reproducing
gui-create-optional = optional
gui-create-favorite-note = star = favorite
gui-create-build-note = exact, never upgraded
gui-loader-build = Loader build
gui-linked-server-heading = Linked server
gui-create-with-server-note = same versions, server-side mods
gui-create-port-note = empty for automatic
gui-accounts-online = Online
gui-accounts-offline = Offline
gui-link-to-instance = Link to instance
gui-create-summary-temporary = This instance runs Minecraft { $first } with { $second }, stored temporarily.
gui-create-summary-persistent = This instance runs Minecraft { $first } with { $second }, stored persistently.
gui-server-pack-drop = Drop a server pack (.zip) here, or choose one
gui-server-pack-drop-detail = Optional. Without one, the instance's server-side mods are installed.
gui-server-pack-remove = Remove
gui-accounts = Accounts

gui-event-storage-temporary = temporary
gui-event-storage-persistent = persistent
gui-event-created = Created in { $value } storage
gui-event-launched = Launched as { $value }
gui-event-exited-clean = The game exited normally
gui-event-exited-code = The game exited with code { $value }
gui-event-exited-signal = The game was stopped by signal { $value }
gui-event-exited-unknown = The game ended
gui-event-stopped-clean = The server stopped normally
gui-event-stopped-code = The server exited with code { $value }
gui-event-stopped-signal = The server was stopped by signal { $value }
gui-event-stopped-unknown = The server stopped
gui-event-server-started = The server started on { $value }
gui-event-log-error = Error in the log: { $value }
gui-event-reproduced = { $count ->
    [one] Seen again, now 1 time
   *[other] Seen again, now { $count } times
}
gui-event-other = Something else happened
# An event of a client launch run alongside its first one; $launch is that launch's handle.
gui-event-of-launch = { $event } (launch "{ $launch }")
gui-case-what-happened = What happened
gui-case-what-happened-empty = Nothing has happened to this instance yet.
