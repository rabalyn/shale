# Typing and resting: what it cost, what was changed, what is left

A note on the work of issues [#1104](https://github.com/rabalyn/shale/issues/1104) (typing and idle),
[#1105](https://github.com/rabalyn/shale/issues/1105) (the graph) and
[#1106](https://github.com/rabalyn/shale/issues/1106) (keeping it that way), and on the rework that
follows it ([#399](https://github.com/rabalyn/shale/issues/399), the windowed editor). It is an overview;
the rules are the spec rows PERF-012 to PERF-076 in [`docs/spec/engineering.md`](../spec/engineering.md), and
the how-to of the benchmark tools is [`README.md`](README.md) in this folder.

Commits are linked by their short id and exist on GitHub once the branch has landed.

## 1. The short version

**The goal:** typing in a note, and a window that rests, cost next to nothing. One frame at 144 Hz is 6.9 ms,
and a key should be painted inside it.

**What was wrong:** every key spent about 120 ms of the main thread, mostly on one search through the whole vault
for the Backlinks panel (the default view).

**Now:** a key costs the open note, not the vault. What is left is mostly frames (egui asks for about 3.5 per
key) and the length of the note.

### Results at a glance

The same numbers as the tables below, drawn. Orange is before, blue is now, green dashed is a target. Where a
table gives the range of two runs ("66 to 69"), the chart shows its middle.

**A key, 0.8.2 against now.** A key is painted in about 9 to 11 ms instead of about 70 ms, and costs the main thread
6 to 12 ms instead of about 120 ms. The dashed line is one frame at 144 Hz.

![Key to first painted frame and main thread per key, 0.8.2 against now, for a short, a ticket and a long note](results-per-key.svg)

**Where the cost went.** Instructions of the main thread per key after each round of changes (section 4):
the fix of the vault search took the first and biggest step, the rounds after it took it down further.

![Million instructions per key after each round of changes, for a short, a ticket and a long note, on a log axis](results-by-step.svg)

**A window at rest, and the heavy views.** An unfocused window draws 10 frames in 120 s instead of 200. A focused
window with the cursor in the note drew 314 frames on 0.8.2 and 278 on the finished branch; with the cursor
that rests (section 4, "The cursor rests") it draws 16. The graph tab and the quick switcher cost about half or less.

![Before and now: idle frames, the graph tab and the quick switcher](results-idle.svg)

**Long notes, before the rework.** Instructions per key by the length of the note (a headless run of one key), before and after the long notes
work (section 5). The cost still grows with the lines.

![Million instructions per key by lines in the note, before and after the long notes work](results-instructions-by-lines.svg)

**The windowed editor.** These are numbers of the `--bench` harness without drawing (sections 6.1 and 6.2); they are
not comparable with the window rig of the charts above. A key now costs about the same from 1,000 lines up
(3.2 to 4.5 ms); the key at 100,000 lines misses its target of 4 ms, the other three gates are met.

![A key by lines in the note with the 4 ms target, and before and after against the targets](results-windowed.svg)

Version 0.8.2 against the finished branch (`98f7dcdde`), in turns on one rig: 80 keys at 8 keys a second typed
at the end of the note, outline, links and backlinks open, software drawing (section 2), two runs each (the
range of both), load average 0.6 to 9. "First frame" is the time from the key to the first painted frame.
"Main thread" is its processor time per key; "all threads" adds the threads that draw (here Mesa's software drawing).

| | 0.8.2 | Finished branch |
|---|---|---|
| **Short note (15 lines)**, first frame, median / p95 | 66 to 69 / 133 to 135 ms | 9.2 to 9.3 / 9.9 to 10.1 ms |
| main thread per key | 120 to 123 ms | 5.9 to 6.4 ms |
| all threads per key | 158 to 159 ms | 88 to 89 ms |
| instructions of the main thread per key | 2526 to 2594 M | 51 M |
| frames per key | 1.5 to 1.6 | 3.5 to 3.6 |
| **Ticket note (464 lines)**, first frame, median / p95 | 72 to 73 / 135 ms | 9.8 to 9.9 / 10.4 to 10.6 ms |
| main thread per key | 123 to 124 ms | 8.3 to 8.4 ms |
| all threads per key | 154 to 158 ms | 90 to 91 ms |
| instructions per key | 2610 to 2613 M | 86 M |
| frames per key | 1.3 to 1.4 | 3.5 |
| **Long note (2078 lines)**, first frame, median / p95 | 72 to 74 / 136 to 139 ms | 11.4 to 11.5 / 12.0 to 12.1 ms |
| main thread per key | 124 to 125 ms | 12.0 ms |
| all threads per key | 158 to 159 ms | 96.5 to 96.6 ms |
| instructions per key | 2442 to 2473 M | 97 M |
| frames per key | 1.4 | 3.5 |

Idle, 120 s, a note open (one run each):

| Window | 0.8.2: frames / main thread / all threads | Finished branch |
|---|---|---|
| unfocused | 200 / 344 ms / 4.8 s | 10 / 24 ms / 0.24 s |
| focused, cursor in the note | 314 / 508 ms / 7.5 s | 278 / 518 ms / 6.8 s |

A window that nobody looks at now rests. A focused window with the cursor in the note is practically unchanged:
the blinking cursor draws it twice a second, and most of the cost of those frames is the software drawing of the
rig. Nothing was done about the blink. Since then the cursor rests after 10 seconds without input (EDIT-041): see section 4, "The cursor rests".

How to read it:

- "M" is million instructions of the main thread. They do not depend on how busy the computer is; the milliseconds do.
- The frames per key of 0.8.2 are low because its main thread could not keep up with 8 keys a second.
- The short note is at 9.2 ms and not at 6.9 ms because about three quarters of a frame in the rig is software
  drawing. Shale's own part of an unchanged frame is 3 to 10 M instructions. A real GPU was not measured.
- The rework (section 6) is measured with another tool, the `--bench` harness, so it has no column here; its numbers are in sections 6.1 and 6.2.

## 2. How it was measured

Two tools, which answer different questions.

- **The real window from outside** ([`scripts/perf-window/`](../../scripts/perf-window/), DEV-127, the section
  "Measuring the real window from outside" of [`README.md`](README.md#measuring-the-real-window-from-outside-1104-dev-127)).
  It starts the finished program on a copy of a generated vault, in a private display (Xvfb with Mesa software
  drawing, a private D-Bus, a new home folder, no network), sends keys with XTest and logs when the window
  changed. It reports the processor time of every thread, the instructions of the main thread (`perf stat`),
  the frames per key, and the time from a key to the first painted frame. Any build can be measured, nothing
  is built into it.
- **The tests that count work** (section 7), which run on every computer and count frames, scans and copies,
  not time.

The runs of this note:

| What | Value |
|---|---|
| computer | a desktop Intel i7-14700KF, runs pinned to four cores, other work on the machine (load average noted in each result file) |
| drawing | Mesa software GL on Xvfb; a real GPU was not measured, a real window under a compositor could not be typed into by the rig |
| vault | generated by [`make-vault.py`](../../scripts/perf-window/make-vault.py): 1500 notes (900 in the format of the ticket add-on), German text with umlauts, one note of 2079 lines; notes of 100 to 20,000 lines by [`sized_vault.py`](../../scripts/perf-window/sized_vault.py) |
| typing | 80 keys at 8 per second, the cursor at the end of the note (in the middle of it for the line and link tables of section 5, 3 runs each), then 8 s of tail |
| checked | every run finds the typed text in the saved note |

**Instructions against time.** The computer was shared, so milliseconds moved by 10 percent or more from run to
run, even more at the start. Instructions of the main thread repeat to a few percent, so the steps below are
compared by instructions first.

**Not measured:** a real GPU (a report from a real GPU of about 4.35 frames per key, against 2.85 to 3.5
in the rig, fits press and release arriving as two events there), a laptop, a battery, the add-ons switched
on (no server), the whole-vault graph beside a note while typing, and any run on macOS or Windows.

**To repeat it:**

```sh
scripts/perf-window/make-vault.py OUT
scripts/perf-window/measure.py run --binary B --vault OUT --out-dir D --label L --scenario type-short --opt layout=r3
scripts/perf-window/measure.py summarize D/*.json
```

`--scenario` is `type-short`, `type-ticket`, `type-big`, `idle-focused`, `idle-unfocused`, `nav-notes`,
`graph-whole` and others (`measure.py` lists them); `--opt layout=` is `default`, `r3` (outline, links,
backlinks), `r3cal`, `r3graph`, `r3wgraph` or `none`.

## 3. Where we started

| Case (an earlier round on a busier computer, load 10 to 15, the build before the fix, 3 runs) | Main thread per key | Instructions | Frames per key | First frame |
|---|---|---|---|---|
| short note, Backlinks shown | 123 to 125 ms | 2532 to 2614 M | 1.2 to 1.3 | 72 to 81 ms |
| ticket note | 124 to 125 ms | 2523 to 2651 M | 1.1 to 1.3 | 78 to 82 ms |
| 2079-line note | 124 to 127 ms | 2359 to 2441 M | 1.0 to 1.3 | 80 to 83 ms |
| short note, right sidebar hidden | 10 to 11 ms | 98 M | 3.5 | 9 ms |

The frames per key were low because the main thread did not keep up with 8 keys a second.

**What ran for each key.** About 92 percent of the main thread per key was `Vault::unlinked_mentions`
([`src/vault.rs`](../../src/vault.rs)), the search of the whole vault for notes that mention the open one without a
link. Every key raises the vault's `generation`; the Backlinks panel (the default) asked the cache of
[`src/vault_cache.rs`](../../src/vault_cache.rs), which was keyed by it, so every key searched about 300,000 lines,
and for a note with a non-ASCII letter each line was normalised and lower-cased first. Version 0.8.2 has the same
code, the cost was not a regression. The cost did not depend on the note or on the other panels, but on the
Backlinks panel being shown; with the right sidebar hidden a key cost 10 ms.

**What never came to rest.**

| Source | Idle or per use |
|---|---|
| a repaint every 3 s and a poll of 300 ms while a note was unsaved, the settings file looked at every second | an unfocused window drew 196 frames in 180 s (a frame every second) for nothing |
| the whole-vault graph (1500 notes) | 517 frames in the first 10 s and a rest after 15 to 20 s, about 670 frames; typing or a save started it again |
| the quick switcher (Ctrl+O) | the whole result list made again in every frame: about 3,400 name scores per frame, and 3 frames per key |
| the `[[` suggestions | made again in every frame while the cursor was inside the brackets, also for a cursor blink |
| the file list, the task count, query blocks, the thesis view, the mail view's list of files and people | each worked on the whole vault once per key, about half of what a key cost after the first fix (40 to 50 of 92 M in a short note) |
| tag learning | a copy of every note's text on the main thread and about 0.4 s of processor time (for 1500 notes) every 2 minutes while the vault changed |

## 4. What the first changes did

One short paragraph per change. "M" is million instructions of the main thread per key, short note unless it
says otherwise, three-view layout; the rounds are described under the paragraphs. Code is named by function,
because line numbers change.

**Typing in a note searches no other note** (PERF-012, in 0.9.0). The lists of backlinks and unlinked mentions were made again for every key, a search through about 300,000 lines of the vault. Both lists now leave out the note itself, so they are kept while the only changes are to the text or the file times of that note; an edit of another note, a new, deleted or renamed file, or a new alias makes them again. Effect: 2575 M to 101 M instructions per key in a short note, first frame 80 ms to about 10 ms.

Code: [`vault.rs`](../../src/vault.rs) (`generation_without`), [`vault_cache.rs`](../../src/vault_cache.rs). Spec: PERF-012. Commits: [`db5fb0c7e`](https://github.com/rabalyn/shale/commit/db5fb0c7e09328bcaa299bba19946bc10f7f08d4).

**Keys cost the open note** (PERF-030 to PERF-035). A key made the file list's rows, counted the open tasks of every note, took a snapshot of the vault for query blocks that were not there, and built the thesis view again. Now the rows are keyed by the files, the tasks are counted not listed, no query block means no snapshot, and the scans of the open note are made once per text. Effect: 101 M to 65 M (short note), 161 M to 118 M (ticket note).

Code: [`tree_rows.rs`](../../src/tree_rows.rs), [`vault_cache.rs`](../../src/vault_cache.rs), [`query_block/store.rs`](../../src/query_block/store.rs), [`app/bib.rs`](../../src/app/bib.rs). Spec: PERF-030 to PERF-035. Commits: [`b7c1e792a`](https://github.com/rabalyn/shale/commit/b7c1e792ac2b734c1bbea63533743d98a4f82ebe).

**The scheduler: events, not polling** (PERF-020 to PERF-025). A repaint every 3 s, a poll while a note was unsaved and a look at the settings file every second kept an unfocused window drawing. Now one `Scheduler` takes the time each feature's work is due, and the window asks egui for one repaint at the earliest; the settings file is watched; a failing save waits longer each time; a safety frame once a minute covers what has no deadline. Effect: an unfocused window draws 10 frames in 120 s instead of 200. The cursor blink was untouched at that point; since then the cursor rests after 10 seconds without input (#1104, EDIT-041).

Code: [`scheduler.rs`](../../src/scheduler.rs), [`app/idle.rs`](../../src/app/idle.rs) (`ask_wakes`), [`settings_file.rs`](../../src/settings_file.rs). Spec: PERF-020 to PERF-025. Commits: [`8af059c57`](https://github.com/rabalyn/shale/commit/8af059c5780a0d3db62e4c1321b75439be4e02ca), [`49a41e81d`](https://github.com/rabalyn/shale/commit/49a41e81defcf70be3504b7867a861338475231e), [`86bea4f98`](https://github.com/rabalyn/shale/commit/86bea4f9871c7775f53667e72b035f8646cc6773).

**The cursor rests** (EDIT-041, PERF-020, #1104). The blink asked for a frame twice a second for as long as the cursor stood in a note. Now a cursor that blinks stops after 10 s without a key, a click, the wheel or the window getting the focus, stays shown and asks for nothing; the next input blinks it again. Measured once in the rig (focused, cursor in the note, 120 s, generated vault, cores 0-3, `bench-release`; the rig settles before it watches, so part of the 10 s was over by then): 16 frames, 39 ms of the main thread and 0.40 s of all threads, against 278 frames, 518 ms and 6.8 s before. Eight of the 16 frames came in the first 0.12 s of the watch and the other eight in the 120 s after them, none twice a second. One measurement, not a series.

Code: [`cursor_style.rs`](../../src/cursor_style.rs) (`blinks`, `note_input`), [`app/idle.rs`](../../src/app/idle.rs) (`cursor_blink_tick`). Spec: EDIT-041, PERF-020.

**The graph comes to rest and has a limit** (#1105, LINK-029, PERF-013, PERF-014). The movement of a big graph went on for 15 to 20 s and started again for a typed key or a save. Now a run has a fixed number of steps and cools down to rest, a change that moves no name and no link starts nothing, and a graph of more than 500 notes shows the 500 most linked (a line above it says how many are hidden, with Show all). Effect, graph tab open for 40 s: 690 to 175 frames, main thread 4628 to 499 ms (one run each).

Code: [`graph.rs`](../../src/graph.rs), [`graph_tree.rs`](../../src/graph_tree.rs). Spec: LINK-029, PERF-013, PERF-014. Commits: [`3c543b8cf`](https://github.com/rabalyn/shale/commit/3c543b8cf9e6cd82c856f917a8e90570b60dacd2), [`d41d4a541`](https://github.com/rabalyn/shale/commit/d41d4a541ac944faf41c065b951d34d28d452ccb).

**The quick switcher and the `[[` list make their list once** (PERF-040 to PERF-044). Both lists were made in every frame, and every name was normalised each time (about 3,400 name scores per frame). Now the names are kept until the vault's names change and a list is made once per typed text. Tag learning is handed the notes by reference instead of a copy and runs every 30 minutes at most, not every 2. Effect: opening a note by Ctrl+O with about 30 typed letters, 907 to 413 ms of main thread per switch (20 switches, one run each); tag learning was not measured again.

Code: [`name_match.rs`](../../src/name_match.rs), [`quick_switch.rs`](../../src/quick_switch.rs), [`picker.rs`](../../src/picker.rs), [`link_assist.rs`](../../src/link_assist.rs), [`import/tagwords.rs`](../../src/import/tagwords.rs). Spec: PERF-040 to PERF-044. Commits: [`bfaf7e37e`](https://github.com/rabalyn/shale/commit/bfaf7e37eb185d0f35055242d581b10d68a8d089), [`d6d401093`](https://github.com/rabalyn/shale/commit/d6d401093e43ee58492200b60442d360cc251956), [`1ea773e22`](https://github.com/rabalyn/shale/commit/1ea773e2249c99893796baa3e3ee394c796a0bdb), [`d9614721f`](https://github.com/rabalyn/shale/commit/d9614721f38ec5939429f51d88f0a9b4f7ec0467).

**Frame caches** (PERF-050 to PERF-056). A key made the mail view's list of all files and addresses (half of a short key), and every frame read the outline, the toolbar's pressed buttons and the key bindings again. Now the mail list is made only where the mail view needs it, the outline and toolbar answers are kept per text, a char's byte is found by counting, and a text whose `@` are all outside brackets builds no thesis. Effect, headless, one key: 25.0 M to 11.6 M (short), 58.6 M to 28.2 M (ticket); in the window together with the next change, 65 M to 51 M, 124 M to 90 M and 233 M to 121 M (short, ticket, long).

Code: [`app/mail.rs`](../../src/app/mail.rs), [`outline_follow.rs`](../../src/outline_follow.rs), [`text_memo.rs`](../../src/text_memo.rs), [`markdown/citations.rs`](../../src/markdown/citations.rs), [`keys.rs`](../../src/keys.rs). Spec: PERF-050 to PERF-056. Commits: [`861250b03`](https://github.com/rabalyn/shale/commit/861250b0306961eb716f28a0d99a20a02b519bbb), [`a30fc8b1d`](https://github.com/rabalyn/shale/commit/a30fc8b1d5307c090fdfb4edf332234705b3f58f).

**The panels follow at a pace** (PERF-060 to PERF-065, ADR-0066 step 5). The outline, links, status bar counts and local graph read the whole note after every key. Now they work from what has settled: 0.3 s after the last key, at most twice a second while typing, and at once on a click, a note switch or a change of the vault. The text, the cursor and scrolling never wait, and a click on an older outline entry finds its heading in the note as it is. Its own effect was not measured apart from the frame caches above.

Code: [`panel_settle.rs`](../../src/panel_settle.rs), [`app/settle.rs`](../../src/app/settle.rs). Spec: PERF-060 to PERF-065. Commits: [`a0f77f26d`](https://github.com/rabalyn/shale/commit/a0f77f26d28f6a661eb33c1dc1e7fa409dbda228).

**Long notes** (PERF-070 to PERF-076). Which line a byte is on was found by counting newlines from the top, about 30 times a frame, the gutter walked every glyph, and egui walked the chars from the top for each edit. Now lines are found by search in an index made once per text, the gutter looks only at rows near the screen, and the text box edits through a counted byte index. Effect: a 2078-line note, 121 M to 97 M per key; 20,000 lines, 325 M to 185 M (section 5).

Code: [`markdown/line_index.rs`](../../src/markdown/line_index.rs), [`text_buffer.rs`](../../src/text_buffer.rs), [`editor.rs`](../../src/editor.rs) (`gutter_numbers`), [`carousel/mod.rs`](../../src/carousel/mod.rs), [`fold_ui.rs`](../../src/fold_ui.rs). Spec: PERF-070 to PERF-076. Commits: [`260ef65ad`](https://github.com/rabalyn/shale/commit/260ef65ad8d4c1fe7486e3ec995b78591e7f8f97).

The measuring rounds behind the window numbers: `fix-mentions` against the build before it, then `cheap-keys`, then
the whole batch (`batch-all`: idle scheduler, switcher, graph and the rest), then `panels`. Per round the
instructions of a key (short / ticket / long note, three-view layout):

| Build | Added | Short | Ticket | Long |
|---|---|---|---|---|
| before the fix | | 2575 M | 2651 M (Backlinks view) | 2413 M (Backlinks view) |
| after the fix | PERF-012 | 101 M | 161 M | 290 M |
| `cheap-keys` | PERF-030 to 035 | 65 M | 118 M | not measured |
| `batch-all` | idle, switcher, graph | 65 M | 124 M | 233 M |
| `panels` | frame caches, panels' pace | 51 M | 90 M | 121 M |
| after the long notes work | PERF-070 to 076 | 51 M | 86 M | 97 M |

(The ticket note's 118 M to 124 M between the two middle rounds was not looked into; the two rounds ran on
different days and loads.)

**What did not bring what was hoped.**

- **Frames per key.** A key still makes about 3.5 frames, each about 17 M, and since the fix those frames are
  most of what a key costs. The cause is not Shale: egui asks for one more frame whenever a frame had input
  events, and then another for the request itself, so any event gives three frames about 15 ms apart (a pointer
  move too). A patched egui with two frames per press-and-release was tried (58 percent fewer frames in a
  GPU-like key) and **not kept**: the owner decided on no custom egui. Fewer frames can only come from making
  each frame cheaper, or from a change upstream.
- **The cost of a key still grows with the vault.** After PERF-012, 40 to 50 of the 92 M of a short key were
  work that scales with the number of notes (0.026 to 0.039 M per note). PERF-030 to PERF-035 took the biggest
  parts away; the window rig did not measure the vault size again afterwards.
- **The panels' pace** was measured only together with the frame caches, so its own part is not known.
- **The short note is at 8.9 ms, not at 6.9 ms**, in the rig. About three quarters of a frame is the software
  drawing; whether a real GPU is under 6.9 ms is not measured.
- **The 60 s and 120 s bumps after typing.** A rise 60 s after the first key was reproduced and fits the tag
  learning; the one at 120 s was not reproduced. After the change the tag learning was not measured again.

## 5. What is left: the cost grows with the line count

Typing in the middle of a note of N lines (lines of one short sentence), three runs each, medians, the window rig.
"Before" is `ac0123159`, "after" the long notes commit `260ef65ad`; the instructions are from a headless run of
one key (a measuring harness that is not part of the repository), the other columns from the window.

| Lines | First frame, before / after | Main thread per key, before / after | Frames per key | Instructions per key, before / after |
|---|---|---|---|---|
| 100 | 9.55 / 9.54 ms | 6.9 / 6.8 ms | 3.55 | 23.0 / 22.3 M |
| 500 | 9.75 / 9.68 ms | 7.7 / 7.3 ms | 3.52 | 24.4 / 20.9 M |
| 1,000 | 10.28 / 9.96 ms | 8.9 / 8.0 ms | 3.50 | 40.2 / 33.3 M |
| 2,000 | 11.16 / 10.58 ms | 11.4 / 9.5 ms | 3.46 | 47.6 / 33.6 M |
| 5,000 | 14.17 / 12.68 ms | 20.0 / 14.7 ms | 3.45 | 94.1 / 59.4 M |
| 10,000 | 18.99 / 15.69 ms | 33.8 / 22.5 ms | 3.46 | 168.9 / 99.3 M |
| 20,000 | 28.91 / 22.04 ms | 62.1 / 39.4 ms | 3.45 | 325.4 / 184.8 M |

![Key to first painted frame over lines, before and after the long notes work, with the target of 6.9 ms](typing-by-lines.svg)

The cost is still a straight line: about 9 M per 1000 lines per key now, against 16 M before. A step between 500
and 1000 lines (24 to 40 M before, 21 to 33 M after) is a jump, not a slope, and is not explained.

Links in a note of 1000 lines (medians of 3 runs; the instructions are headless):

| Links | First frame, before / after | Main thread per key, before / after | Instructions per key, before / after |
|---|---|---|---|
| 10 | 10.38 / 10.10 ms | 9.1 / 8.0 ms | 32.6 / 25.6 M |
| 100 | 11.91 / 11.41 ms | 15.0 / 13.7 ms | 76.7 / 69.3 M |
| 1000 | not usable | not usable | 77.6 / 67.5 M |

The 100 links cost about 36 M more per key than 10; the next 900 add nothing. The window runs with 1000 links
are left out: the rig clicked into the text to focus the editor, hit a wiki link and opened another note, so
they typed into the wrong note.

**Why it is still linear.** The text box is given the whole note, so every pass that reads the text walks all of
it. At 20,000 lines (185 M per key) the biggest left are the layouter's search for code fences, the carousel
scan, the footnote scan, the stitching of the block layouts, the character index of each new layout, the toolbar's
pressed buttons and the headings; and egui's own walks over the rows and copies of the text. Every kept answer
also costs a comparison of the whole text (about 0.1 M each at 1.1 MB, with over 100 asks per key). Fixing these
one by one would take 20,000 lines from 185 M to roughly 100 M, not to the 23 M of a short note; only a text box
over a slice of the note removes all of them.

## 6. The rework: a windowed editor

**Status: in progress, on the branch `dev/windowed-editor`. The results so far are in sections 6.1 and 6.2; the
rest will follow with it.** The decision is [ADR-0035](../decisions/0035-windowed-editor.md) (step 3; it is being set to Accepted on that branch) and issue
[#399](https://github.com/rabalyn/shale/issues/399).

**The idea.** Today the text box holds the whole note, and everything that works on the note works on all of it.
In the rework:

- the text box edits the note itself, through a buffer that shows only the part in view (with a margin, as whole
  blocks); there is no copy of the part that is written back;
- a **block table** knows the byte range and the height of every block (measured once the block has been laid
  out, estimated before), so the scroll bar and the space above and below the window stay right and a jump maps
  its target to a block by a search;
- the work that follows an edit (layout, format, scans, indexes) reaches only the changed blocks and what is in
  view;
- whole-note actions (select all, copy over the window, vim motions, jumps from the outline or a search) get
  their own rules, listed in the ADR;
- saving, the vault index, search and export keep working on the whole text as now.

**The owner's rules for it:** it is always on (no threshold of lines); the view counts, not the cursor; work for
what is not seen may come late, but is never repeated for a text that did not change; the cost of a key should be
independent of the length of the note and, ideally, of the number of links.

**The target** (from the ADR, on the owner's workstation): a key in a note of 20,000 lines in at most 4 ms, flat
up to 100,000 lines (within 1.2 times), and a frame without a key at most 1.5 ms. The earlier steps of the ADR
(stitched block layouts, taking the whole-note work out of the key press) brought the harness's typed key in a
20,000-line note from 16.3 to 18.4 ms to 12.6 to 13.8 ms, and missed the gates of 12 and 6 ms; the ADR records
that those cannot be met without the window. These are numbers of the `--bench` harness on another day and
load, not of the rig of this note.

### 6.1 The passes over the whole note (lane E, #399, EDIT-280 to EDIT-286, PERF-080)

The window took layout and format out of a key, and what stayed was passes over the whole note. Measured with
the `--bench` harness (`bench-release`, one machine that other lanes were building on, so read ratios, not
digits). The notes of the `xl` and `xxl` scenarios are generated (`vault_gen::lines_note`: one short sentence a
line, 20,000 and 100,000 lines); a frame scenario now settles the opened note to rest first (`Rig::rest`), as a
person's window at rest is.

| Scenario | Before | After | Gate (EDIT-254) |
|---|---|---|---|
| `ui.frame.editor.long` (the bench's long note) | 3.20 ms (the pass was still measuring) | 0.42 ms | 1.5 ms |
| `ui.scroll.editor.long` | 3.33 ms | 0.51 ms | 1.5 ms |
| `ui.type.editor.long` | 4.25 ms | 2.82 ms (measured before the later fixes) | 4 ms |
| `ui.type.editor.xl` (20,000 lines) | 15.98 ms | 1.9 to 2.0 ms | 4 ms |
| `ui.frame.editor.xl` / `ui.scroll.editor.xl` | 0.97 / 1.02 ms | 0.53 / 0.58 ms | 1.5 ms |
| `ui.type.editor.xxl` (100,000 lines) | 22.3 ms | 9.0 ms | 4 ms, **not met** |
| `ui.frame.editor.xxl` / `ui.scroll.editor.xxl` | 21.4 / 21.5 ms | 2.4 / 2.3 ms | 1.5 ms, **not met** |

What took the time out of a key at 20,000 lines (profile shares of the 16 ms key): the vault's whole-note parse of
the open note on every key that touched a link or a tag (64 %: now only the blocks the key changed are read again,
EDIT-283), the heading bar, the toolbar's pressed buttons, the line of the cursor and the carousels (each a scan of
the whole note: now asked of the block table or kept per block, EDIT-281, EDIT-284, EDIT-285). What took the time
out of a frame at rest at 100,000 lines: `TextMemo` did not keep a text over 4 MiB (a note of 100,000 lines is
5 MB), so every ask of every frame scanned it again (EDIT-285).

What is left at 100,000 lines: about six comparisons of the whole text (5.5 MB, about 0.35 ms each: the table's
copy twice, the folds', the panels', the layout's tables, the vault's check of the region), the book view's hash,
the copy the vault keeps (a move of the tail of the text), and the note's `String` copies. They are one pass each,
not one per block, and they are the floor of keeping the whole text in memory and comparing it; removing them
needs a revision counter that every writer of the buffer moves, which is its own change.

The background measuring (EDIT-250, EDIT-280, EDIT-286): it starts 0.3 s after the last input and does nothing
after it is done. An opened note takes **249 frames and 0.85 s** (20,000 lines) and **1,850 frames and 10.7 s**
(100,000 lines) to measure every block, at most 2 ms of a frame; the cost per block rises from 3.5 to 5.7 ms with
the note, which says some part of a block's pass still reads the whole note (not found). Five times the lines took twelve
times as long.

### 6.2 The last gaps (lane E2, #399, EDIT-290 to EDIT-292)

A profile of a key at 100,000 lines (`perf record --user-callchains -g -e cpu-clock:u`, callers added up by a script over `perf script`; `--call-graph fp` is refused on this machine) said where the 9 ms went: the fold frame of the note (`Frame::at`, `Parsed::to`: a copy and two comparisons of the 5.5 MB text, and a count of the lines before the key) 14 %, the thesis view (a hash of the text in every frame and the scan for citation tokens) 13 %, the vault's index of the note (two comparisons, a move of its tail, its links) 12 %, the table following the key by comparing and copying the note 10 %, the layout of the slice 11 %, the helpers of the box counting the chars of the note 5 %. One cause was in none of the lists: a typed char reaches the buffer as a delete of nothing and an insert, so the table, the folds and the vault took every key for two edits and followed it by comparing the whole note; counting only what changed bytes (EDIT-292) fixed that for all three.

Measured 2026-12-10 (`bench-release`, one machine that other lanes were building and testing on; read ratios), 30 iterations each:

| Scenario | Before (6.1) | After | Gate (EDIT-254) |
|---|---|---|---|
| `ui.type.editor.xl` (20,000 lines) | 1.9 to 2.0 ms | 3.55 ms | 4 ms |
| `ui.type.editor.xxl` (100,000 lines) | 9.0 ms, 59.8 MiB peak | 4.51 ms, 24.4 MiB peak | 4 ms and flat from 20,000 lines: **not met** |
| `ui.frame.editor.xxl` | 2.4 ms | 0.80 ms | 1.5 ms: met |
| `ui.scroll.editor.xxl` | 2.3 ms | 0.91 ms | 1.5 ms: met |
| `ui.frame.editor.xl` / `ui.scroll.editor.xl` | 0.53 / 0.58 ms | 0.35 / 0.42 ms | met |
| `ui.type.editor.long` / `ui.frame.editor.long` / `ui.scroll.editor.long` | 2.8 / 0.42 / 0.51 ms | 3.27 / 0.27 / 0.34 ms | met |

(The key at 20,000 lines is more than the 1.9 ms of 6.1 because the scenarios were measured on another day on a busier machine, and because 6.1 measured it with fewer helpers of the box running; the ratio between 20,000 and 100,000 lines is what the gate asks for, and it is 1.27.) A key by the length of the note, and by the number of links in a note of 1,000 lines:

| Lines | 100 | 500 | 1,000 | 5,000 | 20,000 | 100,000 |
|---|---|---|---|---|---|---|
| `ui.type.editor.lines_*` ms | 0.68 | 1.98 | 3.17 | 3.21 | 3.55 | 4.51 |

| Links in 1,000 lines | 10 | 100 | 1,000 |
|---|---|---|---|
| `ui.type.editor.links_*` ms | 3.35 | 3.26 | 3.55 |

The step between 500 and 1,000 lines that the long-notes lane could not explain is the window: a note shorter than the slice (about four screens) is laid out whole, so a key costs what its length costs; from the length where the note is longer than the slice, a key costs the layout of the slice, the same at every length (3.2 ms at 1,000 and at 5,000 lines). The links cost nothing more (10, 100 and 1,000 links: the same within the noise), as EDIT-282 says.

What a key at 100,000 lines still costs, by the profile: the layout of the slice (54 %, the same at every length), the comparison of the note with the table's copy at the start of a frame (9 %, the only comparison of the whole text a frame makes now; trusting the revision of the text there needs a way to know that nothing wrote the text after the box did in the same frame), the formatting of the changed block (4 %), the vault's copy of the note (a move of its tail, 2 %), the status counts (2 %). Opening a note and measuring its blocks: the quadratic part (the headings open at each block) is gone; it was not measured again (the bench's `Rig::rest` reports it only above 0.3 s).

## 7. What keeps it this way

Tests count the work, not the time, so they fail on any computer, and a slow machine does not fail them:

| What is counted | Where |
|---|---|
| a key of prose makes no row of the file list, reads the tasks of one note, takes no snapshot, scans the note once; an unchanged frame scans none (PERF-030 to PERF-035, PERF-050, PERF-051) | [`src/typing_cost_ui_tests.rs`](../../src/typing_cost_ui_tests.rs) |
| the panels update at most twice a second and the last key shows by itself (PERF-060) | [`src/typing_cost_ui_tests.rs`](../../src/typing_cost_ui_tests.rs), [`src/panel_settle.rs`](../../src/panel_settle.rs) |
| an idle window asks for the safety frame only, a save is tried again at its due time and not in a loop, every receiver wakes the window itself (PERF-020 to PERF-025) | [`src/app/idle_tests.rs`](../../src/app/idle_tests.rs), [`src/scheduler.rs`](../../src/scheduler.rs) |
| typing in the note keeps its backlinks and unlinked mentions, an edit elsewhere makes them again (PERF-012) | [`src/vault_cache.rs`](../../src/vault_cache.rs) |
| the graph's movement ends for every kind of graph and asks for no repaint at rest (PERF-013, PERF-014) | [`src/graph.rs`](../../src/graph.rs) |
| the switcher scores no name in a frame where nothing changed (PERF-041, PERF-043) | [`src/quick_switch.rs`](../../src/quick_switch.rs), [`src/link_assist.rs`](../../src/link_assist.rs) |
| each fast path gives the answer of the slow one (PERF-053, PERF-070 to PERF-076) | [`src/markdown/line_index.rs`](../../src/markdown/line_index.rs), [`src/text_buffer.rs`](../../src/text_buffer.rs), [`src/markdown_tests.rs`](../../src/markdown_tests.rs) |
| a module uses only its own layer or a lower one, and a function stays at 100 lines (DEV-124, DEV-125, ADR-0066) | [`tests/layers.rs`](../../tests/layers.rs), [`tests/fn_length.rs`](../../tests/fn_length.rs) |
| the rig's own scripts (DEV-127) | [`scripts/test-perf-window.sh`](../../scripts/test-perf-window.sh) |

The layers and the length guard ([`4c828d0e0`](https://github.com/rabalyn/shale/commit/4c828d0e0176c08d7ca6353407d944c131b6d684),
[ADR-0066](../decisions/0066-ui-structure.md)) keep the structure that made these fixes possible: a feature does
not reach into another feature, and work that is due at a time goes through the scheduler. The rig and its
tools ([`c42a106fa`](https://github.com/rabalyn/shale/commit/c42a106fa2861b0a015da798a5c08af250715adb),
[`8e4906e79`](https://github.com/rabalyn/shale/commit/8e4906e7926021c3e1cfe8528bc637b7a04d4821),
[`68dd8efcf`](https://github.com/rabalyn/shale/commit/68dd8efcf28a467b31ddb4b1947df20b13d9beb3)) are for the
number the tests cannot give: the time a person waits.
