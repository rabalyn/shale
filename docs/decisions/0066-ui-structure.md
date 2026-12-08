# ADR-0066: UI structure: views return actions, work wakes the window, four layers, a function-length ratchet

- **Status**: Accepted (2026-12-07, the owner; the answers to the three questions are in the section "Decisions of the owner")
- **Date**: 2026-12-07
- **Specs**: DEV-124 to DEV-126 ([`docs/spec/engineering.md`](../spec/engineering.md); DEV-124 and DEV-125 are IS NOW with steps 1 and 2, DEV-126 stays SHOULD BE)
- **Issues**: #1106 (this decision); #1104 (typing and idle cost), #1105 (the graph), #399 and #980 (the editor), #1044 (the add-on version of the layer rule)
- **Builds on**: [ADR-0006](0006-engineering-baseline.md) section 6 (structure step by step, no big bang), [ADR-0035](0035-windowed-editor.md), [ADR-0056](0056-addon-api-source-protocol.md) (an extension never uses another extension)
- **Amends**: nothing; it makes ADR-0006 section 6 measurable

## Context

The owner's goals (2026-12-07): functions small enough to reason about; loose coupling, so an implementation can be replaced;
less context for an agent to read per task; **DRY as a MUST** (shared behaviour lives in a shared module and is written once);
event-driven work instead of polling, so an idle window rests.

The code is about 1370 Rust files in `src/`, 254 top-level modules. All numbers below are from a text scan of the tree at
`1ba697634` (production code, inline tests cut off) and are **approximate**, unless a tool is named.

### What the code looks like today

| Measure | Value |
|---|---|
| Functions over 100 code lines (lizard) | 118 (my own scan: 121, 22 000 lines; 27 over 200; 9 over 300) |
| Cyclomatic complexity over 15 / 50 / 100 (lizard) | 598 / 45 / 6 |
| Cognitive complexity over 25 / over 100 (rust-code-analysis 0.0.25) | 334 / 34 |
| Functions with more than 7 parameters (lizard) | 39 |
| Copied text (lizard's finder) | 3.24 %; 12 repeated blocks in production, several only module lists |
| `impl ShaleApp` blocks | 117 in 110 files (`grep "^impl.*ShaleApp"`) |

The worst functions are the same in both tools: `show_text` (`src/editor.rs:2204`, 1133 lines), `modals` (`src/panels.rs:811`, 674),
`reader.rs:1035 show` (546). `run_frame` (`src/app.rs:4161` to 4366) is about 205 lines. The copy finder only sees near-identical
text; behaviour written twice in different words is the bigger DRY problem (section "DRY by hand" below).

### How a view reaches the app

- **Most views are methods of `ShaleApp`.** About 460 methods have the shape `fn x(&mut self, ui: &mut Ui)` or take a `Context`;
  they can read and change all of `ShaleApp` (96 fields, `src/app.rs:618-799`). An agent that changes one panel must read what
  else is reachable from `self`.
- **An action layer already exists.** `enum Action` (`src/app.rs:400-607`, about 60 variants), the queue `ShaleApp::actions`
  (`src/app.rs:765`) and one executor `process_actions` (`src/app.rs:3490-3597`), called last in `run_frame` (`src/app.rs:4304`).
  Views push to it 230 times in 39 files (`self.actions.push`), for example `right_panel_body` (`src/panels.rs:523, 534, 546, 553`).
  `handle_editor_action`, `handle_reader_action` and `graph_click` (`src/app.rs:4369-4414`) map a widget's own result to `Action`.
  So direction point 1 is not new: it is **finishing** what exists.
- **The model is the graph.** `Graph::ui(&mut self, ui, vault: &Vault, current, compact) -> Option<GraphClick>`
  (`src/graph.rs:187`): its own state, read-only data in, one result out. No `ShaleApp`.
- **Where a view changes the app directly.** `right_panel_body` changes the tab bar's outline follow state while it paints
  (`src/panels.rs:578-583, 600`). The registry of panels hands the **whole app** to a source panel: `PanelDesc::body:
  fn(&mut ShaleApp, &mut Ui, &Key)` (`src/panel_sources.rs:30`), called at `src/panels.rs:473`. About 64 non-test functions take
  `&mut ShaleApp`, for instance all of `src/addon_ui/` (`panel.rs:79`, `view.rs:156`, `sign_in.rs:282`).

### What happens in a frame

`run_frame` calls about 45 `*_tick` or `poll` functions every frame (`src/app.rs:4161-4270`; 78 `fn *_tick` in all). Sorted:

| Kind | Examples | Event source today? |
|---|---|---|
| **A result arrived** (a job ended, a file changed) | `vault_load_tick`, `rescan_tick`, `media_tick`, `clip_import_tick`, `git_tick`, `sync_tick`, `mail_tick`, `dms_tick`, `calendar.poll` (`src/app.rs:4222-4244`) | Mostly yes: `jobs::spawn(f, notify)` calls `notify` after the send (`src/jobs.rs:17-23`), 58 callers, and the vault watcher is event-driven (`src/vault_watch.rs:1-25`, `Sink`). But 57 sites poll `try_recv` and `Empty` often re-asks at 100, 200 or 250 ms (17 sites, e.g. `src/gitsync/schedule.rs:24`, `src/app/addons_move.rs:168`) when the job could wake the window |
| **Due at a time** | autosave (`src/app.rs:2392`, wait 800 ms `app.rs:802`), undo debounce (`app.rs:4203`), history (`src/app/history.rs:293`), git sync interval (`src/gitsync/schedule.rs:47`), reminders (`src/notify/mod.rs:689-694`), update check (`src/update/mod.rs:503-507`), state save every 5 s (`app.rs:1892`) | No scheduler: each feature measures `elapsed()` in its own tick and asks for its own repaint. Autosave asks every 300 ms while any buffer is dirty (`app.rs:4266`) though its due time is known |
| **Needed each frame** | `overlay::begin_frame`, the drag-zone clears (`app.rs:4166-4168`), shortcuts, painting, toasts, animations (graph physics `src/graph.rs:224`, media player 40 ms `src/media/player.rs:433`, typing rest `src/editor.rs:2170`) | Not a poll: they need frames while they are active |

Polls with **no** event source: the settings file is looked at every second (`src/settings_file.rs:17`), the layout follow
(`src/keymap_view/default_layout.rs:198`) and the chat archive (`src/app/chat_archive.rs:23`) too; the clip folder every 3 s
(`src/app/clip_import.rs:19`); the vault rescan every 3 s as a net under the watcher (`src/vault.rs:802`); and the global
`request_repaint_after(3 s)` (`src/app.rs:4269`). `state_tick` has no repaint of its own and **relies on that 3 s**. In all, 106
`request_repaint_after` and 208 `request_repaint()` calls outside tests: nobody can say today which one keeps an idle window awake.

### Layers and couplings today

A rough sort of the 254 top-level modules:

- **Base** (no window, no feature): `time`, `fsutil`, `userdirs`, `limits`, `secret`, `digest`, `random`, `jobs`, `program`, `proc_run`,
  `sandbox`, `netguard`, `http_curl`, `http_redirect`, `encoding`, `xml_limits`, `vault_path`, `markdown`, `syntax`, `config`.
- **Shared services and widgets**: `theme`, `clickable`, `dialog`, `picker`, `overlay`, `busy`, `fonts`, `themes`, `vault`,
  `vault_cache`, `vault_state`, `search_all`, `keys`, `registry`, `media`, `math`, `reader`, `undo`, `git`, `publish_rules`.
- **Features**: `calendar`, `mail`, `chat`, `matrix`, `social`, `gitsync`, `pdf`, `drawing`, `import`, `site_export`, `xwiki_export`,
  `dms`, `board`, `thesis`, `bases`, `query_block`, `notify`, `update`, `history`, `mermaid`, `graph`, `focus_timer`, `extension`,
  `addons`, `data_usage`, `bibliography`, `clip`.
- **App shell**: `app`, `layout`, `panels`, `sidebar_ui`, `settings`, `cli`, `actions`, `addon_ui`.

The most used are base or shared already (fan-in: `theme` 72 modules, `markdown` 66, `vault` 60, `fsutil` 53, `clickable` 40).
Among the feature-like modules (counting `media`, `math`, `reader`, `editor`, `git` as features, as a plain grep would) there are 136
directed pairs and about 630 references; 17 pairs use each other **both ways**. The worst, by references: `pdf` to `thesis` 30,
`extension` to `addons` 27, `matrix` to `chat` 23, `gitsync` to `git` 21, `pdf` to `reader` 20, `media` 20, `math` 17,
`bibliography` 16, `mermaid` 11, `board` 11; `bases` and `query_block` 11 and 8 the other way; `data_usage` to `mail` 10;
`site_export` and `xwiki_export` to `publish_rules` 9 each. Both ways: `chat`/`matrix`, `pdf`/`thesis`, `thesis`/`bibliography`,
`git`/`gitsync`, `bases`/`query_block`, `mermaid`/`pdf`, `focus_timer`/`notify`, `data_usage`/`social`, `data_usage`/`undo`.
Many are a **misplaced layer**, not a real coupling: `git`, `media`, `math`, `reader` and `publish_rules` are used by many
features, so they belong in the shared layer. Real ones are fewer (`pdf`/`thesis`, `chat`/`matrix`, `bases`/`query_block`).
The same rule for add-ons is #1044 (closed).

### DRY by hand (what a copy finder does not see)

Looked for in likely places; each is behaviour written more than once:

- **Selection that wraps in a list** (`(sel + 1) % n`, `(sel + n - 1) % n`), 10 places: `src/picker.rs:216`, `src/tag_assist.rs:209`,
  `src/link_assist.rs:204, 224, 315, 501`, `src/search_form/complete.rs:158`, `src/find_bar.rs:281`, `src/search_sources.rs:640`,
  `src/mail/view.rs:281`, `src/carousel/view.rs:25`.
- **Dialogs outside `Dialog`**, which promises "every dialog" (`src/dialog.rs:1`): about 12 `egui::Window::new(..).collapsible(false)`,
  e.g. `src/app/clip_dialog.rs:93, 175`, `src/chat/archive/ui.rs:449`, `src/chat/composer/confirm_ui.rs:79`, `src/chat/composer/ui.rs:325`.
- **Debounce**: five constants of their own (`src/board/view.rs:188`, `src/dms/completion.rs:18`, `src/mail/ui.rs:46`, `src/undo.rs:22`,
  `src/search_all.rs:60`) next to ad hoc timers (`src/editor.rs:2170`).
- **"Job running, try_recv, repaint"**: 57 polling sites, see above.
- **Caches keyed by vault state**: `VaultCache` (`src/vault_cache.rs`) and four more of their own: `src/app/thread_ui.rs:33`,
  `src/calendar/store.rs:575`, `src/contacts/contact_view.rs:166`, `src/keys/actions.rs:201`.
- **Names of months and days**: `time::MONTHS` (`src/time.rs:26`) and again `src/bases/eval.rs:365`, `src/bench/content_gen.rs:171`;
  `day_label` twice (`src/chat/item_ui.rs:88`, `src/history/labels.rs:21`); text cut to a length: `ui_text::short` (`src/ui_text.rs:11`)
  and `src/mail/ops.rs:222`, `src/personal_data.rs:125` (these may differ on purpose: check before merging).

### The worked example: the right panel

`right_panel_body` (`src/panels.rs:470`, 204 lines) draws backlinks, unlinked mentions, outgoing links and the outline in one match.
For backlinks it asks `vault_cache.backlinks` and `.unlinked` (`src/panels.rs:496-497`), which work on the **window thread**, in the
frame (`src/vault_cache.rs:38-58`: `v.backlinks(rel)`, `v.unlinked_mentions(rel)` scan the vault). The cache key is
`Vault::generation` (`src/vault_cache.rs:19`), and a key typed into prose bumps it (`src/vault.rs:278-281`); so with the panel open,
**every key press may scan the vault again** (by reading the code; #1104 measures it).

`Vault::index_epoch` (`src/vault.rs:1299`) is **not** the right key: it ignores keys typed into "plain" prose
(`plain_for_index`, `src/markdown/line_edit.rs:96`), but prose typed into *another* open note (split panes) can make or remove an
unlinked mention and moves the line text and numbers both lists show. The right rule is in the two functions: `backlinks` and
`unlinked_mentions` (`src/vault.rs:1496, 1530`) leave out the note itself (`src != rel`). So typing into the **shown** note changes
neither list (unless its own name or aliases change), and when **another** note changes, only that note has to be looked at again.
The cache is therefore kept **per source note**, and an edit re-scans one note.

Before (today, shortened):

```rust
impl ShaleApp {
    pub fn right_panel_body(&mut self, ui: &mut Ui, panel: RightPanel) {
        let rel = self.current_path()?; let v = &self.vault;
        match panel {
            RightPanel::Backlinks => {
                let bl = self.vault_cache.backlinks(v, &rel);   // scans on the window thread
                for (src, lines) in bl.iter() { self.mention_block(ui, src, lines); } // pushes self.actions
            }
            RightPanel::Outline => { /* 100 lines, changes self.tabbar.tabs[..].follow */ }
            /* ... */
        }
    }
}
```

After (the shape; names are proposals):

```rust
// shared layer: the read-only data a panel gets
pub struct PanelCx<'a> { pub vault: &'a Vault, pub note: &'a Path, pub wake: &'a Wake }

// feature: src/links_panel.rs (backlinks + unlinked; the outline is its own panel with its own follow state)
pub enum LinksAction { Open(PathBuf), GotoLine { rel: PathBuf, line: usize }, Create(String) }   // its own type
pub struct LinksPanel { per_source: HashMap<PathBuf, SourceMentions>, shown: PathBuf, job: Option<Job<..>> }
impl LinksPanel {
    /// Paints what it has; never scans. The vault says which notes changed; only those are read again.
    pub fn ui(&mut self, ui: &mut Ui, cx: &PanelCx) -> Vec<LinksAction>;
}
// app shell (the only place that knows both types), one line per panel:
for a in self.links_panel.ui(ui, &cx) { self.actions.push(a.into()); }   // impl From<LinksAction> for Action
```

Only the **first** scan of a note (all sources) is big; every later edit is one note. A job and an owned snapshot are needed at most
for that first scan: `Vault::backlinks` borrows the vault's note texts, so a job needs an owned copy or an `Arc` of the index, and
what that costs is not measured. Fallback: the same per-source cache on the window thread; the first scan is then the only
stall, and typing never scans.

## Decision

1. **A view gets data and returns actions.** A view is a struct with its own state and `ui(&mut self, ui, &Cx) -> Vec<FeatureAction>` (or
   `Option<..>`), with a small read-only `Cx` (vault, open note, palette, wake handle). No `&mut ShaleApp`. **A feature returns its
   own action type** (it may not name the shell's `Action`: that would be an upward use, point 3); the shell converts it with
   `From` and pushes to the queue, and `process_actions` stays the one place that carries actions out. Widgets and views that
   exist today (`GraphClick`, `EditorAction`, `ReaderAction`) already work like this. State that a view changes while painting
   (`panels.rs:578-600`) moves into the view's own struct.
2. **Work wakes the window; due times go to one scheduler.** A job always ends with a wake (`jobs::spawn` takes a mandatory `Wake`; no
   empty `|| {}`, and no poll that re-asks every 100 ms). A feature with a due time (autosave, sync, reminders, history, state
   save, update check) registers it with one `Scheduler`, which asks the context for **one** repaint at the earliest due time. Things
   that need frames while they run (graph physics, media, cursor blink, typing rest) keep asking, only while they are active. The
   global 3 s repaint (`src/app.rs:4269`) and the 1 s polls go once each has an event or a due time.
3. **Four layers, checked by a test.** Base, shared services and widgets, features, app shell. A module uses its own layer or a lower
   one; a feature does not use another feature (shared code moves down). `tests/layers.rs` reads every `crate::<module>` use of
   production code, knows the layer of each top-level module (a list file; a new module must be listed) and fails on an upward or
   sideways use that is not in the **exception list**. The list may only shrink: an entry that no longer matches also fails, so
   whoever fixes a coupling removes the line. This is Rerun's rule in a lighter form: their `ARCHITECTURE.md` says a crate may
   only depend on its own folder or below, CI checks it, and views and panels do not depend on each other (read in that file).
4. **A function-length ratchet.** The limit is 100 lines (the documented default of clippy's `too-many-lines-threshold`). Today's
   longer production functions are a list file with their line counts; `tests/fn_length.rs` fails for a new one, for a listed one
   that grew, and for a listed one that is now short enough (remove it), and the total count and lines may only fall. Complexity is
   **reported, not gated** (two tools disagree on the numbers, and a flat dispatch such as `math/parse.rs:597 command`, complexity
   141 over a `match` of short arms, is long but not hard): such a function stays on the list as long as it is over 100 lines
   and is split by arm family when its area is touched. Test code is outside the ratchet. It is a test, not clippy's `too_many_lines`: that lint is pedantic, and an `#[allow]` per function is forbidden by `CLAUDE.md`.
5. **DRY by a place, an index and a check.** What two features need moves to the shared layer; code that only looks alike stays
   apart (one rule: same reason to change). Before a new helper: look it up in `docs/shared-modules.md` (one line per base and
   shared module: what it does, when to use it), then `grep` for the verb you are about to write (`sel + 1) %`, `try_recv`, `DEBOUNCE`,
   `Window::new`). A test checks that every module of the two lower layers has a line in the index, so it cannot rot. Both guard tests are a text scan like `tests/spec_refs.rs` (no `syn`), calibrated against lizard. A duplicate is
   found by the copy finder (lizard, 3.24 % today: a report, not a gate), by that `grep` list, and in review. The ten wrap-around lists
   above become one `ListSel`; the 12 loose windows use `Dialog`.
6. **View by view, no rewrite.** Order: the right panel and the graph (#1104, #1105), then `modals`, then the editor with #399 and
   #980. Each step leaves the app working and shrinks a list.

## Options considered

| Option | Cost | Verdict |
|---|---|---|
| Leave as is | none now; every task reads 460 methods' worth of `self`; polls keep growing (57 sites) | No: it fails the owner's four goals |
| Only split long functions | cheap, local; but pieces still take `&mut self`, so coupling and reading cost stay; polls stay | Part of the plan (point 4), not enough alone |
| Full Elm style: one `Msg`, one `update` | one giant enum and match (`Action` is already 207 lines); every key press and animation becomes a message; large rewrite; merge conflicts everywhere | No. It also hides work that must be done every frame |
| **The proposal**: views return actions, scheduler and wake, layer test, ratchet | many small steps, each landable; the lists carry the debt openly | Yes |
| A crate per layer now | real enforcement (a compile error), but: `ShaleApp` and the theme are used everywhere, so the cut must be perfect first; orphan rule for impls on types of other crates (the 117 `impl ShaleApp` blocks cannot sit in another crate); a link-time and workspace cost; a rewrite of paths in 1370 files | Later. Do the module guard first; split a crate only when its exception list is empty. Rerun uses crates; it also has years of that |

## Risks

| Risk | How it is handled |
|---|---|
| Borrow checker: a view that holds `&self.vault` and `&mut self.panel` at once | The view is its own field; the shell passes `&Cx` built from other fields (disjoint borrows). Where a job needs data, it gets an owned snapshot (see the example's cost note) |
| Actions run **after** the views of the frame (`app.rs:4304`), so a result shows one frame late | It already works like this for 230 pushes. The executor asks for one repaint when it ran at least one action (check in step 4) |
| Ticks that silently rely on the 3 s or 1 s repaint (`state_tick`, probably more) | Before the 3 s repaint goes, a test runs the window without it and checks that autosave, state save, sync and reminders still happen; the clock hold of `ui_test_support` is used. Each tick is listed with its replacement in step 3 |
| egui keeps the earliest of several `request_repaint_after` of a frame (as I know it; **check in step 3**) | If not, the scheduler is the only caller, so it makes no difference |
| Merge conflicts with other sessions (`app.rs`, `panels.rs` are hot) | One view per branch; lists are sorted text files with one entry per line, so two branches that shrink them merge cleanly; `Refs #N` on each |
| The lists hide debt | They are in the repo, counted in the spec rows, and may only shrink; the report names the count |
| A text scan misses `use crate::{a, b}` and macro paths | The test handles brace groups and is calibrated against my scan and lizard (118 vs about 121 long functions) before it is turned on |

## Steps

Each step lands alone. The gate is something one can count or run.

1. **Guards, no code moved** (DEV-124, DEV-125): `tests/layers.rs`, `tests/fn_length.rs` and their list files made from today's tree.
   Gate: both pass; a test that adds a 101-line function or a `crate::chat` use in `crate::mail` fails. The lists' sizes are recorded.
2. **Index of shared modules** (DEV-124): `docs/shared-modules.md` and its test. Gate: every base and shared module has a line.
3. **Scheduler** (done as far as PERF-020 to PERF-024 say, #1104: autosave, state save, undo, the settings file, the net scan, the day change; the global 3 s repaint is gone and a safety frame of a minute stays; history, sync, reminders, update keep their own due times, which already ask for them; egui keeps the earliest of several `request_repaint_after` of a pass, checked in 0.37): one `Scheduler` in the shared layer; autosave first (`app.rs:2392`, 4266-4268), then state save, undo, history, sync,
   reminders, update. Gate: the 106 `request_repaint_after` sites (today) fall, the ticks listed above going through the scheduler; autosave
   still happens with the 3 s repaint turned off in a test. (The idle and typing budgets are #1104's.)
4. **Wake**: `jobs::spawn` takes a `Wake`; the 17 re-asking polls and the 100-250 ms loops use it. Gate: 17 to 0 sites of `Empty` followed
   by `request_repaint_after`; a test where a job result arrives with no other repaint.
5. **The right panel and `vault_cache`** (#1104, DEV-126): `LinksPanel` as in the example, results per source note. Gate: a test counts the notes scanned: typing in the shown
   note 0, typing in another note 1; `right_panel_body` leaves the long-function list.
6. **The graph** (#1105): it already returns `GraphClick`; its repaint (`graph.rs:224`) goes through the scheduler rule for animations;
   the 500-note limit is #1105's. Gate: as #1105.
7. **Move shared code down**, one module per step: `git`, `media`, `math`, `reader`, `publish_rules`, the date helpers. Gate: the
   exception list shrinks by the pairs that module caused (`gitsync` to `git` 21 references, `pdf` to `media` 20, ...).
8. **`modals` (`panels.rs:811`)**: one function per modal, each returning actions; the 12 loose windows to `Dialog`; `ListSel`
   for the 10 wrap-around lists. Gate: the list lines fall by about 700; `grep "Window::new"` shows only `dialog.rs`.
9. **The editor** with #399 and #980: split `show_text` (1133 lines) along its phases. Gate: its entry falls to under 100 or to
   pieces, each off the list.
10. **Source panels and add-on UI** (DEV-126): `PanelDesc::body` takes a `PanelCx`, not `&mut ShaleApp` (`panel_sources.rs:30`); then `addon_ui`.
    Gate: `&mut ShaleApp` outside `app/` and tests: 64 to 0.

## Consequences

- An agent that changes a panel reads the panel, its `Cx` and the `Action` list, not `ShaleApp`.
- A window with nothing due asks for no repaint; what keeps a window awake is listed in one place.
- The lists make the debt visible; a session that touches a function over the limit sees why it is there.
- Cost: step 1 to 4 add test files and two list files that every session may touch; the ratchet needs a quick tool to regenerate
  the lists (`scripts/` one-liner, part of step 1).

## Decisions of the owner (2026-12-07)

1. **Shared modules.** `git`, `media`, `math`, `reader`, `fonts` and `publish_rules` are shared. `thesis` and `bibliography` stay
   features, and what `pdf` needs of them (the document model) moves to a shared module (called `document`) in step 7.
2. **Crates later, a layer at a time**, once the exception list of that layer is empty. The module guard comes first.
3. **`CLAUDE.md` names the index** of shared modules (`docs/shared-modules.md`) and the two tests, now that step 2 is done.

Notes on the first lists (steps 1 and 2): `tests/layers.txt` puts the pure parts of the note editor and reading view (`editor`,
`table`, `fold`, `callout`, `find`, `vim`, ...) in the shared layer, because the reader, the PDF export and the chat composer use
them; the lists show what that costs. The function-length ratchet counts code lines as clippy does (blank lines and comments are
not counted) and also covers the add-on crates (`crates/*/src`); the layer check covers `src/` only.

### Step 5, the panels' pace (2026-12-08, #1104)

The owner decided that the side panels and the status values that read the open note's text (the outline, the list of links, the
characters, words and open tasks of the status bar, the local graph) do not follow every key: they update **0.3 s after the last key,
and at most twice a second** while the typing goes on, and at once for a click, another note, tab or pane, or any change of the vault
that is not a key of the open note. The text, the cursor, scrolling, dragging and the highlighted section of the outline never wait.
The rule is one function (`panel_settle::due`) and one small state (`panel_settle::Settle`: a copy of the text and an `epoch`); the wake
is a due time of the scheduler (rule 2), so no panel has a timer and a settled window asks for nothing. The panels keep what they make
per `epoch` (`outline_follow::parsed`, `VaultCache`). A click on an entry made from a text up to 0.5 s old finds its heading again in
the text as it is (level and title, nearest to where it was); no byte range of an old text is ever applied to a new one (PERF-060 to
PERF-065).

## Appendix: what wakes an idle window (PERF-024, #1104)

Everything that arrives from outside is queued by the thread that makes it, and that same thread wakes the window. The frame never looks for it on a timer. File and line are of the tree at the commit that added this table.

| Source | Writer (thread) | Wake at |
|---|---|---|
| Matrix chat (messages, rooms, trust, accounts) | the Matrix thread (`Out::send`) | `matrix/hub.rs:37` -> the waker of `ChatState` (`chat/state.rs:171-176`, the context is set every frame by `chat_tick`, `app/chat.rs:77`) |
| Chat media, uploads, files | fetch and upload jobs | `chat/media.rs:114`, `chat/state/files.rs:279,331` |
| Chat held messages, files in flight | the window | 250 ms while any is held or on its way (`app/chat.rs:135`) |
| Mail: jobs (store, search, bodies, sign-in) | `jobs::run` | `mail/ui.rs:761`, `mail/ui.rs:1894` |
| Mail: new mail while the folder is watched (IMAP IDLE) | one thread per watched folder | `mail/watch.rs:220` (`Job::tell`) |
| Mail: a sync that runs | the sync thread (`imap_sync::start`) | none of its own: the mail view is busy while it runs and asks 120 ms (`app/mail.rs:17`); its end is seen at the next of those |
| Mail: auto sync every N minutes, debounces | a timer in `mail.tick` | safety frame (minutes) / busy 120 ms (debounces) |
| Calendar: CalDAV loads and writes | `task.run` of the store (no wake) | polled while one runs: 250 ms (`app.rs` `calendar.is_loading`), 100 ms for writes; the interval of the sync rides the safety frame |
| Calendar reminders | a due time | `notify/mod.rs:689` (next reminder, at most 1 h) |
| Notifications (quiet time, held bundles) | a due time | `notify/mod.rs:694` |
| DMS previews, downloads, uploads | `busy.spawn`, `jobs` | `dms/completion.rs:312,351`, polled 200 ms while waiting (`app/dms.rs:77`, `dms/links.rs:294,336`, `app/dms_upload.rs:122,187`) |
| Social feeds: results | `social::state::run`, `run_task` | `social/state.rs:348,362`; the check every few minutes rides the safety frame (20 s ask while a feed is open, `social/feed_ui.rs:847`) |
| Add-on host: answers, notifications, logs | the host's reader and writer threads | `extension/host.rs:454,635,649` (the waker of `app/addons.rs:18`) |
| Add-on serving, sync runs, matching | the same wakers | `app/addons.rs` (`waker_of`), writer batches 50 ms (`app/addons.rs:118`) |
| Git sync, wizard, LFS, purge | jobs | `gitsync/schedule.rs:128`, `app/sync.rs:175,233,262`; polled 200 ms while one runs; the interval is a due time (`gitsync/schedule.rs:47`) |
| Publish, site export, Xwiki | export thread | `site_export/job.rs:162,180,224`; polled 200 ms while it runs (`:244,263`) |
| Vault watcher (changes on disk) | the system's watching thread | `app/rescan_watch.rs:226` (`ctx.request_repaint` in the sink); the poll of 3 s without a watcher is a due time (PERF-023) |
| Vault rescan, vault load | jobs | `app/rescan.rs` (`request_repaint` after the scan), `app/vault_load.rs:111`; 100 ms while loading |
| Presence of vault folders | a job | `vault_menu.rs:140` |
| Command line, MCP, second start, clips ping | the listener threads of the hand-over | `instance.rs:225,235,335,425` |
| Settings file | the system's watching of its folder, or the stamp thread | `settings_file.rs` (`Watch`), PERF-022 |
| Keyring notices, a renewed sign-in that could not be saved, the first unconfined program | any thread | `jobs::wake_window` (`secrets.rs`, `mail/oauth.rs`, `sandbox/notice.rs`), set by `ShaleApp::new` |
| Tag learner | a job | `jobs::wake_window` (`import/tagwords.rs:468`) |
| Updates | check and download jobs | `update/mod.rs:346`; 300 ms while busy, and the due time of the next check |
| Media player | decoder threads | `media/player.rs:273,306,339,469,619`; 40 ms while playing |
| Fonts, themes | the window; the system's theme event | `fonts.rs:664,713` (100 ms while loading); a theme change is a window event, which is a frame |
| Toasts, key sequences, the typing rest, the cursor blink | the window | their own asks while active |
| Focus timer | a due time | `focus_timer/ui.rs` (`schedule_repaint`) |
| Timers of minutes and hours that start something (add-on sync interval, mail, CalDAV and feed checks, "5 min ago") | the window | the safety frame (PERF-024), at most a minute late |

What no thread wakes and polls at a short interval while it runs is step 4 of this ADR (jobs take a `Wake`); until then it is bounded by the job.
