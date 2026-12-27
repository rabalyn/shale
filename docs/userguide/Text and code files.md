---
title: Text and code files
language: en
created: 2026-12-03T01:25:41+01:00
---
Plain text files and source code are shown by Shale as they are: opened from the file list, embedded in a note, linked, and coloured by their language. Back to [[Start here]]; links and embeds in general are in [[Notes and links]].

You can **edit** these files in Shale. A save writes exactly what you typed: no front matter, no `created:` or `modified:` lines, nothing a note gets (the button **Open in default program** still hands the file to your editor).

![[z_media/screenshots/text-file.webp]]

# Which files

A file is a text file by its name: `.txt`, `.log`, `.csv`, `.tsv`, `.ini`, `.conf`, `.toml`, `.yaml`, `.json`, `.xml`, `.html`, `.css`, `.tex`, `.bib`, and the source code of most languages (`.rs`, `.py`, `.js`, `.ts`, `.go`, `.java`, `.c`, `.cpp`, `.cs`, `.sh`, `.sql`, `.lua` and many more), also `.gitignore`, `.env`, `Makefile` and `Dockerfile`. Notes (`.md`), pictures, PDFs and drawings are shown as before. A file with a text name that is not text after all (a binary called `.txt`) opens in its program as before. The file list shows the extension as a badge, as it does for other files.

A text file is not a note: it has no links, backlinks or tags of its own, and it is not a dot in the graph.

# A text file in a tab

Click it in the file list, or follow a link `[[tool.rs]]`. The tab shows the lines with their numbers, coloured by the language of the extension (the same colours as the code blocks of a note, [[Editor]]); `.txt`, logs and tables of values are plain. The line above the text says how many lines and how big the file is, and whether it is saved or edited. Highlighting is limited for very long files (the first 5000 lines, lines under 2000 characters); the rest is plain text. What the file holds is only text: links, HTML and control characters in it do nothing.

A link `[[tool.rs#L120]]` opens the tab with line 120 at the top.

# Editing a text file

Click into the text and type. Undo and redo, select, copy, cut and paste work as in a note, and **Tab** types a tab character. There is no link completion, live preview, toolbar, list continuation or property panel: it is a plain text box with colours.

The file is saved with **Ctrl+S**, and by itself after a short pause, as notes are, through the same safe write. The file is written as you see it and nothing more: its **line ends** (Windows CRLF or Unix LF) and a UTF-8 **byte order mark** stay as they were. If another program changes the file while you are editing, Shale keeps your version as a copy next to it (“conflict”) and shows the other program's version, as for a note; a file you have not changed is reloaded when it changes.

Shale finds the file's **encoding** itself (the way Notepad++ does): UTF-8, UTF-16, and for other text the best of Windows-1252, ISO-8859-15, ISO-8859-1, Windows-1250, ISO-8859-2, Windows-1251 and KOI8-R. The line above the text names it (“Windows-1252 (detected) · CRLF”); if it guessed wrong, open that menu and choose another encoding to read the file in. The choice is remembered for that file. When the file
later holds something that does not fit it (it was changed elsewhere to UTF-8, say), Shale shows it as it finds it, says so,
and writes nothing until you have chosen with one of the two buttons. A save writes the file in its own encoding; a character it cannot hold (a euro sign in ISO-8859-1) stops the save, and the bar offers **Save as UTF-8** (the original bytes are put in the trash first). While a text file has changes that could not be saved, its tab shows the red dot and the status bar says “Not saved”; Shale then does not switch or close the vault, move the file to the trash or read it again, a rename takes the changes along, and at exit they are kept in the recovery folder. A file with old Mac line ends (CR) is edited as lines too and saved with CR; for line ends other than your system's Shale asks once whether to convert them or keep them.

When the encoding is not UTF-8, a bar asks whether to **convert the file to UTF-8** (written at the next save) or to keep its encoding (remembered for that file). A note (`.md`) in Windows-1252 or another old single-byte encoding is edited like any note and saved in its own encoding (links, front matter and renames keep it); a banner above it offers **Convert to UTF-8** (the original file is kept in the trash first) or **Keep** the encoding. A character the encoding cannot hold, for example when a link is renamed to a name with letters it lacks, stops the write of that note and is reported; Shale never writes a file with two encodings. A note that starts with the invisible **byte order mark** of a UTF-8 file (some programs add it) is read without it, so its properties work as usual, and every save keeps the mark and writes no second block of properties; there is no banner for it. A note that has a **NUL character** (a byte of value zero, which UTF-16 text without a byte order mark is full of) is not read as a note: it opens read-only, the message names the reason and the line, and Shale does not change the file. If the note was open, its last text stays below the message, where you can select and copy it; when the file can be read again the note shows the file. A NUL character in text you paste, import or receive is replaced by the visible replacement character (U+FFFD), so no note is made that Shale cannot read again.

Some files stay **read-only**, and the line above the text says why: a file **over 2 MiB** (its start is shown), a file in **UTF-32**, and a file with **control or invisible characters** (an escape, a zero-width space, a right-to-left mark), because what is shown there is not exactly what is in the file. Open those with **Open in default program**.

A `.bib` file you save is read again at once: a new entry can be cited with `[@` in a note ([[Editor]], the bibliography).

# History

A text file you edit has a history like a note ([[File history]]): the file as it was before your first edit is the first version, every save is kept (looking at a file adds nothing) (at most one every few minutes while you type), and the version panel and **Restore** work for it. A restore writes the old file back exactly as it was, with its line endings and encoding. A file over 2 MiB is read-only and has no history.

# A text file in a note

`![[tool.rs]]` on a line of its own draws the file as a code block with line numbers, in a frame, with its name above it as a link that opens the tab. In the editor the block stands in place of the link while the cursor is elsewhere, as pictures do (the link is its caption). A part after the `#` chooses lines, as on GitHub:

| Link | Shows |
|---|---|
| `![[tool.rs]]` | the whole file (at most 200 lines; the note below says how many more) |
| `![[tool.rs#L10-L40]]` | lines 10 to 40 (also `#L10-40`) |
| `![[tool.rs#L10]]` | line 10 |

The numbers start at the first line of the range. A range past the end of the file shows what exists, or says how long the file is. The PDF export, the Word export and the site draw the embed as a code block of the file's language, with the name above it.

![[z_media/screenshots/text-embed.webp]]

# Files you drop or import

A text or code file dropped on the window or added in [[Import]] is copied into the vault as it is, never turned into a note, and opens in this view at once.

#userguide #files
