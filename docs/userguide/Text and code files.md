---
title: Text and code files
language: en
created: 2026-12-03T01:25:41+01:00
---
Plain text files and source code are shown by Shale as they are: opened from the file list, embedded in a note, linked, and coloured by their language. Back to [[Start here]]; links and embeds in general are in [[Notes and links]].

Shale only **shows** these files. It never writes one, and a text file cannot be edited in Shale yet (the button **Open in default program** hands it to your editor).

![[z_media/screenshots/text-file.webp]]

# Which files

A file is a text file by its name: `.txt`, `.log`, `.csv`, `.tsv`, `.ini`, `.conf`, `.toml`, `.yaml`, `.json`, `.xml`, `.html`, `.css`, `.tex`, `.bib`, and the source code of most languages (`.rs`, `.py`, `.js`, `.ts`, `.go`, `.java`, `.c`, `.cpp`, `.cs`, `.sh`, `.sql`, `.lua` and many more), also `.gitignore`, `.env`, `Makefile` and `Dockerfile`. Notes (`.md`), pictures, PDFs and drawings are shown as before. A file with a text name that is not text after all (a binary called `.txt`) opens in its program as before. The file list shows the extension as a badge, as it does for other files.

A text file is not a note: it has no links, backlinks or tags of its own, and it is not a dot in the graph.

# A text file in a tab

Click it in the file list, or follow a link `[[tool.rs]]`. The tab shows the lines with their numbers, **read-only**, coloured by the language of the extension (the same colours as the code blocks of a note, [[Editor]]); `.txt`, logs and tables of values are plain. The line above the text says how many lines and how big the file is. Select text to copy it. A file over 2 MiB shows its start, and says so. Highlighting is limited for very long files (the first 5000 lines, lines under 2000 characters); the rest is plain text. What the file holds is only text: links, HTML and control characters in it do nothing.

A link `[[tool.rs#L120]]` opens the tab with line 120 at the top.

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
