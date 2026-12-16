# ADR-0084: A trail for private notes that are not synced

- **Status**: Proposed (the owner decides; no code before that)
- **Date**: 2026-12-16
- **Issue**: #1444 (refs #1253, #1404)
- **Specs**: SYNC-006, SYNC-036, SYNC-084, SYNC-089, SYNC-092, SYNC-095 ([`docs/spec/vault-and-files.md`](../spec/vault-and-files.md))
- **Builds on**: [ADR-0003](0003-data-safety.md) (never lose or corrupt a file), [ADR-0008](0008-git-sync.md) (git sync),
  [ADR-0011](0011-mail-encryption.md) (the encryption Shale has)

## Context

Address books and the add-ons folder are on the sync's ignore list by default (SYNC-089), because they hold personal data. So
two devices can hold different versions of one private note, and nothing tells the person. The owner asked for a small synced
list that says "device X changed this note at this time", so that the person can follow the trail by hand. It must show and
explain only; it never changes a note.

The list goes into the repository, so **whoever can read the repository can read it** (the server, a backup, a person who
gets access later). That is the point of each option below.

What a commit already shows today: `Shale-Device:` (the computer's name, `git::host_name`), the time, the git user name and
e-mail (or `Shale <shale@localhost>`), the paths and the reason (SYNC-006, SYNC-036). So a trail that gives away "device and
time of a change" adds nothing for a normal note; it adds something only because the private notes are otherwise not in the
repository at all (their number, their change times).

## Options

### 0. Nothing

Costs nothing and gives away nothing. Two devices can still diverge unnoticed; the person finds out by chance. This is
the baseline the others are measured against.

### A. A plain list: random note ID, device, time, random version ID

- **How**: each device keeps a map from a private note to a random note ID, and on every save of that note picks a **new
  random version ID**. The list has one line per change: note ID, device, time, version ID. No key, no hash of the text.
- **It can tell**: "device X has a newer version than this one" (this device's version ID is not the newest in the list, and
  the list says who wrote the newest).
- **It cannot tell**: that two texts are equal. Two devices that hold the same text by hand-copying have different version IDs.
- **Gives away to a reader of the repository**: the number of private notes, and when and from which device each was edited.
  Nothing about the text, because the IDs are random and carry no content.
- **Needs**: nothing to carry between devices.
- **Goes wrong**: a note edited on two devices before they sync shows two branches, which is correct but cannot be merged
  automatically. A note edited back to its old text gets a new version ID, so it looks changed.

### B. The same, with a keyed hash instead of a random version ID

- **How**: the version value is HMAC(key, text). The key never enters the repository and must be brought to each device by
  the person (typed, or a file).
- **It can tell**: that two texts are equal, so a note copied by hand, or one that already exists on both devices, is
  recognised; and "this device has the newer version" as in A.
- **Gives away more than A**: when a text **returns to an earlier state** (same value again). With a leaked key, short texts
  (a name and a phone number) can be guessed offline, also from the **old history**, which a later key change cannot
  take back.
- **Why a hash without key is rejected**: anyone can compute it. A short private note has few possible texts, so it can be
  found by trying them, and the repository keeps the value forever.
- **Needs**: the key on every device. A device without the key cannot take part. Losing the key on all devices loses the
  ability to compare, not the notes.
- **Goes wrong**: a typed key that differs by one character gives "everything is different" on that device.

### C. The list itself encrypted

- **How**: lines as in B (or A), the whole file encrypted with a key that is on the devices only.
- **Gives away**: only that a file exists, its size and its commit times. Not the number of notes exactly, not which device.
- **Needs**: the key on every device, as in B. Losing the key loses **the list only**, never a note.
- **Goes wrong**: the file is one blob to git, so two devices that both change it conflict as bytes (see "One file per
  device" below, which is then a must). The cipher text stays in the history; a broken cipher later is a risk for old
  entries.

### D. Sync the private notes themselves, encrypted

- **How**: instead of a trail, the private notes are put in the repository as encrypted files, and the other device
  decrypts them. The text arrives, not only a hint.
- **Solves more**: no manual follow-up; the text on the other device is the text.
- **Gives away**: the number of private notes, their rough size, and their change times (file names can be random).
- **Needs**: a key on every device. Losing the key on **all** devices loses all the copies. The cipher text stays in the
  history for good, so a key that leaks later opens every old version.
- **Encryption Shale has** (verified): ADR-0011 uses the system's **GnuPG** (`gpg`, `gpgsm`) for mail; the Matrix chat has
  the matrix-sdk end-to-end encryption (`e2e-encryption`, Cargo.toml); the crypto library for digests and signatures is
  `aws-lc-rs`. Shale has **no file or vault encryption of its own** (searched `docs/spec`, `docs/decisions` and `Cargo.toml`
  for it). GnuPG could encrypt a file, but it would make the sync depend on `gpg` and on a key ring on every device, which
  ADR-0011 accepted for mail only. A symmetric cipher with `aws-lc-rs` is possible but is code and a design of its own.
  Not decided here.
- **Goes wrong**: two devices edit one private note; the sync must merge cipher text, which git cannot, so the conflict
  rules of ADR-0003 and a copy of both versions are needed, and the plain text is on disk again after decrypt.

## Questions that A, B and C share

- **Is it the same note?** The obvious ID in the note's front matter travels with a copied note, so a copy shares the ID and
  looks like the same note. A device-local map (path to ID) does not travel, but does not recognise a note that was moved or
  that already exists on the other device. Proposal: the ID is kept in the device-local map and is tied to the path; a
  move inside Shale (rename) moves the entry (Shale knows it); a note that appears from outside is a new ID. With B, equal
  keyed values let the person say "these two are the same" once, and Shale remembers it.
- **Copies by hand**: A cannot see them (different version IDs). B can (equal value). That is the main thing B buys.
- **Notes that exist on both devices already**: when the trail is switched on, each device lists its notes with new IDs, so
  every note looks different between the devices. With B the first list already shows which are equal. With A the person
  confirms by hand, or Shale offers "mark this one as the same as ..." from the other device's list.
- **One file per device**: each device writes only its own file (`.shale/trail/<device>.json`), so a merge never conflicts
  and no device edits a file of another. A device reads all files.
- **Size and trimming**: only the newest N entries per note (for example 20) and nothing older than a limit
  (for example one year) is kept in the working file; older lines stay in the git history, which is not rewritten (SYNC-084 is
  the one exception and is for chat messages only).
- **Deleting or anonymizing a note**: the entries for it are removed from the working file, or the note ID is replaced by
  `deleted`. The **old lines stay in the git history** (note ID, device, time, and for B the keyed value). Only the purge of
  SYNC-084 reaches that, and it is not built for this list. So the list must hold nothing that is bad when it stays forever;
  this is a reason for random IDs and for A.
- **Off until switched on**: the trail is off by default, per vault, and turning it on shows what it writes and gives away
  (this ADR's lists, in plain words). Turning it off stops new lines; old lines stay in the history.
- **A check before the push**: like SYNC-092, the sync checks the trail file before it commits and refuses a line that holds
  anything but the allowed fields (note ID, device, time, version value). No path, no title, no text.
- **Coarser times**: a day instead of a minute. This gives away less ("some day last week") and is enough to follow a trail.
  The order within a day is by the version chain, not by the clock.

## Proposal (the owner decides)

**If only the hint is wanted: option A, one file per device, times by day, off until switched on**, with the check before the
push. It needs no key, gives away the least of the options with a trail, and cannot spoil the notes. Its limit is honest:
it cannot say "these two copies are equal", so a hand-copied note and a note that exists on both devices already must be
confirmed by the person.

**If the text should arrive too: option D, as a project of its own**, with its own ADR (which cipher, where the key lives,
how a conflict is shown). It is more work and the cipher text stays in the history, but it is the only option that solves the
divergence instead of pointing at it.

**Where the issue and the code speak against the proposal**: the issue asks that a note "copied by hand to the other
device" be compared too. A cannot do that (different random version IDs); only B and D can. And the commits already show device
and time for notes that are synced, so the only new information A adds is for private notes.

## Decisions the owner has to make

1. Which option: 0, A, B, C or D (or A now, D later).
2. If B or C: how the key reaches a device (typed, a file, the keyring of `secrets.rs`) and what happens when it is lost.
3. Whether a hand-copied note must be recognised as the same (decides A against B).
4. Times by day or by minute, and how long entries are kept.
5. If D: whether GnuPG may be a condition of git sync (ADR-0011) or Shale gets its own cipher.
