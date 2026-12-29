# ADR-0063: Store the same file once: a vault-wide hash index, links with the source's own name, edits that ask, and cleanup by reference

- **Status**: Accepted (2026-12-03, owner: the ADR and the six answers below; the owner's four decisions of 2026-12-02 are built in)
- **Date**: 2026-12-02
- **Specs**: IMP-099 to IMP-105 ([`docs/spec/features.md`](../spec/features.md)), ADDON-031 to ADDON-035 ([`docs/spec/addons.md`](../spec/addons.md)), ZAM-119 to ZAM-122 ([`docs/spec/zammad.md`](../spec/zammad.md)), CLIP-090 to CLIP-092 ([`docs/spec/web-clipper.md`](../spec/web-clipper.md)), VAULT-063 and VAULT-064 ([`docs/spec/vault-and-files.md`](../spec/vault-and-files.md)); for the owner's answers IMP-106, IMP-107, VAULT-065, VAULT-066, SYNC-101, ADDON-036, ADDON-037 and SITE-097 ([`docs/spec/site-export.md`](../spec/site-export.md))
- **Issues**: #999 (this record, the specs, then the code); related: #890 (the addons folder)
- **Builds on**: [ADR-0001](0001-spec-driven-development.md), [ADR-0003](0003-data-safety.md) (never lose a user's file), [ADR-0004](0004-link-resolution-and-paths.md) (paths, link rewriting), [ADR-0005](0005-where-state-lives.md), [ADR-0058](0058-addons-folder.md) (the addons folder)
- **Amends**: [ADR-0058](0058-addons-folder.md) §3 (a source's files go to its own `data/`: no longer always) and §5.7 / ADDON-024 (a second, named exception to "a sync never moves")

## Context

The same file often reaches a vault more than once: a PDF that a mail carries and that a Zammad ticket
holds too, a logo in every signature, a picture a web page shows on ten clips, a report the person
dropped into the Import dialog a month after it came by mail. Today:

- The web clipper names a picture by the SHA-256 of its re-encoded bytes and stores the same picture
  once (CLIP-046); ADR-0058 keeps this but per clip folder (ADDON-018).
- Manual import names attachments `z_media/<YYYY>/<MM>/<YYMMDD>_<name>` (IMP-004), with no check.
- Under ADR-0058 every source item keeps its own `addons/<source>/data/<YYYY>/<MM>/<item> files/`, so
  one attachment in a mail and in a ticket is stored twice.
- Sources never delete (MAIL-009, ZAM-036). The one automatic cleanup is the Zammad retention
  (ZAM-046 to ZAM-049, off by default): delete or anonymize moves the ticket's whole files folder to the trash.

The owner asked (2026-12-02, #999) whether an import can check a file's hash against the media already
in the vault so that the same file is stored once, and how cleanup, links and edits then work.

## Decision

### 1. Scope: the whole vault

The check covers **every source** (mail and event import, Zammad, the web clipper, the manual Import
dialog, social and chat archive, any later addon source) **and the person's own `z_media/`** and their
other media files. It covers **attachments and media only** (pictures, audio, video, PDFs, other
files that a note links to). **A note (`.md`) is never deduplicated.** (Owner decision 1.)

This changes ADR-0058: "a source's files go to its own `data/`" becomes "a source's files go to its own
`data/` when the vault holds no copy of the same bytes". A source item folder is therefore no longer
always self-contained (see the open questions).

### 2. A hash index in `.shale/`

- A file in `.shale/` (for example `.shale/media-hashes…`; its format is the code's choice) maps the
  **SHA-256 of a file's bytes to its vault-relative path or paths**. It is a **cache**: it can be
  deleted at any time and is **built again from the files** without losing anything (ADR-0005; Data
  usage lists it like any cache).
- **Built once**, when it is missing, as a **busy task** (JOB-001, JOB-003; task `media-hash-index`,
  "Reading the media of the vault…", Cancel, progress), so the window never waits. While it is missing
  or incomplete, an import does not wait for it: it writes a new file and adds it to the index.
- **Kept current**: every write Shale does of a media file updates it, and the vault watcher's events
  (a file added, changed, renamed or deleted by another program) update it too.
- **Checked before every reuse**: Shale looks that the indexed file **still exists and still has the
  hash**. *Amended by #1531 (IMP-101): size and modification time are no proof. Other bytes of the same
  size and time (a restore, a sync client) were linked and the imported file was never written, so a
  candidate is **read** in pieces and linked only when its bytes give the hash; only the build of the
  index skips a file whose size and time it listed. The read costs time, so it never runs on the
  window's thread: the Import dialog reads in a job (a task with Cancel) before it imports, and a
  caller that cannot read writes its own file.* A **stale entry is dropped** and the new bytes are
  written as a new file. An entry is never trusted over the disk (ADR-0003).

### 3. On import: hash while streaming, link what exists

The hash is computed **while the bytes stream in**. **The bytes that would be stored** are hashed: for
the web clipper that is the re-encoded picture, as CLIP-046 does today. If the vault already holds a
file with these bytes, **no copy is written** and the new note links to the **existing path**. Otherwise
the file is written as before (its source's rule for name and place: IMP-004's `z_media/` naming for the
manual Import dialog, ADR-0058's `data/` for an addon) and is added to the index.

Only **new imports** are deduplicated. **Existing vaults are not touched** (owner decision 4): there is
no pass that finds and merges copies. The index lists existing files too, so a new import can reuse an
old copy.

### 4. The link carries the source's own name

When an import links an existing file, the link points to **that file's path** and carries **the
source's own file name as display text**, in the vault's link style (VAULT-041):

- wikilink: `![[z_media/2026/11/report.pdf|Bericht Q4.pdf]]`
- Markdown: `![Bericht Q4.pdf](z_media/2026/11/report.pdf)` or `[Bericht Q4.pdf](z_media/2026/11/report.pdf)`

This is an **alias in the link**, never a file alias: the vault holds no second name for a file, no
alias file and no table of names. A rename of the file rewrites the path part and keeps the display
text (VAULT-016, VAULT-051).

### 5. Edits to a shared file ask first (owner decision 2)

Before an edit of a file **that more than one note links to** is saved, Shale **asks and lists every
note that links to it** (from the link index), with two answers:

- **Change it for all these notes**: the file is changed in place; every note sees the new bytes.
- **Make a copy for this note**: the copy gets a **new path next to this note's files** (the note's own
  files folder by the layout of its source, or `z_media/` for the person's own note), the edit is saved
  into the copy, and **only this note's link** is rewritten (its display text stays); the other notes
  keep the old file.

This applies to the editing that **Shale itself does**: the drawing editor, picture and PDF edits,
and any other edit of an attachment that Shale writes. **Limit**: a change that **another program**
makes to the file (an image editor, a sync client) cannot be asked about; Shale sees it only afterwards
(the watcher and the hash index notice that the bytes and the hash changed) and updates the index. All
notes that link the file see the new bytes then. The user guide says so.

### 6. Cleanup by reference

Retention, anonymize, delete (ZAM-046 to ZAM-049) and any later cleanup of a source **trash a file only
when no other note links to it** (the link index, not the folder). When another note still links to
it:

- the file **moves to the neutral `addons/shared/data/<YYYY>/<MM>/<hash>.<ext>`** (the month of the
  move; `<hash>` the SHA-256, so a name never clashes with a different file), and
- **every link to it is rewritten** with the engine that rename uses (VAULT-013, VAULT-016): wikilinks,
  Markdown links, embeds and property links, in every note of the vault; the display text stays.

The move is a copy, a check of size and hash, a link rewrite and a removal of the original, per file,
so a crash loses nothing (ADR-0003, ADDON-022).

This is a **second exception to ADDON-024** (and to ZAM-036, MAIL-009 and their siblings: the sync never
deletes, trashes or moves): besides the one-time move of ADR-0058 §5.7, **one module moves a shared
file** (the cleanup's, `addons/shared.rs`), and a test scans that no other code of a source moves
or trashes a file. A source's sync itself still never moves anything; only the cleanup the person
switched on does, and only for a file another note still links to.

### 7. Anonymize keeps a shared file (owner decision 3)

"What is in the vault is in the vault." **Anonymize** removes **the ticket's own link and the name of the
file in it** (the attachment name in the ticket's text and properties), as ZAM-048 does for names and
links today, and **nothing more**: a shared attachment that another note or source also links stays in
the vault (it moves to `addons/shared/` by 6. when it lay in the ticket's own folder). The aim is that
everything stays in sync, transparent and usable for the person. A file only the ticket linked still
goes to the trash with the ticket's folder.

### 8. The web clipper

CLIP-046's naming by the hash of the re-encoded bytes stays, and ADDON-018's dedup **per clip folder**
becomes **vault-wide**: a clipped picture whose bytes are anywhere in the vault (another clip, a mail
attachment, the person's `z_media/`) is **linked, not stored again**; a new picture is written into
the clip's own `data/` as ADDON-018 says.

### 9. Where the code lives

The index, the lookup and the reuse decision are one module that every writer of a media file calls
(`media::dedup`, name by the code); a writer cannot write a media file without asking it. The
cleanup move (6.) is in `addons/shared.rs`, guarded by its test (ADDON-024).

## Rows

IMP-099 to IMP-107, ADDON-031 to ADDON-037, ZAM-119 to ZAM-122, CLIP-090 to CLIP-092, VAULT-063 to
VAULT-066, SYNC-101 and SITE-097, all SHOULD BE. Rows that change when the code lands, and are **not** edited now: ADDON-013 and
ADDON-018 (where a source's files go), ADDON-024, CLIP-046, IMP-004, ZAM-036, ZAM-047, ZAM-048, MAIL-009
and the ADR-0058 text. The user guide (a vault, DEV-018) gets a note on shared files, the edit question
and its limit with the code.

## Alternatives considered

1. **Symlinks** from the copy's place to the first copy. Rejected: ADDON-004 refuses links that lead
   out, Windows needs extra rights to make one, and sync tools differ (some copy the target, some drop the link).
2. **Hard links.** Rejected: Syncthing, Nextcloud, git and SMB or FAT shares do not keep them, so the
   copies come back on the other devices and the saving is lost.
3. **One shared blob store for all files** (every attachment in one folder, only by hash). Rejected:
   it breaks ADR-0058's self-contained, readable item folders and makes "the files of this ticket"
   unanswerable; the neutral `addons/shared/` of 6. holds only what a cleanup had to move.
4. **A file alias** (a second name kept for a file). Rejected: a link's display text carries the
   name where it is needed, and a second name is one more thing to keep in step across renames and devices.
5. **Per source only.** Rejected by the owner (decision 1): the same PDF arrives through different sources.
6. **Always edit in place, no question.** Rejected by the owner (decision 2): a change meant for one
   note would silently change others.
7. **A one-off pass that merges existing copies.** Rejected by the owner (decision 4): it rewrites the
   person's notes for a saving, and the index lets new imports reuse old copies anyway.

## Consequences

- **Good**: one copy of a file in the vault however many sources bring it; less disk and less sync
  traffic; the clipper's dedup reaches mails and the person's own media; nothing is lost on cleanup
  because a file still linked is never trashed.
- **Cost**: a link's target may now lie in another source's folder or in `z_media/`, so deleting or
  moving that file affects several notes; the edit question adds a dialog; the hash index is one more
  cache to build (a busy task) and to keep current; the cleanup needs a link index that is complete.
- **Risk and its test**: a stale index entry (a file changed or replaced from outside) must never be
  linked: covered by tests that change the bytes, delete and rename the file between index and import,
  an index that is missing and one that lists a file twice; cleanup is covered by a fixture with a
  ticket, a mail and a person's note linking the same PDF, retention with delete and with anonymize,
  and a crash between the steps.
- **Limit**: an edit by another program changes every note's view of the file and cannot be asked
  about (5.).

## Questions answered by the owner (2026-12-03)

The owner accepted the proposed answer to each question (comment on #999, 2026-12-03); each answer follows its question.

1. **A minimum size.** Should files below a size (for example 4 KiB: signature icons, tracking pixels)
   be left out of the check, since a tiny file gains little and the link's loss of self-containment
   costs more, or should every file be shared?
   **Answer**: files below 4 KiB are not deduplicated (IMP-106).
2. **Self-contained item folders.** A mail's attachment that was reused is not in the mail's
   `<item> files/` any more but in another place. With 6. a cleanup keeps its links alive, but a
   *manual* delete of that file by the person does not go through it. Should Shale warn before a file
   that other notes link to is deleted in the file tree? And what should "export this item with its
   files" (publishing, a copy of the item) do with a linked file outside the folder: copy it in?
   **Answer**: deleting a file that other notes link to warns first and lists them (VAULT-065); publishing and an item's export copy linked files in (SITE-097).
3. **Git sync, LFS and the personal-data guards.** A shared file in `addons/shared/` or in `z_media/`
   lies outside the source folders that the push check and publishing treat as private (ADDON-025,
   ZAM-080, ZAM-082, SITE-056): a ticket's attachment reused from the person's own note could be
   published with a public note. Should a media file that any private note links count as private for
   the guards (by the link index), and does `addons/shared/` join the Git LFS media patterns
   (SYNC-017, ADR-0015)?
   **Answer**: a file that any private note links to counts as private (ADDON-036); `addons/shared/` joins the LFS media patterns (SYNC-101).
4. **The edit question in a batch.** A batch edit (a rotation of ten pictures) would ask once per shared
   file. Should the dialog offer one answer for the rest of the batch, and is "change for all" ever a default there?
   **Answer**: asked per file with "the same for the rest of this batch", no default (VAULT-066).
5. **A reserved name.** Is `addons/shared/` a reserved name below the addons folder (no source folder
   may be called `shared`; the checks of ADR-0058 §2 refuse it), or an ordinary source folder listed by
   data usage and the ignore rules with the rest?
   **Answer**: `shared` is reserved below the addons folder (ADDON-037).
6. **Reuse of files in the person's other folders.** A new import links any file in the vault with the
   same hash, also one the person moved into a published or project folder. Should the reuse be limited to
   `z_media/` and `addons/`, so an import never links into a folder meant for something else?
   **Answer**: reuse only targets files in `z_media/` and the addons folder (IMP-107).
