# ADR 0036 - Mod isolation applies recoverable dependency-closed rounds

**Status:** Accepted

## Context

A binary search over jar filenames can produce a configuration that never had a
chance to start. A selected mod may need a library in the other half, several
roots may share one library, and a pinned mod may itself have transitive
requirements. Counting those dependencies as independent suspects also makes
the result misleading.

Isolation changes the live host repeatedly while the user launches and tests
it. The application can close between rounds or during a batch of renames, and
the user can answer a round incorrectly. The workflow therefore needs durable
state and an exact way back to the state that existed before it began.

## Decision

The unit of isolation is a candidate root together with its complete transitive
required-dependency closure. The graph is the one ordinary mod toggles use, with
the requirements each jar declares added to it. Forge and NeoForge enforce what a
jar's own metadata declares, so a closure built from catalog relations alone can
leave out a library the loader requires, and a catalog relation never crosses
catalogs (ADR 0037). Isolation therefore reads, from every present jar, the
metadata file the host's loader reads (`neoforge.mods.toml` on NeoForge from
Minecraft 1.20.5, otherwise `mods.toml`), including jars packed inside it, and
maps each required mod id to one jar. When several jars provide an id, every
requirer is mapped to the same jar, chosen as an enabled jar, then one declaring
the id itself, then the one providing the most ids, then path order, so the
requirements stay one plain graph and closures stay transitive. For a jar whose
metadata was read, the jar decides absence: a catalog relation no jar here
satisfies is not reported as missing, since across catalogs it usually names an
installed mod by another project id. Catalog relations that a present jar
satisfies still add to the closure. The catalog-based
relation views keep using catalog relations only.
Every enabled mod outside the pinned closure is a candidate, including one that
another candidate requires. A required edge says which configurations are
valid, not that the required mod cannot be the cause, and Ephervex does not
guess which mods are libraries. Only a required cycle, whose members cannot be
separated by any valid configuration, is merged under one deterministic
representative. Pinned mods and their complete required closure are enabled in
every round.

Every test configuration is recomputed from scratch as the union of the pinned
closure and the closures of the selected candidate roots. It is never formed by
splitting the flat jar list. A dependency shared by several roots therefore
stays enabled whenever at least one selected root needs it. The resulting
configuration is applied through the existing dependency-aware batch mutation
service.

The search is deterministic ddmin over dependency-closed candidate sets. The
suspect set is always closed: every candidate a suspect requires is itself a
suspect. A subset round enables its group and every suspect the group requires.
A complement round removes its group and every suspect that requires a removed
candidate. Both are therefore closed, and a reproducing round's complete
candidate set, not only its selected group, becomes the new suspect set. This
is what keeps overlapping closures honest: when a mod and its dependency were
both enabled, the search keeps both as suspects and can still test the
dependency without the mod.

The search starts at granularity two, tests each subset, and then tests each
complement. A reproducing subset resets granularity to two. A reproducing
complement reduces granularity by one, with a floor of two. If neither kind
narrows the set, granularity doubles up to the suspect count. A configuration
is skipped as not reproducing when it would enable no candidate, every suspect,
or only files that an earlier non-reproducing round also enabled. Exhausting
the count establishes a one-minimal set: removing any one remaining candidate,
together with the candidates that require it, stopped reproduction. Reaching
zero or one candidate uses a confirmation round and reports only that the
smallest testable candidate set was reached.

One session belongs to one client or one server. A client session lists its
linked servers and changes only the installed ones its request names, as
described below. Missing required dependencies and refreshable but unrecorded
dependency knowledge each require an explicit reduced-confidence
acknowledgement, and a named server's gaps count the same way. A mod whose
requirements cannot be known, because its jar declares nothing the loader reads
and no catalog recorded its relations, or because it requires a mod id no jar
provides, needs an acknowledgement as well. The command line takes one flag per
kind of gap; the desktop shows every gap and asks for one acknowledgement
covering all of them. Such a mod is never presented as an
independent candidate: it is listed with the reason, tested only after the
acknowledgement, and the result is reduced-confidence.

The session is a compact version-2 document at
`<host>/.launcher/isolation.json`. It records the safety snapshot, plan, search
state, exact intended round, complete answered-round history, contradiction,
and outcome. The document is atomically replaced before its intended
configuration is applied. Resume idempotently reapplies that configuration, so
an interruption during a batch does not make the partially changed directory
authoritative. Reconciling compares the host's mods with that configuration
first and resumes only when they differ, so an already correct host is not
rewritten. An answer is refused while the host does not have the round's mods,
because it would describe a configuration that was not tested. The desktop
reconciles whenever it reads an active session; a running host or a failed
reapplication leaves the session untouched and blocks answers, undo, and finish
until a retry succeeds. A version-1 document is still read, and a newer
document is rejected.

Each history entry retains the exact configuration, answer, timestamp, and
pre-answer search state. Undo restores that state and reapplies that exact
round.

A round whose launch failed, for example because the game reported a missing
requirement, can be answered as not testable. That answer narrows nothing: the
search moves on as after a non-reproducing round, but the round is never used to
skip a later configuration or to detect a contradiction, and the result is
reduced-confidence and never claims to be one-minimal. A confirmation round
answered that way is asked again.
While a round waits, the user can enable a candidate for that round only, which
adds the candidate's closure to the round's configuration and keeps the answer
describing the configuration as changed, or pin a candidate for the rest of the
session. A pin adds the candidate's closure to the pinned closure, removes the
pinned candidates from the suspects, and starts the current pass again over the
rest, since removing suspects regroups them; configurations history already
answers are skipped as usual. Pins hold across undo: a restored round that
predates a pin is recomputed the same way, with the pinned mods enabled. A round
whose enabled candidates, with those kept for it, cover every suspect cannot
fail to reproduce, so answering that it did records a contradiction. A
confirmation round that reproduced with kept candidates keeps them in the
outcome. A non-reproducing answer for a superset of an earlier reproducing
configuration records a contradiction and stops progression; it is not
silently resolved.

Starting and every operation that changes round state refuse while the host is
running. Merely waiting for an answer holds no launch lock, because launching
the current round is the purpose of the workflow.

Starting creates a local snapshot with origin `before_isolation` before any mod
mutation. Cancel restores that snapshot through the snapshot service and then
removes the session document. Finish reapplies the outcome, removes the session
document, leaves the smallest tested configuration enabled, and retains the
safety snapshot under a dated label. Its report names the remaining candidates
that no other remaining candidate requires, and separates them from the files
they require, from pinned roots, and from the files pinned roots require. The
last two were never tested for removal.

Any change to the host's mod set is refused while a session is active:
installing, updating, changing the version of, removing, adding, restoring,
deleting, enabling, or disabling a mod, changing the loader build, repairing
the host, restoring a snapshot, and linked mod operations. A mod added or
replaced during a session would either break every later round or escape being
a suspect. Rounds, resume, finish, and cancel are the session's own changes and
are not refused; cancel restores the session's safety snapshot itself.

A session starts under the host's recipe gate, and every change that holds the
gate checks for a session again after taking it. A change that was already past
its first check therefore either finishes before the session's safety snapshot
is taken or is refused. The gate holds across Ephervex processes: besides a
process-wide slot it takes a per-host claim file under the launcher state
directory, released by the kernel if its holder dies, so the command line and
the desktop app changing one host's recipe take turns. A wait that cannot be
canceled gives up after a few seconds behind another process instead of
stalling a frontend. The linked mod plan marks a server with a session as
blocked, so a confirmation never offers a change that applying would refuse.

A client session can keep named linked servers in step with each round, so a
problem that needs both sides is narrowed in one session. The session stores a
plan for each such server. A server mod that was enabled follows the client mods
of the same catalog project (the same jar name when neither records a project)
that take part in the search, and is enabled exactly when the round enables one
of them, together with everything its own mods require. Every other server mod
stays as it was, takes no part in the search, and is named in the result as
untested: one only the server has, one whose client mods take no part, and one
the server had disabled. The server's configuration is therefore derived from the
round, and the session document remains the one authority on every host it
changes. Each server has its own safety snapshot, taken before any mod
mutation, and the session records it.

A named server is owned by the session. The client's session is the authority:
it lists the server and holds the server's safety snapshot. A marker at
`<server>/.launcher/isolation-leader.json` names the client, so ownership is
found through the marker or through the server's link, and a marker left behind
by an ended session changes nothing. An owned server refuses what a host with
its own session refuses: mod changes, snapshot restore and deletion of its
safety snapshot, linked mod operations, a session of its own, and deletion of
the server. Starting it to test a round is allowed. Starting a session, and every
operation that changes round state, also refuse while any named server is
running. Resume and reconcile reapply both the client and the servers and write
any missing marker. Cancel restores each server from its own snapshot, records
that in the session, and then restores the client, so a cancel that fails
partway never restores a server over what it has run since. Finish keeps every
host on the outcome and retains every safety snapshot. While the session runs, a
server whose folder cannot be reached is skipped for each operation and brought
back in step once the folder returns. If the session ends first, cancel and
finish still end it, skip that server, and name it with its safety snapshot, so
the result never claims a server was restored or set to the outcome when it
was not. Only a server the registry no longer has is released from the
session. The session document is removed before the markers, because a marker
without a session is inert.

Deleting the safety snapshot is refused while its session is active. A session
whose snapshot is already missing still ends: finish skips the dated label, and
cancel re-enables the mods the plan recorded as initially enabled.

## Consequences

- A round may enable more than half of the jar files because required
  dependencies are validity constraints on every configuration.
- A mod required by a remaining candidate is reported as required by it rather
  than as a cause, because it was tested without that candidate wherever a
  valid configuration allowed.
- A mod required by a pinned mod cannot be tested away. It is reported as
  constrained by the pin, not as ruled out.
- A one-minimal result need not be the globally smallest reproducing set. The UI
  and CLI distinguish it from a smallest testable zero- or one-candidate result.
- A remaining candidate is not a unique culprit when pinned roots stayed in
  every round. Result presentation names those untested pinned roots separately.
- Results based on missing, unrecorded, or unknown dependency information, or
  on rounds that could not be tested, are explicitly unproven.
- Requirements read from jars need no network and no catalog, so isolation
  works for imported, hand-copied, and override jars, and across mods that
  different catalogs recognized.
- The session document makes an interrupted workflow visible after restart and
  gives resume one authoritative intended configuration.
- Cancel and finish have deliberately different recovery semantics. Cancel
  restores immediately; finish keeps both the narrowed host and a retained way
  back.
