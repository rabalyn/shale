---
name: lead
description: Orchestrate a batch of Shale issues from one session in batch mode (one local dev/<name> branch, one implementing subagent per issue in its own worktree, review, merge into the batch, check it with targeted tests, send the main orchestrator a ready message; the main orchestrator alone integrates in dev/integration and lands, clean up). Use when the owner hands over several issues at once, a label or milestone to work through, or says "lead", "orchestrate" or "work these issues".
---

# Lead session (FORGE-022)

You plan, start the subagents, review, merge their work into the batch and hand the finished batch to
the main orchestrator, who is the only session that runs `scripts/land.sh` (#974, FORGE-033; if you
ARE the main orchestrator, see "Main orchestrator" at the end). You do not write the code yourself. Follow `CLAUDE.md` throughout, above all "Sessions side by side"
(FORGE-021) and FORGE-011.

**Batch mode is the rule, for every orchestrator** (#859). Landing is slow (every podman suite runs),
so nothing lands per lane, per issue or per part, and **you never run `scripts/land.sh`** (landing or
`--check-only`) unless you are the main orchestrator (#974). All the work of a session goes to **one**
local branch `dev/<name>`; you check it with fmt, clippy and the tests of what it touched, send
`ready: dev/<name> at <sha>, issues #…` to the main orchestrator and idle. The main orchestrator
merges every ready branch into `dev/integration` and lands that once.

## 1. Plan (in the main checkout, which stays on `main`)

1. `git fetch origin`; read each issue (`gh issue view N -R rabalyn/shale --comments`) and the spec
   rows it touches in `docs/spec/`.
2. Drop issues that another session already claimed (a comment or a `claude/*-N` branch,
   `git branch -a --list '*-N'`). Claim the rest with a comment naming the branch you will use.
3. Make the batch branch from the current `origin/main`, without switching the main checkout:
   `git branch dev/<name> origin/main` (`<name>` says what the batch is, e.g. `batch-2026-11-28`).
   It stays local: do not push it. Another orchestrator's `dev/*` branch is theirs.
4. Sort the issues into **independent** (different files or features: lanes run at the same time) and
   **dependent** (same files, or one needs the other: run in order, the second branched from
   `dev/<name>` after the first was merged into it). Two issues in the same area run in order even
   if they look independent: a conflict at the merge costs more than the wait.
5. Show the owner the plan (issue, branch, order) when it has more than three issues or a dependency
   you guessed; otherwise go ahead.

## 2. Start one subagent per issue (a lane)

The lane branch is `claude/<topic>-<N>` (the claim comment names it). It branches from the batch
branch, not from `origin/main`. How the worktree is made depends on the tool:

- **Claude (desktop or Code)**: start the subagent with `isolation: "worktree"`. A worktree you
  made by hand is refused for new files ("belongs to a different worktree"), because the subagent
  is rooted in your own worktree (#550). The isolated worktree is fresh, so its prompt's first
  step is `git fetch origin && git checkout -B claude/<topic>-<N> dev/<name>` (the batch branch is
  a local branch of the shared repository, so the worktree sees it) and a check that `git log -1`
  is the tip of `dev/<name>`. Its report names its worktree's absolute path and its branch.
- **opencode**, which has no such isolation: make the worktree yourself and give the subagent its
  absolute path:

  ```sh
  git worktree add .claude/worktrees/<topic>-<N> -b claude/<topic>-<N> dev/<name>
  ```

A lane whose previous issue is not in `dev/<name>` yet and which builds on it branches from that
lane's branch instead (`git merge-base --is-ancestor <prev-branch> dev/<name>` tells).

Start the subagent with the model the owner's instructions name for implementation work. It
starts with no context, so its prompt says:

- where it works: the isolated worktree (Claude), or the absolute path of the hand-made one
  (opencode); it works only there;
- the issue number and its text, and the spec rows by ID (a new spec ID is the next free one on its
  branch; a clash with another lane is renumbered when you merge);
- "follow `CLAUDE.md` in the worktree": spec first, tests named after the rule, no warnings, docs,
  user guide, screenshots and a `docs/changelog-pending/I<N>.md` entry;
- portable code and tests (DEV-049 in `CLAUDE.md`): no hardcoded paths, `/tmp`, ports or tools of one system;
- tests hold under load (DEV-130 in `CLAUDE.md`): no assertion on elapsed time or speed, count work instead;
- builds: every cargo command through `~/.cache/build-slot/build-slot.sh cargo …` (it shares two
  slots across all agents and sessions, with `CARGO_BUILD_JOBS` of 6 or less; waiting is normal),
  the one shared target folder on the build SSD for whoever holds the build turn
  (`CARGO_TARGET_DIR=$HOME/.cache/build-targets/turn-target`, `turn-cov` for instrumented coverage
  builds; never a target folder in a worktree, which lives on the system SSD; one cargo command at a
  time, as a parallel build would replace test binaries during a running test; the wrapper moves a
  target folder on the system disk there), and while developing only the targeted tests; before its commit once each `cargo fmt --check`,
  clippy and the tests of what it touched (targeted nextest filters, script tests; `sh .forgejo/scripts/env-tests.sh packages $(git merge-base origin/main HEAD) HEAD` names the packages, BUILD-055; the main
  orchestrator runs the full check on `dev/integration`);
- a new top-level module (`mod x;` in `src/main.rs`) also gets its line in `tools/loc-report/featuresets.toml`; `sh .forgejo/scripts/check-loc-featuresets.sh` checks it in a second, without compiling (DEV-063);
- commit with `Closes #N` (or `Refs #N` when the issue stays open), **do not run `land.sh`, do not
  push, do not comment on or close issues** (the main orchestrator closes a finished issue when the commit is merged into `dev/integration`), and report: the worktree path and
  branch, the commits, the spec IDs, what was checked (`cargo fmt --check`, clippy, `cargo nextest run`,
  run as `scripts/test-lock.sh run -- cargo nextest run …` after `--no-run`: one test run at a time on
  the machine, FORGE-031), what is left open.

Start the independent lanes together; do not poll them, wait for their reports.

## 3. Review each lane, then merge it into the batch

In the worktree path the subagent reported: `git log dev/<name>..HEAD`, `git diff dev/<name>...HEAD`
(the diffstat first: its file list must hold only this issue's files). Check against the issue and
the spec rows: the rows flipped to IS NOW with real test names, every code path tested, docs and
changelog updated, no stray files. Send findings back to the **same** subagent (continue its
session) rather than fixing them yourself; small wording fixes you may do. A subagent that
finished may resend its report; stop it with the task-stop tool once its work is committed.

When the lane is good, merge it into the batch, in a checkout of `dev/<name>` of your own (a
worktree below `.claude/worktrees/`, never the main checkout):

```sh
git merge --no-ff claude/<topic>-<N>
```

A conflict between lanes is resolved here (keep both sides; renumber a clashing spec ID on the lane
side: in the spec, the code comments and tests that name it, the changelog entry and the docs). The
next lane of a dependent issue branches from the new tip of `dev/<name>`. No `land.sh` for a lane.

## 4. Keep the batch current with origin/main

Whenever `origin/main` moves (another orchestrator landed, or a release tag; `git fetch origin` and
`git merge-base --is-ancestor origin/main dev/<name>` tell), merge it into `dev/<name>` and resolve
the conflicts there (keep both sides; renumber a clashing spec ID on the batch side, FORGE-010).
Lanes still running merge `dev/<name>` into their branches when they report. Do this before every
check and before the landing, so the check is of what will land.

## 5. Check the batch with targeted tests

**The slow checks run once, in the main orchestrator's shared tree (FORGE-040).** Tell it as soon as a
lane compiles (`compiles: <branch> at <sha>`), not only when it is finished; it merges all open lanes
into `dev/pool-<date>` and runs clippy, the cross-checks, all tests and the podman suites for all of
them. Where the text below names such a check, run it yourself only when the main orchestrator says so.

You do not run `scripts/land.sh`, not even `--check-only` (#974). On the tip of `dev/<name>` (in
your own checkout of it) run `cargo fmt --check`, `cargo clippy --all-targets --locked -- -D warnings`
and the tests of what the lanes touched (targeted `cargo nextest run` filters, the script tests
of changed scripts), through the build-slot wrapper (`~/.cache/build-slot/build-slot.sh cargo …`; two
slots for all sessions, so waiting is normal). Fix every failure together: send each to the lane that
owns the code (or fix a small one yourself), merge the fixes into `dev/<name>`, and merge `origin/main`
again if it moved. Never run two checks of your own at once. The full suite, the podman stacks and
the cross-checks run once, on `dev/integration`, by the main orchestrator (a landing of the very tree a `--check-only` passed within 12 hours skips the checks, FORGE-034; `--recheck` runs them anyway; if `origin/main` moved, the tree differs and everything runs again).

## 6. Report ready, then idle

When the batch is checked, merge the current `origin/main` into `dev/<name>` (step 4), resolve every conflict yourself (keep both sides, renumber your own clashing spec IDs) and re-run the targeted tests; the main orchestrator will not do that for you. Then send the main orchestrator (session messaging) **one** message:
`ready: dev/<name> at <sha>, issues #…`, then idle. A ready branch is frozen: do not push more
commits to it; a follow-up goes on a new branch from the current `origin/main`. When the main
orchestrator routes a failure back, fix it on the branch (the exception to "frozen"), check it with
targeted tests and send `ready: …` again with the new sha. After the main orchestrator landed,
merge the new `origin/main` into any work you continue.

## 7. Clean up and report (after the landing)

- You do not close issues: the main orchestrator closes each finished issue (`Closes #N`) as soon as
  its commit is merged into `dev/integration` (owner decision of 2026-12-12, FORGE-006). Comment on
  issues that stay open (what was done, what is left).
- Remove the worktrees you made for subagents, once each is no process's working directory, has no
  uncommitted change (`git -C <path> status --short`) and its branch is in `origin/main`
  (FORGE-021). A hand-made worktree: `git worktree remove .claude/worktrees/<topic>-<N>` and
  `git branch -d claude/<topic>-<N>`. An isolated one: `git worktree remove
  .claude/worktrees/agent-<id>`, then delete both branches, `claude/<topic>-<N>` and
  `worktree-agent-<id>` (the latter stays at the old base, so `git branch -d` works once it is in
  `origin/main`; check that first). `pgrep -f` matches its own command line, so look for other hits
  than that. Delete `dev/<name>` when it is in `origin/main`.
- Final report: per issue, landed / open / dropped and why, and the issues you opened, commented on
  or closed.

## Main orchestrator (when this session IS the designated one)

Today the session "MAIN ORCHESTRATOR" (FORGE-033, #974). Besides its own batch you integrate:

1. Keep a local branch `dev/integration` from `origin/main` (never pushed, no upstream; work in a
   worktree of your own, not the main checkout). Merge every `ready: <branch> at <sha>` into it
   (`git merge --no-ff <sha>`; diffstat first: the file list must hold only that branch's issues; a
   conflict is not yours to resolve: abort the merge and send the branch back, see step 3). Right
   after each merge close the issues its commits finish (`Closes #N`) with `gh issue close N -R
   rabalyn/shale -c …`, the comment naming the commit and the GitHub test branch
   `trial/batch-0.9.0` (owner decision of 2026-12-12, FORGE-006). If it turns out not to be done
   (a handback, a failed final check), reopen it; an issue with a running handback stays open
   until the fix is merged.
2. Merge `origin/main` into `dev/integration` whenever it moves, and before every check.
3. Check it as a whole, with every failure reported at once: `scripts/land.sh --check-only
   dev/integration` (through the build-slot wrapper; only you run it, one at a time), then
   `scripts/land.sh --rerun-failed dev/integration` for the fixes. For a change of Rust code the check also
   measures the total line coverage (DEV-128) and fails below the limit of DEV-010 right after the tests; the pass is recorded by the content of the code,
   which `make-tag.sh` and `make-release.sh` need. You resolve no conflict and fix no failure of another session: a branch that conflicts
   with `dev/integration` or fails the integrated check goes back to its owner with the details; the
   owner fixes it, merges `origin/main` again and sends a new `ready:` with the new sha, then you
   try again.
4. When every session is done and idle (no session still running, every one has sent `ready:`), land
   once: `scripts/land.sh dev/integration`. The owner gave a standing go, so there is no per-landing
   ask. One landing at a time; a conflict means `origin/main` moved: merge it in, check, land again.
   A red `main` is fixed first.
5. After the landing remove idle per-branch build folders (the owner's local helper), tell every
   session to merge the new `origin/main` before continuing, delete `dev/integration` when it is in `origin/main`, and report.
