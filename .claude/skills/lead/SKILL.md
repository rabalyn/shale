---
name: lead
description: Orchestrate a batch of Shale issues from one session in batch mode (one local dev/<name> branch, one implementing subagent per issue in its own worktree, review, merge into the batch, check the batch as a whole with scripts/land.sh --check-only, one landing after the owner's go, clean up). Use when the owner hands over several issues at once, a label or milestone to work through, or says "lead", "orchestrate" or "work these issues".
---

# Lead session (FORGE-022)

You plan, start the subagents, review, merge their work into the batch and land the batch once. You
do not write the code yourself. Follow `CLAUDE.md` throughout, above all "Sessions side by side"
(FORGE-021) and FORGE-011.

**Batch mode is the rule, for every orchestrator** (#859). Landing is slow (every podman suite runs),
so nothing lands per lane, per issue or per part. All the work of a session goes to **one** local
branch `dev/<name>`, the batch is checked as a whole, and `scripts/land.sh dev/<name>` runs **once**,
after the owner's go.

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
- builds: every cargo command through `~/.cache/build-slot/build-slot.sh cargo …` (it shares two
  slots across all agents and sessions, with `CARGO_BUILD_JOBS` of 6 or less; waiting is normal),
  its own `CARGO_TARGET_DIR` inside its worktree, a private `TMPDIR` for the full test run, and
  while developing only the targeted tests; before its commit once each `cargo fmt --check`,
  clippy and the full `cargo nextest run` (the whole batch gets the full check in step 5);
- commit with `Closes #N` (or `Refs #N` when the issue stays open), **do not run `land.sh`, do not
  push, do not comment on or close issues** (you do that), and report: the worktree path and
  branch, the commits, the spec IDs, what was checked, what is left open.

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

## 5. Check the batch as a whole

Run the full check of the batch, not one per lane:

```sh
scripts/land.sh --check-only dev/<name>
```

It merges the batch into the current `origin/main` in a worktree of its own, runs every check even
after one failed, and never pushes or moves `main` (FORGE-024). A failed run ends with every failed
step, test and podman suite and the log file of each, and writes the failed tests to
`<git dir>/land/failed-tests.txt`. Fix **all** failures together: send each to the lane that owns
the code (or fix a small one yourself), merge the fixes into `dev/<name>`, merge `origin/main` again
if it moved. Confirm the fixes with

```sh
scripts/land.sh --rerun-failed dev/<name>
```

which runs only the failed tests and the failed podman suites. Steps it does not run again (fmt,
clippy, a build error) it lists: repeat `--check-only` for them, and once more at the end, so that
the last full check is of the tip that will land. Builds go through the build-slot wrapper
(`~/.cache/build-slot/build-slot.sh scripts/land.sh …`); there are two slots for all sessions, so
your checks and your lanes' builds queue behind each other. Never run two checks of your own at
once.

## 6. Land once, after the owner's go

Report to the owner that the batch is green (the tip, the issues in it, what is left) and wait for
the go. Then:

```sh
scripts/land.sh dev/<name>
```

Only one landing at a time, across all sessions (another may be landing: wait for it). A conflict
means `origin/main` moved: merge it into `dev/<name>` (step 4), check the result and land again. A
red `main` is fixed first. A landing of the very tree a `--check-only` passed within 12 hours skips the checks (FORGE-034;
`--recheck` runs them anyway); if `origin/main` moved, the tree differs and everything runs again.

**Several orchestrators.** Each has its own batch and its own `dev/<name>`; nobody lands per part.
When the owner names one of them the **main orchestrator**, the others do not land: each finishes
and checks its batch (steps 1 to 5), hands its green tip (branch name and commit) to the main
orchestrator, and stays available for fixes. The main orchestrator merges the tips into its own
`dev/<name>` (resolving conflicts as in step 3), checks the combined batch as a whole, and does the
one landing after the owner's go. When the owner names none, the batches land one after the other,
each orchestrator merging the new `origin/main` into its batch (step 4) before its own check and
landing.

## 7. Clean up and report

- After the landing, close the issues the batch finished (`Closes #N` in its commits closes them
  when `main` reaches GitHub; otherwise `gh issue close N -R rabalyn/shale -c …` naming the
  commit) and comment on issues that stay open (what was done, what is left).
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
