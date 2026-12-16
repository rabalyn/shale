# ADR-0080: The person's own text in notes that add-ons, imports and the chat archive write

Status: proposed (design for the owner's review); the rule itself is the owner's decision of 2026-12-15 on #1396. Revised the same day after the orchestrator's review (nine findings, below); its decisions on the open points are marked "owner to confirm".

Issue: #1396. Spec: [`docs/spec/own-text.md`](../spec/own-text.md) (OWN-001 to OWN-027, all SHOULD BE). Builds on
[ADR-0003](0003-data-safety.md) (never lose a user's file), #1377 (add-on writes under the tree lock) and ADR-0056 (layout notes).

## Context

Shale writes into notes that a person also edits: the tickets and contacts of the Zammad add-on (layout notes), the archive notes of the
Matrix chat, mails, events, posts and clips that an import wrote and that are ticked again, and whole-note proposals of other add-ons.
Today each of them answers "did the person edit this?" in its own way, and most do not answer it:

| Writer | Today | Person's text on an update |
|---|---|---|
| Layout notes (`addons/layout_note/{merge,hash,write}.rs`), families **with** `hash_key` (Zammad tickets) | `zammad-hash`, a hash of the whole owned text, in the front matter. A mismatch: the old file is kept as `(my edit …)`, the whole note is written anew. | Kept as a copy of the whole note. The intro lines are counted as owned in the hash (`owned_text`) though `merge` keeps them, so an edit there only makes a copy. |
| Layout notes, families **without** `hash_key` (Zammad contacts, EXT-111, EXT-112, ZAM-061) | No fingerprint. | **Overwritten without a copy.** |
| Chat archive (`chat/archive/{transcript,notes,auto,save,follow}.rs`) | A note is read into a `Doc` (what is above the first message, the messages, the line to the neighbours) and written whole again. The text under a message up to the next message (and what follows the last one) is that message's `body`, trimmed and passed through `defang`. `notes::merge` replaces a message whose `(name, user, stamp, body)` differ. | **Lost** when the message changes (an edit, a reaction, a deletion); even when it does not, `defang` puts a backslash before a line that looks like structure, `trim` and `lines()` change blank lines and line endings. What is above the first message is kept. |
| Whole-note proposals (`extension/services/propose.rs::write`, EXT-057) | A SHA-256 of the file as the host left it, kept in memory (`written`), compared before a replace; a mismatch: `keep_copy`. | A copy, but only while the process lives; after a restart the note is replaced with no copy. |
| Import written again (`import.rs`, `edit_note(\|_\| Some(text))`, ADDON-012: mail, event, post, clip) | Replaced whole, by the owner's decision of 2026-12-02. | **Lost.** Also the person's own front-matter keys. |
| Host rewrites (link rewrite of a rename, folder moves, `thread::set_property`, `note_props::stamp`, DMS, groups) | Write through `Vault::edit_note`; no idea of parts. | Change the text of a part the add-on owns, which would later look like an edit. |

The first comment on #1396 found that nothing records what Shale wrote into a chat block, so an older rendering cannot be told from a
person's edit. The owner's decision replaces the chat-only proposal with one rule in the core.

## The rule (owner, 2026-12-15)

The core keeps a check value for each part an add-on owns. A part that matches is updated. A part the person edited gets the new version
and the person's version directly below it between `<!-- shale: mine -->` and `<!-- /shale: mine -->`; what is between the markers is
never changed by an update. The values are in one hidden line at the end of the note. No line or a damaged one: the whole note is copied
once before its first change. Deleting a message for good removes its value, and Shale shows a person's block below it and asks whether to
delete that too.

The decisions below answer the questions of the issue, each with the reason. The words **part**, **S** (the check value), **C** (the part as
the note holds it) and **N** (the version the source gives now) are those of the spec.

## Decisions

### 1. The last line, what is hashed, round trip (OWN-003, OWN-004, OWN-005)

```
<!-- shale: check 1 sha256-64 m-0123456789abcdef=3a7f09c1d2e45b68 m-fedcba9876543210=00ff12ab34cd56ef -->
```

- **The note's line is the last line of this shape outside the blocks, wherever it stands** (finding 1 of the review). A person who types at the end of the note types *below* the hidden line; that must not make the note "unknown state", it is the most common edit of all. The text below the line belongs where it would belong without the line (a layout note: the tail; a chat note: below the last message, which is added text of that message, decision 5) and the next write puts the line last again. The editor does nothing special: Ctrl+End goes after the line, which the reading view hides and the source view shows muted; no cursor trap. Outside text cannot forge the line because it cannot contain an exact line of this shape (decision 2).
- `1` is the version, `sha256-64` the algorithm. A reader that meets another version or algorithm leaves the note as it is and says "written
  by a newer Shale" (the way ADDON-028 treats a newer marker): the line is data of a format it does not know, and a write would destroy it.
- **64 bits**, not the 128 of today's `zammad-hash`. The value is not a secret and not a defence against an attacker: it separates "the text
  Shale wrote" from "the text now", and a chance collision at 2^-64 per edited part is not worth the bytes. A chat day of 500 messages is a
  line of 500 x 36 bytes = 18 KB, which 128 bits would double. (Open point 7.)
- The entries follow the order of the parts in the note, so the same state gives the same line (idempotent writes, OWN-005) and a part that
  is added or changed changes only its own entry for a git merge.
- **Canonical text** (what is hashed): UTF-8; `\r\n` and `\r` are `\n`; trailing spaces and tabs of every line, and blank lines at the start
  and end, are removed; nothing else is touched (no Unicode normalisation: an NFC/NFD edit is an edit). The reason is that the editor, a sync
  tool or Windows may change line endings and trailing blanks, and that is no reason for a block.
- **Per kind**: a layout section is `section::core` as ZAM-037 compares today (no heading: the time zone changes it; no volatile block key; no
  file lines and inline file links: they depend on the vault). A chat message is the sender's name, the user id and the body **without** the
  time, the heading and the time line (all generated from the neighbours) and without the block id (it is the part's id). **Reactions, the
  thread counter and `*(edited)*` are hashed**: they are in the body and Shale rewrites them, so a new reaction is an update; this costs at
  most one block per message, because after the person's edit is in a block the part is Shale's again (decision 5). Excluding them would make
  a person's edit of such a line invisible and overwritten without a copy.
- **The heading and the time line are generated, but a change of them by the person counts** (finding 4). The caller compares the heading as the note has it with what Shale would write from the values it read, the time zone aside; if it differs, it is the person's: it is put in front of the text that is hashed (so no prefix of the text is what Shale wrote, the added-text rule does not apply) and the whole part, heading as a bold line, goes into the block. With nothing new from the source (`hash(N) == S`) the person's heading stays. (`parts::Current::odd_heading`.)
- The check value is of what **Shale wrote** (the canonical text of `N` at the write), never of what it read back: so the value does not
  depend on how the note round-trips.
- **A render after a parse gives the same bytes**: the layout notes already do (EXT-097 b: head, intro, tail written as read). The chat
  transcript does not, for the text under a message (trim, `lines()`, `defang`); `Msg` gets `raw`, the text under the message as read, and
  `render` writes `raw` for every part that no update replaced and generates only the headings, time lines and user lines. Only a part
  Shale replaces goes through `defang`. The check line is cut off first and written last; the text before it ends with a newline and one
  empty line (an HTML comment line may interrupt a paragraph, so the empty line is needed); the parse removes the line and exactly one empty
  line before it, so a tail with extra blank lines comes back unchanged. The one change: a tail that did not end with a newline gets one.

### 2. Text from outside, and unbalanced markers (OWN-006, OWN-007, OWN-008)

- **Markers are two exact lines**, recognised by shape only, **not** by tracking code fences. The reason: a fence tracker is fooled by an
  unbalanced fence in a message, and then a real marker is hidden (a block lost to the update) or a forged one is seen. With line shape only,
  the question is whether outside text can ever contain an exact marker line, and that is closed in two places: `remote_text::neutralise`
  already puts a backslash before a `<` that starts raw HTML, including `<!--`, on every path that writes outside text (chat messages, mails,
  posts, the converter of the section bodies); a spec test (OWN-007) runs every writer with a hostile text and asserts that no exact marker or
  check line comes out. And a marker is only read at the places where the parser looks for blocks (below a part), so even a slip-through is
  one wrong block, never a lost part.
- **A marker in a code block of the person's** (they document Shale in a note): inside their tail or head nothing is read. Inside the text of
  a part (an edited part with a fenced marker) the shape rule makes it a block; the lines of the fence around it stay text of the part. That is
  the one odd result, the price of not trusting fences; the text is kept either way.
- **Doubt is the person's** (the owner's rule "never lose text"). An opening marker pairs with the next closing marker, but only if no other
  opening marker and no start of a part lies between them. An unclosed opening, a lone closing, a nested opening and a pair that would swallow
  the start of a part are **not markers**: their lines are text of the part above, kept until a block is made from that text, when the
  marker-shaped lines get a backslash (the only change to the person's words, and it makes the new block unambiguous). A half-deleted block
  (the person removed the closing line) is therefore text, and the part above is an edit: nothing is swallowed, nothing is lost, and the
  update writes a proper block. A pair that would swallow a part start (a deleted closing marker, then the next part's own block closes it)
  is the case this rule exists for: the part in between would otherwise vanish into a block, never be updated and be added twice.
- **The check line** is the last line of its shape outside the blocks (decision 1); a shaped line inside a block is text. Two shaped lines at the end (a union merge): the last
  is the note's, the other is text; the mismatch that may follow is an extra block, not a loss. The line is read by `own::split` before
  anything else, so a forged line in an article can neither hide the real one nor make a part match.
- **A heading of a message without a block id** (a person pastes `#### 09:12 · Ben` below a message, or into an unclosed block): it is no part, because a part start is a heading **with** a block id (`resolve` already drops a header without one: "its text stays with the message above"). The parser keeps it as text of the message above, byte for byte; an update that replaces that part moves it into the block with a backslash before it (`Rules::is_structure`), and a second run reads the backslash line as text and changes nothing. The random test pastes such lines.
- **No reader sees a block's inside** (OWN-008): `own::split` removes the line and the blocks before any parser looks at the text. This is
  what keeps a block id, a heading and a section's `id:` line from being read twice by `anchors`, the chat index, the layout parser, the
  identity scan or the search.

### 3. An edited front-matter field (OWN-010)

The note keeps the add-on's new value in its front matter; the person's lines of that key go into a block **directly below the closing `---`**,
in a fenced block of the language `yaml` that holds the key's lines as they were (before the head lines). The block is marked mine and sits in
the body, so it is never read as front matter (a YAML parser stops at `---`, Shale's reader also) and no reader takes it for a key; the key at
the head of the fence says which part it belongs to. A field has no place of its own in the text, so position cannot attach the block, the
key does. Only fields the add-on **replaces** are parts: a `union` list (queries, EXT-095) keeps the person's additions by its merge anyway,
and a prefix list is one part of its owned entries (the person's other tags are never touched). A key the add-on does not own is not a part
(EXT-097 a). A person who edits `state` gets: the ticket's state in the front matter, their value in the block under it.

### 4. The block id and headings stay unique (OWN-009)

The person's version is the part as it was, with two changes made once when the block is written: the part's heading line (`## 3. Max, …`,
`#### 09:12 · Ben Weber`) becomes a bold line, and the block id `^m-…` at the end of a line is cut. The part above the block keeps both, so
`[[Note#^m-…]]` finds the message once, the heading `unique()` counters of CHAT-432 stay right, and the section's `id:` line (inside the
fence, inert without its heading) is no second section; `own::split` hides the whole block from every reader anyway (decision 2). Nothing
else in the person's text is touched; links, tasks and tags in a block count as the person's.

### 5. Blocks stay with their parts; no second copy (OWN-011, OWN-009)

- A part is a value: id, text, blocks. Every writer builds the note from parts, so moving a part (a late chat message, a reorder of sections)
  moves its blocks. A block belongs to the part directly above; a block at no part is plain text of the person.
- No update removes a part: layout sections the source does not name stay (EXT-097 c), a deleted chat message stays as `*Message deleted*`
  (CHAT-440), `vault/retire` takes a whole note. So a block never loses its part.
- **Text the person added below is not an edit of the part** (finding 2; replaces open point 11 of the first version). If a line-wise prefix of `C` has the value `S`, the rest is text the person *added* below what Shale wrote. The part is then updated as untouched and only the added lines are kept, as a block below it; the old message is not dragged along. The prefix is found in one pass over the line ends (the hash state is copied and finished at each line end that has text, so the cost is linear), reading blank lines as the canonical rule does (a blank line at the end of a prefix is not part of it). Text added **in front** is an edit of the whole part: a search for a matching suffix would hash from every line start, which is quadratic, and the case is rare. (`canon::added_after`, OWN-026.)
- **Updates only when the source changed** (the three ways of OWN-009): if `hash(N) == S` the part is left alone even when the person edited
  it. Without this the next sync would replace the person's edit each run (today's `holds_current` compares the note with the proposal and so
  it would). With it, running the same sync twice writes nothing and makes no block. (Open point 1.)
- After a block was made, the part holds Shale's version `N` and `S = hash(N)` again; later updates are plain. The person's editing of
  their version is editing the block, which no update touches. If they edit the **part** again, the update makes a further block below the
  existing ones, unless its canonical text equals one that is there (then none). The alternative, appending inside the first block, would
  change what is between the markers, which the rule forbids. (Open point 2.)

### 6. Text between the parts and outside them (OWN-012, OWN-005)

Read from the code:

- **Layout note**: everything between the front matter and the `# ` line (`head`), the lines under the title up to the first section (`intro`),
  `## My notes` and what follows (`tail`) are the person's and written byte for byte (`parse.rs`, `merge.rs`: `head`, `intro` (blank lines
  after it are normalised), `tail`). **Text the person types between two sections, or after the last one above `## My notes`, is inside the
  section above** (`parse.rs` cuts a section at the next section heading or the person's heading). Today it makes `core` differ, so the hash
  mismatches and the whole note is copied.
- **Chat note**: `Doc.pre` (front matter, title, what a person wrote above the first message) is kept, except trailing blank lines and the
  line to the neighbours (CHAT-433). **Text between messages and after the last one is the `body` of the message above** (`resolve` takes
  everything up to the next message start; `take_id` finds the block id). On a render the body is `trim`med, split into lines (`\r` goes),
  each line `defang`ed, and the message is written with its block id on the last line.

What it needs so that the person's words are kept byte for byte: (a) such text is **an edit of the part above** (it changes `C`), so a change
of that part makes the block, and (b) until then the part is written back with its raw bytes (`Msg.raw`, no `defang`, no trim of its inside)
by every rewrite of the note, which today re-renders the whole note on any change (`notes::merge`, `set_nav`). A part that the update replaces
becomes `N` and its old text goes whole into the block. The cost: a person's comment below a message is attached to that message, even if
they meant it for the note. That is what the structure says today too. **Added text does not drag the message along** (decision 5): when that message changes, only the comment goes into a block.

### 7. Two devices (OWN-014, OWN-025)

`gitsync/cycle.rs` runs a real `git merge`; a content conflict becomes a conflict copy (SYNC-008), the remote version at the path and the
local one as `Name (conflict …).md`, **never conflict markers**; the other sync tools (Syncthing, ownCloud) make whole-file conflict copies
of their own (`crate::conflict`). Two devices that update the same ticket write the **same bytes** and merge cleanly. A clean merge in which only one
side touched the line: a part whose text and value both came from one side matches; a part both sides touched in different lines of its text
has the other side's text and the first side's value, so it **does not match** and is read as an edit: its text is kept (in the part or its
block). A false match would need a merged text that hashes to a value Shale did not write for it, and a value changes only together with its part in
one commit, so a false match is the same text.

**Correction (finding 6 of the review; the first version said the line is never merged by hand).** Two devices that update *different* parts of one
note merge cleanly today, because the text of different parts is different lines. With one check line that changes on both sides they would
**always** conflict and leave a copy. `zammad-hash`, also one line, has the same conflict today. So when the **only** conflict of a note is its
check line, the core settles it entry by entry (`line::merge_lines(base, ours, theirs)`, three-way): an entry that changed on one side is that
side's value; the same on both sides is kept; changed on both sides to different values it is dropped (the part is unknown state, which the next
write handles by decision 10); an entry only one side has is kept, in the order of the merged note. No other conflict is settled this way: a
conflict of the text of any part stays a conflict copy, and a damaged or foreign line on any side is not settled. This is **lane 6**, built on
`claude/sync-no-loss-1378` after that is merged; the pure function and its tests are in lane 1. git never gets `merge=union` for notes (it would
give two lines, which decision 2 reads as last-wins plus text). The size remains: 36 bytes per part in one line. (Open point 7.)

### 8. An older Shale (OWN-015)

It knows no markers and no line. What it does: **layout notes**: its parser puts a block inside the section above (a section runs to the next
section heading) and the line in the tail, which it keeps byte for byte; when it updates that section it replaces the section text and the
block is gone. To make that safe, a family with `hash_key` keeps writing `zammad-hash`, **computed over the owned text without the blocks**: the
older Shale computes it with the blocks (they are inside the section text), sees a mismatch, and keeps its old file as `(my edit …)` before
it writes, which is its own rule; the block is in that copy. A note without blocks gets the same hash from both. **Chat notes** have no hash;
an older Shale reads the block and the line as text of the last or the preceding message and rewrites that message when it changes, and the
block can go. That cannot be prevented from here; the loss is bounded: the history of the vault (SYNC-030, git) has the earlier versions, and
the next newer Shale sees a line that does not match its parts and copies the note whole (decision 10). The release order matters more than
a gate: all devices should be updated before the first block is made. The owner decides whether to ship the **reading** side first (a release
that understands and keeps markers and line but writes none) and the writing side one release later; the code is ready for either, and the
spec row only says what a newer Shale does with an older one's note (adopts it when the hash proves it unedited). The legacy hash is kept for
two minor releases after the first release with this rule. (Open points 3 and 9.)

### 9. Deleting a message for good (OWN-016)

`follow::redact_block` is the one place (CHAT-440); `redact_text` is the pure function that the purge applies to every earlier version
(CHAT-446). Both now also take the message's **entry out of the line**. The same function runs on every other note that holds the block id,
which includes the **whole-note copies and conflict copies** of the note (they are ordinary notes, `scrub_other_notes`), the trash copies and
the history. A value would confirm a guessed text, so it goes with the text. **What happens to the person's text (finding 3 of the review).** Without care, redaction would replace the body of a message that the person had edited or added to, and their text would go with it, unasked. So `parts::on_delete` first keeps it: text added below the message (decision 5) is kept as a block; a message that was edited, or whose state is unknown, is kept whole as a block (it may hold the sender's text, so the question says so); then the question covers both. **On disk and in the history until the answer:** the part is the tombstone, the block waits, and the history purge rewrites the old versions of the message as before but reports the note as "waiting for your answer", never as purged, because a block that may hold the sender's text is still on disk. A deletion that arrives on **another device**, or is made by **the other person in the room**, goes through the same `redact_block` on every device, each with its own text. A note whose line is **foreign** (a newer Shale) is not updated, but the deletion must still work (finding 7, OWN-027): the text of the message is removed from the part, the line is left as it is, and the person is told that the newer Shale must finish it (the entry and the question); the deletion stays queued and the purge does not report it done.

The person's block below is not deleted automatically: it is the
person's, and may hold the sender's old text too, so Shale asks: "Delete your text below the deleted message too? It may hold the text of the
message." The question is a notification and a dialog; it is kept on this device (note, event id, no text) until answered and can be opened
again in Settings → Matrix → Deleted messages. Delete removes the block and queues the note for the purge of the history like the message;
Keep leaves it for good. The saved file of the message goes only when no block links it any more (CHAT-444: "unless anything else names it").
A layout note that is anonymised (`vault/retire` replace, ZAM-048) drops all its values and applies the replacement pairs to the blocks as it
does to the person's part today; that is the one writer allowed to change a block (open point 5).

### 10. Moving from `zammad-hash` and "my edit" without a wave of copies (OWN-017)

**Unknown state** is a note with no line, a damaged line, or a part with no entry. The rule of the owner (a whole-note copy once before the
first change) is applied in the narrowest way that still never loses text:

1. A note with a `hash_key` whose hash **matches** its owned text (old algorithm, `owned_text`) proves every part unedited: the line is made from
   the parts as they are, no copy, no block. This is the owner's "an existing matching hash proves the note is unedited". The same for a
   whole-note proposal whose file still has the hash the host kept (EXT-057).
2. Otherwise the whole note is copied **only when the update would replace the text of a part of unknown state**. A part whose `N` equals its
   text is adopted (`S = hash(C)`), and a note whose update changes nothing is not copied and not written. **A part of unknown state that the update did not name** (a proposal with some sections, a sync with some messages) gets **no entry** and stays unknown; it takes the value of its own text only if the note was copied whole in this same write (finding 5): otherwise the person's edit in a part nobody looked at would count as Shale's text and be overwritten later without a copy (`parts::settle`). So the chat archive, which has no
   hash, makes a copy of a day note only when a reaction, an edit or a deletion arrives for one of its old messages, not when a new message is
   put in or when the sync looks at it; most old notes are never touched again and never copied. A note is therefore copied at most once for the parts a copy covers; a part still unknown and not covered by a copy is copied for when a later write would replace it.
3. The contacts (no hash key) get a copy at their first real change, where today they get none (EXT-112). That is the rule being applied, one
   copy per contact that really changes.
4. Old `(my edit …)` copies stay and are still skipped by name.

### 11. Crash safety (OWN-018)

One function builds the finished text (parts, blocks, line) and one writes it. Order inside the hold of the tree lock (`write.rs`, #1377):
read the note; work everything out in memory; **(1) write the copy** with `create_new` and sync it; **(2) replace the note** with
`write_atomic_in` (temp, fsync, rename). The parts, the blocks and the line are **one file write**, so they cannot disagree on disk. A crash
after (1) leaves a copy and the old note; the next run sees a conflict copy of this note with the same bytes and does not make another (the
name is looked for before a number is taken). A crash during (2) leaves the old or the new note (ADR-0003). The chat archive writes through
`NoteIo::edit` (the window's `edit_note`) with the same two functions; the person's buffer is saved first or the write is deferred as today
(DATA-003, ADDON-012).

### 12. Export, publishing, search, the chat view, the ticket view (OWN-020, OWN-021)

- **Export and publishing** drop the check line and the marker lines everywhere, and **drop the content of blocks** in every path, publishing
  (site, XWiki, sinks) and exports (PDF, Word, TeX, books) alike, so a person's version of a mail is never published by accident; one
  function, `own::strip_for_output`, in the shared note reader. The person who wants it published takes the text out of the markers. (Open
  point 4: PDF and Word are for the person's own use, where the block could stay.)
- **Search** indexes the text of blocks (the person's) and not the check line; **the editor** hides the line and the marker lines in the
  reading view and shows a block as a framed quote "Your version"; the source view shows them muted. **The chat view** (timeline) and its
  search read the server, not the notes. **The ticket card** and the family list read parts, never a block.
- Tasks, tags and links in a block count in the vault as the person's; the deletion of OWN-016 knows that a link there keeps a file.

### 13. Third-party add-ons, protocol (OWN-022)

The proposal already carries the parts and nothing of the person's; the host already merges and finds the note by its identity. So the rule is
entirely in the host and **the wire does not change** (no protocol version, EXT-006): the add-on needs only stable section ids. Specifically
unchanged: `NoteLayout` (the `hash_key` stays, read and written as in decisions 8 and 10), `LayoutProposal`, `VaultProposed`. `conflicts` now counts
the places where the person's version was kept (a block or a copy); that is a change of the doc comment in
`crates/shale-source-protocol/src/v1/vault.rs`, nothing else. EXT-098, EXT-111, EXT-112 and ZAM-039 say what changes. An add-on cannot write
a marker (`neutralise`, OWN-007) and never sees a block or the line; a family without a hash key gets the rule. The whole-note proposals (EXT-057)
are one part `note`.

### 14. Tests

One test per answer; each carries its row's ID (DEV-014):

| Answer | Test |
|---|---|
| 1 | `own_003_the_line_is_read_and_written_exactly`, `own_003_damaged_and_foreign_lines_are_told_apart`, `own_004_the_canonical_text_ignores_line_endings_trailing_blanks_the_time_and_the_heading`, `own_004_a_reaction_is_an_update_a_time_zone_is_not`, `own_005_render_after_parse_is_the_same_text`, `own_005_a_part_that_is_not_replaced_keeps_its_bytes` |
| 2 | `own_006_a_pair_is_a_block_and_doubt_is_text`, `own_006_unbalanced_nested_and_half_deleted_markers_lose_no_text`, `own_006_markers_inside_a_code_fence_are_read_by_their_shape`, `own_007_*` (every writer, hostile text), `own_008_*` |
| 3 | `own_010_an_edited_state_keeps_the_persons_value_in_a_yaml_block_below_the_front_matter` |
| 4 | `own_009_a_second_sync_makes_no_second_block`, plus a test that `anchors()` and the chat index see a message once with a block under it, and that a heading is in the note once |
| 5 | `own_011_blocks_travel_with_their_message`, `own_011_blocks_travel_with_their_section`, `own_009_the_three_cases`, `own_009_*` (no second copy after a second run and after a second edit) |
| 6 | `own_012_text_between_messages_and_below_the_last_is_kept`, `own_012_text_between_sections_is_kept` |
| 7 | `own_014_two_devices_that_update_the_same_note_make_a_conflict_copy_and_no_marker`, `own_014_a_merge_of_texts_that_touched_one_part_reads_as_an_edit` |
| 8 | `own_015_the_legacy_hash_does_not_match_a_note_with_a_block`, `own_015_an_older_shale_that_rewrites_a_note_is_adopted_not_copied` |
| 9 | `own_016_a_deletion_removes_the_value_and_asks_about_the_block`, `own_016_the_history_loses_the_value`, `own_016_anonymising_reaches_the_blocks`, `own_019_*` (copies are scrubbed) |
| 10 | `own_017_a_matching_legacy_hash_makes_no_copy`, `own_017_unknown_state_copies_once_and_only_when_a_part_would_change` |
| 11 | `own_018_a_crash_between_the_copy_and_the_note_makes_no_second_copy`, `own_018_the_note_is_one_atomic_write` |
| 12 | `own_020_the_output_has_no_line_no_marker_and_no_block` (one per export path), `own_021_*` |
| 13 | `own_022_the_wire_is_unchanged`, `own_022_an_addon_without_a_hash_key_gets_blocks` |
| findings 1 to 8 | `own_003_text_typed_below_the_line_is_the_persons_and_stays_where_it_is`, `own_026_*`, `own_016_a_deletion_keeps_what_the_person_wrote_in_a_block_and_asks`, `own_004_an_edited_heading_counts_and_the_time_zone_does_not`, `own_017_unknown_state_copies_once_and_only_when_a_part_would_change`, `own_025_*`, `own_027_*` (lane 3), the pasted heading in the random test |
| all | `own_024_the_persons_lines_are_never_lost` (random, seeded, the seed is printed) |

The random test (OWN-024) makes layout notes, chat days and whole-note proposals and runs random steps: the person edits a part, a field, the
tail, adds a block, deletes a marker or the line; parts are reordered and inserted; add-ons update with changed and unchanged parts; two devices
update and merge (a git merge of two versions or a conflict copy); an older Shale rewrites a note; a message is deleted and the person answers
the question. **Invariant after every step: every line the person wrote is in the note, in one of its blocks, in a named copy, or was
deleted by an answer of OWN-016, and so is every character of it, with only the changes the rows name: trailing blanks, the heading of a part made a bold line, the block id at the end of a line cut, a backslash before a line that looks like structure or like a marker.** Also: every part once, no block id or heading twice, a second run of the same update writes nothing, the
line parses and covers every part that has a value.

### 15. A rewrite by the host keeps what the source gave (OWN-003, OWN-009, OWN-013, #1408, #1409)

**The problem.** A rename makes the host rewrite a link in an untouched part (`own::rebase` moves the value to the new text, OWN-013). The source knows nothing of
the rename and sends its old text again: its value is not the entry's value any more, the part matches the entry, so it is "untouched and the source is new"
and the old text, with the old link, comes back (#1408). A layout note could not even be rebased, because the core cannot split it into parts without its
add-on's layout: the rewrite left the value and the legacy hash stale, the part counted as edited, and the next update wrote a needless block, or, for a note that
had only the legacy hash, a needless copy of the whole note (#1409).

**The pair in one token.** The entry keeps, beside its value, the value of the text the **source** gave last, only while a rewrite made the part differ from it:
`<id>=<value>/<source>` (OWN-003). The issue text asked for a second entry. One token is better: it cannot clash with an id (OWN-002), `line::forget` takes
both values out at once with the message (OWN-016: a source value is a hash of a text that may hold the deleted words, so the reply's quote that forgets them drops
it too), the merge of two lines settles one entry (OWN-025), and a line read by a reader that knows the form is no longer than needed. The source value is never equal
to the value (that is `Keep`), and a line that says otherwise is damaged.

**What the source value may do.** It says "nothing new" and nothing else. `decide` keeps the part when `N` hashes to it, whatever the part holds. It never says "untouched":
the three ways look at the value only, so a text of the person that equals the source's old text is an edit, in whatever order the edit and the rewrite came. When `N`
hashes to the value of an entry that has a source value, the source now gives what the note holds: the entry loses its source value and only the line is written, so that
the source going back to its old text later is an update and not ignored. `rebase` sets it only for a part that matched, to the one it had or, when it had none, the
value it matched; renamed back, it is none; a part that did not match keeps its entry whole. Where a deleted message could leave a trace of a text, the source value is
dropped with the value.

**Where the source's text is not what is written.** An import that replaces an untouched front matter writes the new front matter **plus the keys carried over** from the
old one (the thread links, a property of a sink), so what is written is not the item's text. Without the item's value as the source value, a later rename of a link in the
front matter would be undone by the next import of the same item, the bug again. The import stores it when it differs from what it wrote.

**The layouts reach the core through a registry.** `note_rules` holds, per add-on id, functions `(old, new) -> Option<text>`; the code of the add-ons fills it (an add-on
that starts gives its manifest's layouts, `addons/layout_note/rewrite.rs`), the core asks it for a note of a kind it does not know and for a note without a line, and names
no add-on and depends on none. When the layouts that answer disagree, or none does, the rewrite is as the host made it: doubt is the person's. A layout writes the new
legacy hash only when the old one matched (the note was proven unedited), checks that it matches the new text, and a proven note without a line gets its line, since
without one the source's value could not be kept; an unproven note without a line stays without. The registry is not emptied when an add-on stops: its layout is still the
right one for the notes it wrote. A note of an add-on that has not run since Shale started is rewritten as before.

**An older build.** A build from before this change reads `<id>=<value>/<source>` as a damaged line: it copies the note whole once before it replaces a part, as it does for
any note of unknown state (decision 8, decision 10). Nothing is lost, and OWN was never in a release.

## Every writer of a note, and whether the rule covers it (OWN-023)

| # | Writer | Where | Today | Covered by the rule |
|---|---|---|---|---|
| 1 | Layout write, families with a hash key (Zammad tickets) | `addons/layout_note/{merge,write}.rs` | hash + `(my edit)` whole-note copy | Yes, the core of the rule; the hash stays for older Shales |
| 2 | Layout write, families without a hash key (Zammad contacts) | same | overwritten, no copy (EXT-112) | Yes; the first real change copies once |
| 3 | A part after the first of a big note (EXT-096 `append`) | `merge.rs` `front_appended`, `append` | appends sections | Yes: new sections get values, the line is carried over and extended |
| 4 | Whole-note proposals | `extension/services/propose.rs::write` (EXT-057) | in-memory hash + copy | Yes, one part `note`; the in-memory hash is replaced by the line |
| 5 | Chat archive, automatic (`sync_room`: `merge`, `set_nav`, `track_undecrypted`, `refresh`) | `chat/archive/auto.rs`, `notes.rs` | whole re-render, body replaced | Yes |
| 6 | Chat archive, save by hand (a file added to a message that was saved, `replace_message`) | `save.rs`, `notes.rs` | block replaced | Yes: an update of one part |
| 7 | Chat archive, follow (`rewrite_block`, an edit by the sender) | `follow.rs` | block rewritten keeping reply, reactions, file | Yes |
| 8 | Chat archive, deletion (`redact_block`, `redact_text`, the history purge) | `follow.rs`, `purge.rs`, `git/purge.rs` | block becomes "deleted" | Yes, plus the value and the ask (OWN-016) |
| 9 | Chat notes of the first version (monthly, `legacy_block`) | `notes.rs::replace_message` | span replaced | Yes: the same parts read; the first change copies once |
| 10 | Mail, event, post, clip imported again (ADDON-012) | `import.rs` (`edit_note(\|_\| Some(text))`), `import/addon.rs::target_over` | replaced whole; the person's keys and text lost | **Not today; yes with this change** (OWN-023): one part `note` and `f:<key>` per key the importer writes; the person's other keys and tail are kept; an edited note gets the new import and a block |
| 11 | Neighbour links of a mail (`thread::set_property`), contacts made for an import (`people::ensure_note`) | `import.rs`, `import/people.rs` | one key set; a missing note made | Host rewrite (rebase, OWN-013); a made note is new |
| 12 | Social posts (`social/note.rs`, `clips.rs`, post index) | `social/` | written by the import pipeline | Through 10; no other writer found |
| 13 | Calendar | `calendar/store.rs`, CalDAV add-on | writes `.ics` files, not notes (the event import is 10) | Not a note writer; ETag rules of CalDAV apply |
| 14 | Web clipper | `clip/` | the spool is outside the vault; the import writes (10) | Through 10 |
| 15 | `vault/retire` `trash` and `replace` (anonymise) | `addons/retire.rs` | merges owned parts from the anonymised text, replacement pairs over the person's part and the text outside | `trash`: the whole note goes. `replace`: yes, drops the values and applies the pairs to blocks as well (open point 5) |
| 16 | Host rewrites: rename and move link rewrite, folder moves (ADDON-022), DMS link rewrite, group blocks (PPL-044), tag rename, `note_props::stamp` | `vault.rs`, `addons/migrate*.rs`, `dms/rewrite.rs`, `app/group_update.rs`, `note_props.rs` | change part text with no idea of parts | Yes, by `own::rebase` in `edit_note` (OWN-013), tested by listing the callers |
| 17 | The person's own editor and property edits | `save_note`, `app/property_edit.rs` | the edits themselves | These are the edits the rule detects; `property_edit` must use the person's path, not `edit_note` |
| 18 | Sync merge (git, Syncthing, ownCloud) | `gitsync/cycle.rs`, `crate::conflict` | conflict copies, no markers | Yes, decision 7 |
| 19 | Sinks that make a new note (`sinks/new_note.rs`), `include_books`, `addons/migrate_{zammad,xwiki}.rs` | | create a note or set one key | Not parts: new notes, or a key the person's own book note owns; the migrations write no part text |

No other writer of the text of an add-on's or an import's note was found in `src/` and `crates/` (a grep of `edit_note`, `write_note`,
`write_atomic_in`, `create_file` over note paths); the guard test makes that a property of the code (OWN-023).

## Consequences

- One new module `src/own/` (line, blocks, parts, rebase, write) and `own::split` in every reader of parts. The layout notes and the chat
  transcript are rebuilt from parts; the hash key of a family becomes optional and is kept only for older Shales (decision 8).
- ZAM-039 and EXT-098's "my edit" copy are replaced; ADDON-012 ("replaces its note") stays true for an unedited note and changes for an edited one.
- The check line is metadata in every note an add-on writes: a vault that is read by another program shows an HTML comment line at the end.
- A mixed-version vault can lose a chat block that an older Shale rewrites; the history keeps it (decision 8).
- Size: 36 bytes per part in one line; 18 KB for a chat day of 500 messages.

## Points that change the owner's decision or that only the owner can decide

The orchestrator decided these on 2026-12-15 (**owner to confirm** each).

1. **Updates only when the source changed** (decision 5): yes. *Owner to confirm.*
2. **A further edit of the part after a block exists** makes a further block, deduplicated: yes. *Owner to confirm.*
3. **Release order**: ship together; keep writing `zammad-hash` (without the blocks) for **two minor releases** after the first release with the rule. *Owner to confirm.*
4. **Blocks in exports**: left out of every export and publishing path, **never silently**: the export's result says how many of the person's versions
   were left out (OWN-020). *Owner to confirm.*
5. **Anonymising changes a block**: yes. *Owner to confirm.*
6. **Importers** (writer 10): yes, as the last lane. *Owner to confirm.*
7. **One line, 64 bits**: keep one line, with the settling of lines in lane 6 (decision 7, OWN-025). *Owner to confirm.*
8. **Whole-note copy name** `Name (conflict date time).md`: yes (the index fix for conflict copies is a commit of its own, OWN-019). *Owner to confirm.*
9. **Chat notes written by an older Shale may lose a block**: accepted, with a clear release note. *Owner to confirm.*
10. **Copy only when a change would touch a part of unknown state**: yes, with the rule of finding 5 (decision 10). *Owner to confirm.*
11. **Person's text under a chat message**: see decision 5 (added text does not drag the message along). *Owner to confirm.*
12. **The question about the block of a deleted message**: the proposed wording is fine. *Owner to confirm.*
13. **The backslash in a block**: yes. *Owner to confirm.*

## Lanes

1. `src/own/`: pure functions on text with their tests and the random test on them.
2. Layout notes (parse, merge, write, retire; the legacy hash): **built**. The legacy hash is true only when every part holds what Shale wrote for it, else it is another value (a part the person edited that an update left as it is would otherwise be read as unedited, OWN-015, OWN-017); the heading of a section is a part of its own (`h:<id>`, compared with the value Shale wrote, so a time zone is no edit); a foreign line plans the note as frozen (no message to the person yet). 3. Chat archive: **built** except the question (`owned::questions` finds the deleted messages that have a block; the window that asks, the answer kept and the purge that reports "waiting" are not built: they touch `git/purge.rs` and `app/purge.rs`, which `claude/sync-no-loss-1378` rewrites). `Msg` has `blocks`, `Doc` has the line; `owned.rs` decides; a line of a message that would be read as the layout is made safe whoever wrote it (so it cannot become a message of its own), hence no `Msg.raw`. 4. Whole-note proposals.
5. Importers. 6. The settling of the check line in the sync (built on `claude/sync-no-loss-1378`).
The index fix for conflict copies (OWN-019) came first, as its own commit.
