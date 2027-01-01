# Decision records

This folder holds the **decision records** (ADRs, `NNNN-title.md`): *why* Shale is built the
way it is. They are append-only. *What* Shale does today is in the living specs in
[`docs/spec/`](../spec/README.md). How the two work together: [ADR-0001](0001-spec-driven-development.md).

## Decision records

| ADR | Title | Status |
|---|---|---|
| [0001](0001-spec-driven-development.md) | Spec-driven development with IS NOW / SHOULD BE specs | Accepted |
| [0002](0002-documentation-structure.md) | One job per document | Accepted |
| [0003](0003-data-safety.md) | Data safety: never lose or corrupt a user's file | Accepted |
| [0004](0004-link-resolution-and-paths.md) | Link resolution, link rewriting and vault paths | Accepted |
| [0005](0005-where-state-lives.md) | Where state lives: global settings vs. per-vault data | Accepted |
| [0006](0006-engineering-baseline.md) | Engineering baseline: CI gates, background jobs, external programs, structure | Accepted |
| [0007](0007-mail-client.md) | A built-in mail view (IMAP), and later sending and signing | Accepted |
| [0008](0008-git-sync.md) | Integrated git sync | Accepted |
| [0009](0009-mail-server-writes.md) | Mail phase 2: writing to the server (flags, move, delete) | Accepted |
| [0010](0010-sending-mail.md) | Mail phase 3: writing and sending mail (SMTP) | Accepted |
| [0011](0011-mail-encryption.md) | Mail phase 4: OpenPGP and S/MIME with the system's GnuPG | Accepted |
| [0012](0012-social-feeds.md) | Social feeds: Mastodon and Bluesky, saved as notes | Accepted, amended by 0045 |
| [0013](0013-forgejo-and-issue-tracking.md) | Forgejo is the home of development; its issues track all work; GitHub builds and distributes releases | Accepted, amended by 0017 |
| [0014](0014-sidebar-layout.md) | The sidebar layout: one list of icons per menubar, stacked views on the right | Accepted, amended by 0033 |
| [0015](0015-media-playback-and-storage.md) | Media playback in notes (own audio engine, ffmpeg for video) and media files in Git LFS | Accepted, amended by 0059 |
| [0016](0016-local-landing.md) | Changes land locally: merged, checked and pushed by `scripts/land.sh`; CI checks `main` afterwards | Accepted, amended by 0018 |
| [0017](0017-github-issues-forgejo-ci.md) | GitHub is the public home and holds the issues (numbers kept); Forgejo keeps git and CI; GitHub builds only releases | Accepted, amended by 0018 and 0025 |
| [0018](0018-tag-only-ci.md) | Forgejo CI runs for tags only; `make-tag.sh` makes pre-release check tags, `make-release.sh` releases; `land.sh` moves the local `main` | Accepted |
| [0019](0019-latex-export-managed-texlive.md) | PDF export through LaTeX templates, with a managed TeX Live (LuaLaTeX), templates in the vault | Accepted, amended by 0020 |
| [0020](0020-current-texlive.md) | The managed TeX Live and the test image follow the current TeX Live | Accepted, amended by 0021 |
| [0021](0021-weekly-texlive-check.md) | The current TeX Live is checked weekly and for releases, not on every tag | Accepted, amended by 0022 and 0026 |
| [0022](0022-env-tests-podman-storage.md) | The env-tests job keeps podman's storage on a runner volume | Accepted |
| [0023](0023-auto-update.md) | Shale checks GitHub releases and updates itself (notify, download or install) when the person wants it; package-managed installs are never touched | Accepted |
| [0024](0024-gpl-licence.md) | Shale is licensed under the GPL-3.0-or-later (before: MIT); releases up to v0.6.7 stay MIT | Accepted |
| [0025](0025-github-checks-main.md) | GitHub checks macOS and Windows on every push of `main` (per green check tag) and saves the Rust cache there; `make-release.sh` stops on a red run | Accepted, amended by 0095 |
| [0026](0026-weekly-only-texlive-refresh.md) | Only the weekly run rebuilds the TeX image without the cache; tags use the cached image | Accepted |
| [0027](0027-managed-git.md) | A managed git, installed with one button | Accepted |
| [0028](0028-file-history.md) | File history: snapshot commits and restoring a version | Accepted |
| [0029](0029-sync-wizard-and-git-credentials.md) | The sync wizard, git credentials through GIT_ASKPASS and detection of shared folders | Accepted |
| [0030](0030-media-outside-the-vault.md) | Media outside the vault: library links and file links | Accepted |
| [0031](0031-performance-gates-on-the-workstation.md) | Performance gates only on the owner's workstation (a flagged time regression is confirmed by an interleaved re-run); statistics only on GitHub, nothing on Forgejo | Accepted |
| [0032](0032-thread-links-of-imported-items.md) | Thread links of imported mails and posts: `previous` / `next` wikilinks, a `thread-id`, reply-header matching, a thread view in the right sidebar | Accepted |
| [0033](0033-views-on-either-side.md) | Files, Search and Tags on either side of the window: move or copy, one shared state, the same stored layout | Accepted, amended by 0038 |
| [0034](0034-kanban-boards.md) | Kanban boards as notes, one query language with a validator and budget, a background search worker, note properties (created, modified, priority), dependencies, board PDF | Accepted |
| [0035](0035-windowed-editor.md) | A windowed editor for very long notes: stitched block layouts first, a window over the text only if that is not enough | Proposed |
| [0036](0036-browser-extension-clipper.md) | A companion browser extension saves web pages into the vault (native messaging into a spool folder, allowlist capture, images only from the browser) | Accepted |
| [0037](0037-signed-release-files.md) | Release files are signed by the owner with an SSH ed25519 key (SSHSIG, namespace per file), the public key is built into Shale and the updater requires the signature | Accepted, amended by 0045 |
| [0038](0038-main-views-as-sidebar-companions.md) | Mail, Calendar and Feeds as compact companions in the right sidebar: placed by move or copy like Files, a view state of their own per place, shared data | Accepted |
| [0039](0039-thesis-citations-and-references.md) | Thesis writing: Pandoc citations, `{#fig:x}` labels with `@fig:x` references for figures, tables, equations and sections, a BibTeX `.bib` bibliography, biblatex+biber in TeX, hayagriva for the built-in PDF and site, pandoc `--citeproc` for Word | Accepted |
| [0040](0040-export-fonts.md) | Fonts of the exports: `print-font`, `print-font-sans`, `print-font-mono` take any family or a font file; the vault `fonts/`, then system fonts, then TeX Live; real faces; `fsType` licence bits; fontspec overrides with one retry | Accepted |
| [0041](0041-word-export-citations-and-references.md) | Citations and cross-references in the Word export: pandoc `--citeproc` formats the citations (the same CSL styles as the built-in exports), Shale numbers and resolves the references itself and hands marks to its Lua filter; no pandoc-crossref | Accepted |
| [0042](0042-formula-svgs-and-the-formula-builder.md) | Formula SVGs and the formula builder: a builder dialog on the engine of EDIT-047 with palettes and placeholder snippets, formulas written as SVG outlines with the TeX in `<metadata>`, shown by typesetting that TeX (never as a picture), exports use the TeX, a right-click menu, "Used in" through the peek, and search over the TeX | Accepted |
| [0043](0043-one-file-picker.md) | One file and folder picker: the system's dialog first (rfd, off the UI thread), Shale's own picker as the fallback and by setting; one ask/answer mailbox for every place that needs a path | Accepted |
| [0044](0044-callouts.md) | Callouts: Obsidian's syntax with one model and parser, colours derived from the theme (contrast-checked in every theme), Shale's own icons as one path definition, the fold mark written to the file, a fixed print palette for the exports | Accepted |
| [0045](0045-matrix-client.md) | The Matrix client: tokio allowed for Matrix only, on one thread; aws-lc-rs replaces ring (one crypto implementation); rusqlite 0.41; the `matrix` cargo feature (off in dev builds at first, on by default since #843); the test stack on the homelab; build time and size measured | Accepted |
| [0046](0046-notification-center.md) | The notification center: one bus all sources post to, per-source on/off and minimum interval with bundling, dedup, a focus rule, a privacy rule (no message text), a device-local recent list, one delivery step where OS backends plug in later; calendar reminders ring in the app | Accepted |
| [0047](0047-purging-deleted-chat-messages.md) | Purging deleted chat messages: a 24 h holding window keeps chat notes out of the history, Shale's own stores and the local history are purged without asking, the synced history only with a typed consent and a yes per run (force-push with a lease; a marker makes other devices rewrite theirs); what cannot be reached is said | Accepted, amends 0008 and 0028 |
| [0050](0050-cli.md) | A command line over a shared action layer: verb groups, one hand-written table for parser, help, completions, IPC and MCP, exit codes, a user-only socket instead of the TCP hand-over port, a vault lock, no sign-in without a window | Accepted |
| [0051](0051-typed-properties.md) | Typed properties: widgets for the front matter, edited in place, the YAML kept as written | Accepted |
| [0052](0052-obsidian-queries-bases-and-canvas.md) | Obsidian's search embeds, Bases and Canvas: read what a vault has, on the query worker and the renderer of #664 | Proposed |
| [0053](0053-typst-engine.md) | Typst as a second template engine: embed the compiler behind a cargo feature, one block model and two writers, templates as data built in by default (#705, owner decision 2026-11-27) | Accepted |
| [0054](0054-zammad-tickets.md) | Zammad tickets as notes: configured queries, an incremental sync that never deletes, ticket cards, quote bars, a contacts address book linked to the own one, guards against publishing and syncing personal data | Accepted |
| [0055](0055-confinement-at-the-program-chokepoint.md) | Confinement at the program chokepoint: every start of a program has a policy or names why not; per-system backends, Windows restricted token with low integrity (SEC-B13, owner decision 2026-11-29) | Accepted |
| [0056](0056-addon-api-source-protocol.md) | An extension API as a versioned Shale Source Protocol between the host and helper executables: sources, engines and sinks, helpers only (no WASM), host-drawn views and declarative panels, no secret/get in v1, vault access only through the core, OS sandboxes from the first extension, first-party signed packages (#810) | Accepted |
| [0057](0057-mermaid-diagrams.md) | Mermaid diagrams: mermaid-rs-renderer always built in and in the core for good, painted with egui, first scope flowchart, sequence, state, class, ER and pie, all five exports, the code block as the fallback (#738) | Accepted |
| [0058](0058-addons-folder.md) | One addons folder for everything a source brings into a vault: no-escape checks, one dated layout (`<YYYY>/<MM>/` and `data/`), the web clipper brought in line, an automatic one-time move of existing vaults (#890) | Accepted |
| [0059](0059-lfs-for-pdfs-and-pictures.md) | PDFs and pictures go to Git LFS too: the vault's block grows, SVG stays plain, old plain files are left, an older block is refreshed by the next sync, a site repository stays media-only (#930) | Accepted |
| [0060](0060-ui-tests-of-the-real-window.md) | UI tests of the real window: scenario files, a runner with a report, the podman fence, and the suite runs on demand only, not from land.sh or the Forgejo CI (epic #888, owner decision 2026-12-01) | Accepted |
| [0061](0061-paperless-ngx-integration.md) | Paperless-ngx integration (DMS): find, link, download and upload documents behind a seam shaped like the Source Protocol; system curl, hostile-input rules, a stopgap consent until #810, an own podman stack (#870) | Accepted |
| [0062](0062-xwiki-export.md) | Export to a stock XWiki through its REST API in XWiki 2.1 syntax: DokuWiki → Shale → XWiki, one space per vault, a changed page is refused and reported, deleted notes are only reported, HTTP Basic over HTTPS, or for a wiki behind an identity provider a pasted browser session cookie (amendment 2026-12-03, OPEN-023) | Accepted |
| [0063](0063-store-the-same-file-once.md) | Store the same file once: a vault-wide hash index, links that carry the source's own name, an edit question for shared files, cleanup by reference (#999) | Accepted |
| [0064](0064-network-allowlist-and-socket-relay.md) | Each connector and extension reaches only its hosts: an allowlist in the core, redirects followed and addresses pinned by the core, and a socket relay so a confined program has no network of its own | Proposed |
| [0065](0065-one-connection-broker.md) | One connection broker: Shale alone resolves, checks and opens every connection of a confined program and hands it over through one per-sandbox socket (curl and git over SOCKS5, ssh through `shale --relay`), extensions over the protocol channel | Accepted |
| [0066](0066-ui-structure.md) | UI structure: views return actions, work wakes the window, four layers, a function-length ratchet | Accepted |
| [0067](0067-hybrid-ed25519-and-ml-dsa-signature.md) | Update files get a second signature, ML-DSA-65, in a file next to the Ed25519 one; both must verify once a version expects it; the owner makes and keeps the key; work starts only when a list of checks on `aws-lc-rs` is ticked | Accepted |
| [0068](0068-note-templates-and-capture.md) | Note templates and capture: Markdown templates in `templates/notes/` with `{{…}}` placeholders and no scripts, a one-key capture menu and `shale capture`, folder rules, add-on templates, the XWiki home folder as the target space, page layouts and no raw xwiki block, status colours (#1149) | Accepted |
| [0069](0069-xwiki-pull-and-force-push.md) | Pull from the XWiki home folder (own reader, protected blocks, only on command, nothing deleted locally) and an opt-in force push | Accepted |
| [0070](0070-person-colours.md) | Person colours: own, group (#1183) and automatic colours (the 12 most-linked people of the last 90 days, sticky, cached in `.shale/`), split when a person has a group and a personal colour, one palette readable in every theme, resolved by the core for links, mail, chat, Zammad, graph and every export (XWiki as an inline style of fixed shape) | Accepted |
| [0071](0071-i18n-fluent.md) | Interface languages with Fluent: `fluent-bundle` as the only i18n crate, one `.ftl` per language (en source, de first-class, drop-in files as untrusted text), per-key fallback to English, dates and numbers from messages in each file instead of `NUMBER()` or ICU4X | Accepted |
| [0072](0072-matrix-out-of-process.md) | Matrix out of process: the Matrix backend becomes the add-on `shale-addon-matrix` (chat UI stays core, protocol 1.2, the helper holds its own session secret, own network limited to the account's hosts, in process on Windows and macOS until #1046, not installed by default) | Accepted |
| [0073](0073-engine-contribution-point.md) | The engine contribution point: a compile service (the Typst writer stays in core, the compiler moves into an add-on that gets a prepared read-only folder, a hard kill at the time limit, no network), Typst out of `shale` before the next release (#1026, #1118) | Accepted |
| [0076](0076-people-identities.md) | People and identities (accepted 2026-12-13): one person note per human, sources attach identities (`identities` key, source-owned keys, panels per source), matching by e-mail, E.164 phone and name (automatic only when unambiguous, else asked once and remembered), "Merge into..." with aliases, the identity record that CardDAV (#1237) and LDAP (#1255) deliver (#1253) | Accepted |
| [0077](0077-addon-sdk-and-two-classes.md) | One SDK for every add-on (`shale-addon-sdk`, compiled into each helper, add-on side only), the protocol crate split into the wire contract and domain helpers, two classes of add-ons (first-class signed by the owner, third-party from a list with a warning and trust rules), the version soft until the extractions settle (#1269) | Accepted |
| [0078](0078-latex-engine-addon.md) | The LaTeX compile and the LaTeX templates move into the engine add-on `shale-addon-latex` (accepted 2026-12-13): the writer stays in the host, Shale downloads and the helper parses, the sandbox is kept in process, not installed by default (confirmed by the owner 2026-12-14, with the rule that Shale never depends on the SDK), Typst's templates follow in #1310 (#1239) | Accepted |
| [0079](0079-text-encodings.md) | Text encodings (accepted 2026-12-14): a text file is detected (mark, UTF-16 by NUL pattern, NUL = binary, valid UTF-8, a score of Windows-1252, ISO-8859-15 and -1, Windows-1250, ISO-8859-2, Windows-1251, KOI8-R; Windows-1252 wins ties), edited and written back in its own encoding; the tables are ours in `encoding.rs` (no encoding_rs or chardetng: size goal #1118); a choice from the status line is stored per file; notes stay UTF-8 (DATA-008); no CJK, no UTF-32 | Accepted |
| [0080](0080-own-text-in-add-on-notes.md) | The person's own text in notes that add-ons, imports and the chat archive write (proposed, #1396): one rule in the core, a check value per part in one hidden last line, the person's version of an edited part in `<!-- shale: mine -->` blocks below it, unbalanced markers are text, three-way update, a copy of the whole note only for notes of unknown state, the legacy hash kept for older Shales, deletion removes the value and asks about the block, every writer of a note listed |
| [0081](0081-forge-accounts-addon.md) | Forge accounts add-on (accepted 2026-12-14): GitHub, Gitea, Forgejo and GitLab through plain REST via the host's `http/request` (not the CLIs), one add-on `forge` with three backends, the Matrix pattern, live views with an in-helper cache and prefetch, a host index, notes only on Follow, writes behind preview and confirm with a per-account switch, the code view last (#1327) | Accepted |
| [0082](0082-shape-catalogue.md) | The shape catalogue (accepted 2026-12-15): shapes are TOML files in sets (set / family / shape), loaded, validated and listed by Shale; an add-on only carries them as `[[shape_sets]]`, vault sets in `.shale/shapes/` need no add-on; ports with fixed kinds, a generated body, one shape in two outputs (a draw.io cell, an Excalidraw group), inserted as a copy, searched in a panel and a picker, sets read as hostile input with limits; amended 2026-12-24: named shapes in a tree, typed ports, suggested cables, own shapes, replacing a device (#1427) | Accepted |
| [0083](0083-addon-file-formats-and-diagrams.md) | The add-on API for file formats and diagrams (accepted 2026-12-15): `[[file_formats]]` in the manifest, the protocol feature `diagrams` (open, page, edit, save, index, relink), a display list that Shale paints, edit ops with the host's undo, ids given by the host, every returned file checked before the safe write, bytes Shale did not write trashed before they are replaced, a way back check, one sandboxed session per file, limits; amended 2026-12-24: one drawing editor for Excalidraw and draw.io files (#1642) | Accepted |
| [0084](0084-trail-of-private-notes.md) | A trail for private notes that are not synced (#1444): how two devices know the same note, and a plain list, a keyed hash, an encrypted list or the notes themselves encrypted; what each gives away | Accepted (option C) |
| [0085](0085-link-sources-and-cards.md) | Link sources and link cards: an add-on answers a search after `[[x ` and says what an address leads to; plain web links, cards in memory only, read only enforced by the host, downloads written by Shale; NetBox and Immich first (#1584, #1585, #1586) | Proposed |
| [0086](0086-changes-that-wait-for-an-answer.md) | Changes that wait for the person's answer (#1499): one place to approve or decline; only what is written nowhere else is stored, one file for each question in the address book itself, so it syncs exactly when the book does; an answer counts on all devices | Accepted |
| [0087](0087-addon-state-on-the-device.md) | What an add-on keeps on the computer goes over the protocol (#1395): `device/state`, documents declared in the manifest and written by the core; damaged is never empty; only declared SDK databases stay with the add-on | Accepted |
| [0088](0088-inventories.md) | Inventories: an add-on offers rooms, devices and cables to the drawing editor, and writes single approved changes; NetBox is the first (#1734) | Accepted |
| [0089](0089-device-details-in-the-vault.md) | The details of a device (name, room, serial number, tags, addresses) are kept once in the vault, one readable file per device in `.shale/devices/`; a drawing holds only the id; nothing removes them by the way (#1736) | Proposed |
| [0090](0090-loose-coupling.md) | Modules and systems are loosely coupled; a tight coupling needs the owner's approval; what is coupled today waits for the split of the core (#1633) | Accepted |
| [0091](0091-shared-lists-and-records.md) | Shared lists and records: an add-on says what a thing is, the core draws it, keeps the changes and asks; lines as icon packs; KitchenOwl is the first (#1776) | Proposed |
| [0092](0092-texts-of-add-ons.md) | Texts of add-ons: each brings its own language files and sends keys with values, the core makes the sentence; plain text stays valid (#1230) | Proposed |
| [0093](0093-git-transfer-repository.md) | The git that talks to a server works in a repository of its own, never in the vault; what it brings is checked and then taken over (#1807) | Accepted |
| [0094](0094-heavy-checks-on-the-owners-computer.md) | Heavy checks run on the owner's computer, Forgejo runs light checks and passes `main` on, GitHub tests again before a release (#1814) | Accepted, amended by 0095 |
| [0095](0095-release-linux-x86-64-only.md) | Only Linux x86_64 is released for now; macOS, Windows and arm64 are built and tested but block nothing (#1813) | Accepted |

Format: Context, Decision, Consequences (and Alternatives if any). Statuses: *Proposed* →
*Accepted* → (*Superseded by NNNN*). An accepted ADR is not edited; a new one supersedes it.

## Review 2026-11-14

Two reviewers looked at the README, the docs and the code: the lead, and a second agent who
checked every claim against the code and looked for anything missed. The findings below are the
basis for the specs and ADRs.

### Good: keep it

- **Plain data, no lock-in**: `.md` notes, Excalidraw JSON with unknown fields kept, iCalendar.
  No database.
- **Pure, well-tested core modules**: `markdown`, `lists`, `calendar::ics`, `time`, `mail` and
  `diagram_canvas::layout`.
- **Strong testing culture**: 179 tests.
  - Headless egui UI tests click the real controls.
  - Real-window runs use `--screenshot --keys`.
  - A pretend CalDAV server is driven through real `curl`.
  - A UTF-8 torture test.
- **Security for CalDAV is thought through**:
  - One chokepoint, `request_with`, with https only and limited redirects.
  - Passwords in the keyring, sent to `curl` on stdin with `-q`.
  - XML read without DTDs.
  - External programs started without a shell.
- **Safe-by-default moves in places**:
  - Trash instead of delete.
  - Calendar moves write the new copy before deleting the old one.
  - Drops ask mail programs for a copy only.
  - Import folders cannot leave the vault.
  - Broken drawings open read-only.
- **An action queue** (`enum Action`) decouples the UI from the main mutations.
- **Release discipline**: semver and a changelog, and CI checks that the tag matches the version
  and that release notes exist.
- **Few dependencies**: a pure-Rust PDF stack and no date library.

### Bad: fix or decide

| Finding | Severity | Spec / ADR |
|---|---|---|
| Note and drawing writes are not atomic (plain `fs::write`) | high | DATA-004, ADR-0003 |
| An outside change made while typing is silently overwritten by autosave; drawings are never reloaded | high | DATA-002/003, ADR-0003 |
| A note that cannot be read opens empty and is overwritten on the first key | high | DATA-008, ADR-0003 |
| Write errors are swallowed; a broken config resets to defaults and loses the calendars | high | DATA-009, CFG-003/004 |
| Rename can move a note outside the vault (`../../x`, `/tmp/x`) | medium | VAULT-018, ADR-0004 |
| Rename rewrites links by name text: it drops folder parts, rewrites links to other same-named files, loses `#heading` in markdown links, and compares ASCII only. Folder rename rewrites nothing | medium | VAULT-013/016, ADR-0004 |
| A path link to a missing file silently falls back to any same-named file and shows blue | medium | LINK-003/010, ADR-0004 |
| Per-vault state lives in the global config; the config has no version | medium | CFG-005, ADR-0005 |
| A panic in a background job leaves its spinner running forever | medium | JOB-002, ADR-0006 |
| `xdg-open` gets server URLs and mail attachments without a check | medium | SEC-006, ADR-0006 |
| CI does not run on PRs and has no clippy, fmt or `-D warnings`; actions are not pinned by SHA | low | BUILD-004 |
| 22 crates are vendored only for an old offline sandbox, so they get no upstream fixes | low | BUILD-006 |
| Per frame: `all_tasks()` and `backlinks()`; the rescan is O(n²) | low | PERF-001/002 |
| `ShaleApp` is a god object with ~50 fields, its `impl` is spread over 3 files, and 38 modules sit flat | low | ADR-0006 §6 |
| No spec layer; `IMPLEMENTATION.md` mixes four jobs and has drifted (stale backlog, dependency list, test count, sandbox notes, two keyboard tables) | process | ADR-0001, ADR-0002 |

### Where the reviewers disagreed

- **Specs and ADRs in one folder?** The second reviewer argued that ADRs are fixed records and
  specs are living, so they should not be mixed. Resolution: two sibling folders,
  `docs/decisions/` (append-only) and `docs/spec/` (changes with the code).
- **How far to spec**: we agreed to spec guarantees (data, formats, links, security, sync,
  keys), about 5–15 rules per area, and not layout, wording or heuristics.
- **The lead's first draft** said rename at least handled path links. The second reviewer showed
  that it matches them but rewrites them wrongly (it drops the folder and picks links by name).
  That changed VAULT-013 into a documented defect.
