# ADR-0084: A trail for private notes that are not synced

- **Status**: Accepted: option C, with a key entered once on each device (*owner*, 2026-12-16)
- **Date**: 2026-12-16
- **Issue**: #1444 (refs #1253, #1404)
- **Specs**: SYNC-215 to SYNC-226 (the rules of this decision), SYNC-006, SYNC-036, SYNC-084, SYNC-089, SYNC-092, SYNC-095 ([`docs/spec/vault-and-files.md`](../spec/vault-and-files.md))
- **Builds on**: [ADR-0003](0003-data-safety.md), [ADR-0008](0008-git-sync.md), [ADR-0011](0011-mail-encryption.md)

## Context

Address books and the add-ons folder are not synced by default (SYNC-089), because they hold personal data. So two devices can
hold different versions of one private note, and nothing says so. The owner asked for a small synced list: which device
changed which private note, when, and a value to compare versions by. It shows and explains; it changes no note.

The list is in the repository, so **whoever can read the repository can read it**, now and from the old history.
A commit already shows `Shale-Device:` (the computer's name), the time, the paths and the git user (SYNC-006, SYNC-036;
`git::host_name`). So device and time are new only for private notes, which are not in the repository otherwise.

## Which note is the same note?

Every option needs this answer first. Two devices must know that their two files are one note.

| Way to recognise | Notes that exist on both already | Hand copy to the other device | After a rename | Gives away | Changes the note |
|---|---|---|---|---|---|
| (a) random ID in a device-local map | No | No | Shale's own rename moves the entry; a move from outside is a new note | Nothing | No |
| (b) random ID in the front matter | Only once the ID is written on both | Yes (the ID travels), which is wanted | Yes | The ID, random | **Yes**; a copy inside one vault shares the ID, so Shale must give the second one a new ID |
| (c) keyed hash of the vault path | Yes, if the path is the same on both | Yes, if the same path | No, unless Shale writes the old value next to the new one | Nothing without the key | No |
| (d) an ID a source wrote in the note (`zammad-user-id` of a contact, ZAM-061) | Yes, same on both | Yes | Yes | The number names a customer, so it must go through the key too | No |

(a) cannot work alone: device B never learns that its note is the one device A listed. (c) and (d) need the key; (d) works only
for notes a source made. (c) says "same path", not "same text". Equal text under another path needs a keyed hash of the text (B).

## Options

### 0. Nothing

Gives away nothing. Two devices diverge unnoticed.

### A. A plain list: note ID, device, time, random version ID. No key.

- **Can say** "device X has a newer version" only when the notes are linked. With (a) the person must link each pair once
  ("this is the same note"), and must confirm each hand takeover: after the text is carried over, the next save gives a
  new random version ID, so the devices look different for ever until the person says "taken over". With (b) no link is
  needed, but Shale writes into private notes.
- **Cannot say** that two texts are equal.
- **Gives away**: the number of private notes, and when and from which device each was edited. With the whole history the
  rhythm of edits of single notes can be followed.
- **Needs**: no key. **Goes wrong**: a person who does not link or confirm sees only noise.

### B. The same with a keyed hash of the text as the version value

- The key never enters the repository and must be brought to each device. Equal texts have equal values, so hand copies
  and notes that exist on both already are found by content.
- **Gives away** what A does, and also when a text **returns to an earlier state**. With a leaked key, short texts (a name
  and a phone number) can be guessed offline, also from the **old history**.
- **A hash without a key is rejected**: anyone can compute it, a short private note has few possible texts, and the repository
  keeps the value for good.

### C. The list itself encrypted (IDs and values may be plain inside)

- **Gives away least**: that a file exists, its size and its commit times. Because the file is one per device
  (`.shale/trail/<device>.json`), the commit also shows **which device** wrote it and when (`Shale-Device`), but not which note,
  how many notes, or the rhythm of one note. A key that leaks later opens the old history of the list.
- **Needs the key as B does**, so the same effort for the person. Since the recognition by (c) or (d) needs the key too, C
  costs little more than B and gives away less; inside the file the path hash can be a keyed one and the version value
  can be a random ID or a keyed hash of the text.
- **Needs what B does not**: a cipher. **Verified**: `aws-lc-rs` 1.19 (already in `Cargo.toml` and `Cargo.lock`) has
  `aead::AES_256_GCM` and `aead::CHACHA20_POLY1305` (authenticated), `hmac`, `rand` and `pbkdf2` in its source. **Not used by
  Shale today** (no `aws_lc_rs::aead` in `src`), so it is new code and a design of its own (nonce, format, key check).
- **Key store**: `src/secrets.rs` keeps account secrets in the system keyring through `secrets::addon::{get, put, remove}`
  (`Secret`: locked, zeroed on drop, SEC-016); without a keyring the secret stays in the settings file or in memory. It could
  hold the key on one device; it does **not** carry it to another, so the person types or imports it once on each device.
- **Losing the key** (on all devices) loses the list only, never a note.

### D. Sync the private notes themselves, encrypted

- The text arrives, so no manual follow-up. Gives away the number of notes, their rough size and times. It needs the same key
  as C, so a key brought to the devices for C serves D later. Losing the key on every device loses the copies. The cipher text
  stays in the history, and a key that leaks later opens every old version.
- **Encryption Shale has**: ADR-0011 uses the system's GnuPG for mail; matrix-sdk has end-to-end encryption for chat;
  `aws-lc-rs` offers the ciphers above. There is **no file or vault encryption of Shale's own** (searched `docs/spec`,
  `docs/decisions`, `Cargo.toml`). GnuPG would make sync depend on `gpg` and a key ring on every device.
- **Goes wrong**: two devices edit one note, and git cannot merge cipher text, so a design for conflicts and for copies of both
  versions is needed (ADR-0003). It is a project of its own.

## Questions that A, B and C share

- **One file per device**, so a merge never conflicts; each device reads all files.
- **Size and trimming**: only the newest entries per note and nothing older than a limit stay in the working file. The numbers
  (**20 entries per note, one year**) are a **suggestion of this ADR**, not a rule. Older lines stay in the git history;
  SYNC-084 (the purge) is for chat messages only.
- **Deleting or anonymizing**: the entries are removed from the working file or the note ID becomes `deleted`; **the old lines
  stay in the git history**. So the list must hold nothing that does harm if it stays for ever (a reason for C).
- **Off until switched on**, per vault. Switching on shows, in plain words, what the option gives away.
- **A check before the push**, like SYNC-092: a line with anything but the allowed fields (note ID, device, time, version
  value) stops the sync. No path, title or text.
- **Coarser times**: a day instead of a minute; the order within a day comes from the version chain.

## Proposal (accepted by the owner, 2026-12-16)

- **If only the hint is wanted: C, with the recognition of (c) and (d)**, one file per device, times by day, off until
  switched on, with the check before the push. It gives away least, and finds notes that exist on both already.
- **A only if no key is acceptable**, with its limits named: the person links each pair once and confirms each takeover, and
  the repository shows the number of private notes and the rhythm of their edits.
- **D as a project of its own** if the text should arrive too; the key brought for C serves it later.

**Where the issue may be wrong.** The issue asks that a hand copy be compared too. Only (b), (c) with the same path, (d) and
B/D do that; A with (a) cannot. The issue's wish that the trail changes no note excludes (b). Also, (c) recognises a path, not
a text: two private notes that were moved apart on the devices are not recognised without B's text hash.

The answers of 2026-12-16: 1 yes; 2 the hint only (C); 3 the key is typed once on each device. The rest is settled in the spec before the code.

## Decisions the owner has to make

1. Does the person accept bringing a key to each device once? (No: A, with its limits. Yes: B, C or D.)
2. Hint only (C) or the notes themselves (D, its own ADR)?
3. If a key: how it gets to a device (typed, a file) and what happens when it is lost.
4. Must a hand copy under another path be recognised (B's text hash), or is the same path enough (c, d)?
5. Times by day or by minute, and the limits for trimming.
