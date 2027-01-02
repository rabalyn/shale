# Working on Shale

Shale is a native Rust notes app. These rules are binding; the full versions are spec rows in
[`docs/spec/engineering.md`](docs/spec/engineering.md) (FORGE, DEV, BUILD) and the decisions in
[`docs/decisions/`](docs/decisions/README.md), above all
[ADR-0001](docs/decisions/0001-spec-driven-development.md) (spec-driven) and
[ADR-0013](docs/decisions/0013-forgejo-and-issue-tracking.md) with
[ADR-0017](docs/decisions/0017-github-issues-forgejo-ci.md) (Forgejo for git and CI, GitHub for issues).

## Forgejo, GitHub and issues (FORGE)

- **Issues are on GitHub** (`rabalyn/shale`, remote `github`), worked with `gh`
  (`gh issue list -R rabalyn/shale`, `gh issue view 5 -R rabalyn/shale`, `gh issue create`,
  `gh issue comment`, `gh issue close`). Issues are written `#N`; `raba/shale#N` in older text
  is the same issue (the Forgejo issues were imported with their numbers, FORGE-012,
  [ADR-0017](docs/decisions/0017-github-issues-forgejo-ci.md)). Never open pull requests on GitHub
  for your own work, and never push branches there.
- **Git and CI are on Forgejo**: <https://git.home.rabalyn.de/raba/shale> (remote `origin`, the
  owner's homelab, not public), which has no issues or pull requests any more. Its CI runs **only
  for `v*` tags**, not for a push to `main`, and only light checks (`checks`, `tested-here`, `unused-deps`; `build`,
  `coverage` and `env-tests` run by hand only, [ADR-0094](docs/decisions/0094-heavy-checks-on-the-owners-computer.md));
  when they passed, its `mirror` job pushes `main` to GitHub (where
  `main-check.yml` tests Linux (x86_64 and arm64), macOS and Windows and warms the Rust cache, BUILD-039, and `codeql.yml` scans it, BUILD-058,
  [ADR-0025](docs/decisions/0025-github-checks-main.md)), and a release tag too, which GitHub builds and publishes, for now for Linux x86_64 only (BUILD-086,
  [ADR-0095](docs/decisions/0095-release-linux-x86-64-only.md); FORGE-002, FORGE-003,
  BUILD-016, [ADR-0018](docs/decisions/0018-tag-only-ci.md)). `fj --host git.home.rabalyn.de` is only for CI
  runs (`fj … actions tasks`), not for issues.
- **Before you start**: read the open issues of your area (`gh issue list -R rabalyn/shale`,
  `--label security` for findings of `cargo audit`, BUILD-021). If the work has no issue, create
  one first.
- **Every open to-do is a GitHub issue**: owner notes, SHOULD BE spec rows with planned work,
  bugs and follow-ups you find in passing. Do not leave to-dos only in chat, in a file or in
  `docs/spec/open-points.md` (that file holds undecided questions only).
- **Commits name their issue**: `Refs #N`, or `Closes #N` in the change that finishes it (the main
  orchestrator closes the issue when the commit is merged into `dev/integration`); `no-issue:` only for a typo or formatting fix.
- **Done work is reflected**: an issue is closed as soon as the commit that finishes it
  (`Closes #N`) is merged into the local `dev/integration` (owner decision of 2026-12-12, FORGE-006);
  only the main orchestrator closes it, with `gh issue close N -c …` naming the commit and the GitHub
  test branch `trial/batch-0.9.0`, and reopens it when it turns out not to be done (a handback, a
  failed final check); an issue with a running handback stays open until the fix is merged. Other
  sessions do not close issues. Comment on an issue when you make partial progress or the plan changes. A
  SHOULD BE row names its issue; flipping it to IS NOW closes the issue.
- **Your final report** lists the issues you opened, commented on or closed.
- **Landing changes** (FORGE-010, FORGE-011, FORGE-033, [ADR-0016](docs/decisions/0016-local-landing.md)):
  `main` changes only through `scripts/land.sh <branch>…`, which merges each branch into the
  current `origin/main`, runs fmt, clippy (Linux, and macOS and Windows via `scripts/cross-check.sh`), `cargo nextest run` (the whole workspace, or only the add-on crates `.forgejo/scripts/env-tests.sh packages` names when a change touches nothing else, BUILD-055; `--release` and `--all-tests` test everything; a lane picks its targeted tests the same way) (and the podman suites when CalDAV or mail
  code changed) and pushes `main` when all pass (a failed macOS or Windows clippy is only a note for now, FORGE-043, ADR-0095); for a change of Rust code the instrumented run replaces the nextest step and the coverage ratchet of DEV-010 fails the landing right after it (DEV-128, `scripts/coverage-check.sh`; `--skip-coverage` only with the owner's word); `make-tag.sh` and `make-release.sh` stop without a passed coverage record of the code of `origin/main`; one landing at a time (its test runs hold the machine-wide test lock of FORGE-031: run your own tests as `scripts/test-lock.sh run -- cargo nextest run …` after compiling with `--no-run`, and never start a build slot while holding it). It then fast-forwards the
  local `main` (when its checkout is clean), so new sessions start from the landed state.
  **Only the main orchestrator** (one designated session, today the session
  "MAIN ORCHESTRATOR") runs `land.sh`, landing and full `--check-only` alike (#974); every other session
  or orchestrator checks its own work with `cargo fmt --check`, clippy and the tests of what it
  touched (targeted nextest filters, script tests), **never `land.sh`**. When your branch or batch
  is done, merge the current `origin/main` into it, resolve every conflict yourself (keep both
  sides, renumber your own clashing spec IDs), re-check your targeted tests, then send the main orchestrator one message `ready: <branch> at <sha>, issues #…` (session
  messaging) and idle; a ready branch is frozen, follow-ups go on a new branch. The main
  orchestrator merges the ready branches into a local `dev/integration` (never pushed), merges
  `origin/main` in when it moves, checks it as a whole (every failure at once), resolves no conflict and fixes
  no failure of others: a branch that conflicts or fails goes back to its owner with the details, who
  fixes it, merges `origin/main` again and sends a new `ready`; it lands it once with `scripts/land.sh dev/integration` when every
  session is done and idle (standing go from the owner), then removes idle per-branch build
  folders. After a landing, merge the new `origin/main` into your work before continuing. Why: a
  landing runs the full podman stack; one integrated landing saves most of that cost. A conflict:
  merge `origin/main` into your branch, resolve it there (keep both sides; renumber a clashing
  spec ID on your side). A change near `cfg!(debug_assertions)` or build profiles: `land.sh
  --release` (main orchestrator). A red `main` is fixed first. Pull requests are optional.
- **Tags and releases are made only by script, and only when the owner asks** (ADR-0018):
  - `scripts/make-tag.sh [patch|minor|major]` makes a **check tag** `vX.Y.Z-rc.N` for "done for
    now" (FORGE-013): it bumps `Cargo.toml`/`Cargo.lock`, merges `docs/changelog-pending/` into
    `[Unreleased]`, lands the bump, tags the landed commit and pushes the tag to Forgejo, whose CI
    runs once; when green, `main` goes to GitHub (only `main-check.yml` runs there: the tests on Linux, macOS and Windows).
  - `scripts/make-release.sh [patch|minor|major]` makes a **release** `vX.Y.Z` (FORGE-014): the
    version bump, `[Unreleased]` and `docs/changelog-pending/` merged into the version's
    `CHANGELOG.md` section, the release check (BUILD-013), landing, tag; when Forgejo is green,
    `main` and the tag go to GitHub, which publishes the release.
  - Before either script the main orchestrator runs the **full check** on that code, `scripts/land.sh --check-only --release
    --all-tests <branch>` (every test, every real-server suite, the coverage of DEV-128). The tag's message names the tested
    commit; without that record both scripts refuse to tag (FORGE-042).
  - Both stop with "the changelog needs an update first" when there is nothing new in the
    changelog (a check tag: no change since the previous tag; a release: no entries), so every
    change carries its `docs/changelog-pending/` entry.
  - `make-release.sh` also stops when a Linux x86_64 test job of GitHub's latest `main-check` run is
    red or still running, or the run had none; macOS, Windows and arm64 jobs only get a note
    (FORGE-020, ADR-0095); `--ignore-github-check` skips that. It also stops while a code scanning alert of
    severity high or critical is open on GitHub's `main`, or the newest CodeQL analysis is of an older
    commit (FORGE-036; only the count is printed, alerts are private); `--ignore-code-scanning` skips that.
  - Before the last landing of a release, try the release on a copy: merge the changelog and run
    `.github/check-release.sh X.Y.Z` there (#1117), so a missing heading or issue number is found before the
    long test run. Name the release's big features in
    `tools/loc-report/milestones.toml` first (DEV-129), or the LOC report notes the gap. The size report needs rustc's default linker (lld), not mold; `size-report.sh` sees to
    that itself (BUILD-045), so do not set linker flags for it.
  - Both name the issue `Release X.Y.Z` (made when missing) and accept `--dry-run`. Never tag by
    hand, never move or delete a pushed tag: a red run is fixed in a branch, landed, then the next
    tag is made.

## Sessions side by side (FORGE-021, FORGE-022)

This file is read by opencode and by Claude desktop alike; several sessions of both may run at once.

- **The main checkout stays on `main`.** Never edit, commit or switch branches in it; it is where
  sessions start and where `land.sh` fast-forwards `main`.
- **One issue, one branch, one worktree**: branch `claude/<topic>-<N>` from the current
  `origin/main`, in a worktree below `.claude/worktrees/` (the tool's own worktree is fine). Taking
  up another issue in the same session: a new branch from `origin/main`, not the old one.
- **Claim before you start**: check the issue for a claim (a comment or a branch naming it); if
  none, comment "Working on this in `<branch>`". If another session holds it, pick other work or
  ask.
- **Removing worktrees**: only one that is no process's working directory, has no uncommitted
  change, and whose branch is in `origin/main` (or whose issue was closed another way). Remove the
  worktrees you made for subagents once their branches are in `origin/main`; leave your own to the tool or the owner.
- **One shared tree for the slow checks** (FORGE-040, owner's rule for this machine): never let each
  branch run its own clippy of the whole workspace, `scripts/cross-check.sh`, wide test filters or
  podman suites. As soon as two branches have code that compiles, the main orchestrator merges all of
  them into the local `dev/pool-<date>` and runs everything there **once**; failures go back to their
  branches. A lane runs only its own compile, its new tests with their proofs, the direct tests of code
  that writes files, and a look in a real window. The pool is never pushed or merged back.
- **A batch of issues**: load the `lead` skill (`.claude/skills/lead/SKILL.md`) and orchestrate
  subagents from one session in batch mode, the rule for every orchestrator: lanes branch from and merge into one
  local `dev/<name>`, checked with fmt, clippy and targeted tests (never `land.sh`, #974); when the batch is done,
  merge `origin/main` in, resolve conflicts yourself, re-check, then send the main orchestrator `ready: dev/<name> at <sha>, issues #…` and idle. No landing per lane, and only
  the main orchestrator lands (`dev/integration`, FORGE-033).
- **Windows VM work** comes back as a lane over the Forgejo branch `vm/windows`, based on `dev/integration`, fast-forward pushes only, and ends with `ready: vm/windows at <sha>, issues #…, Windows tests: …` (FORGE-037).

## Specs first (ADR-0001)

- Change the spec in `docs/spec/` before the code; flip `SHOULD BE` → `IS NOW` in the change
  that makes it true, with the test name in the Test column.
- Tests that check a rule carry its ID in the name or a `// spec: ID` comment.

## Code and tests (DEV, BUILD)

- **No warnings.** `cargo fmt --check`, `cargo clippy --all-targets --locked -- -D warnings`,
  `cargo build` and `cargo test` must be clean. If a warning cannot be fixed cleanly, stop and
  ask the owner (and record it in an issue); do not silence it with `#[allow]` without their OK,
  and do not loop on it.
- **No dead code**, no unused dependencies.
- **Every code path gets a sensible test.** External behaviour (IMAP, CalDAV, …) is tested
  against real servers in podman test stacks with seeded data (`tests/mail-env/`).
- **Tests hold under load** (DEV-130). A test asserts on work (counts of blocks, calls, bytes,
  steps; growth from n to 2n), never on elapsed time or machine speed. No wall-clock budget
  decides what a test sees (a count budget under `cfg(test)`, or a clock the test controls); a time
  limit only guards against a hang (about 10x the normal time), and waiting for an event polls the
  condition with a long deadline. It must pass on a busy machine, in `cargo test --release`, in
  the coverage run and on every CI runner. Speed is measured by the benchmarks (BUILD-038) and the window rig (DEV-127).
- **Portable code and tests** (DEV-049). Shale is built and tested on Linux, macOS and Windows,
  x86_64 and arm64 (for now only Linux x86_64 is released and the others block nothing, ADR-0095), but macOS and Windows tests run only on GitHub, after the work is pushed there. So never hardcode what
  differs between systems:
  - **Paths:** build them with `Path`/`PathBuf` (`join`, `parent`, `display()`), never by gluing
    strings with `/`. In a test, build the expected value **the same way the code builds it**, not
    as a literal like `"/a/notes"` or `"/work/x.lua"`. Vault-relative paths (always `/`):
    `vault::rel_to_string`; a path as stored: `known_vaults::canonical` / `fsutil::plain_path`
    (they handle `\\?\`, 8.3 short names and `/private/var`).
  - **Absolute paths:** `Path::is_absolute` / `has_root`, not `starts_with('/')`. File addresses:
    `media::testdata::file_address`.
  - **Temporary files:** in a test a folder is `test_dir::TestDir::new(tag)` (DEV-052: unique per
    call, removed on drop; never a name made from `std::process::id()`, because `cargo test --release`
    runs the tests as threads of one process), elsewhere `std::env::temp_dir()` with a unique name
    (pid + counter); never `/tmp/...`. Test ports: `closed_port()` (`http_curl::tests`).
  - **File names:** none that Windows forbids (`: * ? " < > |`, trailing dot or space, `CON`...),
    and no assumptions about case sensitivity.
  - **Users and processes:** don't assume a non-root user (CI runs as root), a Unix shell or Unix
    permissions; code that needs them goes in `#[cfg(unix)]` / `#[cfg(windows)]` with a
    counterpart or a reason.
  - **Downloaded tools** (Hugo, Pagefind...): pick by OS **and** CPU (`uname -s`/`uname -m`,
    `cfg!(target_arch)`) with a pinned checksum per target, never a fixed x86_64 build.
  - **Before committing:** `scripts/cross-check.sh`. It only catches compile and clippy errors for
    macOS and Windows, not wrong expected values in tests, so check every new path test against
    this list.
- **Before a new helper, read `docs/shared-modules.md`** (one line per base and shared module); a new function stays at
  or below 100 lines and a feature does not use another feature (`tests/fn_length.rs`, `tests/layers.rs`, ADR-0066).
- **If a good test is hard to write**, first think about developer tooling (a test server,
  fixture generator, debug setting or helper tool) and propose it to the owner as a side track
  (an issue) before writing a shallow test.
- Keep the code modular: feature folders, small sub-states instead of more fields on `ShaleApp`.
- **Loose coupling** (DEV-241, [ADR-0090](docs/decisions/0090-loose-coupling.md)): design every new module and
  system so that its data and rules know no view, editor, file format, server or add-on; these come in through a
  small interface. A tight coupling needs a strong argument and **the owner's own approval before it is built**; no
  session or helper approves it, also not as "decided by the orchestrator". What is coupled today stays until the
  core is split (#1633): do not break it, do not take it apart on the side, make it no worse; new parts reach it
  through a thin adapter.
- **Docs and screenshots**: every change checks README, `docs/FEATURES.md`, the specs,
  `CHANGELOG.md` (or `docs/changelog-pending/`) and the screenshots in `docs/screenshots/`, and
  updates what it made stale.
- **User guide**: the user guide is a Shale vault (DEV-018, raba/shale#182). Every change that
  adds, changes or removes a feature or a setting updates the guide's notes, its settings
  reference, and the screenshots and videos that show it, in the same change.
- **Releases**: every tag bumps the version (semver, `Cargo.toml` and `Cargo.lock`); a release has
  notes in `CHANGELOG.md` for everything since the previous release. Use `scripts/make-tag.sh` and
  `scripts/make-release.sh`, which do both (see Forgejo above).
