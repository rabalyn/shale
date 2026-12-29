# Recording session: a guide video for every feature

Issue #1351 (epic), under #1260. Written 2026-12-14 for an unattended session of several days while the owner is away.

This file is the plan and the resume point. It is in git so no reboot or cleaned worktree loses it. Keep the **Progress** table at the end current, in a commit after every domain.

## Goals

1. **Find gaps and bugs by real use.** Every feature is driven through the real window, the way a person uses it. Whatever does not work, looks wrong, is slow, or cannot be reached by keyboard or mouse becomes an issue. It is fixed in the same session where that can be done safely (see "Bugs found while recording").
2. **A publishable clip per feature, and a recipe that records it again.** Each clip is a recipe in `docs/screenshots/videos.conf`. It has a fixture vault in `docs/screenshots/fixtures/` and, when it needs one, a seeded podman stack. `scripts/guide-video.sh <name>` records it again after the feature changes. The coverage report (#1348) proves that no feature is left without a clip, and the stale report (#1348) names the clips that must be recorded again.

## Rules that hold all the time

- **Nothing lands and no tag is made until the owner says so.** No pushes to GitHub and no PRs. Only the main orchestrator merges into `dev/integration`, closes issues and hands out the build turn.
- **Build turn.** Ask the main orchestrator for the build turn before running cargo, and send it "build slots free: <name>" as soon as nothing of yours builds. Run cargo only through the wrapper: `BUILD_TURN=<name> CARGO_TARGET_DIR=$HOME/.cache/build-targets/turn-target … ~/.cache/build-slot/build-slot.sh cargo …`.
  - Recording needs no cargo. Record with the last built release binary while someone else builds.
  - At night, never pass the turn on without asking (see memory "ask before passing slots at night"). If no one can be asked, keep recording and hold the fixes.
- **Implementation goes to `model: sonnet` subagents.** This session plans, records, reviews and merges.
- **Spec first.**
  - A fix changes its spec row before the code.
  - A new spec ID is the next free one on its branch.
  - Tests carry the rule's ID.
  - Tests never assert wall-clock time (DEV-130).
- **No personal data in fixtures.** Use placeholder people (Max Mustermann, Erika Musterfrau, Lena Vogt, Tom, Grace, Sam …), example domains (`*.example`, `shale.test`) and the student number 12345678. Use no real accounts, no real servers and no real tokens. Use the test credentials of the stacks only.
- **No new crates without research.** A crate needs active maintenance, several maintainers, real users and a small size cost (#1118: small base binary). Otherwise it waits for the owner as an issue labelled for the owner.
- **Servers only inside the fence.** Every recording that talks to a server runs in `tests/ui-env` (#1347). There it can reach nothing but our stacks.
- **Takes stay out of the repository.** They go to `~/Videos/shale-review/<name>-<time>/`. Only a clip the owner approved is promoted into the guide (`scripts/promote-video.sh`, BUILD-044 media limits).

## Phase 0: before the owner leaves

These must be done, or decided, before the unattended days start. Without them about half of the domains cannot be recorded.

| # | Item | State |
|---|------|-------|
| #1347 | `guide-video.sh` records inside the fence. Recipe keys `fence`, `stacks`, `config`, `secrets`, `addons` (DEV-222, DEV-174); ffmpeg in the ui-env image; the fonts of a fenced take match those of a host take as far as the binary draws them (`tests/ui-env/README.md`); paperless, zammad and xwiki in the host table. | written on `claude/fenced-recording-1347`, not compiled or run yet; the three new stacks and a take in a real container are untried |
| #1348 | `guide-video.sh --coverage` and `--stale` (`scripts/guide-video-report.sh`, DEV-175, DEV-176): `scripts/guide-video.sh --coverage` lists the uncovered `IS NOW` rows and FEATURES sections and exits 1 on an unknown ID, section or bad entry of `docs/screenshots/not-showable.conf`; `scripts/guide-video.sh --stale ~/Videos/shale-review` names the takes to record again. Both need no program, ffmpeg or display. | done, needs the merge |
| #1349 | a local Matrix homeserver stack (decided: local stack: Synapse). `tests/matrix-env/` (DEV-177), in the ui-env host table as `matrix`. | written on `claude/matrix-stack-1349`; started and seeded on the host on 2026-12-16 (`tests/matrix-env/README.md`); the Rust tests, the encrypted room and Shale's sign-in in the fence are open |
| #1350 | a local Mastodon-API and Bluesky stack (decided: GoToSocial plus a Bluesky stub) | written (`tests/feeds-env/`, DEV-179 to DEV-181, in the ui-env host table as `feeds`); started and seeded on the host on 2026-12-16, Shale in the fence and the Rust tests are open; the gaps it fills are in `mastodon-gaps.md` for the owner to check |
| — | the open #1315 and #1320 lanes compiled and ready (the `tuda-thesis` clip needs #1320) | waiting for the build turn |
| — | release binary of the branch that is recorded, built once per day after fixes merged | — |

### Decisions of the owner

**All five were accepted as recommended on 2026-12-14.** Added that day: every finding is classified by kind and root cause in a ledger in git, for a pattern review after the recordings (see "The findings ledger").

1. **Matrix.** A local homeserver stack (#1349), or record chat on the host against the existing test homeserver (accounts in `~/.config/shale-test`)? Recommended: the local stack. A guide video should not show a real server, and the fence cannot reach the external one.
2. **Feeds.** Real small servers (GoToSocial, a Bluesky PDS), or a stub that replays recorded API answers (#1350)? Recommended: GoToSocial plus a stub for Bluesky. A full PDS is heavy.
3. **Samba and NFS.** These stacks need root (#477). Should the session skip "Vaults on network folders", or is a `sudo -v` window acceptable? Recommended: skip and record when the owner is back.
4. **Fixes during the session.** Should the session fix bugs it finds (Sonnet lanes, `ready` to main, nothing lands), or only file issues? Recommended: fix small and medium bugs. A bug that needs a design choice or a new crate only gets an issue.
5. **Clip shape.** Should each guide note get one clip of 30–120 s, plus a few long story videos (like `monday-plan`, `templates-tour`, `tuda-thesis`)? Recommended: yes. The short clips go into the guide notes, and the story videos are for publishing.

## Rules for the picture

A viewer watches on a laptop or a phone, often scaled down. Each rule is checked on a still scaled to 640x360: captions, note text, menus and the file list must be readable there. The `link-completion` recipe is the pattern for the others.

1. **A small vault.** Every video uses a small, believable, invented vault (about 5 to 10 notes), never the user guide or another full vault. The note is short, and the action happens in the upper half of the picture.
2. **Everything large.** The whole window is zoomed to 140 %: the steps begin with `pace:step=1|key:ctrl+Plus` (four times `key:ctrl+Plus`) and then set the normal pace. A larger font setting alone leaves menus, tabs and the file list small. More than four steps makes the icon bar overlap. The finished file starts 0.5 s later than the take, so that the zooming is not seen: `ffmpeg -ss 0.5 -i video.webm -c:v libvpx-vp9 -crf 24 -b:v 0 <ready file>`.
3. **The right sidebar is shown** in every video with an open note, with the graph, the sections, the links and the backlinks under each other (`video-settings.toml`); the graph has the year rings and the colours by type, set in the example vault's `.shale/graphs/side.json`, so its notes need a `created:` date and at least two types; a view of the whole window, such as the board or the graph, looks as that view normally does. Check that at this zoom the note keeps enough width and the hover card is not cut; if it gets too narrow, take a smaller zoom (about 125 %).
4. **The pointer rests beside the text**, not on it, when it is not in use (`move:` to an empty spot).
5. **No waits around typing.** None before, between or after typed text and Enter. `pace:type=1`; if the eye cannot follow that, 2. The only wait inside typing is where a list opens and the viewer must see it: at most 1 s.
6. **A caption comes with its action**, not before it: it is read while something happens. No start or end pause without a caption.
7. **After a result at most about 1 s**, longer only as long as a new caption needs to be read (about 0.3 s per word). No standstill above 2 s; the end is at most 2 s. `scripts/guide-video.sh` prints the total and the longest standstill of each take and warns above 2 s.
8. **The end shows what the feature gives** (follow the link, open the result). Each caption says something new. As short as these rules allow; `link-completion`: below 40 s.
9. **A believable vault name.** It shows at the bottom left and is the name of the vault's folder: "Summer festival" or "My notes", never "video-vault", "video-capture-vault", "monday-vault" or "templates-vault".

**For the next takes:** the ten guide videos (`first-start` to `plan-the-week`) are in this pace; the other recipes still wait and hide the right sidebar in their steps. A submenu entry that shares its name with something on screen is clicked by position (`move:` along the menu first, so it stays open), not by `click:@…`. An export notification shows the full local path: cut it out of the clip.

## How a clip is made

1. **Fixture.** Reuse a vault in `docs/screenshots/fixtures/` or make a small new one, named `<domain>-vault`.
   - Its content is believable but invented.
   - It contains only what the clip shows.
2. **Stack.** Bring the stack up with its own script (`tests/<stack>-env/<stack>-env.sh up`). It is seeded by its seed. When a clip changes server state, reset the stack between takes (`reset` or `down` + `up`), so a re-record starts from the same data.
3. **Recipe.** Write the recipe in `videos.conf`:
   - `title`, `feature` (the FEATURES.md section) and `spec` (every row it shows);
   - `vault`, `view`, `env` (`SHALE_FAKE_NOW`);
   - `fence = yes`, `stacks`, `config` and `secrets` for fenced runs (a stack implies the fence; secrets are the stack's test credentials, only in the fence), `addons = latex typst` for the add-ons a take needs, on the host and in the fence. The keys are described in the header of `videos.conf`.
   The steps use `pace:`, `pointer:on`, `say:` (a caption per idea), `type:` for what a person types, `text:` for long pastes, and `waitfor:@…` rather than long `wait:` before server results. Set `overlay = keys` where keys matter.
4. **Take.** Run `SHALE=<release bin> scripts/guide-video.sh <name>`, then check the take:
   - watch the video at 2x;
   - read `result.json`;
   - for every bug, look at `events.jsonl` and `video-failed.png`.
5. **Judge the take.** Ask whether the feature works as the guide note says. Note everything off:
   - a wrong label;
   - a dialog that jumps;
   - a missing busy state;
   - a key that does nothing;
   - a text that is cut;
   - an error toast;
   - something slow.

   Each of these is a bug or an issue (next section).
6. **Re-take** after a fix, until the take is clean. Keep the best take per clip in `~/Videos/shale/<domain>/<name>.webm` for the owner's review. Do not promote it.
7. **Guide note.** If the take shows that the guide note is wrong or missing a step, fix the note in the same lane as the bug (DEV-018).

## Bugs found while recording

- **One issue per finding** (`gh issue create -R rabalyn/shale`). It names:
  - the recipe and the step;
  - the take folder;
  - the frame (from `events.jsonl`);
  - what was expected (spec row or guide note).

  Label it `found-by-recording` and `kind:<code>` (see "The findings ledger"). Add its row to the ledger and its number to the Progress table.
- **Fix or file:**
  - A clear defect in code that a lane can own (small, inside one feature) gets a Sonnet lane. Its branch is `claude/<topic>-<N>`, from `dev/recording-session`.
  - A design question, a spec change of meaning, a new crate, a security relevant change or anything touching sync, mail sending or data loss only gets the issue, marked "needs owner".
- **One batch branch: `dev/recording-session`** (local, never pushed), from `dev/integration`.
  - Lanes merge into it.
  - Recipes and fixtures are committed to it per domain.
  - Merge `dev/integration` in whenever it moves.
- **Checks per lane** (never `land.sh`): `cargo fmt --check`, then clippy with `-D warnings`, then targeted nextest through `scripts/test-lock.sh` after `--no-run`, then `scripts/cross-check.sh`. Before every check, review the diffstat: the files must belong to that issue only.
- **Ready.** At the end of each day (or after about five fixes), send the main orchestrator `ready: dev/recording-session at <sha>, issues #…`. Then record with a binary built from that sha.
- **Re-record** the clips whose feature a fix touched, and the clips `--stale` names.

## The findings ledger (owner request 2026-12-14)

Every finding is classified so that, after the recordings, we can see recurring kinds of bugs and add the test cases or tooling that would have caught them.

**Where it lives.** `docs/screenshots/recording-findings.md`, in git on `dev/recording-session`.
- It has one table row per finding, written when the issue is opened.
- The row is completed when the fix is merged.
- The ledger is committed with each domain, like the Progress table.
- Each issue also gets the GitHub labels `found-by-recording` and `kind:<code>` (create the labels once), so `gh issue list -l kind:state` works as well.

**Columns:**

| Column | What goes in it |
|--------|-----------------|
| Issue | `#N` |
| Domain | 1 to 15, as in this plan |
| Recipe / step | the recipe name and the step that showed it |
| Kind | one code from the list below; a second one only if it really has two |
| Severity | `blocker` (the feature cannot be used), `major` (wrong result, or a workaround is needed), `minor` (looks or reads wrong) |
| Symptom | one line: what a person sees |
| Area | the module or feature folder of the cause (`src/…`), once known |
| Root cause | one line, once known (for example "state not refreshed after an async job", "egui id clash", "key consumed by a parent") |
| Why tests missed it | one code: `no-test`, `unit-only` (logic tested, the UI path not), `fake-server` (a stub answered what the real server does not), `spec-gap` (no rule said it), `test-shallow` (a test was there but asserted too little), `platform` (only on one system or display), `timing` (depends on order or speed) |
| Guard | the test or check that would have caught it: `ui-scenario`, `env-test`, `unit`, `property/fuzz`, `lint-test` (a repository check like fn_length or layers), `spec-row`, or `none` |
| Fixed in | commit sha, or `needs owner` |

**Kinds:**

| Code | Kind | Examples |
|------|------|----------|
| `crash` | a panic, a hang or an exit | a panic on an empty list; a dialog that never returns |
| `data` | data lost, damaged or written where it should not be | a save drops a line; front matter rewritten |
| `state` | stale or wrong UI state | a list not refreshed after a sync; a counter off after a delete |
| `focus` | keyboard and focus | a key that does nothing; focus lost after a dialog; a shortcut eaten by another widget |
| `layout` | drawing and layout | clipped text; overlapping panels; a dialog that jumps; wrong scroll position |
| `text` | wording, labels, translations | a wrong or untranslated label; a raw error string; a missing key name in a tooltip |
| `feedback` | busy state and feedback | no spinner; no toast after an action; a double trigger possible |
| `error` | error handling | a silent failure; an unclear error; no way to retry |
| `perf` | slow or laggy | typing lag; slow open; a frame stall during sync |
| `server` | server interop | a protocol detail the real server handles differently from our tests |
| `config` | settings | a setting not saved, not applied, or applied to the wrong vault |
| `reach` | discoverability | a feature with no menu entry or key; a guide step that cannot be done as written |
| `docs` | guide or spec does not match the program | the guide names a button that is not there |
| `privacy` | a leak of personal data, or a security rule broken | a path or account name in a log or an export |

**Pattern review** (step 4 of domain 16, written into `~/Videos/shale/REVIEW.md` and as a comment on #1351):
1. Counts by kind × domain, by kind × "why tests missed it", and by area.
2. A pattern is three or more findings with the same kind and the same root cause or the same "why missed" code. For each pattern:
   - name it;
   - list its issues;
   - propose the guard that catches the whole class (for example "every dialog closes with Escape and gives focus back: one UI scenario per dialog, generated from a list", "every async job ends in a toast or an error line: a lint test over the job types", "every protocol call has an env-test against the real server").
3. Open one issue per proposed guard, labelled `test-guard` and referring to the pattern's issues. Do not build them in this session unless they are small. The owner decides the order (CLAUDE.md: tooling for hard tests is proposed as a side track first).

## Stacks and memory

The machine has 31 GB, of which about 12 GB are free while builds run. Run at most two heavy stacks at once, and never Zammad and XWiki together while a build runs. Stop a domain's stacks before the next domain starts.

| Stack | Script | Fence host | Memory | Used by domains |
|-------|--------|------------|--------|-----------------|
| mail | `tests/mail-env/mail-env.sh` | `dovecot`, `mailpit`, `oauth` | small | 8, 9 |
| caldav | `tests/caldav-env/caldav-env.sh` | `radicale` | small | 7, 9 |
| forgejo | `tests/forgejo-env/forgejo-env.sh` | `forgejo` | ~1 GB | 13 |
| paperless | `tests/paperless-env/paperless-env.sh` | `paperless`, forwarded as `localhost:18100` | ~1.5 GB | 11 |
| zammad | `tests/zammad-env/zammad-env.sh` | `zammad`, forwarded as `localhost:18095` | ~4 GB | 11 |
| xwiki | `tests/xwiki-env/xwiki-env.sh` | `xwiki`, forwarded as `localhost:18190` | ~2 GB | 12 |
| tex | `tests/tex-env/tex-env.sh` (image) | — | build only | 6 |
| matrix | `tests/matrix-env/matrix-env.sh` | `matrix.shale.test` (`https://matrix.shale.test:18448`) | ~1 GB | 10 |
| feeds | #1350 | `gts`, `bsky` | ~1 GB | 10 |
| ext (Firefox) | `tests/ext-env/ext-env.sh` | — | ~1 GB | 9 (clipper side) |
| smb, nfs, syncthing | need root (#477) | — | — | 14, only with decision 3 |

paperless, zammad and xwiki are in the ui-env host table (#1347, DEV-222). They speak plain HTTP and have no certificate, so the fence forwards the port they have on the host to `localhost` inside (as for the mail stack's provider): the settings of a recipe use `http://localhost:18100`, `:18095` and `:18190`, the addresses of the stacks' own tests. Their names, ports and compose projects come from the stacks' files and are compared by a test, but they were not tried in podman: the first fenced take against each is also its test.

## The domains, in recording order

Order: domains without servers first, so the recorder is proven and bugs in the core surface early. The heavy stacks come later, one at a time. Each domain ends with a commit of its recipes and fixtures, a Progress row, and the coverage report for its spec files.

Clip names are recipe names. "Story" marks a long video meant for publishing. The others are short clips for the guide note named in brackets.

### 1. Getting started and the window (no server)
[Start here, Window layout, Tabs, Themes, Fonts, Settings reference, Vault settings]
- `first-start`: start screen, make a vault, the welcome note, the vault dropdown, known vaults.
- `tabs-and-panes`: open in a new tab, tab menu, panes side by side, drag a tab into a pane.
- `ribbon-and-sidebars`: the app icon, Files, Search and Tags on either side, collapse, F1.
- `themes-and-fonts`: switch theme, the font and text sizes, the editor font.
- `languages`: switch the interface language and back.
- `settings-search`: the settings search, settings that travel with the vault, vault settings.
- `command-palette`: Ctrl+Shift+P, steps, New note from the palette.
- `keymap`: the keymap view, rebinding a key, a conflict shown.
- `notifications`: the bell, toasts, do not disturb (driven by a local action).

### 2. Writing notes (no server)
[Notes and links, Editor, Reading view, Callouts, Text and code files]
- `link-completion` (exists), `preview-toggle` (exists).
- `headings-and-outline`: numbered headings, the heading-level bar, lift headings on paste, the outline following the cursor.
- `formatting`: the format bar, bold, italic, underline, sub- and superscript, colours, alignment, page breaks.
- `lists-and-tasks-in-notes`: lists, Enter continues, Tab indents, task boxes.
- `callouts`: in the editor, in the reading view, custom types.
- `footnotes-comments-quotes`: footnotes, comments, quote levels, folding in the editor and the reading view.
- `code-blocks`: syntax highlighting, code blocks as boxes, folding.
- `math-and-formula-builder`: inline and display math, the formula builder.
- `embeds-and-block-ids`: embedded notes, block IDs, links to a block.
- `properties`: front matter as a summary and as a card, type change, created, modified, priority, the title line, the date prefix.
- `find-and-replace`: find in a note, replace, regex.
- `text-files` (needs #1320): a `.bib` and a `.csv` edited in their own tab, line endings, the encoding banner, Convert to UTF-8.
- `carousel`: a carousel of notes and pictures.
- `media-in-notes`: pictures, sound and video players, media outside the vault, the media folder setting.

### 3. Keyboard only (no server)
[Keyboard shortcuts, Search and pickers]
- `keyboard-sidebar-and-list`: drive the sidebar and the file list without a mouse.
- `vim-editing`: vim-style editing with the key overlay; counts, operators, text objects as far as #1260 part E made them.
- `quick-open-and-pickers`: Ctrl+P, the pickers, the file picker, the vault folder picker.

### 4. Organising and finding (no server)
[Search syntax, Query blocks, Bases, Tags and people, Unlinked notes, Graph and backlinks]
- `search-and-filter-form`: the sources of the search, the query language, the filter form, rendered hits.
- `query-blocks`: a query block in a note, Obsidian searches, the extra terms.
- `bases`: a base, read only.
- `tags-and-auto-tags`: tags, colour tags, tags found automatically.
- `people-notes`: person notes, a link to a missing person makes the person, the addons folder.
- `unlinked-notes`: notes and drawings without links.
- `graph-tour` (story): graph views, back and forward of the filter, filter from the right-click menu, leave notes out, colours (type, age), tags as nodes and forces, the graph following the note.
- `year-rings`: the year-rings layout, weeks and days, labels, created versus modified.

### 5. Tasks, boards, templates, focus (no server)
[Tasks, Boards, Templates, Focus timer, Guide board]
- `todo-list`: the to-do list across notes, due dates, filters.
- `kanban-boards`: Space b, drag a card to a lane, from the file list, keys, long boards, dependencies.
- `templates-tour` (exists, story), `monday-plan` (exists, story; its calendar part runs on the local calendar).
- `capture`: the capture window, its keys, lists in capture (needs #1315).
- `focus-timer`: start, a phase end, the settings.
- `drawings`: draw, Obsidian canvases.
- `diagrams`: a Mermaid diagram, editing it, export.

### 6. Exports (no server; TeX image)
[PDF, Publishing a vault, Thesis sample]
- `pdf-builtin`: print properties, the built-in PDF, a folder as a book, a board as one PDF.
- `word-export`: export to Word, paste as Markdown.
- `latex-setup`: guided setup, Settings → LaTeX, fonts, template sets.
- `thesis-export` (story, #1351; replaces `tuda-thesis`, which used a university's template and a pretend TeX): the neutral set "Thesis
  (KOMA-Script)", a folder of chapter notes, a real LaTeX export (`ui-env-tex.sh`). It is recorded last, on a quiet machine. The waits for
  TeX are cut out, which the caption says. Look at, before it is shown:
  1. `result.json` says `"ok": true`.
  2. The figure is the picture, not the folder's note; the table has its caption.
  3. The entry `halliday2014` is typed into `references.bib` and saved; `[@hal` offers Halliday.
  4. The reading view numbers the figure and the table, with no toast or caption over them.
  5. The export window shows the set "Thesis (KOMA-Script)"; no list of template sets or catalogue entries is ever opened.
  6. The pages of the PDF are readable: title, contents, chapters, figure, table, citations, references.
  7. Names are invented (Max Mustermann), and no path of this computer is in a picture.
- `typst-export`: through the Typst add-on.
- `site-export`: a vault as a website, the personal-data check, opt-in, search and theme. The publish step itself goes to domain 13.

### 7. Calendar (caldav)
[Calendar]
- `calendar-local`: day, week and month views, make an event, move and resize by dragging.
- `calendar-caldav`: add a CalDAV account against Radicale, sync, edit on the server and see the change, attendees from the address book.
- `meeting-from-event`: the Meeting template filled from an event.

### 8. Mail (mail)
[Mail, Connection security and keys, Thread view]
- `mail-account`: add an account (password, then OAuth2 against the stack's pretend provider), the certificate question.
- `mail-reading`: read, flag, move, delete, mark read when opened, search, keyboard first (the mail view keys).
- `mail-compose`: compose, set up sending, the questions before sending, undo send, the Sent copy.
- `mail-encrypted`: signed and encrypted mail, answers to encrypted mail, keys, Thunderbird keys, keeping the key unlocked.
- `mail-to-vault`: import to vault, a follow-up mail continuing its thread, the thread view.

### 9. Import and the web clipper (mail, caldav, ext)
[Import, Web clipper]
- `import-files`: Add files…, Word files, saved web pages, the Import dialog.
- `import-dokuwiki`: a DokuWiki import from a fixture.
- `web-clipper-in-shale`: the clip target, the clipper's page, what arrives in the vault. The browser side is recorded with `tests/ext-env` Firefox only if the fence allows. Otherwise the plan records that this half has no clip, and why.

### 10. Chat and feeds (matrix, feeds: decisions 1 and 2)
[Chat, Feeds, Matrix at Northfield University]
- `matrix-tour` (story): settings, rooms, unread and favourites, notification modes, verify this device, pictures, files, saving a chat into the vault, sending with the Markdown preview.
- `feeds-tour` (story): several feeds, new posts waiting, notifications as a feed, search, a conversation, pictures big, save to vault, like, boost, reply, quote, post.

### 11. Helpdesk and documents (zammad, paperless; one at a time)
[Paperless, Zammad]
- `paperless`: settings, `[[d ` completion, a picked document, Paperless links, upload.
- `zammad`: an account, configured queries, the sync, the tickets tree and filters, the reading pane, open in the source, your text survives, the contacts, removing an account.

### 12. XWiki (xwiki)
[Publishing to a server]
- `xwiki-push`: push a vault to XWiki, its states, a re-push after a change.

### 13. Git sync and history (forgejo)
[Turn on sync, Git sync, Git sync sign-in problems, File history]
- `sync-wizard`: turn on sync against Forgejo, the address field, the token in the keyring, install git with one button (the fence's no-git mode).
- `sync-daily`: an edit, a sync, a change from the server, a conflict and its resolution, `.gitignore`, LFS media.
- `file-history`: the history panel, the comparison, source side by side, go back, thinning.
- `publish-site`: publish the vault site from the app.

### 14. Vault places (only with decision 3)
[Vaults in cloud and network folders]
- `vault-on-share`: a vault on SMB or NFS, shared files ask first, symbolic links.

### 15. Add-ons, updates, the command line, background work
[Add-ons, Updates, Command line, Background work, Data usage and caches]
- `addons-page`: Settings → Add-ons, a page per add-on, an add-on's accounts, what it reports.
- `updates`: Settings → Updates, release notes after an update. Use a fixture update feed: no real download.
- `busy-states`: the spinner, what is happening, Cancel, no double trigger.
- `data-usage`: data usage and caches, cleaning a cache.
- `cli`: a terminal clip of `shale <group> <verb>`, a running Shale and commands in the window. It is recorded with a terminal recorder, or listed as not showable in the window.

### 16. Sweep
- Run `guide-video.sh --coverage` over everything. Every uncovered spec row or FEATURES section gets one of these:
  - a clip;
  - a place in an existing clip;
  - an entry in the "not showable" list with a reason.
- Record the clips that `--stale` names after the day's fixes.
- Write the owner's review list: per domain, the clip files, the issues found, what was fixed, and what waits for the owner.
- Complete the findings ledger (root cause, why missed, guard for every row), then do the pattern review described in "The findings ledger".

## What "done" means

- Every user-facing `IS NOW` spec row and every FEATURES.md section is either named by a recipe or listed as not showable with a reason (`--coverage` shows zero gaps).
- Every recipe has a clean take in `~/Videos/shale/<domain>/` with its manifest.
- Every finding is an issue:
  - fixed ones are in `dev/recording-session`, sent `ready` to main;
  - the rest are marked "needs owner" or have a plan comment.
- The guide notes match what the takes show.
- The findings ledger is complete, and the pattern review is written, with a `test-guard` issue per pattern.
- The owner gets one report, `~/Videos/shale/REVIEW.md` (outside git), linking every take and issue. A summary goes on #1351.

## Re-recording later

`git log` on `docs/spec` and on the recipe since a take's manifest commit tells which clips are stale (`guide-video.sh --stale`, #1348). Bring the recipe's stack up, then run `scripts/guide-video.sh <name>`. The recipe, the fixture and the stack seed are all in git, so a take can be made again on any day by any session.

## Progress

| Domain | Recipes committed | Clean takes | Issues found | Fixed | Notes |
|--------|-------------------|-------------|--------------|-------|-------|
| 0 Phase 0 | — | — | #1347 #1348 #1349 #1350 | | |
| 1 Window | | | | | |
| 2 Writing | link-completion, preview-toggle | | | | |
| 3 Keyboard | | | | | |
| 4 Finding | | | | | |
| 5 Tasks/templates | templates-tour, monday-plan | | | | |
| 6 Exports | thesis-export | | | | needs #1320 |
| 7 Calendar | | | | | |
| 8 Mail | | | | | |
| 9 Import | | | | | |
| 10 Chat/feeds | | | | | decisions 1, 2 |
| 11 Zammad/Paperless | | | | | |
| 12 XWiki | | | | | |
| 13 Git sync | | | | | |
| 14 Vault places | | | | | decision 3 |
| 15 Add-ons etc. | | | | | |
| 16 Sweep | | | | | |

Guide videos (#1351), 2026-12-27: the "project meeting" video (`videos-meeting.conf`, three parts and one joined file, with
the Matrix room) is recorded. The single-feature recipes are recorded up to `carousel`, media-in-notes again with the new
build (no play click: the picture did not move). exports has no LaTeX run, which needs a download. The clips that showed bugs fixed since are recorded again. Next: the clips that need test servers. The thesis take is last.

**Block D (clips with test servers), 27 Dec.** Drafts, never taken, are in `videos-servers.conf`; their settings and secrets files are made by `video-servers-config.py` (`sync` also clones the vault of `sync-daily`; `forge` seeds the made-up repository `shale/room-tech` on the test Forgejo). Written: `calendar-local`, `calendar-caldav`, `mail-reading`, `mail-compose`, `mail-to-vault`, `file-history`, `zammad-tickets`, `feeds-tour`, `forge-panel`, `netbox-lookup`, `paperless-lookup`, `sync-daily`. Not written, and why: `matrix-tour` (a recording window never starts the Matrix client, CHAT-157, so a sign-in hook would not help: it needs a normal window as in `video-meeting-matrix.py`, more than 20 minutes of work), an Immich search with pictures (Immich is not a stack of the fence, `ui-env.sh` would need it, with its tests), `mail-account` (the account dialog needs a running stack to aim at; no pretend browser for OAuth2), `mail-encrypted` (test keys in the fence), `web-clipper-in-shale` (needs Firefox outside the fence), `xwiki-push` (a vault whose sink names the stack), `sync-wizard` (the token is typed in the take), `publish-site`.

**Server-free drafts, 27 Dec.** `busy-states`, `data-usage` and `import-dokuwiki` in `videos.conf`, never taken. Word export is shown by `exports`, templates by `templates-tour`. Skipped: `updates` and `cli` (need a download or a terminal), `site-export`, `latex-setup`, `typst-export` (a download, or a template list that names a workplace).

**Rules for recipes.** Every recipe runs in the container (`fence = yes` or `stacks`), so no path of this computer can appear; the only exception is `meeting-2-clip`, which needs the clipboard of the computer. A recipe with `overlay = keys` waits `wait:10` after setting the zoom, and the clip is cut at the second that `video-zoom-lead.sh <take>` prints, so the Ctrl++ keys are not seen.