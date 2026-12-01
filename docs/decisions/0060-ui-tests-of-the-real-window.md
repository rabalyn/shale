# ADR-0060: UI tests of the real window: scenarios, a fence, and a run on demand only

- **Status**: Accepted (owner decisions 2026-11-30 and 2026-12-01; two points stay open, see the end)
- **Date**: 2026-12-01
- **Specs**: DEV-080 to DEV-093 and DEV-097 ([`docs/spec/engineering.md`](../spec/engineering.md)), BUILD-007
- **Issues**: #887, epic #888 (#883 checks in a script, #884 the fence, #885 the runner, #886 the scenarios)
- **Builds on**: [ADR-0001](0001-spec-driven-development.md) (spec-driven), [ADR-0018](0018-tag-only-ci.md) (CI for tags only)

## Context

Shale has two kinds of UI test. The `*_ui_tests.rs` files drive egui headless: they feed events to a context and read the
shapes it draws. They are fast and run in every `cargo nextest run`, but they never open a window, never load the real fonts
and the real graphics path, and never see what a person sees. The other kind is the real window: `shale --screenshot … --keys`
(BUILD-007) opens the app, runs a script of steps and writes a picture. Until now that was only used for the documentation
screenshots (`docs/screenshots/regen.sh`, DEV-007), and nothing checked the result.

A real window can also do harm. It reads the person's profile (settings, accounts, saved passwords), it can reach the internet
and the LAN, and a scenario that logs in to a mail or CalDAV server must not talk to a real one.

## Decision

1. **A script can check and fail** (DEV-080 to DEV-083). `--keys` has the steps `expect:`, `absent:`, `expect-file:`,
   `absent-file:` and `timeout:`. The first failed check ends the run with exit code 4, a picture of the window as it was and
   the drawn texts; `--result` writes a machine-readable report.
2. **A scenario layer on top** (DEV-088 to DEV-093). A scenario is a section of `tests/ui/<area>.conf`, in the format of
   `docs/screenshots/recipes.conf`. `scripts/ui-tests.sh` runs a chosen set of them, one after another, each with a fresh copy
   of its vault, a fixed clock and a time limit, and writes a report (`junit.xml`, `report.md`, a static `report.html`, logs,
   pictures and the spec coverage). Every scenario names the spec rows it checks.
3. **The fence** (DEV-084 to DEV-087). The program under test runs in a pinned container on a podman `--internal` network
   (`shale-ui-net`): it has no route to the internet or the LAN. Only our own test stacks (mail, CalDAV, Forgejo) are attached
   to it, by name. The profile is fresh on every run, the binary is read-only, all capabilities are dropped, and the home and
   the system mounts are refused. `ui-env.sh check` proves it.
4. **Scenarios wait for labels, not for time** (DEV-058). A step waits with `waitfor:@label` until the thing is drawn. No
   `sleep` stands in for a state. A scenario that passes only sometimes is a bug in the scenario or the app.
5. **No automatic retries.** A failed run is a failed run. `--repeat N` exists to hunt a flake; it never hides one.
6. **The suite runs on demand only** (DEV-097). A person or a session runs `scripts/ui-tests.sh` when it wants the answer.
   `scripts/land.sh` does not run it, and neither does the Forgejo CI (not weekly, not at a tag). What `land.sh` does run, when
   its files change, is the podman suite `ui_env`: the tests of the fence and of the runner, including a smoke run of two
   scenarios. So a break of the machinery is found at landing; a break of the app seen through the window is found when someone
   runs the suite. The reasons:
   - Xvfb, Mesa's software rendering and podman networks have not been tried on the arm64 Forgejo runner. The base image for
     arm64 is an unofficial one.
   - The run takes minutes and grows with every scenario, and `land.sh` is already long (fmt, clippy for three systems, the
     tests, the podman suites).
   - A window test is more sensitive to the machine than a unit test. Making it a gate before enough scenarios exist and
     before its flakes are known would block landings for reasons that are not the change.
   - It can be moved later without a change of the scenarios: `scripts/ui-tests.sh <area>` already picks the areas, so a
     landing could run the areas of the changed files. That would be a new decision.

## Consequences

- **Linux with Xvfb only.** The fence is podman, and the window is a software-rendered X11 window. Native dialogs (the file
  chooser, the notification of the system) are not drawn by egui and cannot be reached. The UI of macOS and Windows stays
  manual; the unit tests and the `main-check` run there cover the rest.
- **A scenario that fails is a bug or a regression**, not noise: it is fixed or the scenario is corrected with a reason, never
  retried or deleted to get green. Because nothing runs it by itself, someone has to run it: before a change of a screen, and
  before a release. A scenario nobody runs is worth nothing, so the report names the spec rows that no scenario covers
  (`--coverage`).
- **The screenshot recipes use the same isolation of the profile** (DEV-087: a fresh `HOME` and XDG folders, no session bus,
  no agent sockets), but **not the container** (DEV-007): they need no test server and run on the person's machine.
- The fence makes the run safe from the network; it does not make the scenarios right. Each scenario still needs a
  reviewed script and a spec row.

## Open points

- **Homelab test hosts.** Whether a host of the owner's homelab (for example the Matrix host of #757) may be used by a
  scenario with an explicit opt-in, or only the local podman stacks. Until it is decided, only the local stacks are reachable
  (the network has no route to anything else). Epic #888, decision 3.
- **An application-level host allowlist.** Whether the app itself should refuse hosts outside a list in a test run, as a second
  fence inside the first. Not decided, nothing built.
