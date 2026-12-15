# ADR-0058: One addons folder for everything a source brings into a vault, one dated layout, and an automatic one-time move of existing vaults

- **Status**: Accepted (2026-11-30, owner; the open questions are decided below, #890)
- **Date**: 2026-11-30
- **Specs**: ADDON-001 to ADDON-030 ([`docs/spec/addons.md`](../spec/addons.md), all SHOULD BE); the rows of existing spec files that change are listed in "Rows that change" below, not edited now
- **Issues**: #890 (this record, the specs, then the code); related: #875 (the dated folders of the Zammad sync), #878 (every source in data usage, caches, retention), #891 (the Unlinked notes view ignores source folders), #835 and #836 (personal-data guards)
- **Builds on**: [ADR-0001](0001-spec-driven-development.md), [ADR-0003](0003-data-safety.md) (never lose a user's file), [ADR-0004](0004-link-resolution-and-paths.md) (paths, link rewriting), [ADR-0005](0005-where-state-lives.md), [ADR-0054](0054-zammad-tickets.md) (Zammad tickets as notes)
- **Amended by**: [ADR-0063](0063-store-the-same-file-once.md) (Accepted 2026-12-03, #999): a source's files stay in its own `data/` only when the vault holds no copy of the same bytes, and a cleanup of a shared file is a second exception to 5.7 (ADDON-024)
- **Amends**: ADR-0054 §4 (where a ticket's note and files live) and the rule that the sync never moves anything (ZAM-036), for one move

## Context

Shale fills a vault with notes the person did not write: mails and events (IMP-003), saved social
posts (SOC-012), saved chat days (CHAT-412), web clips (CLIP-012), and, with ADR-0054, Zammad tickets
and Zammad contacts. Each source has made its own folder and its own layout:

| Source | Notes today | Files today |
|---|---|---|
| Mail and event import | a folder asked for in the Import dialog each time (last one remembered), flat | `z_media/<YYYY>/<MM>/<YYMMDD>_<name>` (IMP-004) |
| Social import | the folder used last, first `Social` (SOC-012), flat | `z_media/` |
| Chat archive | `chat_archive_folder` (default `Chat`), `<account>/<room>/` (CHAT-412) | next to the notes |
| Web clipper | the clip folder of the clip target, **flat**, `YYYY-MM-DD <title>.md` (CLIP-012) | `z_media/<YYYY>/<MM>/` (CLIP-046) |
| Zammad tickets | `Zammad-Tickets/` (flat; #875 makes it dated) | `Zammad-Tickets/<number> files/` |
| Zammad address book | `Zammad-Kontakte/` (ZAM-060, ZAM-061) | none |

The result is a vault root cluttered with folders the person did not make and rarely wants to browse,
a growing flat folder per source, and `z_media/`, which EDIT-003 means for the person's own files,
full of mail attachments. Every rule that must treat these notes as a group (the ignore rules ZAM-011,
SYNC-089, the push check ZAM-082, publishing ZAM-080 and SITE-056, the personal-data check #835, data
usage #878, the Unlinked notes view #891) has to name each folder separately, and the settings that name
them can point anywhere.

The owner (2026-11-30, #890): everything a source syncs, imports or caches into a vault (an
**addon**) lives below one folder, in one layout, and existing vaults are moved automatically.

## Decision

### 1. The addons folder

1. A vault has an **addons folder**: `addons/` below the vault root by default. It is a per-vault
   setting (CFG-006, `.shale/settings.json`, so it travels with the vault), holding a **folder name
   below the root**, with the same checks as any vault folder (2.).
2. Every path an addon's settings hold (the chat archive folder, the Zammad account folder, the clip
   folder, the mail and social import folders, the Zammad address book folder) is **relative to the
   addons folder and below it**. The Import dialog's folder box for mail and social still asks, but
   starts in and is limited to the addons folder's source folders.
3. The default source folders are `Mail`, `Social`, `Chat`, `Clips`, `Zammad-Tickets`,
   `Zammad-Kontakte`. The names of the existing settings keep their meaning; only their base moves.

### 2. No escape

A setting or a stored path is checked **when it is saved and again each time it is used**, on the
**resolved** path (the check is the one `VaultPath` of VAULT-018 plus a resolve step; it is not a
string test alone). Refused: an empty name; `..` anywhere; an absolute path; a drive (`C:`), a UNC
prefix (`\\server\share`), a `\\?\` prefix; a name Windows or macOS cannot hold (VAULT-026); a symlink
or Windows junction (or any component of the path) that resolves outside the addons folder. The
addons folder itself cannot be the vault root, cannot be `.shale/` or `.git/`, and cannot resolve
outside the root. A path that fails on use stops that one action, names the setting, and writes
nothing. Tests cover every case on Linux, macOS and Windows (DEV-049); the symlink case uses a real
symlink on Linux and macOS and a junction on Windows, and the test skips with a said reason only
where the platform denies creating one.

### 3. The layout of each addon

```
addons/<source folder>/
    <YYYY>/<MM>/<note>.md              the notes
    data/<YYYY>/<MM>/<item> files/     their attachments and pictures
```

- `<YYYY>/<MM>` is the **item's own date** in local time, never the import or sync date, so an item
  stays in one place for its whole life: a mail, its `Date`; an event, its start; a ticket,
  `created_at` (a new article does not move it); a clip, its capture time; a chat archive day, that
  day; a post, its date. An item with no date of its own goes into the month Shale first wrote it, kept from then on.
- A source's files go to its own `data/`, **not** to `z_media/`. `z_media/<YYYY>/<MM>/` stays for the
  person's own files (EDIT-003) and for what the person drops into a note. (`z_media` is the default
  of the media folder, a vault setting since #924, VAULT-053: wherever this text says `z_media/`, the
  vault's media folder is meant. The layout of the addons does not change.)
- The name of the note and of its files keeps the source's rule (IMP-003 `YYYY-MM-DD Subject`,
  ZAM-050 `<number> <title>`); only the folder around it is new. **On Windows, when the whole path
  would pass 260 characters, only the title part of the file name is shortened** (to fit, link-safe);
  the number or date part stays and the full title stays inside the note (its heading or property).
- A **free subfolder** below the source folder stays possible (`addons/Mail/<free>/<YYYY>/<MM>/`, the
  Import dialog's folder box, IMP-006); the date levels always follow it. The folder is made on first use.
- A note is found by its identity (the `zammad-id`, the `message-id`, the `room-id`, the clip's source
  URL and time), anywhere below the source folder, as ZAM-050 does today, so a note the person moved
  within the source folder is still the item's note, never moved back, and the sync does not write a
  second one. A note the person drags **out of `addons/`** stays private by its type (the guards and
  publishing look at the type, not only the folder), and Shale **says so** when it happens.
- The chat archive keeps its own inner levels (`<account>/<room>/`) and puts the date levels below
  them (`Chat/<account>/<room>/<YYYY>/<MM>/<day>.md`); the account and room parts are not a second
  source.

### 4. Which sources are addons

| Addon (folder below `addons/`) | Today's deviation |
|---|---|
| Zammad tickets | not released yet: ships in its final layout (see 5), no move |
| Zammad address book (`Zammad-Kontakte`) | not released yet: ships in its final layout, dated by `created_at` of the user record, or the month Shale first wrote it when Zammad gives none |
| Chat archive | undated per room, at the root |
| Mail and event import | folder asked each time; files in `z_media/` |
| Social import | folder used last; files in `z_media/` |
| Web clipper | **flat** note (CLIP-012); pictures in `z_media/` (CLIP-046) |

Not an addon: **the person's own address book** (the people folder, PPL-001), the person's own notes,
and `z_media/`. Their folders stay where they are, and nothing below them is moved. A later source
(a feed reader, a calendar archive) is an addon by default; a spec row of its own says otherwise.

**The web clipper** changes in two places: the note goes to `<clip folder>/<YYYY>/<MM>/` of the
capture time (CLIP-012; the `YYYY-MM-DD <title>` name stays), and the pictures go to
`<clip folder>/data/<YYYY>/<MM>/<note name> files/` named by their hash as today (CLIP-046; the hash
name, the re-encoding and the dedupe of the same picture twice stay, now per clip folder instead of
vault-wide). The clip target (CLIP-057) is a vault and a folder **relative to its addons folder**.

### 5. Moving existing vaults, once, automatically (owner decision, 2026-11-30), after a question (owner decision, 2026-12-15)

On the first start of the version that brings this, **per vault**, Shale finds the source folders
outside the addons folder and moves them into the layout.

**Shale asks before the first move in a folder it does not know** (owner decision, 2026-12-15, #1389: "yes,
ask before the first move in an unknown folder"; this changes "at once, without asking" of the 2026-11-30 decision for the first move;
the vault is moved automatically from then on). A folder is unknown while **this device has no recorded
yes for the vault**. The yes is kept in Shale's own settings of this device, by the resolved path of the vault
(`known_vaults::canonical`), and **never in the vault**: a folder that comes from elsewhere can bring its own `.shale/` with the
marker (6.) and a journal (4.). Neither is a yes, and being in the list of known vaults is none either. With nothing to move and no journal Shale asks
nothing; with a recorded yes it moves as below, also at every later start and for an interrupted move. **A journal without a recorded yes is not a
confirmed move:** Shale asks, and reads, repairs and removes nothing of it (not even a partial copy) before the yes. The question
shows the folder with its full path, how many notes and files move from which folder to which, and how many notes get their links
rewritten (counted in the background, reading only); its buttons are Move and Not now. The yes is saved before the first change, and when it cannot
be saved nothing moves and the person is told. Not now changes nothing, and Shale asks again at the next start, not again in
this session; Move now in Settings → Vault stays, and its click is the yes. Until the answer, and after Not now, the sources and the add-ons write
nothing into the vault and say why (`sources_blocked()`), proposals wait, and no add-on matching of contacts starts; this holds from the first
frame on, so a folder that was not looked at yet blocks as well. A sync of the vault runs as usual unless a journal is there. After the yes the sources also stay blocked while a journal is left (a run that failed keeps it): Shale says the move was
interrupted and that Move now goes on with it. A start that was refused because something else holds the vault is tried again later, without a second
question. The click of Move or Move now counts for the vault that was open when it was made, and for no other. The command
line never moves: only the window (`app/addons_move.rs`) runs the move, and a test scans for it. The steps:

1. **Finding**: from the settings (the one function that names the source folders, shared with #891 and
   #878), and by type (`chat-*`, `type: email`, a note with the mark `imported:` (IMP-076), `social-post`; never by the Import dialog's last folder, which is the person's own, #913)
   for notes the settings do not name. Anything the person's own people folder or `z_media/` holds is
   not touched, except a mail or clip picture that a moved note embeds: it goes to `data/` with the
   note **only when no other note embeds it** (otherwise it is copied, and the original stays).
2. **A background job** (JOB-001, Cancel, progress, a result line "Moved N notes and M files into
   `addons/`"); the window never waits. Nothing is moved while the vault has unsaved edits in a note it
   would move, and a note open in the editor is moved after it is saved and reloaded at the new place.
3. **Each note** to its dated folder (3.), **its files** to `data/`, and **every link rewritten** that
   points to a moved note or file: wikilinks, Markdown links, embeds, properties that hold links
   (ADR-0004, VAULT-013, VAULT-016), in every note of the vault, with the same rewrite engine rename
   uses. A source folder outside `addons/` today (`Archiv/Chat`, a clip folder at the root) is moved to `addons/<its last folder name>`; **its setting and the links to it are rewritten** too.
4. **A file that cannot be moved** (locked, no permission, a name that the target cannot hold, a clash
   that the person's own file causes) **stays, is named in the result, and is tried again at the next
   start**; Settings → Vault also has a **Move now** button that runs the job again at once. A clash never overwrites (DATA-013): the second file gets a number. A move is a rename that never replaces
   where the file system allows it, and otherwise (across a mount inside the vault) a copy, a check of the bytes and a removal of the original, per file, so a crash loses nothing (ADR-0003). *Changed 2026-12-02 by the owner's decision on #890: rename where the file system allows it, copy-check-remove otherwise.*
   A journal in the vault's device-local state (`.shale/`-free, ADR-0005) lets the next start resume. **An interrupted move resumes before any sync of the vault runs**; the syncs of a vault wait for the move.
5. **One commit** in the vault's history (the vault has git: one commit "Move source folders into
   addons/", containing only the move; a vault without git gets the same via the file history
   snapshot, HIST). Sync is paused while the move runs and the commit is made before the next sync, so
   a second device sees a rename, not a delete and a new tree.
6. **Once**: the done state is a per-vault marker (`addons-moved` with a version in the vault's
   settings, so a second device of the same synced vault finds the files moved already and does
   nothing). The move happens **at once after the yes**, without waiting for other devices. The marker is information about the files, **not a
   yes** (a copied folder can carry it). A Shale that knows the
   marker, on a device that did not move itself, **warns "update Shale" and stops writing into the
   sources** until the device runs the new version. **An older Shale cannot know the marker, so it may
   recreate the old source folders (and write new items there) until it updates.** For the released
   sources (chat archive, mail and social imports, clips) the move **runs again at every start** (and
   by Move now) and picks up whatever an older device wrote into an old folder, by the same job
   (5.1 to 5.5).

   **Zammad is not part of the move.** The Zammad sync has never been released (the owner's own local
   tests are its only use), so no vault holds old-layout tickets or contacts. It ships in its final
   layout (#875 plus #890) before its first release, and its tickets cannot be duplicated across the
   old and the new place; there is no clash rule and no trash path for it.
7. **The one exception** to the rule that a sync never moves anything: ZAM-036 and its siblings (the
   sync never deletes, trashes or moves a note, a folder or a file) get this single, named exception,
   scanned for the way ZAM-036's test scans: the move code is in one module (`addons/migrate.rs`), and
   no other code path of a source moves a note.

### 6. Rows that change (the code phase edits them; this record changes none now)

| Row | Change |
|---|---|
| ZAM-011, SYNC-089 | the default ignore rules name **one rule, `addons/`** (anchored, from the setting), instead of one per source folder; the old per-folder rules are read as before for a vault not yet moved and dropped from Shale's block after the move |
| ZAM-082, SYNC-092 | the push check's private folders are "below the addons folder" plus the people folders; the check by type stays for notes found elsewhere |
| ZAM-080, SITE-056, SITE-095 | `site_export/rules.rs::private_folders` returns the addons folder and the people folders; the private types stay as they are |
| #835 personal-data check, ZAM-083, SITE-090 | treats "below the addons folder" as the private kind, with the private types |
| ZAM-045, ZAM-050, ZAM-053 | the account folder is relative to the addons folder; the note and `<number> files` paths are those of 3. (extends #875) |
| ZAM-060, ZAM-061 | the Zammad address book is a source folder below the addons folder; the people folder is not |
| ZAM-036 | the one exception of 5.7 |
| ZAM-085, #878's USE rows | data usage lists each addon by its folder below the addons folder, with `data/` counted with its notes; the cache and retention rows follow the same list |
| CHAT-412 | the archive folder is relative to the addons folder; the date levels are added |
| CLIP-012, CLIP-046, CLIP-057 | see 4. |
| IMP-003, IMP-004, IMP-006, SOC-012 | mail and social notes go to the dated source folder, files to `data/`; the dialog's folder is limited to the addons folder |
| EDIT-003 | adds that `z_media/` is only for the person's own files |
| NAV-072, QUERY-031 (#891) | "the source folders" is "below the addons folder", plus any old folder not moved yet |
| VAULT-018 | names the addons folder among the checked vault folders |
| CFG-006 | the new per-vault setting |
| The user guide (a vault, DEV-018) | the addons folder, the layout, the setting, the one-time move, and the screenshots that show a source's folder |

## Alternatives considered

1. **Leave each source where it is and only add a list of source folders** (the minimum #891 and
   #878 need). Rejected by the owner's wish for an uncluttered vault; it also leaves the guards with N
   rules instead of one.
2. **A hidden folder (`.shale/addons/`).** Rejected: the notes are real notes the person reads, links to
   and searches; a hidden folder is not synced by every tool and is skipped by the index.
3. **No `data/`: files next to the note.** The first Zammad design did so. A dated tree of notes with
   attachment folders between them makes the note list noisy and the folder rules ("everything under
   `data/`") hard; `data/` mirrors the date tree and keeps the notes' folders pure.
4. **Keep files in `z_media/`.** Rejected by the owner: `z_media/` is the person's.
5. **Date by import time.** Rejected: an item would move when it is refreshed, and a re-import would
   write the same item twice.
6. **Move only on request ("Move now" button).** Rejected by the owner: automatic, once, with a
   result line. A **Move now** button stays available to retry (owner, Q7).
7. **Fixed folder name `addons/`, not a setting.** A person who already has an `addons` folder of their
   own needs another name; a setting costs one row and the checks of 2. exist anyway.

## Consequences

- **Good**: one place for everything not written by the person; one rule for ignore, push, publishing,
  personal data, orphans, data usage; one layout; a flat folder never grows beyond a month.
- **Cost**: a large one-time move with link rewriting in every vault (the riskiest part: it touches
  notes the person wrote, because they link to moved notes); sync clients see a lot of renames once;
  a vault used on two devices needs both updated, or the older device recreates the old folders
  (the marker of 5.6 stops a Shale that knows it; an older Shale cannot know it and may recreate the
  old folders until it updates, which the next new Shale moves again).
- **Risk and its test**: link rewriting at the scale of a vault with thousands of mails; covered by a
  fixture vault with every source, the person's own notes linking in and out, a moved-and-edited note,
  a locked file, and a crash between copy and removal.
- **Settings of existing users** keep working: an old absolute-looking or vault-relative source folder
  setting is converted by the move; a setting that cannot be converted is named and
  the source is paused, not written to a wrong place.
- **Windows long paths**: `addons/<source>/<YYYY>/<MM>/<name>.md` plus `data/<YYYY>/<MM>/<item> files/<file>`
  is deeper than today's paths: past 260 characters the title part of a name is shortened (3.).

## Decided by the owner (2026-11-30, comment on #890)

1. **The setting's name and place, and the default.** The default is `addons`, a vault setting in
   Settings → Vault.
2. **A source folder setting that points outside the new folder today.** The source is moved to
   `addons/<its last folder name>`, and its setting and the links to it are rewritten (5.3).
3. **A person's manual moves.** A note moved inside `addons/` is found by its id and never moved back.
   A note dragged out of `addons/` stays private by its type (guards, publishing), and Shale says so (3.).
4. **Windows paths over 260 characters.** Only the title part of the file name is shortened; the number
   or date part stays, and the full title stays inside the note (3.).
5. **The move and a running sync.** The syncs of a vault wait for the move; an interrupted move resumes
   before any sync runs (5.4).
6. **The same ticket in the old and the new place.** Dropped: the Zammad sync has never been
   released, so no vault holds old-layout tickets. Zammad ships in its final layout (#875 plus #890)
   before its first release and is not part of the move (5.6).
7. **A file that could not be moved.** It is tried again at the next start, and Settings → Vault has a
   **Move now** button (5.4).
8. **A device on the old version.** The move happens at once and a version marker goes into the vault;
   a Shale that knows it warns "update Shale" and stops writing into the sources; an older Shale cannot
   know the marker and may recreate the old folders until it updates (5.6).
9. **The Import dialog.** A free subfolder below the source folder stays possible
   (`addons/Mail/<free>/<YYYY>/<MM>/`); the date levels always follow (3.).
10. **An item with no date of its own.** It goes into the month Shale first wrote it, kept from then on (3.).
