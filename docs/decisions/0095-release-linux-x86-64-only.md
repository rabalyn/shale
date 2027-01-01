# ADR-0095: Only Linux x86_64 is released for now; the other systems are built and tested but block nothing

- **Status**: Accepted (*owner*, 2026-12-31), temporary ("for a while"). The ways to carry it out below are the *orchestrator's*.
- **Date**: 2026-12-31
- **Issues**: #1813
- **Specs**: BUILD-086, FORGE-043, FORGE-003, FORGE-011, FORGE-020, BUILD-004, BUILD-005, BUILD-010, BUILD-011, BUILD-012,
  BUILD-014, BUILD-017, BUILD-024, BUILD-039 ([`docs/spec/engineering.md`](../spec/engineering.md))
- **Amends**: [ADR-0025](0025-github-checks-main.md) (a red macOS or Windows run no longer stops a release) and
  [ADR-0094](0094-heavy-checks-on-the-owners-computer.md) (which tests a release waits for). [ADR-0037](0037-signed-release-files.md)
  is unchanged: the owner signs the files a release has.

## Context

The owner's words: "lets build and release only linux x86 build on github for now. the builds and tests for windows and macos
should still run, but not block a release." For now the owner is the only user. Faults that show only on macOS or Windows would
hold up everything, above all the rework of the core.

## Decision

1. **A release has Linux x86_64 downloads only** (with the guide, the keymap and the web clipper packages, which belong to no
   system). The job `release` of `build.yml` needs `linux` and `linux-tests` alone and takes the artifact of `linux` alone, by its
   name. The release page says that there are no downloads for macOS and Windows.
2. **macOS, Windows and Linux arm64 are still built and tested**, on a release tag, by hand and in `main-check.yml`. Their jobs
   are red when they fail, and nothing waits for them.
3. **`make-release.sh` looks at the Linux x86_64 test jobs** of the latest `main-check` run, not at the whole run. A red job of
   another system prints a note.
4. **The macOS and Windows clippy of `land.sh`** (`scripts/cross-check.sh`) runs as before; a failure is reported and kept in the
   history as a note and stops nothing. No other step has this exception.

## To switch the systems on again

All of these:

- #1046 and #1575 are done;
- the macOS and Windows runs on GitHub are green;
- the owner says so.

Then `release` needs the builds and tests of every released system again, `make-release.sh` and `land.sh` block on them again, and
this decision is superseded.

## What is lost

- macOS and Windows users get no new version. Shale there announces a new release and says that it has no file for this system
  (UPD-005); it offers no download.
- Faults of those systems can pile up unseen, and switching them on again can cost more than keeping them green would have.
- Code that does not compile for macOS or Windows can land.
