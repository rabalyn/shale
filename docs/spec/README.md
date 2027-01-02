# Shale specs

Living specs: what Shale guarantees today (**IS NOW**) and what it should guarantee (**SHOULD BE**).
How they work: [ADR-0001](../decisions/0001-spec-driven-development.md).

| File | Areas | IDs |
|---|---|---|
| [vault-and-files.md](vault-and-files.md) | Vault, create/rename/move/trash, writing data, settings, git sync, the file history panel and comparison, network shares and cloud folders, data usage and caches | VAULT, DATA, CFG, SYNC, HIST, NET, USE |
| [links-and-editor.md](links-and-editor.md) | Link syntax and resolution, editing, navigation, keys and keybindings | LINK, EDIT, NAV, KEY |
| [features.md](features.md) | Tasks, drawings, calendar, network security, import, people, tags, PDF, window layout (ribbon, right sidebar), selecting and copying text | TASK, DRAW, CAL, SEC, IMP, PPL, TAG, PDF, LAY, MEDIA, TXT, UX |
| [tex-export.md](tex-export.md) | PDF export through LaTeX templates, the managed TeX Live, template sets, the test stack, the Typst engine | TEX, TYP |
| [book-export.md](book-export.md) | A folder, up to the vault, as one PDF: the folder convention, the book layout, the dialog and `shale export pdf` | BOOK |
| [word-export.md](word-export.md) | A note as a Word file through pandoc: the dialog, the filter, the reference document, finishing the file | DOCX |
| [site-export.md](site-export.md) | A vault as a Hugo site: what is published, `shale export site`, links, front matter, media, backlinks, theme and server recipe | SITE |
| [search-queries.md](search-queries.md) | The shared query language (boards, sidebar search, picker), its validator and budget, the background search worker, the filter and sort form | QUERY |
| [boards.md](boards.md) | Kanban boards: the board note, lanes, cards, peek, drag, dependencies, sort keys, board PDF | BOARD |
| [web-clipper.md](web-clipper.md) | The browser extension that saves a page or selection into the vault: native host and spool, capture, conversion, images, clip target | CLIP |
| [social.md](social.md) | Mastodon and Bluesky feeds, saving posts as notes | SOC |
| [chat.md](chat.md) | The embedded Matrix client: the `matrix` build feature, aws-lc-rs as the one crypto library, the one async thread, `shale matrix-versions`; later sign-in, trust, the Chat view (reading UI against a made-up source: timelines, threads, media, accounts in the settings), the archive | CHAT |
| [focus-timer.md](focus-timer.md) | The focus (pomodoro) timer: presets of work and break phases, the widget and status bar item, the sound, the break overlay, restart | FOCUS |
| [updates.md](updates.md) | Checking GitHub releases, the checksum, notify / download / install, the install kinds, restart | UPD |
| [file-picker.md](file-picker.md) | The one file and folder picker: the system's dialog first, Shale's own picker, shortcuts, New folder | PICK |
| [cli.md](cli.md) | The command line: verb groups, one table, exit codes, JSON output, where a command runs, the vault lock, the user-only socket, credentials, MCP | CLI |
| [addon-api.md](addon-api.md) | The add-on API: helper executables, the versioned Shale Source Protocol, the host's powers, packages and signing, engines, file formats and diagrams (Proposed, all SHOULD BE) | EXT |
| [netbox.md](netbox.md) | The NetBox add-on: account and token, the search behind `[[n `, the card of an object, the inventory for drawings | NBX |
| [kitchenowl.md](kitchenowl.md) | The KitchenOwl add-on: account and token, shopping lists, amounts, item pictures (Proposed, all SHOULD BE) | KOW |
| [immich.md](immich.md) | The Immich add-on: account and key, the search behind `[[i `, the card of a picture, the download | IMM |
| [mermaid.md](mermaid.md) | Mermaid diagrams: a native Rust renderer, the first scope, on screen and in the exports (Proposed, all SHOULD BE) | MERM |
| [engineering.md](engineering.md) | Forge and work tracking, development rules, build and release, background jobs, performance | FORGE, DEV, BUILD, JOB, PERF |
| [busy-states.md](busy-states.md) | The inventory of every long action: where it runs, whether it can stop, what it shows, what is moved onto the busy registry (JOB-003…JOB-014) | JOB |
| [notifications.md](notifications.md) | The notification center: the bus, privacy, the recent list and bell, the banner, opening, shortcuts, settings, the sources Tasks, Calendar reminders, Mail, Feeds | NOTIF |
| [zammad.md](zammad.md) | Zammad tickets as notes: account and token, queries, seed and incremental sync, the notes, quote levels, the ticket cards, contacts and their matching, address-book views, privacy guards, the test stack | ZAM |
| [xwiki-export.md](xwiki-export.md) | Export to a stock XWiki: the pages pushed through the REST API in XWiki 2.1 syntax, one space per vault, nothing overwritten that changed in the XWiki, deleted notes only reported, the login, the writer, the test stack | XWIKI |
| [templates.md](templates.md) | Note templates and capture: Markdown templates with `{{…}}` placeholders, new note from template and insert, shipped templates and the person's copies, the one-key capture, folder rules, the XWiki template set, no scripts | TPL |
| [addons.md](addons.md) | The addons folder: one folder below the vault root for everything a source syncs or imports, its no-escape checks, the dated layout, the web clipper's change, the one-time move of existing vaults | ADDON |
| [dms.md](dms.md) | Paperless-ngx documents: the seam shaped like the Source Protocol, the test stack, the client, settings, `[[d` completion, download into the vault, upload, recognising links (Proposed, all SHOULD BE) | DMS |
| [mail.md](mail.md) | Local mail store, IMAP account and sync, flags and moves, sending, signing and encrypting | MAIL |
| [i18n.md](i18n.md) | Interface languages: English source and German, message keys and key lints, one file per language and drop-in files as untrusted text, per-key fallback, the Language setting, dates, numbers and plurals, the command palette as proof area (SHOULD BE, #1216) | LANG |
| [own-text.md](own-text.md) | The person's own text in notes that add-ons, imports and the chat archive write: check values per part, the person's version in `<!-- shale: mine -->` blocks, the check line, deletion, migration (all SHOULD BE, #1396) | OWN |
| [forges.md](forges.md) | Forge accounts as an add-on: GitHub, Gitea, Forgejo and GitLab through REST via the host, accounts and write permission, hostile content, supported versions, cache and prefetch, the views, writes, index and links, CI, the test stack, the code view (all SHOULD BE, #1327) | FRG |
| [crashes.md](crashes.md) | A crash of the window: the panic hook and the report, where reports are kept, the crash window with its buttons, the repeat rule and the start without tabs; the end without a panic and the jobs in the background are planned (#1451) | CRASH |
| [shapes.md](shapes.md) | The shape catalogue for drawings: sets of shape files (set / family / shape), ids, the format, ports and their kinds, generated bodies, the draw.io and Excalidraw outputs, copy and update, panel and search, extending from Shale, sets as untrusted data (SHOULD BE, #1354, #1427) | SHAPE |
| [drawio.md](drawio.md) | The draw.io add-on, the reader: what files are read (mxfile, bare model, `.drawio.svg`, `.drawio.png`), hostile-input limits, the checked page model, style strings, labels as runs; the display list and the server are SHOULD BE (#1436, #1354) | DIO |
| [open-points.md](open-points.md) | Undecided questions (open work: GitHub issues) | OPEN |

## Rules for editing

- One rule per row, one testable sentence, present tense. Describe behaviour, not code.
- IDs are stable: never renumber or reuse; mark a dropped rule *Retired*.
- A known defect is an `IS NOW ⚠` row (how it behaves) next to the `SHOULD BE` row (the fix).
- Change the spec **before** the code; flip `SHOULD BE` → `IS NOW` in the same change that
  makes it true, with the test name in the Test column.
- Tests that check a rule carry its ID in the name or a `// spec: ID` comment; a test checks that
  every such comment names an existing row (DEV-014, `tests/spec_refs.rs`).
- The Test column of an `IS NOW` row names tests that exist (`file.rs::test_fn`, a `cargo test` filter or a script),
  or starts with `process`, `CI` or `untested`; a test checks this (DEV-033, `tests/spec_refs.rs`). A test a row names carries that row's ID in its name or in a `// spec: ID` comment above it (DEV-039; the exceptions of today are in `tests/spec_refs_allowlist.txt` and only shrink).
- A `SHOULD BE` row with planned work names its GitHub issue (`#N`; `raba/shale#N` in older rows is the same number); open work is
  tracked in the issues, not in these files (FORGE-004, FORGE-007).
