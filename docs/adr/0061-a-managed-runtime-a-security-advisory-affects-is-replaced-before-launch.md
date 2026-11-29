# ADR 0061 - A managed runtime a security advisory affects is replaced before launch

**Status:** Accepted (amends ADR 0046)

## Context

Java runtime builds are sometimes found to carry security flaws that are fixed
in a later build of the same release. Ephervex runs clients and dedicated
servers on runtimes it found on the system and on Temurin runtimes it
installed itself. A managed runtime is installed once and then reused, so a
build installed before a fix stays in use indefinitely. Dedicated servers
listen on the network, which makes such a build a real exposure.

ADR 0046 makes every change to which runtime a host uses a previewed fix, and
installing a managed runtime never pins it.

## Decision

**Advisories are data.** `ephervex-java` keeps a table of known advisories.
Each names the affected builds per release line and the first fixed build
(none for a line that gets no fix), the architecture and processor features
the flaw needs, and JVM arguments that turn it off. A runtime is affected when
its probed version is in an affected range, its `os.arch` is the advisory's
architecture, and this machine's processor has every listed feature. A new
advisory is a new entry.

**An affected runtime is a Java problem.** The host's Java status and
Diagnostics report it with the advisory and the fixed build, the runtime list
marks it, and a server start emits a warning before the process starts. The
runtime is still used: a reproduction may need it, and refusing it would
change the environment under test.

**A managed runtime is replaced by the current build of its major.** The
replacement never changes the major. The new build is installed and probed
first. Hosts whose own override names the old build, and the launcher
preference when it does, are moved to the new build, and the old build is
removed only once nothing names it and no process runs from it. A host that is
running keeps its override, and the old build is kept for it. This is the one
place a host's Java override changes without a preview: the old build is
Ephervex's own, the user asked for the replacement or the advisory forced it,
and the new build is the same release.

**A launch forces it.** A client launch or server start that would run an
affected managed runtime whose line has a fixed build replaces it first, while
it holds the host, so a launch the host's claim or lock refuses changes
nothing. A dry run and a runtime given for one launch are left alone. A
replacement that cannot complete, for example offline, is logged and the
launch continues on the old build with the warning. A launch does not change
launcher settings, so a build the launcher preference names is not replaced
by a launch, and the status does not promise it; the user replaces it from the
runtime list or `ephervex java replace`.

**A system runtime is only reported.** It belongs to whoever installed it.
The mitigation arguments are shown, never added to a host's JVM arguments.

## Consequences

- A launch can download a runtime even with automatic download off, because
  the replacement is a security fix for a runtime Ephervex already chose to
  install.
- The version comparison uses the OpenJDK version every vendor reports. A
  distribution that backports a fix without raising that version reads as
  affected, and the vendor is shown beside the warning.
- Processor features are detected when the launcher starts. A runtime is not
  reported on a machine whose processor cannot reach the flaw.
