# Spec: the addons folder (ADDON)

**IS NOW** = true of the code today · **SHOULD BE** = agreed target. Format: [ADR-0001](../decisions/0001-spec-driven-development.md).
Design: [ADR-0055](../decisions/0055-addons-folder.md) (Proposed 2026-11-30, the owner reviews it before code). Issue: #890; related: #875, #878, #891, #835, #836.
Every row is SHOULD BE; nothing of this is built. The rows of other spec files that change are listed in the ADR ("Rows that change"), not edited in place.

## The folder and its checks (ADDON-001 to ADDON-008)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| ADDON-001 | **A vault has an addons folder,** `addons/` below the vault root by default, a per-vault setting (CFG-006) holding a folder name; everything a source syncs, imports or caches into the vault (an addon) lives below it. (#890) | SHOULD BE | `settings/`, `addons/mod.rs` | — |
| ADDON-002 | **Every path an addon's setting holds is relative to the addons folder and below it:** the chat archive folder, a Zammad account folder, the clip folder, the mail and social import folders, the Zammad address book. (#890) | SHOULD BE | `addons/mod.rs` | — |
| ADDON-003 | **No escape:** a name that is empty, holds `..`, is absolute, has a drive, UNC or `\\?\` prefix, or is a name a platform cannot hold (VAULT-026) is refused. (#890, VAULT-018) | SHOULD BE | `addons/path.rs` | — |
| ADDON-004 | **A symlink or junction that leads out is refused:** the check is made on the resolved path, for every component, so a link inside the addons folder that points outside it stops the action. (#890) | SHOULD BE | `addons/path.rs` | — |
| ADDON-005 | **The addons folder itself cannot be the vault root, `.shale/` or `.git/`, and cannot resolve outside the root;** the setting is refused with the reason. (#890) | SHOULD BE | `addons/path.rs`, `settings/` | — |
| ADDON-006 | **The check runs when a setting is saved and again each time a path is used,** on the resolved path; a path that fails on use stops that one action, names the setting and writes nothing. (#890) | SHOULD BE | `addons/path.rs` | — |
| ADDON-007 | **The checks are tested on Linux, macOS and Windows** (DEV-049): each case of ADDON-003 to ADDON-005, a real symlink (Linux, macOS) and a junction (Windows). (#890) | SHOULD BE | `addons/path_tests.rs` | — |
| ADDON-008 | **The setting is edited in Settings → Vault** with the default shown, and changing it asks before it moves the sources (ADDON-020); an invalid value keeps the old one and says why. (#890) | SHOULD BE | `settings/vault.rs` | — |

## The layout (ADDON-009 to ADDON-015)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| ADDON-009 | **Each addon has `<source>/<YYYY>/<MM>/<note>.md` for its notes and `<source>/data/<YYYY>/<MM>/<item> files/` for their attachments and pictures.** (#890) | SHOULD BE | `addons/layout.rs` | — |
| ADDON-010 | **`<YYYY>/<MM>` is the item's own date** in local time, never the import or sync date: a mail its date, an event its start, a ticket its `created_at`, a clip its capture time, a chat archive day that day, a post its date; an item with no usable date gets the month of its first write and keeps it. (#890, #875) | SHOULD BE | `addons/layout.rs` | — |
| ADDON-011 | **A source's files go to its own `data/`, not to `z_media/`;** `z_media/<YYYY>/<MM>/` stays for the person's own files (EDIT-003). (#890) | SHOULD BE | `addons/layout.rs`, `import.rs` | — |
| ADDON-012 | **An item stays in one place for its whole life:** a refresh, a new article or a re-import writes the same note; an item is found by its identity (`zammad-id`, `message-id`, `room-id`, clip source and time) anywhere below its source folder, so a note the person moved there is still the item's note. (#890, ZAM-050) | SHOULD BE | `addons/layout.rs` | — |
| ADDON-013 | **The names keep their source's rule** (IMP-003, ZAM-050); only the folders around them are new, and a taken name gets a number (DATA-013). (#890) | SHOULD BE | `addons/layout.rs` | — |
| ADDON-014 | **The chat archive keeps its account and room levels** and puts the date levels below them, `<account>/<room>/<YYYY>/<MM>/`. (#890, CHAT-412) | SHOULD BE | `chat/archive/` | — |
| ADDON-015 | **The people folder is not an addon:** the person's own address book, their notes and `z_media/` are never moved by the addons code, and nothing below them is counted as a source folder. (#890, PPL-001) | SHOULD BE | `addons/mod.rs` | — |

## The sources (ADDON-016 to ADDON-019)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| ADDON-016 | **These are addons:** the Zammad tickets, the Zammad address book, the chat archive, the mail and event import, the social import, the web clipper; a later source is an addon unless its own row says otherwise. (#890) | SHOULD BE | `addons/mod.rs` | — |
| ADDON-017 | **The web clipper's note goes to `<clip folder>/<YYYY>/<MM>/` of the capture time** (a change of CLIP-012; the `YYYY-MM-DD <title>` name stays). (#890) | SHOULD BE | `clip/import.rs` | — |
| ADDON-018 | **The web clipper's pictures go to `<clip folder>/data/<YYYY>/<MM>/<note name> files/`,** named by their hash as today (a change of CLIP-046); the clip target's folder is relative to the addons folder (CLIP-057). (#890) | SHOULD BE | `clip/import.rs` | — |
| ADDON-019 | **One function names the source folders of a vault** from the settings (the addons folder and, until the move has run, the old folders): the ignore rules, the push check, publishing, the personal-data check, data usage (#878) and the Unlinked notes view (#891) all use it. (#890) | SHOULD BE | `addons/mod.rs` | — |

## Moving existing vaults (ADDON-020 to ADDON-024)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| ADDON-020 | **On the first start that brings this, Shale moves the source folders it finds outside the addons folder** into the layout, once per vault, as a background job (JOB-001) with progress and Cancel, and says what it moved; a vault another device moved already is found moved and left alone. (#890, owner decision 2026-11-30) | SHOULD BE | `addons/migrate.rs` | — |
| ADDON-021 | **Each note goes to its dated folder, its files to `data/`, and every link to a moved note or file is rewritten** in every note of the vault, with the engine that rename uses (VAULT-013, VAULT-016); the settings that held the old folders become relative. A file another note embeds is copied, not moved. (#890) | SHOULD BE | `addons/migrate.rs` | — |
| ADDON-022 | **A file that cannot be moved stays, is named in the result and is tried again at the next start;** a move is copy, check, remove per file, never overwrites (DATA-013), and a crash between the steps loses nothing (ADR-0003). (#890) | SHOULD BE | `addons/migrate.rs` | — |
| ADDON-023 | **The move is one commit in the vault's history** (or one history snapshot without git), made before the next sync; the sync waits while the move runs. (#890) | SHOULD BE | `addons/migrate.rs`, `gitsync/` | — |
| ADDON-024 | **This is the one exception to ZAM-036 and its siblings** (the sync never deletes, trashes or moves): the move code is in one module and a test scans that no other code of a source moves a note. (#890) | SHOULD BE | `addons/migrate.rs` | — |
