# Performance of Shale

How fast Shale is, measured the same way on every release (raba/shale#343, spec rows BUILD-028
to BUILD-038). This folder holds the stored results, the flamegraphs, the page
[`index.html`](index.html) that draws them, and below the how-to, the schemas and the **baseline
analysis**: what was measured before any optimisation, and the weak spots it found (the work order
for whoever fixes them).

**Typing and resting** (#1104, #1105, #1106): what a key and an idle window cost, what the changes did and what
is left: [`typing-and-idle.md`](typing-and-idle.md), with charts of the results (`results-*.svg` in this folder).

## Running it

Everything needs a build with the cargo feature `bench`; no shipped build has it.

| What | Command |
|---|---|
| all scenarios (the `full` profile), result in `target/bench/<commit>.json` | `scripts/bench.sh` |
| a minute of it, small data (for development) | `scripts/bench.sh --profile quick` |
| the worst case (everything loaded at once) | `scripts/bench.sh --profile worst` |
| only scenarios whose ID contains a text; `=id` for exactly one; several, comma separated | `scripts/bench.sh --filter ui.frame` |
| flamegraphs of every scenario of the profile (or of `--filter`) into `docs/perf/flamegraphs/` (git-ignored: they are made again from any commit, and go with the release as an attachment, #400) | `scripts/bench.sh --flamegraph` |
| two commits, built and run in temporary worktrees (3 interleaved runs each), then compared | `scripts/bench-compare.sh <old> <new>` |
| two result files; several runs of one commit as one result | `shale --bench-compare old.json new.json --out dir`; `shale --bench-merge out.json run1.json run2.json` |
| the page `docs/perf/index.html` | `scripts/bench-report.sh` |

`scripts/bench.sh` builds with `--profile bench-release` (the release profile plus line tables, so
a flamegraph names functions and lines; `Cargo.toml`). Timings include the (small) cost of the
counting allocator. Run on a quiet computer: a second program on the same cores moves the numbers
by 10 % or more. `--iters N` sets the iterations of every scenario, `--min-ms MS` keeps measuring
until that much time has passed (flamegraphs use it).

**Flamegraphs** need `perf` (`kernel.perf_event_paranoid` of 2 or less lets it profile your own
processes) and `inferno` (`cargo install inferno`). Without them `bench.sh` says so and goes on.
Each scenario is profiled alone (`perf record -F 999 --call-graph dwarf`) and only the stacks
through the measured loop are kept: the data generation and the scenario's setup are not in the
picture. Reading one: the width of a box is the share of the time (the samples) spent in that
function **including everything it calls**; the stack grows upward, so the widest boxes right
above the bottom are where the time goes, and a wide box with little above it is time spent in
that function itself. Click a box to zoom, use the search to highlight a name. Look for a wide
plateau (one function doing a lot itself) or many thin towers (a loop that calls something
costly per item).

## Profiles

| Profile | What it runs | Use |
|---|---|---|
| `quick` | a part of the scenarios on small data (600 notes, 1500 messages), at most 5 iterations | landing, development: about a minute |
| `full` (default) | every scenario except `worst.*`, standard data (5000 notes, 20,000 messages, 5000 events, 3000 posts) | releases |
| `worst` | the `worst.*` scenarios: one window, everything loaded at once | releases |

Results of different profiles are never compared (the data differs): `--bench-compare` ends with
exit code 2.

**A release** (`scripts/make-release.sh`, via `scripts/bench-release.sh`) runs `full` and `worst`,
stores `docs/perf/results/vX.Y.Z.json` and `docs/perf/results-worst/vX.Y.Z.json`, compares each
with the highest earlier release that has one (`docs/perf/compare/vX.Y.Z.{md,json}`,
`vX.Y.Z-worst.{md,json}`), regenerates `index.html`, and puts all of it into the release commit.
A regression stops the release (`--allow-perf-regression` lets it pass, `--skip-bench` leaves the
step out). The step takes about ten minutes. **A flagged time regression is confirmed first**
(ADR-0031, BUILD-034): the stored comparison is one run of each side against a result of another
day, which at v0.7.0 flagged nine regressions that were all noise (#493). So the release measures
the flagged scenarios again, alone, against the previous release, X and Y interleaved, 5 runs
(`BENCH_RECHECK_RUNS`), and stops only if the regression shows again there. Allocations and peak
bytes are exact and stop the release without a re-run. The re-run is kept in
`docs/perf/compare/vX.Y.Z-recheck.{md,json}` (`-worst-recheck` for the worst profile) whatever it
found, and its numbers are commented on the release issue.

**Where performance is measured.** The only gate is the owner's workstation (the release step
above). GitHub runs the `full` profile on Linux, macOS and Windows after the release page is up
(job `bench` of `build.yml`, `scripts/bench-github.sh`): the result is kept as the release asset
`shale-bench-<version>-<system>.json`, compared with the previous release's asset of the *same
system*, and the odd findings are in that job's summary. That is statistics, read by a person: a
shared runner is noisy and its hardware changes, so it never fails or delays a release. Forgejo
measures nothing (its runner is a shared aarch64 machine). To see how a system developed, download
the assets of the releases and `shale --bench-compare` two of them.

**Flamegraphs are not in git** (#400). The Linux job of a release also renders the flamegraphs of the
scenarios its comparison flagged and of the slowest ones (at most 8) and attaches them to the release
as `shale-flamegraphs-<version>.tar.gz` (a folder `flamegraphs/` of `<scenario id>.svg`); the page
`docs/perf/index.html` links to the attachment of its latest release. They are made on GitHub because
the release page does not exist yet when `make-release.sh` ends. For a regression, make your own on
the workstation (step 5 below); `docs/perf/flamegraphs/` is git-ignored.

## The scenarios

IDs are stable; the first word is the module or feature. `L` = the large vault (5000 notes), the
long note is 200 KB. "UI frame" scenarios run `ShaleApp::run_frame` headless in an egui context
(1500 x 900 points) and also tessellate the shapes, as the real window does before painting; only
the GPU upload and drawing are left out. A frame has 16.7 ms at 60 Hz.

| ID | What one iteration does |
|---|---|
| `vault.open.small/large` | `Vault::open`: walk the folder, read and index every note |
| `vault.rescan.large` | `Vault::rescan` of an open, unchanged vault (what the 3-second timer does) |
| `vault.check.large`, `vault.check.problems` | the vault check for other systems (`vault_check::check`) of L, and of a folder of 600 unportable names |
| `markdown.scan.long` | links, tasks, tags, headings, math, footnotes and fences of the long note |
| `note.read.long` | one note of about 200 KiB of UTF-8 read through `vault::read_note_file` (#1320) |
| `note.save.long` | the same note saved through `Vault::save_checked`, the text alternating so each run writes (#1320) |
| `editor.highlight.long`, `editor.layout.long` | the editor's layout job of the long note; and the galley egui makes from it |
| `search.sidebar.large` | `Vault::search`, the sidebar search of a common word |
| `search.all.large`, `.hit.large`, `.wild.large`, `.wild.hit.large` | `search_all::note_hits`: a word no note has (reads everything), a word most have (stops at the limit), and the same with a wildcard |
| `index.backlinks.large`, `index.unlinked.large`, `index.tasks.large` | backlinks and unlinked mentions of the most linked note; the task list and the tag list |
| `graph.build.large`, `graph.layout.small/large` | `Vault::graph`; the graph view's own build and 10 physics steps |
| `ui.frame.idle.large` | a window on L with no note open, no input |
| `ui.frame.sidebar.large` | the same with every folder of the file list open |
| `ui.frame.editor.long` / `ui.type.editor.long` / `ui.scroll.editor.long` | the long note open in the editor: idle, one typed letter in the middle, one scroll step |
| `ui.frame.backlinks.large` | the most linked note open with the backlinks panel |
| `ui.frame.graph.small/large`, `ui.frame.tasks.large` | the graph view; the task view |
| `ui.frame.drawing.large`, `drawing.scene.large` | a drawing of 2000 elements in the window; parsing and writing its JSON |
| `ui.frame.math.note`, `ui.frame.tables.note`, `ui.frame.code.note` | a note of 300 formulas, 60 tables, 120 code blocks |
| `ui.frame.reading.long` | the long note in the reading view |
| `picker.fuzzy.large` | the quick switcher: 3 typed prefixes scored against all 5000 names |
| `ui.type.vim.long`, `vim.keys.long` | vim mode: a key per frame in the long note; 40 vim commands on the text |
| `syntax.highlight.long`, `math.typeset.formulas`, `table.parse.long` | the highlighter on the fenced blocks of the long note (uncached); 200 formulas typeset; the table parser |
| `startup.app.large` | `ShaleApp::build` on L and 3 frames |
| `startup.app.recovery.large` | the same with a crash's leftovers waiting: recovered notes and half-written temp files |
| `startup.recovery.rescue`, `startup.recovery.unseen` | writing 300 rescued notes; finding the unseen days of the recovery folder |
| `import.docx.big` | 3 Word files of 1.5 MB text imported through pandoc into a vault (needs pandoc) |
| `pdf.export.note.long`, `pdf.export.book.large`, `pdf.export.book.docx` | Shale's own PDF writer: the long note; a folder of 100 notes as a book; the imported Word notes as a book |
| `pdf.render.book` | hayro renders 6 pages of the book |
| `pdf.typst.folder.note`, `pdf.typst.engine.check` | the Typst export without its compile (EXT-228, ADR-0073): Shale's writer and the preparation of the input folder for the long note (the counts of the folder are asserted: no file copied), and the start of the Typst add-on's helper with its `engine/check` (skipped without the add-on) |
| `pdf.export.note.typst`, `pdf.export.book.typst` | the whole Typst export of the long note and of the large book through the installed add-on (folder, process start, compile; skipped without the add-on) |
| `pdf.tex.blocks.long`, `pdf.tex.engine` | the TeX export's parser (Shale's part); the engine run of its test document (the TeX program's time; skipped without `lualatex`) |
| `mail.sync.store.large` | what a sync does with the messages it fetched: save 20,000 messages and index them (the network is not in it) |
| `mail.open.large`, `mail.list.large`, `mail.search.large`, `mail.read.message`, `mail.index.rebuild.large` | opening the store; two pages of the list and the counts; full-text and wildcard search; reading 100 messages; rebuilding the index of 5000 messages |
| `ui.frame.mail.large` | the mail view with the 20,000-message inbox |
| `calendar.ics.parse.large`, `.write.large`, `calendar.store.load.large`, `calendar.occurrences.year.large`, `ui.frame.calendar.large` | 5000 events (a third repeating): parse, write, load a calendar, expand a year, the calendar view |
| `social.markup.html.large`, `social.mastodon.parse.large`, `social.bluesky.parse.large`, `social.index.add.large`, `social.index.search.large`, `ui.frame.social.large` | 3000 posts: HTML to Markdown; parsing both services' JSON; the local post index (add, search); the feed view |
| `git.sync.initial.large`, `git.sync.incremental.large`, `git.sync.pull.large` | `gitsync::sync` of L against a local bare repository: the first commit and push of 5000 notes; 50 edited notes; another computer pulling all of it |
| `git.lfs.sync.media` | six 4 MB files stored with git-LFS and uploaded (skipped without `git-lfs`) |
| `media.audio.decode` | decode and resample 60 s of audio (symphonia, rubato) |
| `recorder.encode` | 30 frames through the ffmpeg encoder of `--record` (skipped without `ffmpeg`) |
| `worst.startup`, `worst.frame.idle`, `worst.frame.typing`, `worst.views.cycle`, `worst.memory.growth` | the worst case below |

**The worst case** is one vault (L plus the Word files imported into it, a git repository with a
remote, a crash's leftovers in the recovery folder) with the 20,000-message inbox, the 5000-event
calendar and 3000 social posts loaded, the long note open beside its backlinks.
`worst.startup` starts the window on it; `worst.frame.idle` and `worst.frame.typing` are frames;
`worst.views.cycle` goes through every view (graph, tasks, mail, calendar, social, the note);
`worst.memory.growth` runs 1000 frames (typing, scrolling, view round every 100) twice, the
first as a warm-up, and reports in `retained_bytes` what the second left behind: steady growth
there is a leak or a cache without a limit. The result's `peak_rss_kb` of the `worst` profile is the
resident memory of the whole process.

### What is not measured, and why

Every module of `src/` that does work with data of its own has a scenario above. These are left
out on purpose:

- **The network**: `mail/imap_*`, `smtp_client`, `oauth`, `calendar/dav` (CalDAV), `social/mastodon`
  and `bluesky` calls, `import/tb_store` and `wl_drop` (Thunderbird, Wayland drops). Their pretend
  servers live in test-only code (they need a test-only certificate), and the time in them is the
  server's and the line's. What Shale does with the answers is measured (store, parse, index, view:
  `mail.*`, `calendar.*`, `social.*`). There is no `--stack` mode against the podman stacks of
  `tests/mail-env` and `tests/caldav-env`.
- **TeX**: the document writer needs the downloaded template sets, and the engine run needs
  `lualatex`: `pdf.tex.engine` is skipped without it, `pdf.tex.blocks.long` measures the parser.
- **The GPU and the system**: texture upload and drawing, audio output (`media/engine`, `output`:
  needs a sound card), video playback and `ffmpeg` cover art (`media/video`, `cover`), the clipboard
  and drag and drop (`import/wl_drop`, `app/drops`), system fonts (`fonts`), the keyring (`secrets`,
  `secret`), the instance lock and hand-over socket (`instance`), `opener`, `program`.
- **Dialogs and settings** (`dialog`, `settings*`, `data_usage`, `keys_ui`, `import/dialog`,
  `pdf/*_dialog`, `mail/dialog`, `mail/compose*`, `calendar/dialog`, `social/accounts_ui`): forms with
  no data of their own; a frame scenario draws them when they are open.
- **Small pure helpers** that a frame or another scenario already runs: `caption`, `colour_tags`,
  `cursor_style`, `embed_size`, `format`, `format_bar`, `key_badges`, `keys`, `layout`, `link_assist`,
  `link_preview`, `lists`, `theme`, `vault_path`, `jobs`, `script`.
- **`--screenshot`, `--record`, `--export-pdf`** as processes: `--export-pdf` is the same code as
  `pdf.export.*`, `--record` is `recorder.encode`.
- **Windows and macOS**: the harness runs on Linux (peak RSS is Linux only).

## The result files

`shale --bench out.json` writes (schema 2; `docs/perf/results/*.json` are such files; schema 1 files are read too: their scenarios are version 1, one run):

```json
{
  "schema": 2,
  "commit": "full sha",  "describe": "v0.6.0 or git describe", "date": "2026-11-18T10:00:00Z",
  "host": {"cpu": "…", "cores": 28, "os": "linux x86_64 6.x", "load": 3.2},   // load: one-minute load average at the end of the run, Linux
  "profile": "bench-release",           // the build profile (SHALE_BENCH_PROFILE), else release or debug
  "run": "full",                        // quick, full or worst
  "scenarios": [{"id": "vault.open.large", "iters": 5, "median_ns": 0, "p95_ns": 0, "min_ns": 0,
                 "allocs": 0, "alloc_bytes": 0, "peak_bytes": 0, "retained_bytes": 0,
                 "version": 1,                  // bumped when the scenario's definition changes (see Comparing)
                 "run_medians_ns": []}],        // only in a merged result: the median of each run
  "repeats": 1,                         // how many runs the result merges (--bench-merge)
  "skipped": [{"id": "import.docx.big", "reason": "pandoc is not installed …"}],
  "peak_rss_kb": 123456                 // VmHWM of the process, null off Linux
}
```

`allocs` and `alloc_bytes` are medians per iteration; `peak_bytes` is the largest of the
iterations (live bytes above the start of the iteration); `retained_bytes` is live bytes after the
last iteration minus before the first (what the iterations left behind; negative: they freed
memory). `SHALE_BENCH_COMMIT` and `SHALE_BENCH_DESCRIBE` set the header when the run is not inside
the repository.

## Comparing (for agents and releases)

`shale --bench-compare x.json y.json [--threshold 10] [--bytes-threshold 15] [--allocs-threshold 10] [--changed ID[,ID]] [--out dir]`,
X the older run, Y the newer one. Writes `dir/compare.md` and `dir/compare.json`, prints the summary
line and one `REGRESSION <id> <metric> <delta>` line per regression (and a `NOISY` line per scenario
to run again), and exits **0** (`ok` or `faster`), **1** (`regression`) or **2** (`error`: a missing
or unreadable file, a schema this build does not read, results of two profiles; `compare.json` then
holds `{"schema": 2, "verdict": "error", "exit_code": 2, "error": "…"}`).

### How a verdict is made (BUILD-036)

Two kinds of numbers, weighed differently:

| Metric | Kind | Rule |
|---|---|---|
| allocations per iteration (`allocs`) | **exact**: the same on every run, busy computer or not | `REGRESSION` above +10 %; `more`/`fewer` beyond ±2 %; a difference under 500 allocations is `ok` |
| peak bytes (`peak_bytes`) | **exact** | `REGRESSION` above +15 %; `larger`/`smaller` beyond ±5 %; under 64 KiB is `ok` |
| median time (`median_ns`) | **noisy**: a busy computer only makes it larger | needs the difference above the noise band (5 %) and 20 µs **and** the *spreads of X and Y not to overlap*; then `REGRESSION` above +10 %, else `slower`/`faster`. A difference inside the spread is `noisy` |

A side's spread is the range of the medians of its runs (`--runs`, merged by `--bench-merge`; the
time of a merged side is its *smallest* median, the best the computer managed); a single run has
the range from its fastest to its 95th percentile iteration. So repeated, interleaved runs make a
time verdict trustworthy on a busy computer, and an allocation or peak regression is a clear signal
without any repeat. A time regression under 30 % while a computer was busy (load above half its
cores) has `confidence` `low`: run it again. More allocations or memory in a scenario that got clearly
faster (a quadtree for the graph) is a `tradeoff`, listed, not a regression. A scenario whose `version` differs between X and Y
(next section) is `changed`: no verdict. A scenario only one file has is `added` or `removed`.

**Scenario versions.** Every scenario has a `version` in the result file (1 unless a file says
otherwise; schema 1 files have none). When a change to the harness makes a scenario measure
something else (`calendar.occurrences.year.large` is at version 2: it shifts its year every
iteration, because the calendar store now keeps the ranges it made), the harness bumps the
version in its definition (`Scenario::version`, `src/bench/scen_data.rs`), and every comparison across
the change says `changed`. For results made before the field existed, name the scenarios:
`--changed id[,id]` (also on `scripts/bench-compare.sh`).

**Quiet threads.** The allocation counters are the process's. Before a scenario's warm-up and its
measured loop the harness waits until no thread allocates (under 50 allocations in 100 ms, at most
10 s): a background job that a dropped window left behind would otherwise be counted into the next
scenario (`vault.check.large` showed three times its allocations after a fast graph frame).

### compare.json

```json
{"schema": 2, "verdict": "ok|faster|regression|error", "exit_code": 0,
 "x": {"commit": "", "describe": "", "date": "", "load": 3.2, "cores": 28, "repeats": 3}, "y": {…},
 "busy": false,                       // a computer was busy during a run: times are less steady
 "threshold_time_pct": 10, "threshold_bytes_pct": 15, "threshold_allocs_pct": 10,
 "regressions":  [{"id": "", "metric": "time|allocs|peak_bytes", "x": 0, "y": 0, "delta_pct": 0.0, "confidence": "high|low"}],  // the worst first
 "improvements": [{…same…}],          // the best first
 "tradeoffs": [{…same…}],             // more allocations/peak, but the time is clearly better: not a regression
 "noisy": ["id"],                     // time moved more than the threshold, inside the spread: run again with --filter
 "changed": [{"id": "", "reason": "version|--changed", "x_version": 1, "y_version": 2}],
 "skipped": [{"id": "", "side": "x|y|both", "reason": ""}],
 "summary": {"compared": 0, "faster": 0, "slower": 0, "regressions": 0, "noisy": 0, "changed": 0, "added": 0, "removed": 0},
 "rows": [{"id": "", "status": "both|changed|added|removed",
           "x_median_ns": 0, "y_median_ns": 0, "time_delta_pct": 0.0, "time_verdict": "ok|faster|slower|noisy|REGRESSION|changed|-",
           "x_range_ns": [0, 0], "y_range_ns": [0, 0],
           "x_allocs": 0, "y_allocs": 0, "allocs_delta_pct": 0.0, "allocs_verdict": "ok|fewer|more|REGRESSION|tradeoff|changed|-",
           "x_peak_bytes": 0, "y_peak_bytes": 0, "bytes_delta_pct": 0.0, "bytes_verdict": "ok|smaller|larger|REGRESSION|tradeoff|changed|-",
           "x_version": 1, "y_version": 1}]}
```

`compare.md` is for people: the verdict, the regressions, the 15 best improvements, the noisy and
changed scenarios, the skipped ones, then the table of every scenario; the last line is the summary.

### scripts/bench-compare.sh

`scripts/bench-compare.sh <X> <Y> [--profile quick|full|worst] [--runs N] [--filter IDS] [--changed IDS] [--max-load L] [--flamegraphs] [--out DIR]`
does the whole round: a temporary worktree and a `bench-release` build per commit (the comparison
itself is made by the harness of the checkout the script is in, so X and Y may be older than
`--bench-merge`), then `--runs` runs of each side (default 3, `worst` 2) **interleaved** (X, Y, Y,
X, X, Y …: a busy minute hits both sides alike), `--bench-merge` per side, `--bench-compare`. The
output folder (default `target/bench-compare-out`) has `x.json`, `y.json`, `runs/`, `compare.md`,
`compare.json`. `--max-load L` waits (at most `--max-wait`, default 600 s) before each run until
the one-minute load average is below `L`. `--filter` takes IDs or parts of IDs, comma separated
(`=id` for exactly one): measure only those. With `--flamegraphs` it renders, for the regressed,
the noisy and the best improved scenarios (at most `--flame-max`, default 6), `flamegraphs/x/<id>.svg`,
`flamegraphs/y/<id>.svg` and `flamegraphs/diff/<id>.svg` (`inferno-diff-folded`: red is more
time in Y) in the output folder, never in git. The same exit codes as `--bench-compare`; a failure
before the comparison (a commit without the harness, a failed build or run) writes
`compare.json` with `verdict: "error"` and exits 2. Cost: three builds and `2 × runs` runs; the
`full` profile takes about ten minutes a run on a quiet computer, so give the whole thing the better
part of an hour (run it in the background).

## Agent playbook: a performance check in a release or after a fix

What an agent does, and in this order. Everything is a command; nothing needs a person.

1. **A release does it for you.** `scripts/make-release.sh` runs `scripts/bench-release.sh` in the
   release worktree: `full` twice (`BENCH_RUNS`, merged) and `worst` once (`BENCH_WORST_RUNS`),
   compared with the last release's stored result into `docs/perf/compare/vX.Y.Z.{md,json}` and
   `vX.Y.Z-worst.{md,json}` (the same `compare.json` as below). **Time regressions are run again by
   the step itself** (4 below, `--runs 5`, interleaved, against the previous release, the numbers in
   `vX.Y.Z[-worst]-recheck.{md,json}` and on the release issue): a "regression" that the re-run does
   not show is noise and the release goes on, saying so. When something is confirmed (or is an
   allocation or peak regression) it ends with "performance regression" and the lines `<id> <metric>
   <x> -> <y> (<delta> %, confidence …)`. Go on at 5. `--allow-perf-regression` lets the release
   pass (also when the re-run confirmed it): only with the reason in the release issue (step 6), `--skip-bench` leaves the step out and
   says so. After the release, GitHub's job `bench` adds the statistics of the three systems
   (job summary, release asset); they are for reading, not a gate.
2. **A fix or a branch** (is it faster, did it break something): `scripts/bench-compare.sh <before>
   <after> --profile quick` (about 15 minutes with the three runs; `full` for what `quick` lacks,
   `worst` for the worst case; `--max-load 12` on a shared computer).
3. **Read `compare.json`, and only that**: `jq '{verdict, regressions, noisy, changed, busy}' compare.json`.
   - `verdict` `ok` or `faster` and exit 0: done; `improvements` says what got better.
   - `error` (exit 2): `error` says why; fix the cause (a commit older than the harness, a
     failed build), do not retry blindly.
   - `regression` (exit 1): `regressions` is sorted, the worst first. An `allocs` or `peak_bytes`
     entry is certain (the numbers are exact). A `time` entry with `confidence` `high` has spreads
     that do not overlap, so it is very probably real; `low` means a busy computer and less than
     30 %: run it again (4).
   - `noisy` lists scenarios whose time moved over the threshold *inside* the spread: not a regression, but
     look at them again (4) before a release.
   - `changed` scenarios have no verdict by design; `skipped` ones lacked a tool (pandoc, ffmpeg,
     lualatex, git-lfs) on one side: not a failure.
4. **Run the flagged scenarios again, alone** (a release does this for its flagged time
   regressions), quiet if you can:
   `scripts/bench-compare.sh <X> <Y> --profile full --runs 5 --filter =id1,=id2 --max-load 8`
   (the profile of the flagged scenario: `worst.*` is `worst`). A regression that stays is real.
   A `noisy` one that vanishes was noise.
5. **Find the cause.** The same command with `--flamegraphs` writes `flamegraphs/x`, `y` and
   `diff` of the regressed scenarios into the output folder (needs perf, `inferno`, `jq`;
   `kernel.perf_event_paranoid` 2 or less). Open `diff/<id>.svg` first: the red boxes are code that
   takes more of the time in Y (read the flamegraph section above); then the Y flamegraph for the
   whole stack and `git diff <X>..<Y> -- <file of that function>`. Do not commit these SVGs.
6. **Open an issue with the numbers** (`gh issue create -R rabalyn/shale`, label `performance` when it
   exists): the scenario, the metric, X and Y values and the delta (from `compare.json`), the two commits,
   the number of runs and the load (`x.load`, `y.load`), what the diff flamegraph shows (function names,
   `file:line`), and the command that reproduces it. For a release, say in it that and why the
   release went on with `--allow-perf-regression`, or fix first and release again (a red check is
   fixed in a branch, landed, then the next release is made; never tag by hand).
7. **After the fix**, step 2 again against the commit before it; keep the numbers in the issue's
   closing comment.

Rules of thumb: trust `allocs` and `peak_bytes` anywhere; trust a `time` verdict from three or more
interleaved runs; never trust a single run on a computer with a load average above half its cores;
never compare across a `changed` scenario or across profiles.

To check a fix quickly: `shale --bench out.json --filter <id> --iters 20` measures one scenario.

## Baseline: how it is now

Made by `scripts/bench.sh` (`--profile full`) and `scripts/bench.sh --profile worst` on commit
`4ec690f131` (`v0.6.0-16-g4ec690f`), 2026-11-18, build profile `bench-release`
(`docs/perf/results/baseline-4ec690f.json`, `docs/perf/results-worst/baseline-4ec690f.json`).
Host: Intel(R) Core(TM) i7-14700KF, 28 threads, linux x86_64 7.3.4-1-cachyos, **load average 7.31** at the end
of the `full` run (28.89 at the end of `worst`).

> **A shared computer.** Other builds and tests ran on the same 28 threads while these were
> measured (see the load averages above). Frame scenarios repeated within about 25 %, the scenarios
> that write files or start programs (git, mail, import, vault open) within a factor of two between
> runs on this computer; the allocation counts and peak bytes do not depend on the load at all (the
> same on every run). `Min` is the steadier of the two time columns. The baseline is for ranking
> and for the order of magnitude; for "did my fix help" run `scripts/bench-compare.sh` on a quiet
> computer and trust only differences above 30 %.

Time budgets: one frame at 60 Hz is **16.7 ms**; a click should answer within 100 ms; a start
within a second or two. `Allocs` and `Allocated` are per iteration; `Kept` is `retained_bytes`
(what the iterations left alive; see the file schema). Peak resident memory of the whole `full` run:
354 MiB; of the `worst` run: 671 MiB.

### Every scenario (full profile)

| Scenario | Median | Min | Allocs | Allocated | Peak | Kept |
|---|---:|---:|---:|---:|---:|---:|
| `vault.open.small` | 7.1 ms | 7.0 ms | 46 k | 6.8 MiB | 2.2 MiB | 640 B |
| `vault.open.large` | 154.9 ms | 154.0 ms | 931 k | 141.4 MiB | 47.9 MiB | 160 B |
| `vault.rescan.large` | 512.9 ms | 501.3 ms | 179 k | 8.6 MiB | 1.4 MiB | 320 B |
| `markdown.scan.long` | 1.8 ms | 1.7 ms | 4434 | 1.7 MiB | 234.8 KiB | 640 B |
| `editor.highlight.long` | 5.2 ms | 5.1 ms | 4464 | 13.9 MiB | 10.1 MiB | 640 B |
| `editor.layout.long` | 74.7 ms | 73.2 ms | 288 k | 150.3 MiB | 44.6 MiB | 3.9 MiB |
| `search.sidebar.large` | 89.4 ms | 88.9 ms | 35 k | 5.1 MiB | 4.3 MiB | 320 B |
| `search.all.large` | 101.5 ms | 101.2 ms | 5007 | 112.7 KiB | 33 B | 320 B |
| `search.all.hit.large` | 87.7 µs | 87.4 µs | 126 | 14.6 KiB | 8.5 KiB | 320 B |
| `search.all.wild.large` | 195.3 ms | 190.5 ms | 1.3 M | 564.7 MiB | 14.3 KiB | 160 B |
| `search.all.wild.hit.large` | 140.6 µs | 138.6 µs | 1205 | 518.0 KiB | 15.9 KiB | 320 B |
| `index.backlinks.large` | 26.8 ms | 26.6 ms | 349 k | 14.8 MiB | 1.8 MiB | 320 B |
| `index.unlinked.large` | 27.6 ms | 26.6 ms | 206 k | 35.7 MiB | 112.2 KiB | 160 B |
| `index.tasks.large` | 75.5 ms | 74.4 ms | 2.6 M | 103.1 MiB | 6.6 MiB | 320 B |
| `graph.build.large` | 24.1 ms | 23.9 ms | 405 k | 25.3 MiB | 6.0 MiB | 320 B |
| `graph.layout.small` | 4.4 ms | 4.3 ms | 20 k | 1.2 MiB | 280.2 KiB | 320 B |
| `graph.layout.large` | 778.2 ms | 752.2 ms | 405 k | 26.2 MiB | 6.0 MiB | 96 B |
| `ui.frame.idle.large` | 110.6 ms | 107.7 ms | 2.8 M | 139.2 MiB | 5.8 MiB | -38.7 MiB |
| `ui.frame.sidebar.large` | 132.0 ms | 128.4 ms | 2.8 M | 145.1 MiB | 7.0 MiB | 960 B |
| `ui.frame.editor.long` | 189.9 ms | 130.4 ms | 2.8 M | 171.3 MiB | 18.7 MiB | 960 B |
| `ui.frame.backlinks.large` | 470.6 ms | 446.4 ms | 3.5 M | 174.0 MiB | 5.8 MiB | 960 B |
| `ui.type.editor.long` | 161.3 ms | 158.5 ms | 2.8 M | 198.8 MiB | 21.5 MiB | 2.5 MiB |
| `ui.scroll.editor.long` | 133.8 ms | 131.7 ms | 2.7 M | 173.5 MiB | 18.7 MiB | 3.8 KiB |
| `ui.frame.graph.small` | 3.8 ms | 3.7 ms | 71 k | 11.2 MiB | 4.3 MiB | 960 B |
| `ui.frame.graph.large` | 312.9 ms | 309.0 ms | 2.5 M | 191.5 MiB | 47.9 MiB | -42.7 MiB |
| `ui.frame.tasks.large` | 566.5 ms | 541.0 ms | 6.0 M | 263.5 MiB | 5.8 MiB | 960 B |
| `vault.check.large` | 3.1 ms | 3.0 ms | 57 k | 2.4 MiB | 26.9 KiB | 320 B |
| `vault.check.problems` | 617.5 µs | 597.9 µs | 14 k | 796.4 KiB | 341.4 KiB | 640 B |
| `startup.recovery.rescue` | 2.2 ms | 2.1 ms | 6931 | 2.8 MiB | 6.3 KiB | 160 B |
| `startup.recovery.unseen` | 554.7 µs | 547.6 µs | 1857 | 119.5 KiB | 19.5 KiB | 640 B |
| `startup.app.large` | 1.25 s | 1.25 s | 25.3 M | 1.48 GiB | 96.2 MiB | 96 B |
| `startup.app.recovery.large` | 1.25 s | 1.25 s | 25.2 M | 1.48 GiB | 96.2 MiB | 96 B |
| `syntax.highlight.long` | 2.1 ms | 2.0 ms | 36 k | 1.1 MiB | 16.2 KiB | 10.6 KiB |
| `math.typeset.formulas` | 887.9 µs | 839.5 µs | 14 k | 892.3 KiB | 339.0 KiB | 1.3 MiB |
| `table.parse.long` | 2.7 ms | 2.6 ms | 32 k | 13.9 MiB | 129.5 KiB | 640 B |
| `vim.keys.long` | 2.7 ms | 2.6 ms | 77 | 34.2 MiB | 801.4 KiB | 640 B |
| `drawing.scene.large` | 2.1 ms | 2.1 ms | 13 k | 5.4 MiB | 2.8 MiB | 320 B |
| `ui.frame.drawing.large` | 107.4 ms | 105.8 ms | 2.7 M | 156.5 MiB | 8.5 MiB | 640 B |
| `ui.frame.math.note` | 1.2 ms | 1.1 ms | 6986 | 3.8 MiB | 1.7 MiB | 640 B |
| `ui.frame.tables.note` | 993.5 µs | 961.8 µs | 6814 | 2.2 MiB | 776.7 KiB | 640 B |
| `ui.frame.code.note` | 1.4 ms | 1.4 ms | 7916 | 4.0 MiB | 1.1 MiB | 640 B |
| `ui.type.vim.long` | 131.9 ms | 129.8 ms | 2.7 M | 174.7 MiB | 18.7 MiB | 832 B |
| `ui.frame.reading.long` | 124.1 ms | 122.6 ms | 3.0 M | 157.9 MiB | 7.0 MiB | 640 B |
| `picker.fuzzy.large` | 1.1 ms | 1.1 ms | 30 k | 431.1 KiB | 39 B | 640 B |
| `media.audio.decode` | 69.2 ms | 68.3 ms | 2452 | 10.3 MiB | 156.0 KiB | 160 B |
| `recorder.encode` | 164.2 ms | 162.9 ms | 112 | 107.4 KiB | 102.0 KiB | 96 B |
| `mail.sync.store.large` | 1.30 s | 1.30 s | 2.8 M | 302.9 MiB | 995.9 KiB | 80 B |
| `mail.open.large` | 239.0 ms | 237.7 ms | 160 k | 12.0 MiB | 4.4 MiB | 160 B |
| `mail.list.large` | 9.7 ms | 9.5 ms | 3093 | 366.1 KiB | 105.9 KiB | 640 B |
| `mail.search.large` | 24.6 ms | 24.4 ms | 809 | 91.9 KiB | 26.5 KiB | 320 B |
| `mail.read.message` | 664.9 µs | 657.3 µs | 13 k | 1.5 MiB | 17.6 KiB | 320 B |
| `mail.index.rebuild.large` | 443.1 ms | 443.1 ms | 698 k | 85.5 MiB | 1.3 MiB | 4.8 KiB |
| `ui.frame.mail.large` | 2.1 ms | 2.0 ms | 68 k | 3.5 MiB | 397.9 KiB | 960 B |
| `calendar.ics.parse.large` | 8.7 ms | 8.6 ms | 211 k | 17.8 MiB | 10.0 MiB | 320 B |
| `calendar.ics.write.large` | 15.5 ms | 15.4 ms | 434 k | 22.9 MiB | 3.9 MiB | 320 B |
| `calendar.store.load.large` | 8.9 ms | 8.8 ms | 211 k | 19.3 MiB | 11.6 MiB | 320 B |
| `calendar.occurrences.year.large` | 59.6 ms | 59.3 ms | 138 k | 11.6 MiB | 4.9 MiB | 160 B |
| `ui.frame.calendar.large` | 17.3 ms | 17.2 ms | 151 k | 7.1 MiB | 1021.4 KiB | 960 B |
| `social.markup.html.large` | 7.9 ms | 7.8 ms | 232 k | 11.8 MiB | 2.2 KiB | 320 B |
| `social.mastodon.parse.large` | 7.4 ms | 7.3 ms | 201 k | 10.9 MiB | 2.5 KiB | 320 B |
| `social.bluesky.parse.large` | 1.4 ms | 1.4 ms | 39 k | 2.5 MiB | 1.3 KiB | 320 B |
| `social.index.add.large` | 111.9 ms | 111.2 ms | 158 k | 21.9 MiB | 3.6 KiB | 96 B |
| `social.index.search.large` | 3.2 ms | 3.2 ms | 1540 | 305.6 KiB | 77.5 KiB | 320 B |
| `ui.frame.social.large` | 39.7 ms | 39.1 ms | 336 k | 49.1 MiB | 1.7 MiB | 960 B |
| `import.docx.big` | 3.55 s | 3.52 s | 4233 | 19.8 MiB | 4.9 MiB | 64 B |
| `pdf.export.note.long` | 113.1 ms | 112.5 ms | 767 k | 87.7 MiB | 8.9 MiB | 160 B |
| `pdf.export.book.large` | 174.8 ms | 174.3 ms | 1.3 M | 161.4 MiB | 16.3 MiB | 96 B |
| `pdf.export.book.docx` | 1.02 s | 1.02 s | 9.6 M | 959.4 MiB | 79.7 MiB | 96 B |
| `pdf.render.book` | 10.9 ms | 10.9 ms | 11 k | 50.9 MiB | 16.9 MiB | 96 B |
| `pdf.tex.blocks.long` | 3.3 ms | 3.2 ms | 41 k | 10.6 MiB | 734.9 KiB | 640 B |
| `git.sync.initial.large` | 763.0 ms | 763.0 ms | 12 k | 1.6 MiB | 287.2 KiB | 32 B |
| `git.sync.incremental.large` | 102.5 ms | 102.0 ms | 14 k | 1.7 MiB | 33.2 KiB | 160 B |
| `git.sync.pull.large` | 250.6 ms | 250.6 ms | 20 k | 2.5 MiB | 614.9 KiB | 32 B |
| `git.lfs.sync.media` | 1.30 s | 1.30 s | 12 k | 1.1 MiB | 39.2 KiB | 32 B |

Skipped here (no failure):

- `pdf.tex.engine`: no TeX for the engine run: the TeX of this computer: no lualatex in PATH

### The worst case (worst profile)

| Scenario | Median | Min | Allocs | Allocated | Peak | Kept |
|---|---:|---:|---:|---:|---:|---:|
| `worst.startup` | 2.55 s | 2.55 s | 55.0 M | 3.15 GiB | 131.1 MiB | 96 B |
| `worst.frame.idle` | 136.3 ms | 133.1 ms | 2.8 M | 176.9 MiB | 19.1 MiB | 1.9 KiB |
| `worst.frame.typing` | 163.3 ms | 159.0 ms | 2.8 M | 203.4 MiB | 21.9 MiB | 2.5 MiB |
| `worst.views.cycle` | 3.67 s | 3.63 s | 40.2 M | 2.87 GiB | 216.6 MiB | 118.3 MiB |
| `worst.memory.growth` | 561.08 s | 561.08 s | 3376.1 M | 219.35 GiB | 190.6 MiB | 510.9 KiB |

`worst.memory.growth` runs 1000 frames after one warm-up run of the same 1000; its `Kept` is what
the second run left behind.

## Before/after (phase 2)

> **Commit names.** The branch was rewritten before it landed, only to drop the flamegraph SVGs
> (#400); the code is the same. The results and file names below keep the names they were measured
> with: `c82f693` is `44413e1` in the history, `4858dc5` is `46136af` and `c4918fe` is `41689dc`
> (`4ec690f` kept its name). To repeat the comparison: `scripts/bench-compare.sh 44413e1 46136af`.

Three results: the **baseline** (`4ec690f`, above, a single run), **X** = `c82f693` (the harness
merged with the then-current `main`, before the fixes of #377 to #386; it already had the editor
cache of #372) and **Y** = `4858dc5` (the fixes, plus the benchmark tooling of BUILD-036/037). X and Y
were run three times each (`worst`: twice), interleaved, with `scripts/bench-compare.sh c82f693
4858dc5` on a shared 28-thread computer (load average 3 to 11 before a run; 22.9 and 16.7 at the end
of the `full` runs of X and Y, so the times carry the spread of the runs: the full tables are
[`compare/c82f693-4858dc5.md`](compare/c82f693-4858dc5.md) and `-worst.md`; `.json` for tools; stored
results `results/c82f693.json`, `results/4858dc5.json` and the same in `results-worst/`). Medians
(the best of the runs); allocations per iteration; the verdict is that of `compare.json`.

| Scenario | Baseline | X | Y | Allocations X -> Y | Verdict (time / allocs) |
|---|---:|---:|---:|---:|---|
| `ui.frame.idle.large` | 110.59 ms | 30.64 ms | **0.75 ms** | 208,909 -> 2,698 | faster / fewer |
| `ui.frame.sidebar.large` | 131.95 ms | 47.47 ms | 17.38 ms | 267,905 -> 61,694 | faster / fewer |
| `ui.frame.editor.long` | 189.95 ms | 31.72 ms | **1.57 ms** | 208,033 -> 3,845 | faster / fewer |
| `ui.type.editor.long` | 161.28 ms | 124.73 ms | 30.51 ms | 2,835,784 -> 150,303 | faster / fewer |
| `ui.scroll.editor.long` | 133.81 ms | 31.75 ms | **1.60 ms** | 208,162 -> 3,969 | faster / fewer |
| `ui.frame.backlinks.large` | 470.61 ms | 357.18 ms | **10.07 ms** | 606,655 -> 52,527 | faster / fewer |
| `ui.frame.tasks.large` | 566.46 ms | 485.71 ms | **1.15 ms** | 3,491,247 -> 4,235 | faster / fewer |
| `ui.frame.graph.small` | 3.80 ms | 1.71 ms | **2.43 ms** | 2,449 -> 5,455 | REGRESSION / REGRESSION |
| `ui.frame.graph.large` | 312.91 ms | 230.13 ms | 25.25 ms | 2,328 -> 17,934 | faster / tradeoff |
| `ui.frame.drawing.large` | 107.38 ms | 35.16 ms | **4.75 ms** | 227,559 -> 21,353 | faster / fewer |
| `ui.frame.reading.long` | 124.08 ms | 34.46 ms | **4.32 ms** | 246,634 -> 42,446 | faster / fewer |
| `ui.frame.calendar.large` | 17.30 ms | 14.72 ms | **0.82 ms** | 82,658 -> 3,154 | faster / fewer |
| `ui.frame.social.large` | 39.73 ms | 35.37 ms | **0.81 ms** | 267,283 -> 11,065 | faster / fewer |
| `ui.frame.math.note` / `tables.note` / `code.note` | 1.15 / 0.99 / 1.41 ms | 0.47 / 0.44 / 0.50 ms | 0.19 / 0.15 / 0.18 ms | about 2,900 -> 800 | faster / fewer |
| `ui.frame.mail.large` | 2.10 ms | 0.23 ms | 0.23 ms | 2,327 -> 2,327 | ok / ok |
| `vault.open.large` | 154.94 ms | 144.93 ms | 72.77 ms | 931,321 -> 857,572 | faster / fewer |
| `vault.rescan.large` | 512.86 ms | 496.77 ms | 8.34 ms | 179,432 -> 100,634 | faster / fewer |
| `startup.app.large` | 1.25 s | 580.09 ms | 131.05 ms | 7,525,894 -> 1,639,701 | faster / fewer |
| `worst.startup` | 2.55 s | 1.32 s | 752.32 ms | 9,908,881 -> 4,963,539 | faster / fewer |
| `worst.frame.idle` | 136.28 ms | 34.55 ms | **1.55 ms** | 220,420 -> 3,919 | faster / fewer |
| `worst.frame.typing` | 163.29 ms | 127.38 ms | 30.78 ms | 2,852,985 -> 150,425 | faster / fewer |
| `worst.views.cycle` | 3.67 s | 2.56 s | 140.59 ms | 9,695,705 -> 378,064 | faster / fewer |
| `worst.memory.growth` (1000 frames, twice) | 561.08 s | 139.88 s | 27.63 s | 1,059 M -> 111 M | faster / fewer |

**Bold** = inside the 16.7 ms budget of a frame at 60 Hz. Still over it: `ui.frame.sidebar.large`
(17.4 ms, every folder open), `ui.type.editor.long` and `worst.frame.typing` (30 ms: a keystroke
in a 200 KB note, #375), `ui.frame.graph.large` (25 ms, bounded by the 6 ms budget of the physics
plus the drawing of 5000 nodes). Overall verdict of the `full` comparison: `regression`
(exit code 1) by three scenarios (below), 35 scenarios faster, 9 noisy, 1 changed; `worst`:
`faster` (exit 0), all five.

What the comparison flags, and what it is:

- `ui.frame.graph.small` (+42 % time, +123 % allocations; 1.7 -> 2.4 ms) and `graph.layout.small`
  (+50 % time and +51 % allocations: 10 steps of 200 notes, 4.1 -> 6.2 ms): a real regression of
  #382: the new force routine (`graph_tree::forces`) allocates per step even below 300 notes,
  where the old pair loop did not. Small in absolute terms, a few hundred microseconds a frame.
- `index.unlinked.large` +79 % peak bytes (112 -> 200 KiB): the per-note cache (#377) keeps its
  result; the time is 30 % lower and allocations 38 % fewer (inside the spread of the runs, so the
  time says `noisy`). Accepted.
- `ui.frame.graph.large` / `graph.layout.large`: more allocations (the quadtree) for 9 to 5 times less
  time: `tradeoff`, not a regression. `worst.startup`: 5.8 % more peak for half the time.
- `calendar.occurrences.year.large` is `changed` (version 2, see above) and has no verdict.
- Noisy (moved over 10 % inside the spread, shared computer): `index.backlinks.large`,
  `math.typeset.formulas`, `table.parse.long`, `social.index.add.large`, `pdf.export.note.long`
  (the last two are I/O and compression bound).

A first comparison of `c4918fe` itself (before the harness waited for quiet threads) said 19
regressions in scenarios nobody touched (`syntax.highlight.long`, `table.parse.long`, ...): a
background job left behind by a fast graph frame was counted into the following scenarios'
allocations. See "Quiet threads" above; this is why Y is `4858dc5` and not `c4918fe`.

## What the baseline says: the weak spots, in the order to fix them

Ranked by what a person feels: a frame over 16.7 ms is a stutter, over 100 ms is a freeze. The
flamegraph of every scenario was made with `scripts/bench.sh --flamegraph` at `4ec690f`
(`docs/perf/flamegraphs/<id>.svg`, not kept in git, #400; check out `4ec690f` and run it again to
see them); the percentages below are shares of the measured loop of the named
scenario, read from them (`perf`, frame pointers, a software clock; sums over 3 s or more).
`file:line` is the definition of the function to change.

**The headline: with a 5000-note vault every frame of the window costs 110.6 ms with nothing
happening** (`ui.frame.idle.large`; 2.8 M allocations per frame, about seven times the budget of the whole
frame; 110 to 150 ms on every run), and **starting Shale on it takes
1.25 s** (`startup.app.large`, 25.3 M allocations, 96.2 MiB peak; the worst case
2.55 s). A typed letter in a 200 KB note takes 161.3 ms, a scroll step
133.8 ms, the graph view 312.9 ms a frame, the task view 566.5 ms. The causes of the window-wide cost
are few, and all but the graph are the same two mistakes: **work that depends on the whole vault is
redone every frame** (PERF-001 says it must not be) and **paths are compared and sorted as
strings and as `Path` components** (PERF-002). Everything below is measured, not guessed.

| # | Weak spot | Where (file:line) | Evidence | Fix |
|---|---|---|---|---|
| 1 | **The status bar counts the open tasks every frame**: `all_tasks()` clones every task of every note and sorts them with a comparator that builds two lower-cased path strings per comparison | `src/layout.rs:951` calls `Vault::all_tasks` `src/vault.rs:711` (comparator `:713`) | 37 to 60 % of every window frame at 5000 notes: idle 53 %, editor 45 %, typing 39 %, sidebar 52 %, drawing 53 %, the first frame of start-up 61 %. `index.tasks.large` is the same call: 75.5 ms, 2.6 M allocations | Count the open tasks once per `vault.generation` (PERF-001); never sort to count; where a sorted list is needed sort with `sort_by_cached_key` or by an index, not by allocating in the comparator (the same comparator is in `src/vault.rs:393`, `:649` and `:690`) Status: **Fixed** in phase 2 (`vault_cache.rs`, sorts with cached keys; #377). |
| 2 | **Backlinks and unlinked mentions of the open note are computed every frame** (right panel and status bar), each reading the text of every note | `src/panels.rs:514` `Vault::backlinks` `src/vault.rs:632`, `src/panels.rs:515` `Vault::unlinked_mentions` `:654`, `src/layout.rs:932` (`backlinks().len()` for the status bar) | `unlinked_mentions` 16 to 19 % of an idle frame, a note with few links; backlinks 26.8 ms and unlinked 27.6 ms per call in `index.backlinks.large`/`index.unlinked.large` | Compute per (note, `vault.generation`) and keep the result; unlinked mentions could be searched lazily when the panel section is opened Status: **Fixed** in phase 2: per note and vault state in `VaultCache`, unlinked mentions skip notes without the name (#377). |
| 3 | **Looking up a file by path is a linear search over `PathBuf == &Path`**, which compares component by component, and it is called per row | `Vault::file` `src/vault.rs:547` (called from `src/panels.rs:625` `mention_block`, `:416`, `:687`, `:717`) | a note with many backlinks (`ui.frame.backlinks.large`, 470.6 ms a frame): 56 % in `mention_block`, 48 % of it `PathBuf::eq`. The task view `ui.frame.tasks.large` (566.5 ms) pays the same per task group: 48 % in `Components::next_back` | A `HashMap<PathBuf, usize>` of the files built with `rebuild_name_index` (`src/vault.rs:460`) Status: **Fixed** in phase 2: `Vault::file` is a hash lookup (#378). |
| 4 | **The 3-second rescan runs on the window's thread and has a quadratic check** | `src/app.rs:2726` calls `ShaleApp::rescan` `:1352`, `Vault::rescan` `src/vault.rs:381`; the `any(\|o\| o.rel == f.rel)` check at `:401` is the quadratic part, the sort at `:393` allocates per comparison | `vault.rescan.large` 512.9 ms (15 to 20 % of the time of every frame scenario, a stall of that length every 3 s; 95 % of the scan is path comparison) | A `HashSet` of the old paths (PERF-002), `sort_by_cached_key`, and the scan as a background job (JOB-001) that hands over its result Status: **Fixed on the window's thread** (40 ms instead of 513 ms, no quadratic check, cached sort keys; #378). Not moved to a background job: 40 ms every 3 s does not need one. |
| 5 | **The editor rebuilds the layout job of the whole note every frame**, though the text did not change | `src/editor.rs:1712` (the `layouter` closure: `highlight_with_math` `:268`, `make_room_for_numbers` `:494`) | `ui.frame.editor.long` 189.9 ms and `ui.type.editor.long` 161.3 ms: the editor is 14 to 25 % of the frame, 9 to 15 % in the layouter itself; the galley (egui's text layout, `editor.layout.long` 74.7 ms) is what a keystroke must pay, but a frame without an edit should pay nothing | Keep the `LayoutJob`/galley by (text hash, width, fonts, preview range) and rebuild only when one changes; lay out only the visible part of a 200 KB note Status: **Covered by #372** (the editor keeps the laid-out note): `ui.frame.editor.long` 190 ms -> 2.8 ms. A keystroke in a very large note is #375, open. |
| 6 | **The graph's physics is quadratic and runs three steps every frame** | `GraphView::step` `src/graph.rs:124`, called three times per frame at `:193` | `ui.frame.graph.large` 312.9 ms (63 % in `step`); `graph.layout.large` 778.2 ms for 10 steps (97 %); PERF-003 already says "a few hundred notes" | A grid or Barnes-Hut repulsion, steps bounded by a time budget, stop when the energy is low (`:193` keeps going while it is above 0.05), a smaller sample for the local graph Status: **Fixed** in phase 2: quadtree repulsion above 300 notes, a 6 ms budget for the steps (#382). |
| 7 | **Opening a vault parses every note on one thread, and the window waits for it** | `Vault::open` `src/vault.rs:356` → `rescan` → `reparse` `:520`: `markdown::find_links` `src/markdown.rs:161` (31 %), `find_tags` `:363` (28 %), `find_tasks` `:254` (11 %), `inline_code_ranges` `:104` (10 %), `Vault::resolve` (6 %) | `vault.open.large` 154.9 ms (931 k allocations, 47.9 MiB); `startup.app.large` 1.25 s (its first frame is 61 % fix 1; 5 frames are in it) | Parse on worker threads (the notes are independent), open the window first and index in the background (JOB-001), scan each line once for links, tags, tasks and code spans instead of four times Status: **Partly fixed**: the notes are parsed on up to 8 threads (#384); the walk and the reading of the files are still on one thread, and the window still waits for the index. |
| 8 | **Search over the vault is a lower-casing scan of every line, and it runs again every frame while a query is typed** | `Vault::search` `src/vault.rs:731` (`markdown::find_ci` `src/markdown.rs:991`: 80 %), called per frame at `src/panels.rs:339`; `search_all::wildcard_find` `src/search_all.rs:66` builds a `Vec<(usize, char)>` per line (41 %) | `search.sidebar.large` 89.4 ms; `search.all.large` (a word no note has) 101.5 ms; with a wildcard 195.3 ms and 1.3 M allocations; a word most notes have stops at the limit of hits: 87.7 µs | Search on the key press (not every frame), on a worker thread; lower-case each note once when it is indexed; no allocation per line Status: **Partly fixed**: the sidebar search is kept per query and vault state, ASCII lines are searched without being taken apart, `wildcard_find` keeps its buffers (#379). Not on a worker thread. |
| 9 | **The task view builds and lays out every task every frame** | `src/panels.rs:644` (`all_tasks()` again, 1), per-row `v.file` (3) | `ui.frame.tasks.large` 566.5 ms, 6.0 M allocations | 1 and 3, then `ScrollArea::show_rows` (only the visible rows) Status: **Fixed** in phase 2: the cached task list and only the visible rows (#377). |
| 10 | **The calendar view recomputes the occurrences every frame** | `CalendarStore::occurrences` `src/calendar/store.rs:450` sorts `Occ` (50 % in the sort) over `ics::occurrences` `src/calendar/ics.rs:613` (`localtime_r` per occurrence) | `calendar.occurrences.year.large` 59.6 ms; `ui.frame.calendar.large` 17.3 ms a frame | Cache per (`generation`, range); `sort_by_cached_key`; one time-zone lookup per event, not per occurrence Status: **Fixed** in phase 2: the occurrences of a range are kept until the events change (#380). |
| 11 | **Opening the mail store checks the whole index every time** | `db::quick_check` `src/mail/db.rs:180` (SQLite's `quick_check` with the FTS integrity check), called from `prepare_index` `src/mail/store.rs:660` (`MailStore::open` `:211`), and `reconcile` `src/mail/store.rs:703` | `mail.open.large` 239.0 ms for 20,000 messages: 73 % `quick_check`, 26 % `reconcile`; grows with the inbox | Check only after an unclean shutdown or on request, `reconcile` from the directory's change time; it is on a background job already, so the window does not freeze, but the inbox is empty for that long Status: **Partly fixed**: `reconcile` asks for the known messages once per folder (#385); `quick_check` stays (it is MAIL-006's integrity check, the owner decided on 2026-11-19); the open starts with the first frame of the window as the task "Checking the mail index…" (JOB-015), so the index is ready before the mail view is opened and the view shows a spinner meanwhile. |
| 12 | **Feed view: thousands of posts are laid out each frame** | `ShaleApp::social_view` `src/app/social.rs:16` (91 % of the frame) | `ui.frame.social.large` 39.7 ms for 3000 posts (336 k allocations); `social.index.add.large` 111.9 ms for 3000 posts (the FTS writes: `src/social/post_index.rs:115`) | Virtualise the list (`show_rows` with measured heights); batch the index writes off the window's thread Status: **Fixed** in phase 2: posts far from the view keep their measured space, the index writes with prepared statements (#381). |
| 13 | **Memory that stays**: typing keeps about 86 KB per key in a 200 KB note; a round through the views keeps tens of MB the first times | typing: the undo history (suspect: `History::checkpoint` `src/undo.rs:119`, which keeps a copy of the note and the steps of the edits); views: not found yet | `ui.type.editor.long` kept 2.5 MiB in 30 keys; `worst.frame.typing` 2.5 MiB; `worst.views.cycle` kept 118.3 MiB in 3 rounds, yet `worst.memory.growth` 510.9 KiB in 1000 frames with 10 rounds: it is a first-visit cost, not a leak, but 40 MB per round is worth a look (suspects: the graph, the mail list, the feed) | Store undo steps as diffs; find what the first visit of a view keeps with `retained_bytes` per view (add scenarios) Status: **No unbounded growth found** (#383): typing keeps nothing that grows; the 118 MiB of `worst.views.cycle` is the first visit of the graph (60 MiB), the feed (174 MiB, freed again) and the long note's galley (44 MiB), all bounded. |
| 14 | **PDF export spends a third of its time compressing** | `deflate` `src/pdf/write.rs:443` (`compress_to_vec_zlib(…, 6)`), `Page::text` | `pdf.export.note.long` 113.1 ms (38 % `miniz_oxide`), `pdf.export.book.docx` 1.02 s (9.6 M allocations, 79.7 MiB) | Level 1 to 3 for page streams, compress on worker threads; fewer allocations per drawn line Status: **Partly fixed**: the bundled fonts are compressed once per run (#386); level 6 stays, because level 3 saves 10 % of the time for 3 to 5 % more bytes and level 1 saves 18 % for 24 to 40 % more. |

Smaller things the numbers show:

- `search.sidebar.large`, `index.*`, `graph.build.large` (24.1 ms) and the sorts in 1 all call
  `rel_to_string(..).to_lowercase()` in a comparator; one `sort_by_cached_key` helper fixes them all.
- `startup.app.recovery.large` is not slower than `startup.app.large`: a crash's leftovers cost
  nothing at start-up (`startup.recovery.*` are 2.2 ms and 554.7 µs). The vault check
  is 3.1 ms for 5000 notes.
- Fine as they are (well under a frame): `markdown.scan.long` 1.8 ms, `ui.frame.math.note`
  1.2 ms, `ui.frame.tables.note` 993.5 µs, `ui.frame.code.note` 1.4 ms, `ui.frame.mail.large` 2.1 ms (the
  list is virtualised), `mail.list.large` 9.7 ms, `mail.search.large` 24.6 ms (SQLite FTS), `vim.keys.long`
  2.7 ms, `table.parse.long` 2.7 ms, `syntax.highlight.long` 2.1 ms, `pdf.render.book` 10.9 ms, `calendar.ics.parse.large`
  8.7 ms, `social.*.parse.large`, `media.audio.decode` 69.2 ms for 60 s of sound.
- Time that is not Shale's: `import.docx.big` (3.55 s) is pandoc, `git.sync.*` and `git.lfs.sync.media` are
  git, `recorder.encode` is ffmpeg; their `allocs` are the harness's own glue.
- `mail.sync.store.large` (1.30 s for 20,000 messages, 2.8 M allocations) is the MIME parse
  for the search index (`shale::mail::parse` 42 %) and a file per message; it runs in the sync job.

**Phase 2 (commits after the merge of `origin/main`, 2026-11-19):** the fixes above are in. The benchmark
scenario `calendar.occurrences.year.large` now shifts its year by a day each iteration, because the
store keeps the ranges it made and the old scenario would have measured the cache; it is version 2
now, so a comparison across the change says `changed`.

**Status after phase 2** (see "Before/after"): weak spots 1, 2, 3, 4, 5 (editor cache, #372), 6, 9, 10
and 12 are fixed; 7 (the vault open waits for the index), 8 (search not on a worker thread), 11
(`quick_check`, the owner decides) and 14 (PDF compression level) are partly fixed; 13 found no
growth. Open: a keystroke in a very large note (30 ms, #375) and the small-graph regression of #382
(issue below). The file list with every folder open is fixed by phase 3.

**Phase 3, the file list (#398, PERF-011).** Measured again on the `bench-release` build (frame
pointers) of the commit before the fix: `ui.frame.sidebar.large` (5000 notes, every folder open)
took **30 to 38 ms** and 61,842 allocations a frame (63 to 71 ms on a busy computer; the 17.4 ms
above were from before the window changed: #573, #583). Where it went, from the flamegraph (shares of
the measured loop; the rest is the drawing of the visible rows, about 14 %, and egui):

| Share | Where |
|---|---|
| 92 % | `ShaleApp::file_explorer` -> `ShaleApp::tree` (`src/panels.rs:212`), once per open folder |
| 67 % | `ShaleApp::sorted_files_in` (`src/panels.rs:139`): `v.files.iter().filter(\|f\| f.rel.parent() == Some(dir))` walks **every file of the vault for every open folder** (folders x 5000 files, 54 % in the closure, 26 % in `Path::parent`, 23 % in `Components::parse_next_component_back`, 17 % in `Rev<Components>::eq_by`), then sorts and lower-cases the display name twice per comparison (2.4 %) and allocates a `PathBuf` and a `String` per file |
| 14 % | `tree_row` (`src/panels.rs`): a galley, the guides and the arrow of every one of the 5000+ rows, though only 30 are in view, plus `allocate_exact_size` / `allocate_response` (13 %) and the tessellation of what was painted (4.5 %) |

So the cost was `O(folders x files)` for the filter and `O(rows)` for the drawing, both every frame.
The fix: `tree_rows::TreeRows` (`src/tree_rows.rs`) makes the flat list of rows once per state (vault
`uid`, scans merged, `generation`, the sort setting, the open folders) with one pass over the vault
and one lower-casing per name; the list draws only the rows in view and a 150 point margin
(`ShaleApp::tree`, all rows are 26 points high, so two spaces stand for the others); a keyboard
selection out of the drawn rows is scrolled to with `scroll_to_rect`. After: **0.2 to 0.4 ms and
1,321 allocations a frame** (a frame of the file list costs the rows in view, not the vault).

| `ui.frame.sidebar.large` | before | after |
|---|---|---|
| time | 30.1 / 31.6 / 37.9 ms | 0.43 / 0.41 / 0.21 ms |
| allocations | 61,842 | 1,321 |
| peak | 1.6 MiB | 0.65 MiB |

### How to use this list

1. Fix 1, 2, 3 and 4 first: they are small, they are the same kind of change (a cache keyed by
   `vault.generation`, a path index, no allocation in comparators) and together they should take the
   idle frame of a 5000-note vault from 110.6 ms to a few milliseconds; `ui.frame.idle.large`,
   `ui.frame.sidebar.large`, `ui.frame.editor.long`, `ui.type.editor.long`, `ui.scroll.editor.long`,
   `ui.frame.backlinks.large`, `ui.frame.drawing.large`, `startup.app.large`, `vault.rescan.large`,
   `index.tasks.large` show it. Then 5 (the editor), 7 (start-up) and 6 (the graph).
2. After each fix: `scripts/bench-compare.sh <before> HEAD --profile quick`, then keep the faster
   numbers: a release stores them in `results/` and stops on a regression.
3. A new feature that can be slow with a lot of data gets a scenario in `src/bench/` (the ID
   rules and the data generators are there, `docs/spec/engineering.md` BUILD-028).

## The math report

A developer tool of the same build (DEV-057): `cargo run --features bench -- --math-report <vault>` prints the TeX commands and environments of the vault's formulas that Shale's math does not draw, most used first. It reads the notes and changes nothing.

## Measuring the real window from outside (#1104, DEV-127)

`shale --bench` runs `ShaleApp::run_frame` in an egui context without a window (BUILD-029): no event loop, no repaint
timers, no GPU, no background thread of the window, a vault without add-on notes, one frame per event. It cannot show what
a person feels or what an idle window costs. `scripts/perf-window/` measures the shipped binary (build with
`--profile bench-release`, no `bench` feature; any version, because nothing is built into it) in a real window on a private
display:

| What | Command |
|---|---|
| a synthetic vault (1500 notes, about 2000 links, 60 % Zammad ticket notes, German text; the same seed gives the same bytes) | `scripts/perf-window/make-vault.py OUT [--repo]` |
| one run: idle, typing, navigating, graph | `scripts/perf-window/measure.py run --binary B --vault V --out-dir D --label L --scenario type-short [--display xvfb\|kwin] [--cores 8-11] [--opt layout=r3cal] [--flame NAME]` |
| the speed and CPU baseline (#1668, DEV-237): all runs, resumable | `scripts/perf-window/baseline.py run --out DIR --binary B [--addons DIR] [--deadline "YYYY-MM-DD HH:MM"] [--check-only] [--retry-failed] [--no-frame-log]` |
| what is done and what failed; the tables | `scripts/perf-window/baseline.py status --out DIR`, `baseline.py report --out DIR` |
| notes with many links and backlinks (#1673, DEV-238) | `scripts/perf-window/baseline.py run --table links --out DIR --binary B [--cases out-10 ...] [--repeats 1]`; `status` and `report` take `--table links` too |
| a table of a result file | `scripts/perf-window/measure.py summarize D/*.json` |
| its own tests (no display needed) | `bash scripts/test-perf-window.sh` |

The run copies the vault, starts a private D-Bus daemon and a private display (Xvfb with Mesa's software GL, or
`kwin_wayland --virtual --xwayland` with the real GPU), a new HOME and XDG folders, no ssh-agent, no network
(`unshare -rn`), sends keys, clicks and wheel steps with XTest and logs the XDamage events of the window on the same clock
(`xrig.c`, built with `cc`). Layouts of the right sidebar are made with a settings file
(`--opt layout=default|r3|r3cal|r3graph|r3wgraph|none`): `r3` is outline, links and backlinks, each its own view.
Everything it started is stopped by process ID at the end.

Measured: key to painted frame (the first frame after a key and the last one within 60 ms), frames per key and per minute,
CPU of every thread (`/proc/PID/task/*/schedstat`, every 20 ms), user instructions (`perf stat -p`), voluntary context
switches, child processes seen (a poll: a lower bound), the CPU tail after the last key. **Limits**: damage events are
what the display saw, not the program's own swap count; Xvfb has no window manager (no minimise, so "hidden" is only
measured on kwin); on Xvfb the drawing is Mesa's software GL (`WGPU_BACKEND=gl`, there is no lavapipe and no DRI3), whose
threads (`llvmpipe-*`) are listed apart from the program's own; latency numbers move with other work on the machine, so CPU
time and instructions are the numbers to compare, and every run records the load average. A profile run (`--flame`) is a run
of its own: its latency numbers are not used.

### The frame log: what Shale itself says about its frames (PERF-081)

`shale --frame-log <new file> <vault>` writes one line for every frame the window draws (also in a `--screenshot` run):

```
# shale-frame-log 1 clock=monotonic columns=start_ns,app_us,prev_frame_us
8123456789012,2310,
8123473456789,1874,4120
```

- `start_ns`: the start of Shale's part of the frame. With `clock=monotonic` (Linux) it is the clock of `xrig.c`, so the lines
  can be laid over the key and damage times of the run above; with `clock=start` (macOS, Windows) it counts from the start of the log.
- `app_us`: Shale's own `logic` and `ui`.
- `prev_frame_us`: eframe's figure for the **previous** line's frame, with tessellation and painting and without the waits for
  the display; empty when there is none. After a time the window was hidden it can belong to an older frame.

**Shale draws only when something changes**, so at rest there are next to no lines and "frames per second" is near 0: that is
right, not a stall. Read the time of a frame, and count frames per key or per action, not per second.

### The speed and CPU baseline (#1668, DEV-237)

`baseline.py` runs the table of scenarios over vaults of 100, 1,000 and 10,000 notes, three times each, drawn in software,
once on all cores and once with Shale on 4 slow cores (the stand-in for a weak computer). `--sizes`, `--scenarios`,
`--passes` and `--repeats` make a part of the table. What its numbers mean:

- **type-sync**: the run's copy of the vault ignores `.shale/state.json`, as **Exclude them** on the sync page does. The file names
  the open notes, and with a contact's note among them the personal-data check holds the whole push back (SYNC-092).
- **input to frame** (`summary.input_ms`): from the moment xrig sends a key, click or wheel step to the end of the first
  frame that starts after it, seen by XDamage from outside. A frame that was coming anyway (a blinking cursor) can be
  counted. An input without a frame within 5 s is counted apart.
- **frame interval**: the time between the starts of consecutive frames while input is steady (first input to 1 s after
  the last). It is not the cost of a frame: with keys every 125 ms an interval of 125 ms is the rhythm of the input.
- **frame cost** (`frame_log`, PERF-081): what the program writes itself. `app` is Shale's own part of the frame, `whole`
  is eframe's time for the frame without the waits for vsync. Only frames of the measured phases count.
- **start**: `first window` is the first frame in which the left side of the screen is no longer blank, `vault shown` the
  first frame whose left side is like the last one (ribbon and file tree), `quiet` the first second of 8 seconds with
  flat CPU (no second above twice the lowest plus 15 ms, none above 500 ms). The CPU split of this scenario is taken when
  the watching ends.
- **CPU**: run time of Shale's threads (`shale_ms`, of which `main_ms` on the main thread), of the software renderer's
  `llvmpipe-*` threads (`renderer_ms`) and of the child programs (`children_ms`). A thread that ends inside a phase is
  not counted.
- **memory**: PSS of Shale and every program it starts, sampled every second (peak and end, total, Shale, children), and
  the kernel's VmHWM, which also sees a short peak.

### Links and backlinks (#1673, DEV-238)

`--table links` asks whether anything grows with the number of links although only a screenful of the note is visible. One
vault of 10,116 notes (`links_vault.py OUT`) holds every case, so its size is not a second variable. A case is one start of
Shale with three measured actions (open and settle, scroll to the end and back, type 10 s), the four notes with many
backlinks are renamed too, each in a fresh copy of the vault. The right sidebar shows outgoing links, backlinks and the
local graph. Read `report/links.md` row by row from 10 to 10,000, and each links-out row against its control note (the same
words without brackets): what grows in both comes from the length of the text, what grows only with links is a finding and
gets its own issue. The three repeats are estimated at about 140 minutes (`--check-only` lists the runs and the estimate).

## How much memory does Shale need? (#1448, DEV-201 to DEV-221)

`scripts/perf-memory/` measures the memory of a real Shale and of everything it starts (add-on helpers, ffmpeg, pandoc, git, a TeX), one change at a
time from the same **base**: 1,000 notes, one ordinary note open, no account, no add-on. The result is one data file, `memory.jsonl` in the state folder (one JSON
line per run, schema 1; `memory.py publish` copies the complete attempts to `docs/perf/memory.jsonl`), and charts made from it by a script. Every size, number of runs, time, stop time and
limit is in one table, `scripts/perf-memory/points.toml`; an answer of the owner changes the table, not the code.

**What is measured, per process:** PSS (shared memory counted once) and RSS, VmSize and VmPeak (the address space that RLIMIT_AS and the limit of EXT-368
count), VmHWM (the kernel's own peak), and processor time. **Per point:** the *settled* value (processor use low and the total PSS within 1 % for 30 s, then
the median of 60 s of samples), the *peak* (the sample with the highest total PSS and its parts, plus the kernel's peaks per process), and per kind of
process the processor time in total and the most in any 15 and any 30 minutes. A point that does not settle is recorded as `did-not-settle` with the values of
its last window; one that takes longer than 2 hours as `longer-than`; a point whose program is missing (ffmpeg, pandoc, lualatex, an add-on helper) as `skipped`
with the reason. Nothing is downloaded.

**The points** (`memory.py list`): A1 to A6 vault size (100 to 50,000 notes, with and without pictures and PDFs; A5 and A6 open a note that shows many
pictures in a second phase), B1 to B5 one feature on (git sync with a local bare repository, Typst, LaTeX, XWiki, DokuWiki), D1 to D13 heavy work (a book of about
500 or 100 pages exported with the built-in writer, Typst, LaTeX or to Word; video; 10 and 50 tabs; the graph of 1,000, 10,000 and 50,000 notes, each twice: with Shale's default limit of
500 nodes (LINK-029) and with all nodes, the switch `show_all` of the graph tab). Part C (the size of the accounts, C1 to C8), D14 (the archive of a Matrix room) and the last points (E2, F, G, H) are described below. Stage 1 is what the limits of #1317 need (A2, D2, D3, D5, D6, C2, C4 to C8, D14, and E2 and H1 to H3, which measure the helpers' processor time and the cores), stage 2 the rest (A1, A3 to A6, B, D1, D4, D7 to D13, C1, C3, F, G, H4, H5).

### Running it

```sh
python3 scripts/perf-memory/memory.py tex                         # once: the TeX Live of the local test image for the LaTeX points (D3, D6, H3, G5, G6)
python3 scripts/perf-memory/memory.py estimate --stage 1          # runs and time (the table's estimates), with the longer settle, and the total with servers filled ahead
python3 scripts/perf-memory/memory.py estimate --stage 1 --measured   # read only: the measured minutes, seeding and servers' memory of the result file next to them
python3 scripts/perf-memory/memory.py dry-run --stage 1 --binary B --addons DIR [--tool ffmpeg=DIR …]
python3 scripts/perf-memory/memory.py start --stage 1 --binary B --addons DIR [--data FILE] [--tool lualatex=DIR] [--series SERIES_DIR]   # data and series default to the state folder
python3 scripts/perf-memory/memory.py status [--list]             # stage, done / failed / skipped / left, the current run, time left, alive
python3 scripts/perf-memory/memory.py stop                        # ends the stage after cleaning up
python3 scripts/perf-memory/memory.py publish                     # the complete attempts into docs/perf/memory.jsonl
python3 scripts/perf-memory/charts.py docs/perf/memory.jsonl --out docs/perf/memory-charts
```

`--binary` is a release build; `--addons` is a folder with the helpers `shale-source-<id>` and their `.toml` files built from the same commit (a point copies
only the helper it needs beside a copy of `shale`, where a shipped helper is found, EXT-083); `--tool NAME=FILE_OR_FOLDER` names ffmpeg, pandoc or lualatex.
Give `--build-version/--build-commit/--build-profile` (else the version is read from `shale --version`). The sizes are the table's; `dry-run` runs every point once
at the small sizes of `[dry_run]` with shortened settling into its own data file and lists ok, failed and skipped per point.

**Unattended.** `start` runs the stage as a systemd user service of its own (`shale-memory-….service`, DEV-225), so it does not end with the program or
terminal that started it, goes on when the kernel ends one of its processes for memory, and is started again after a crash, continuing with what is missing (a
point at which it crashed three times is left out until the next `start`; a reboot ends the service: run `start` again). `status` shows the service, `stop` stops
it and nothing else. The log is `harness.log` in the state folder `${XDG_STATE_HOME:-~/.local/state}/shale-memory`, one instance at a
time through a lock file there, and the service holds `systemd-inhibit --what=sleep:idle --mode=block`. **That inhibitor lock is the only thing that keeps the machine
awake:** it belongs to the process and is gone when the process ends; no system or desktop setting is changed. If the lock is refused, `start` does not start and says
so (`--without-sleep-lock` starts anyway). Each finished run is appended to the data file at once; starting the same stage again continues with what is missing (the
resume key is point, run, parameters, Shale version and commit, so two builds are never mixed); a failed or hung run is recorded and the stage goes on;
`--retry-failed` runs the failed ones again. A crash or reboot leaves a folder `shale-memory-…` behind; the next start removes it only if it is directly in the
configured folder, is no link, belongs to this user, carries the marker file and its recorded process is gone. `--run-root DIR` puts the run folders and all
scratch (`TMPDIR` = `DIR/tmp`) below a folder of your choice, for example on the build disk (DEV-226).

**Guards.** The harness refuses to run, and looks again before every run and about every 5 s during it, while a build or test run is going on (the test lock and build
slots of `scripts/test-lock.sh`, and `cargo`, `rustc` or `cargo-nextest` seen by name in `/proc/*/comm`), while less than 50 GB are free where the run folder is,
while MemAvailable is below what the point needs and, during a run, below 4 GB or under memory pressure. A build seen before a run is waited for (up to a limit, then the
point fails and the next one waits again); a build that starts during a run is a *disturbance* in the record and the run is repeated once; memory trouble ends the run as
failed and the stage waits for the machine to recover; a disk shortage stops the stage. Each run holds the machine's test lock, so no test run starts beside it. Every
wait has an upper limit, and what hangs is stopped by the process group of the harness's own child only. The run folder is below `/var/tmp` (on disk; `/tmp` is memory),
with its own HOME and XDG folders, no session bus, no ssh-agent and an explicit environment; the harness removes exactly the folders it made.

**Running out of memory (DEV-227).** Every measured Shale with its helpers has a control group of its own with a hard limit and no swap: the memory that is
available less what the point's test servers need less 4 GB, at most 16 GB (part G keeps its caps). The servers are limited too, and when the kernel has to end
something it takes Shale first, then a server, and only then the desktop's programs. A `run` or `dry-run` by hand starts itself in a scope of its own for this.

**Outcomes (DEV-229, DEV-230).** A run in which Shale reached its own limit is the result "needs more than X GB"
(an open bar in the charts, never averaged). A run in which a test server lost a process, the machine ran short or
Shale was swapped is `void`. Both are made once more; void twice is "not measurable on this machine".

**Growth (DEV-232).** Each settled value records `growth_kb_per_min`; A2, F1 and F2 settle for 5 minutes.

**Deadline (DEV-233).** `start --deadline "YYYY-MM-DD HH:MM"` starts no run that is expected to end after it, ends the
stage and lists what is missing in `status`.

**Trying the faults (DEV-234).** `python3 scripts/perf-memory/faults.py --dir <folder>` makes four faults with stand-in
programs (limits of at most 300 MB) and says whether each is handled.

**Servers filled ahead (DEV-231).** `start --prefilled DIR` (or `SHALE_MEMORY_PREFILLED`) uses the copies that
`prefill.py` made; `status` says whether a stage does.
`python3 scripts/perf-memory/prefill.py make --root DIR` (with `--tool matrix-seed=FILE` and `--zammad-upstream DIR`) makes them, two
at a time and at low priority; `status` lists them, `verify` restores, starts and counts them, `stop` ends a filling, `remove --only NAME`
is the only way one goes. A matrix server being filled does not wait for the disk after each commit (about 7 times as fast).

### The vaults, the book and the LaTeX template

`make-vault.py --pictures N` writes PNGs of 1600 x 1200 made from four generated base images whose files are about 0.1, 0.3, 0.6 and 1.2 MB (bands of seeded random bytes
do not compress), so a picture is as heavy to decode as a photo and about 0.5 MB on average: A5 (500 pictures) is about 0.3 GB and A6 (5,000 pictures and 500 PDFs) about 3 GB per
copy of the vault (the vault is made once per stage and copied for each run). The book (`--book-pages`) is the folder `Buch/` with chapters, headings, tables, formulas,
footnotes and pictures; `Buch-Einzelnote.md` is the same text as one note for the Word export. **LaTeX (D3, D6):** the harness writes Shale's own thesis set "Thesis (KOMA-Script)"
(TEX-051, class scrbook, from `assets/tex/sets/thesis/`) into the vault's `templates/tex/thesis/` (TEX-005) and exports with `--template thesis/thesis-book`, the same for both
lengths. The TeX Live behind `--tool lualatex=DIR` needs lualatex and the packages of `assets/tex/packages.txt` (among them koma-script, xcharter, roboto, csquotes, microtype,
babel, fontspec, hyperref, biber); a TeX without them makes the export fail and the point `failed` with the TeX's message.

**B1 (git sync).** The vault is a repository with a bare repository in the run folder as `origin`. Shale's confined git is allowed to read and write the folder of a local remote
(`sandbox::policies::git`, `Remote::Local`), so this works inside the rules. A repository that Shale did not make is not used until the person answers "Use git sync" (SYNC-076,
`git::known`): the harness writes that answer the way Shale stores it (the trust file in the run's data folder), and B1 checks after settling that Shale pushed to the remote.

### How it reads Shale's memory

Shale calls `PR_SET_DUMPABLE 0` (`src/secret.rs`), so another process of the same user may not read its `smaps_rollup`. It can be read from inside the user namespace, so
`memory.py` starts itself under `unshare -rn` and the display, Shale and the sampler all run there (no network as a side effect). Shale's protection is not changed. A
process is read only when it descends from a process the harness started and, for the root, has its HOME in the run folder. If the PSS of a process cannot be read it is
recorded as null with the reason and the run is not `ok`. A process that has ended between two reads (gone, a zombie) counts 0 and is no problem; one that still lives and
stays unreadable on a second try is. A child between `fork` and `exec` (the same program and command line as its parent) is not counted until it has executed, and an `exec` resets the
memory maxima of that process, so the address-space numbers of a helper are its own. The harness is the subreaper of its processes (`_one` sets the flag too), writes the list of the
processes it sampled into the run folder, and after every run, also one killed at the hard limit, stops what is left: the processes below it whose HOME is in the run folder and the
listed ones, by pid and start time, never anything else.

### What it does not show

- **Linux only.** macOS and Windows need another method.
- **Software drawing adds memory to Shale.** The display is Xvfb with Mesa's software GL; a real graphics card draws differently (the plan has a check, H4).
- **A process that lives shorter than the cheap sampling interval (0.2 s) is missed**, and nothing of it is in any number. A process seen once has the values of that pass.
- **The window is hardly driven.** The notes, tabs and the graph tab that a point needs are written into the vault's `.shale/state.json` before the start (NAV-026, NAV-044) and
  Shale restores them; only the picture note (A5, A6) and the video note (D7, D8) are opened with the quick switcher (Ctrl+O), a click starts the video, and the tabs are shown
  once each with Ctrl+PageDown. Exports are the command `shale export pdf|docx` (a second root of the sampler: the export runs in the command's own process, as in the dialog),
  not the dialog.
- **What a point checks after its work** (so that it never says `ok` for nothing): Shale's own state file holds the tabs and the open one (NAV-041: it is written at every tab
  change and at least every 5 s), the export wrote a non-empty file, an ffmpeg process played the video, B1 pushed to its remote. A run that fails a check is `failed` with that reason.
  For a person to look at, the dry run (or any run with `--series DIR`) leaves a small PNG of the virtual display before and after the work in the series folder.
- **An add-on that is on but unused may have no process at all.** A helper is started when something asks for it; a point B2 to B5 that finds no helper below Shale has measured
  Shale with the add-on installed and switched on, which is a valid result and not an error.
- The profile of the fence of `tests/ui-env/ui-env.sh` is a memory disk; `ui-env.sh run --profile DIR` keeps it on disk instead (DEV-206), which the account points use.

### Part C: the size of the accounts (DEV-208 to DEV-211)

One row of `points.toml` per kind and size (`C1-small` … `C8-large`, `D14`): Mail 1,000 to 200,000 messages (C1), Matrix 10 rooms with 1,000 messages to 2,000 rooms with 100,000 (C2, half of the
rooms encrypted), Mastodon 100 to 10,000 posts scrolled through (C3), CalDAV 100 to 20,000 events (C4), Zammad 22 to 5,000 tickets (C5), a Forgejo forge with 50 issues in 1 repository and 2,000 in 20 (C6),
a DokuWiki import of 100, 1,000 and 10,000 pages (C7), an XWiki push of 50, 500 and 2,000 pages (C8). `runs` is first syncs + restarts (3+3, 3+3, 2+3, 1+3; C6 3+3; C7 and C8 3, 3, 2 and no restart); `seed_minutes`
is the estimate of making and seeding the stack once. `memory.py estimate` and `status` count it. The data are made by `scripts/perf-memory/seed/` (its README); `memory.py` makes a copy of the stack for each row
(project `shale-<stack>-mem-<size>`), seeds it once, runs all runs of the row against it and takes it away with its volumes. It is all in podman's own storage and the run folder, both counted in the 50 GB rule.

```sh
python3 scripts/perf-memory/memory.py start --stage 1 --binary B --addons DIR --tool matrix-seed=PATH --zammad-upstream DIR
```

**What the stage needs besides the build.** The images of the stacks (`podman image exists`; nothing is pulled; the stage start prints what is missing and the points of that kind are `skipped` with the image's
name), the image of the fence (`ui-env.sh image-tag`), `--tool matrix-seed=PATH` for Matrix (else its points are `skipped`), `--zammad-upstream DIR` (the folder `tests/zammad-env/.work/upstream` of a checkout,
else the Zammad points are `skipped`: the first start of a copy would clone it from the internet), `--addons` with the helpers `caldav`, `forge`, `matrix`, `zammad`, `dokuwiki`, `xwiki`. XWiki (C8) needs the offline snapshot
of its stack (`~/.cache/shale-xwiki-env`; its copy only restores it, DEV-213) and is `skipped` without it.

**Where it runs.** The stage runs outside any namespace (podman and 127.0.0.1 are needed); a run of the old points under `unshare -rn`, a run of an account point under `podman unshare`, where Shale in the
container of `tests/ui-env` is readable (its container lies in a child user namespace of podman's) and podman works. The container is made by the harness itself under a name `shale-ui-run-mem-<token>` and the
label `shale.memory-harness=<token>`; the sampler reads only the `shale` below the first process of that container whose HOME is `/profile/home`, with `/profile` mounted from this run's folder (the second form
of the rule of DEV-201). Everything else of the container is not counted. A container or a stack copy that a crash left is removed at the next start, by name and label (and marker) of ours only.

**How the accounts get in** (not by clicks where Shale allows otherwise): mail, CalDAV, Zammad, Forgejo and Mastodon through the settings file and the pretend keyring (the shapes are in `accounts.py`'s
docstring, read in `src/config.rs`, `src/extension/accounts/model.rs` and `src/secrets/addon.rs`); Matrix through the sign-in dialog driven by xrig (`podman exec` with xrig mounted in) and the stack's pretend
browser; the DokuWiki import and the XWiki push by the command line of Shale (`shale import dokuwiki/import`, `shale publish xwiki`), which runs the same helper code as the window, as the root of the sampler.

**When a first sync is over:** mail, Mastodon, Zammad and DokuWiki by a count in the store (`syncwatch.py`'s docstring has each), calendar, forge and Matrix by *quiet* (`[accounts] quiet_min` minutes with the
tree idle and the store still, and growth since the start); XWiki by the exit of the push. After 2 hours the run is `longer-than` with the peak so far and the fraction reached. **What a first sync really
fetches:** mail the last 3 years of every folder it syncs; the post index at most 10,000 posts and 200 new ones per check, and only what the Feeds view scrolled to (so the workload scrolls); Matrix the
rooms of the sliding sync and the messages Shale pages in, not every room's whole history; Zammad every ticket of the query `state.name:*` (the account never asks first); the calendar the window of
120 days back and 400 ahead. Restarts are normal starts on a copy of the profile of the first first sync; a cut-off first sync is the state they start from, and their record says so. If the kept profile is
gone (a resume after a crash) it is made again by a first sync that is not recorded, or the restart fails with the reason.

**What is not verified yet** (nothing here was run in a container): the Matrix sign-in by `shale matrix-signin --legacy` (found beside the binary by `system_installer`, `src/extension/app/mod.rs:148`; the CLI syncs no room, the window restores the account at its start), the wheel position in the Feeds and forge lists, the XWiki proof (one GET per note), the shapes of the settings files (compared with the serde structs, named in `accounts.py`, never loaded
by Shale) and the PSS read of a container's process from `podman unshare` (tried only with a stand-in process). **Matrix:** no room is opened, so the number is the memory after sign-in and first sync with the room
list; the encrypted half of the rooms stays undecryptable (a fresh sign-in without the recovery key shows `Enter recovery key…`; no recovery is tried), and every Matrix record says both in `notes`. The forge
helper keeps its cache in memory only and works when a list is shown (a ForgeRef is not saved in `state.json`, so clicks choose the repository, see "The forge click"); the calendar helper holds its events in memory too. For both the proof is the
server's log of the copy (`requests_seen` in the record; Forgejo's copy logs at `Info`, `SHALE_FORGEJO_ENV_LOG_LEVEL`) plus quiet processors, and a run whose log shows nothing within `proof_wait_min` fails.
For the forge the log lines that count are the list requests of the view (`limit=30&page=N`), not the background "did anything change" request (`limit=1&since=`): the record has `pages_seen` and `last_page`.

**The forge click** (DEV-214). The tab `{"view": "forge"}` is restored from the vault's state file and shows the tree of the forge view (`src/forge/nav.rs`, FRG-296) with no list chosen. The list is opened by three clicks: the Forges icon of the ribbon (needed by a joint run, which starts on another tab), the row of the first favourite (it opens to its lists; the favourites are the repositories of the settings, `AccountEntry.repos`, so every repository of the seeding is one) and that row's "Issues". Where these are drawn is read from an unsampled start of Shale in script mode in the same fence and profile (`scripts/perf-memory/forgeview.py`): `shale --screenshot /out/locate.png --vault /vault --size 1360x840 --keys 'timeout:90|waitfor:@Forges: browse|click:@Forges: browse|waitfor:@<repository>|click:@<repository>|waitfor:@Issues|dump'`
prints `script: "Issues" at X,Y` for every drawn label (`src/script.rs`, `dump_texts` in `src/app.rs`). The sampled start clicks the three places with xrig; the same is done before every restart (the profile is the kept one). A click on an opened repository closes it, so what the vault's state file remembers of the opened rows (`tree_folds`) is taken out before the start that finds the places (`forget_folds`). **What the two starts share** (read in the source; the three clicks themselves were tried on the demo of the view, `--view forge`):
the window size (`--size` against the default of `src/main.rs`, 1360 x 840, `points.toml` `[accounts] window` for both); the settings file with the account (a script run reads it only when `SHALE_KEEP_CONFIG=1`, `src/script_live.rs:117`,
`src/app.rs:1255` and `:1262`; the locate start sets it); the account and its helper (`forge_tick`, `src/app/forge.rs:75`, has no `persist` condition: the accounts come from `cfg.addons`, the helper from `extension::forge::start`, the rows of the favourites from the
repositories of the settings, so they are drawn before any answer arrives); the restored tabs (`open_vault` restores `.shale/state.json` whatever `persist` is, `src/app.rs:1886`), so the same tab is the active one in both; the real network (the fence's). **What script mode switches off** (`persist` false, `src/app.rs:1093`, `:1108`): saving the vault's state, the stores of mail, feeds, calendars and recovery (they live in temporary folders named `shale-…-screenshot` below the profile's `tmp`, emptied at the start,
`src/app.rs:1304-1313`), the add-ons' own data folder (`shale-addons-unsaved`, `src/app.rs:1381`; helpers beside the program are found from the executable's folder either way, `src/extension/app/mod.rs:148`), the update check and the user guide. None of it changes where the rows are drawn.
**What it can change in the profile:** the settings file (a start that keeps its settings may write it, as the sampled start does when the first account brings the Forges icon, `src/app/forge.rs:96`); the forge cache is in memory only, so nothing that is measured is fetched into the profile. The server's log is read from the time of
the sampled start on. **The pixel ratio** is proved at run time: the picture of the locate start must be exactly the window's size in pixels, else the run fails. **What only a dry run can show:** that the dump lists the rows (a start that does not is a failed run that names it) and that the clicks open the list (a run whose log shows no list request fails after `proof_wait_min`).
**C6 scrolls the list of the first repository** of the account (30 items a page, the next page is asked when the end of the list is in view, `src/forge/list.rs`) until no new page was asked for `forge_stall_rounds` rounds or `forge_rounds` rounds have passed; the quiet time follows. A restart does the same: the forge's cache is in memory only, so
a restart that merely showed the tree would measure an empty cache; the record says so in `notes`.

**Attempts and where the results are.** The point is the unit (DEV-212): a record carries an attempt id; a point counts only when all its runs are there under one id, one build and one state of the harness; an
interrupted point (a crash after run 4 of 6) starts again from run 1 under a new id, and `--retry-failed` repeats the whole point. Nothing is deleted from the data file; status, estimate, charts and `publish`
use the newest complete attempt, and an interrupted one is named, not shown. **A resume seeds the stack again** (up to about 3 hours for the very large Matrix). Results and state are in
`${XDG_STATE_HOME:-~/.local/state}/shale-memory/` (`memory.jsonl`, `dry-run.jsonl`, `harness.log`, `status.json`, `now.json`, `series/`, pictures), not in the worktree; `--state-dir` and `--data` below /tmp or on a
tmpfs are refused. `python3 scripts/perf-memory/memory.py publish` copies the complete attempts into `docs/perf/memory.jsonl` after the check for private data; `charts.py` reads either file. The large
run folders and the server copies are below /var/tmp. `--binary` and `--addons` must exist, their sha256 is in every record and the stage stops when the binary's hash changes between points. **The checkout that runs the
stage must hold no binary in a `target*` folder:** a clean-up job clears those even in a locked worktree; give the binary by a path outside them.

**A restart** has no `--config` and no `--secrets`: the kept profile holds the settings file and the pretend keyring (`data/fake-secrets`) and the marker `.shale-ui-env-profile` that `--profile` accepts, and the feeds
stack's own `fake-secrets` folder is mounted again. A failed run carries no token in its reason (the values of the run's secrets file are removed).

### The last points: E2, F, G, H (DEV-216 to DEV-219)

**E2, F1 to F3: several accounts in one profile.** `jointrun.py` (driver `acct-joint`). E2 is Matrix, CalDAV, Zammad and Forgejo at the large size, connected for 35 minutes after their joint first sync with nothing new: the processor time of each helper in the busiest
15 and 30 minutes of that stretch only (`phases.idle.cpu`, `memory-idle.md`) is what EXT-368 (#1317) needs; its memory is in the settled and peak charts. F1 to F3 are 1,000, 10,000 and 50,000 notes with mail, Matrix, Mastodon, CalDAV, Zammad and the forge at the small, medium and large size,
git sync on, and XWiki, DokuWiki, Typst and LaTeX switched on without a run (their helpers must be in `--addons`: eight helpers in all, else the point is skipped and says which). Run 1 is the joint first sync, runs 2 to 4 restart from its profile (the plan's "1 joint first sync + 3 restarts").
A joint first sync ends when every kind's own sign says done; the record has when each was (`durations.done_at_<kind>`, in seconds from the start of the sync), the requests and pages of the two kinds that have a server's log (`requests_seen_<kind>`, `pages_seen_forgejo`), and the usual phases. **How the tabs share the window:** the window shows one tab, and the
Feeds view and the forge list load only when shown, so the window starts on the Feeds tab and the wheel is turned until the post index has the posts of the seeding; then the Issues row of the first repository is clicked (the list opens in a tab of its own, DEV-214) and scrolled until no new page was asked; then the note
tab is shown again for the settling. The other kinds need no view. **How the accounts get one profile:** one settings file with every account block, one secrets file, one keyring (Mastodon's secret files are copied into the profile's `fake-secrets` instead of pointing `FAKE_SECRET_DIR` at them), and one CA bundle: ui-env can mount one file over the system's bundle
and does so for Matrix, so the certificates of the other stacks are added to that file in the Matrix copy (a file of our own copy; the normal stacks are never touched) and `SSL_CERT_FILE` names it. **Memory of the machine:** the servers of all the kinds run beside Shale, `[servers_mb]` and `shale_mb` of `points.toml` are estimates
(F1 about 10 GB, F2 and E2 about 17 GB, F3 about 21.5 GB: its `shale_mb` of 10,000 is a plain guess), and a point whose servers, Shale and the 4 GB that the harness keeps free are more than the memory of the machine is `skipped` with these numbers, never forced; the runtime guard protects the machine instead of the guess: before each server of a joint point is started MemAvailable must hold its estimate and the floor (else the point waits, then fails and is recorded), and during a run MemAvailable under the floor or memory pressure ends it (`runone.tick`: seeding, the sign-in, the start that finds the Issues row, the sync, the idle time, the book), the stage waits for the machine and goes on. After stage 1, `memory.py estimate --measured` prints the real numbers to put into `[servers_mb]`.
**Seeding is shared where the order allows:** a stack copy stays for the next point when it stands on the same kind and size: H1 stands right after C2-medium (the same Matrix copy), E2 right before C2-large (the large Matrix copy, 80 minutes of seeding, is made once), G1 and G2 after F1, G3 to G8 after F2 (`memory.py estimate` counts it that way; the other copies are seeded again for their rows).

**G1 to G8: the memory of the container capped at 4 and at 8 GB, without swap.** `ui-env.sh run --memory` (`--memory SIZE --memory-swap SIZE`). G1 and G2: F1 settled; G3 and G4: F2 settled; G5 and G6: F2 with the book of about 500 pages exported by LaTeX in the same container; G7 and G8: F2's joint first sync. G1 to G6 restart from the profile of F1 or F2 (kept by the stage while a G point needs it;
made by an uncapped first sync that is not recorded when it is not there). The question is what fails first and whether Shale says so. A process that the cap ends is a result: outcome `capped`, the reason (what ended, when, whether Shale lived on), the `cap` block with `memory.events`, `memory.peak` and the last values, the tail of the container's log, and a picture of the window (`<point>-run<n>-capped.png` in the
series folder); the run goes on `cap_after_s` seconds after the first kill to see whether Shale lives on. Where a run is capped it is made again (`runs` 2, the second only after a capped first). **What counts against the cap besides Shale and its helpers:** the virtual X server and Mesa's software drawing (a real card draws differently, H4), the 512 MB memory disk of `/tmp`,
the page cache of what the container writes; the servers are other containers and are not capped. The book needs a TeX in the container, and this machine has none of its own (no `lualatex` anywhere): `memory.py tex` copies the self-contained TeX Live of the local image `localhost/shale-tex-env:latest` (tests/tex-env, `/opt/texlive`, the packages of `assets/tex/packages.txt`, the font names database already built) into the state folder once; the LaTeX points (D3, D6, H3, G5, G6) use it by themselves, and a start without it is refused with "run `memory.py tex` first" (`--skip-latex` records them as skipped). The fence refuses to mount a dot folder of the home folder, so G5 and G6 copy the tree into their run folder and mount that copy read-only at its own place.
`memory-small-computer.md` lists every run with what the cap did.

**H1 to H3: 4 cores instead of 28.** Not a CPU quota: an affinity of 4 logical processors on 4 separate physical performance cores, picked from the topology (`checks.pick_cores`; on the i7-14700KF of this machine the first thread of each of the P cores, `0,2,4,6`). H1 (Matrix, medium) runs the container on that cpuset (`ui-env.sh run --cpuset-cpus`), H2 and H3 (the 500-page book, Typst and LaTeX) run Shale and the export under `taskset -c`.
`Cpus_allowed_list` of Shale and of every process below it is checked at the start and at every look (H2, H3: about every second during the export) and a different list fails the run. **What the limit of EXT-368 counts:** `cores()` of `claude/helper-budget-1317` (`src/extension/limits.rs`) takes the most of `available_parallelism` and `sysconf(_SC_NPROCESSORS_ONLN)`, and neither is changed
by an affinity or a quota, so the limit itself stays that of the whole machine; what H1 to H3 show is how much the helpers use when they see 4 cores. **H4:** the base with the real graphics card: the window is a `kwin_wayland --virtual --xwayland` of its own as `scripts/perf-window/measure.py --display kwin` makes it (its own runtime folder and private bus, never the session of the owner);
the renderer is read from Shale itself (a DRM render node held open and no software library mapped; the node and kernel driver are in `machine.renderer`) and a run that still draws in software is `failed`. This machine has an AMD Radeon RX 9070 (`/dev/dri/renderD128`); that Vulkan or GL really draw there is only known by the run. **H5:** no sampler; Shale runs for `hold_s` seconds and VmHWM, VmPeak and VmSize of every process are read once
at the end (`kernel_only` in the record); `memory-checks.md` puts H1 to H5 beside their bases.

**What none of this was run against:** a container, a server or a window (nothing was started to write it): the merged CA bundle, the trust of git sync by device and inode of a bind mount, the keys that change tabs, the readability of the cgroup's files from `podman unshare`, the TeX tree in the container, the kwin window and its renderer, the real size of the servers' memory.
The dry run (`memory.py dry-run`) runs every point once at its smallest size and is the first thing that shows which of these hold; its pictures (`forge-list`, `capped`, `start`, `after-sync`) are for a person to look at.

### A TeX Live for the LaTeX points: `memory.py tex` (DEV-221)

`python3 scripts/perf-memory/memory.py tex` makes a container of our name (`shale-ui-run-mem-tex-<pid>`, label `shale.memory-harness=tex`) from the local image with `podman create --pull=never` (it is never started), `podman cp`s `/opt/texlive` out of it into `<state folder>/texlive`, removes the container and checks the copy: `lualatex`, `biber` and `kpsewhich` in `bin/<system>`, `texmf-dist`, the font names database in `texmf-var/luatex-cache/generic/names`, `kpsewhich -var-value SELFAUTOPARENT` naming the copy itself (so it works at that place) and a `lualatex --version` that starts. `texlive.json` records the image id, the size and the date; a second call with the same image and a tree that still checks does nothing. It never builds an image and never downloads: with no image it says to run `tests/tex-env/tex-env.sh build`.
**How Shale finds the TeX (read from the source, not run):** the engine is chosen by `TexChoice` (`src/pdf/tex/engine.rs`): the managed TeX Live under `<data>/shale/texlive`, else the `lualatex` in `PATH`; the harness puts the tree's `bin/<system>` on `PATH` (`--tool lualatex=`), so the TeX of the computer is the tree. The confined compile and the helper of the LaTeX add-on read the trees that `kpsewhich` names for that TeX (`confine.rs`, `trees`; `addon.rs`, `engine_read`), so a tree in the state folder is readable there whatever its place. A tree is movable (kpathsea works from the program's place; Shale itself installs to `texlive.partial` and renames), which `memory.py tex` checks for the copy; **if that check fails** the tree must be at `/opt/texlive`: the containers (G5, G6) can then mount it there (the mount takes any place, `ui-env.sh --mount`), and for the host driver the alternatives are a bind mount of the copy at `/opt/texlive` inside the harness's own `unshare -rn` namespace (it is user-and-network only, a mount namespace would need to be added) or the managed place `<data>/shale/texlive` of the run (its data folder, with the engine setting `Managed`). **The font cache:** the names database comes from the tree (`shared_cache`); the compile works on a private copy of the font cache below its scratch folder, so the first compile of every run loads and caches the fonts it uses again, the same in every run (the run's HOME and scratch folders are its own); that cold start is part of every LaTeX number and is not warmed up. **Which packages:** `src/pdf/tex/thesis_env_tests.rs` compiles `thesis-book` and `thesis-report` in this image (`book_env_tests.rs` the book export), so the packages cover `thesis/thesis-book`. Not run: the copy, the check, the relocation.
