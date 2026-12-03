# Spec: the addons folder (ADDON)

**IS NOW** = true of the code today · **SHOULD BE** = agreed target. Format: [ADR-0001](../decisions/0001-spec-driven-development.md).
Design: [ADR-0058](../decisions/0058-addons-folder.md) (Accepted 2026-11-30, owner). Issue: #890 (ADDON-031 to ADDON-035: #999, [ADR-0063](../decisions/0063-store-the-same-file-once.md), Proposed); related: #875, #878, #891, #835, #836.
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
| ADDON-010 | **`<YYYY>/<MM>` is the item's own date** in local time, never the import or sync date: a mail its date, an event its start, a ticket its `created_at`, a clip its capture time, a chat archive day that day, a post its date; an item with no date of its own goes into the month Shale first wrote it, kept from then on. (#890, #875) | SHOULD BE | `addons/layout.rs` | — |
| ADDON-011 | (The media folder is the vault's setting, VAULT-053; `z_media/<YYYY>/<MM>/` is its default.) **A source's files go to its own `data/`, not to `z_media/`;** `z_media/<YYYY>/<MM>/` stays for the person's own files (EDIT-003). (#890) | SHOULD BE | `addons/layout.rs`, `import.rs` | — |
| ADDON-012 | **An item stays in one place for its whole life:** a refresh, a new article or a re-import writes the same note; an item is found by its identity (`zammad-id`, `message-id`, `room-id`, clip source and time) anywhere below its source folder, so a note the person moved there is still the item's note and is never moved back. (#890, ZAM-050) | SHOULD BE | `addons/layout.rs` | — |
| ADDON-013 | **The names keep their source's rule** (IMP-003, ZAM-050); only the folders around them are new, and a taken name gets a number (DATA-013). A free subfolder below the source folder stays possible (`addons/Mail/<free>/<YYYY>/<MM>/`); the date levels always follow it. (#890) | SHOULD BE | `addons/layout.rs` | — |
| ADDON-014 | **The chat archive keeps its account and room levels** and puts the date levels below them, `<account>/<room>/<YYYY>/<MM>/`. (#890, CHAT-412) | SHOULD BE | `chat/archive/` | — |
| ADDON-015 | (The media folder is the vault's setting, VAULT-053; `z_media/<YYYY>/<MM>/` is its default.) **The people folder is not an addon:** the person's own address book, their notes and `z_media/` are never moved by the addons code, and nothing below them is counted as a source folder. (#890, PPL-001) | SHOULD BE | `addons/mod.rs` | — |

## The sources (ADDON-016 to ADDON-019)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| ADDON-016 | **These are addons:** the Zammad tickets, the Zammad address book, the chat archive, the mail and event import, the social import, the web clipper; a later source is an addon unless its own row says otherwise. (#890) | SHOULD BE | `addons/mod.rs` | — |
| ADDON-017 | **The web clipper's note goes to `<clip folder>/<YYYY>/<MM>/` of the capture time** (a change of CLIP-012; the `YYYY-MM-DD <title>` name stays). (#890) | SHOULD BE | `clip/import.rs` | — |
| ADDON-018 | **The web clipper's pictures go to `<clip folder>/data/<YYYY>/<MM>/<note name> files/`,** named by their hash as today (a change of CLIP-046); the clip target's folder is relative to the addons folder (CLIP-057). (#890) | SHOULD BE | `clip/import.rs` | — |
| ADDON-019 | **One function names the source folders of a vault** from the settings (the addons folder and, until the move has run, the old folders): the ignore rules, the push check, publishing, the personal-data check, data usage (#878) and the Unlinked notes view (#891) all use it; **imported mails and events are not found by a folder** but by their mark `imported` (IMP-076, NAV-076), because the Import dialog's folder is the person's own. (#890) | SHOULD BE | `addons/mod.rs` | — |

## Moving existing vaults (ADDON-020 to ADDON-030)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| ADDON-020 | **On the first start that brings this, Shale moves the source folders it finds outside the addons folder** into the layout, once per vault, as a background job (JOB-001) with progress and Cancel, and says what it moved; a vault another device moved already is found moved and left alone. (#890, owner decision 2026-11-30) | SHOULD BE | `addons/migrate.rs` | — |
| ADDON-021 | **Each note goes to its dated folder, its files to `data/`, and every link to a moved note or file is rewritten** in every note of the vault, with the engine that rename uses (VAULT-013, VAULT-016); a source folder outside the addons folder goes to `addons/<its last folder name>` and its setting and the links to it are rewritten. A file another note embeds is copied, not moved. (#890) | SHOULD BE | `addons/migrate.rs` | — |
| ADDON-022 | **A file that cannot be moved stays, is named in the result and is tried again at the next start;** a move is copy, check, remove per file, never overwrites (DATA-013), and a crash between the steps loses nothing (ADR-0003). Settings → Vault has a **Move now** button that runs the job again at once. (#890) | SHOULD BE | `addons/migrate.rs` | — |
| ADDON-023 | **The move is one commit in the vault's history** (or one history snapshot without git), made before the next sync; the syncs of a vault wait while the move runs, and an interrupted move resumes before any sync runs. (#890) | SHOULD BE | `addons/migrate.rs`, `gitsync/` | — |
| ADDON-024 | **This is the one exception to ZAM-036 and its siblings** (the sync never deletes, trashes or moves): the move code is in one module and a test scans that no other code of a source moves a note. (#890) | SHOULD BE | `addons/migrate.rs` | — |
| ADDON-025 | **A note dragged out of `addons/` stays private by its type** (the push check, publishing and the personal-data check look at the type as well as the folder), and Shale says so when it sees it. (#890, ZAM-080, SITE-056) | SHOULD BE | `addons/mod.rs`, `gitsync/guard.rs` | — |
| ADDON-026 | **On Windows, a path over 260 characters shortens only the title part of the file name;** the number or date part stays and the full title stays inside the note. (#890) | SHOULD BE | `addons/layout.rs` | — |
| ADDON-027 | **The move writes a version marker into the vault** (its settings, CFG-006) and happens at once; a second device of a synced vault finds the files moved. (#890) | SHOULD BE | `addons/migrate.rs` | — |
| ADDON-028 | **A Shale that knows the marker and runs on a device that has not moved warns "update Shale"** and stops writing into the sources until it is updated. An older Shale cannot know the marker and may recreate the old source folders until it updates; the next new Shale moves them again. (#890) | SHOULD BE | `addons/migrate.rs` | — |
| ADDON-029 | **For the released sources (chat archive, mail and social imports, clips) the move runs again at every start** and picks up what an older device wrote into an old folder; **Zammad is not part of the move:** it ships in its final layout (#875 plus #890) before its first release, so no old-layout ticket exists and no clash rule or trash path is built. (#890) | SHOULD BE | `addons/migrate.rs` | — |
| ADDON-030 | **Settings → Vault has a "Move now" button** for files the last run could not move; they are also tried again at the next start (ADDON-022). (#890) | SHOULD BE | `settings/vault.rs` | — |

## One copy of a file in the vault (ADDON-031 to ADDON-035)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| ADDON-031 | **A source's files go to its own `data/` only when the vault holds no copy of the same bytes** (IMP-102): vault-wide deduplication amends ADDON-013's and ADDON-018's "own `data/`", and an item's folder is not always self-contained. (#999, ADR-0063) | SHOULD BE | `addons/layout.rs`, `media/dedup.rs` | — |
| ADDON-032 | **A shared file that a cleanup must keep lies in `addons/shared/data/<YYYY>/<MM>/<hash>.<ext>`** (the month of the move, the SHA-256 as name, the extension the file had); the folder is made on first use. (#999, ADR-0063) | SHOULD BE | `addons/shared.rs` | — |
| ADDON-033 | **Every link to a file that moves to `addons/shared/` is rewritten** in every note of the vault with the engine that rename uses (VAULT-013, VAULT-016): wikilinks, Markdown links, embeds and property links; the display text stays. The move is copy, check of size and hash, link rewrite, removal of the original, per file (ADDON-022), so a crash loses nothing. (#999, ADR-0063) | SHOULD BE | `addons/shared.rs` | — |
| ADDON-034 | **This is the second exception to ADDON-024 and to ZAM-036, MAIL-009 and their siblings:** besides the one-time move, the cleanup the person switched on moves a file that another note still links to, in one module (`addons/shared.rs`); a test scans that no other code of a source moves or trashes a file. A source's sync itself still never moves anything. (#999, ADR-0063) | SHOULD BE | `addons/shared.rs` | — |
| ADDON-035 | **The web clipper's dedup is vault-wide** (a change of ADDON-018): a picture whose re-encoded bytes are anywhere in the vault is linked, not written again; a new one goes to the clip's own `data/` as ADDON-018 says. (#999, ADR-0063) | SHOULD BE | `clip/import.rs`, `media/dedup.rs` | — |
