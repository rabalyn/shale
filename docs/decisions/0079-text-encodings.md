# ADR-0079: Text encodings: detect, edit and write a text file in its own encoding, with tables of our own

- **Status**: Accepted (2026-12-14, the owner, on #1320)
- **Date**: 2026-12-14
- **Specs**: EDIT-315, EDIT-202 ([`docs/spec/links-and-editor.md`](../spec/links-and-editor.md)), VAULT-062 ([`docs/spec/vault-and-files.md`](../spec/vault-and-files.md)), SEC-069 ([`docs/spec/features.md`](../spec/features.md))
- **Issues**: #1320 (editing text files), #1002 (text files, read-only), #1118 (size goal)
- **Builds on**: [ADR-0001](0001-spec-driven-development.md), the size goal of #1118 (base Shale as small as possible)
- **Amends**: DATA-008 (a note in a supported single-byte encoding is read and written in it)

## Context

A text file of the vault (`.bib`, `.txt`, `.yml`, source code, VAULT-061) opens in a tab of its own and, since #1320, is edited and
saved as typed. Such files come from everywhere: old `.bib` files from Windows are Windows-1252, Eastern European texts are Windows-1250
or ISO-8859-2, Russian logs are Windows-1251 or KOI8-R, some tools write UTF-16. Before this decision a file that was not UTF-8 (or
UTF-16 with a mark) was "not text" and went to the system's program; saving it back in UTF-8 would have changed every byte of a file
the person only wanted to touch in one place. The owner wants Shale to read what it finds, show it right, and write the file back in
the encoding it had, as Notepad++ does.

The mail reader already had hand-written tables for Latin-1, Latin-9 and Windows-1252 (`mail::decode_charset`).

## Decision

**UTF-8 is and stays the default.** The other encodings exist only to cover the likely cases of non-UTF-8 files (vendor and Microsoft
files in Windows-1252, Latin-1 and the like), so that Shale can read and keep them as they are. A file that Shale creates is always
written as UTF-8 (no code of this decision creates a file in another encoding); valid UTF-8 always wins the detection (the score
below is tried only for bytes that are not valid UTF-8); and a `.md` note in a supported single-byte encoding is read and written in it (DATA-008, amended below), never converted unless the person clicks Convert.

### What is read, in what order

`encoding::Charset::detect` looks at the bytes of a file in this order and stops at the first answer:

1. a **byte order mark**: UTF-8, UTF-16 LE, UTF-16 BE (UTF-16 followed by two NUL bytes is UTF-32, which is no text);
2. **UTF-16 without a mark**, by the pattern of NUL bytes in the first 8 KiB (the bytes at the odd, or at the even, places are NUL in a
   third of the units or more, the others hardly ever);
3. **NUL bytes** in the first 8 KiB: not text (a binary);
4. **valid UTF-8** (a file of ASCII only is UTF-8);
5. otherwise a **score of the single-byte sets** over the first 64 KiB: Windows-1252, ISO-8859-15, ISO-8859-1, Windows-1250,
   ISO-8859-2, Windows-1251 and KOI8-R. Letters of a set's languages count for it; control characters, strange signs, letters of other
   languages, a capital in the middle of a word and a run of accented letters count against it (for the Cyrillic sets: a letter between
   Latin ones). **Windows-1252 wins a tie**, as browsers default for Western text (so an ISO-8859-1 file reads as Windows-1252; the two
   differ only in control characters).

The person can choose another encoding in the menu of the status line; the choice is **stored per file in the vault's state** and wins
over the detection from then on. The status line says what was found ("Windows-1252 (detected)").

### What is written

A save writes the file in the encoding it was read in, byte for byte where nothing was edited: UTF-8 with or without its mark, UTF-16
with or without its mark, the single-byte sets through the same table in the other direction. Line ends (LF, CRLF, lone CR) are kept
line by line (EDIT-315). A character that the encoding cannot hold stops the save, names the character and its line, and offers to
save as UTF-8. The write is the vault's safe write (`Vault::save_bytes_checked`), the same check and conflict copy as for a note.

### No crate

The tables (a byte to a character for the upper half of each set, 128 characters) and the detector are written in
`src/encoding.rs`, the base module that already holds base64 and percent encoding. The crates `encoding_rs` and `chardetng` were
looked at: both are active and widely used (Firefox), and each has one main maintainer, and together they add a few hundred KiB to the
binary (encoding_rs carries the tables of every legacy encoding, CJK included, which Shale does not read). With the size goal of #1118
(base Shale as small as possible) and a need for seven small tables, our own code is smaller and has no dependency to watch. The mail
reader's decoding now calls the same tables (one table of each set in the program, DRY).

### Where it applies

**Notes in a supported single-byte encoding are read and written in it** (owner decision of 2026-12-14, replacing the first idea of a read-only note
with a convert button). DATA-008 was written so that Shale never overwrites bytes it could not read; Shale reads these encodings exactly
now (the tables round-trip all 256 bytes), so that reason does not hold for them. DATA-008 keeps protecting what Shale still cannot read:
**damaged UTF-8** (valid multi-byte sequences that cover most of the non-ASCII bytes, with a few bad bytes: read as Windows-1252 its umlauts would
become “Ã¤”, and Convert would write that mojibake as UTF-8; it stays unreadable, `damaged UTF-8 (byte N)`), NUL bytes, UTF-32, invalid UTF-16, control characters and every encoding that is not supported. UTF-8 stays the default for every new file.
The encoding found when a note is read is stored with the note (`NoteIndex::form`) and is applied in **one place, the vault's write path**
(`Vault::save_checked`, `edit_note`, `write_rewrite` through `encode_note`), so the editor, the autosave, the stamps, task toggles, property
edits, link rewrites on rename and every refactor write the note back in its encoding without any caller knowing. A character that the
encoding cannot hold (a link to a note renamed to `Łódź` in a Windows-1252 note) fails that file's write: the editor shows a banner with the
character and its line, an automatic edit reports the file it could not update, and a file is never written with two encodings. Front
matter, stamps, the index, search and links work on the decoded text.

**The byte order mark of a UTF-8 note** (#1479, DATA-026) is handled in the same place and the same way, as the second form a note can have besides a single-byte
set (`NoteForm::Utf8Mark`, `NoteForm::Single(charset)`; `None` is plain UTF-8). `decode_note` takes exactly one leading mark off the text, so every reader finds
`---` in the first line, and `encode_note` writes it back, so a save writes the mark and one front matter block and never a second block above the mark. A
mark is no encoding: no banner, and Convert to UTF-8 says it is UTF-8 already. The texts that are compared (the stamps of a save, the disk bytes against the buffer) are
without the mark, and the mark on the disk at the moment of the write decides whether the file keeps one, so a program that only added or took off the mark is
no conflict and is not undone; the form of the index is used only for a file that is not there. A new note never starts with a mark.

**Convert to UTF-8** is offered where it applies: a banner for any file or note that is not UTF-8 or UTF-16 names its encoding with
**Convert to UTF-8** and **Keep <encoding>** (the answer stored per file in the vault's state). Converting a plain-text file applies at the
next save; converting a note writes the buffer as UTF-8 through the safe write after the original bytes were put in the vault's trash (where
Shale already keeps files it replaces or deletes, `Vault::trash_bytes`), and writes nothing when the file changed on disk since the note was
opened. That click is the only way an encoding of a note changes.

The encodings apply to the **plain-text tab and its embeds** (VAULT-061, EDIT-202, EDIT-205) and to the **notes** as described. **New files, and notes made by Shale, are UTF-8**; DATA-008 is
amended as above. Drawings, bases and the settings files are UTF-8 too.

SEC-069 stays: the check for control, direction and zero-width characters runs **after** decoding, and a file that has any is
read-only, since the text shown would not be the text saved.

### Not supported

**CJK encodings** (Shift-JIS, GBK, Big5, EUC-KR, ...), **UTF-32** and the other single-byte sets (Windows-1253 to 1258, other
ISO-8859 parts, MacRoman). Such a file opens as the nearest single-byte reading, which the person sees is wrong, and can be opened
with the system's program. A table is about 600 bytes of source, so a set can be added later without a crate; CJK would need the large
tables of the crates above and a new decision.

## Consequences

- A Latin-1 or Windows-1252 file is text now (VAULT-062 changes); embeds of such a file show its text instead of "is not a text file".
- The detector is a heuristic: a short text in a Central European set may read as Windows-1252 when it has no letter that tells them
  apart. The menu and the stored choice are the answer.
- `encoding.rs` grows by about 400 lines, with tests that make their samples by encoding strings through the tables.
- The text of a file is held in one buffer of up to 2 MiB (EDIT-204); a size cap for editing may follow when it is measured (#1320).
