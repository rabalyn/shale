---
created: 2026-11-26T15:24:01+01:00
---
Shale can be the text processor of a bachelor's or master's thesis: the chapters are notes, the sources come from a `.bib` file, the numbers of figures, tables and equations are worked out and never typed, and the result is a PDF, a LaTeX document or a Word file. Back to [[Start here]]. This note walks through the features with a short example each; the folder **[[Thesis sample]]** is a small, complete thesis that uses all of them, and you can read it, export it and copy it as the start of your own.

![[thesis-sample-reading.webp]]

# The sample thesis

Open the folder `Thesis sample` of this guide (in the file list, or by [[Thesis sample]]). It is a book ([[PDF#A folder as one PDF]]): one note per part, and the text of the notes says how each line is written.

| File | What it is |
|---|---|
| `Thesis sample.md` | The **top note**: the properties of the whole thesis, the blocks of the abbreviations and the glossary, and the markers of their lists. |
| `Abstract.md`, `Declaration.md`, `About this sample.md` | The **front matter** (`thesis-part: abstract`, `declaration`, `preface`): before chapter 1, with roman page numbers. |
| `01 Introduction.md`, `02 Method.md`, `03 Results.md` | The **chapters**, with citations, references, a figure, tables and equations. |
| `Appendix A.md` | An **appendix** chapter (`thesis-part: appendix`), lettered A. |
| `sample.bib` | The **bibliography**: four entries in BibLaTeX. |
| `thesis-sample-speed.png` | The picture of the figure. |

The thesis is made up: the question, the writers and the numbers are invented so that there is something to cite and measure. To use the sample for your own thesis, copy the folder into your vault, rename it, replace the text of the notes and the entries of `sample.bib`, and take out the paragraphs that start with "How this was written". For remarks to yourself in a chapter ("check this figure", a to-do), use a comment, `%%like this%%`: the reading view and every export leave it out ([[Reading view]]).

# The top note

The properties of the top note, the folder note that is named like the folder (or `index.md`), are the thesis's, for every chapter:

```
---
title: Writing a thesis from plain notes
author: Ada Example
bibliography: sample.bib
citation-style: authoryear
language: en
float-numbering: chapter
---
```

`bibliography:` names the `.bib` file, `citation-style:` is one of `numeric`, `authoryear` (the default), `alphabetic`, `ieee` and `apa`, `language:` (`en` or `de`) is the language of the words "Figure", "Table" and "Chapter" and of the headings of the lists, and `float-numbering:` is `chapter` (3.1, 3.2, the default of a book) or `continuous` (1, 2, 3). `figure-caption:` and `table-caption:` (`above` or `below`) say where captions stand; tables above and figures below are the default. A chapter's own properties of these names are ignored. The details are in [[Editor#The bibliography of a thesis]].

# Citations

```
Knuth called it literate programming [@knuth1984, p. 97].
As @lamport1994 shows, ... [see @ahrens2017]; several: [@knuth1984; @lamport1994].
```

`[@key]` is a citation, with a locator after a comma and a prefix before the key. `@key` without brackets is a citation whose author is the subject of the sentence, and `[-@key]` leaves the author out. While you type `[@` or `@`, a list offers the keys of the bibliography with author, year and title; hold the pointer on a key to read its entry; a key the bibliography does not have is drawn red. `@todo`, `ada@host.org` and `@name@host.social` stay plain text. The list of references is made from the cited keys and printed at the end, or where the line `<!-- shale: bibliography -->` stands.

# Figures, tables, equations and sections

A **label** `{#kind:id}` names what it follows, and `@kind:id` refers to it.

```
![[thesis-sample-speed.png|Writing speed of each writer]]{#fig:speed}

| Condition | Mean |
|---|---|
| Plain notes | 11.34 |
: Writing speed in both conditions {#tbl:summary}

$$ v = \frac{w}{t} $$ {#eq:speed}

## Measure {#sec:measure}

@fig:speed shows it, @tbl:summary lists it, @eq:speed defines it, see @sec:measure.
```

The alias of a picture is its caption; the line below a table that starts with a colon is the table's. A reference reads "Figure 3.1", "Table 3.1", "Equation (2.1)" or "Section 2.2" (words in the language of the thesis), and `[-@fig:speed]` is the number alone. Nothing is numbered without a label, so existing notes do not change. A label that is used twice and a reference to a label nobody has are drawn red and are warnings of every export.

A label holds an id of letters, digits and `_ - . :`, without spaces; the caption is the alias of the picture, not part of the label. `![[formula 1.svg]]{#fig: A caption of the formula}` is therefore no label: the editor draws it red, and its peek says why and which line to write instead (`![[formula 1.svg|A caption of the formula]]{#fig:a-caption-of-the-formula}`). Right-click the red text and press **Move the caption into the link** to write that line for you (one step of Ctrl+Z undoes it). The same goes for a label at a place where none is read (a figure label that does not follow a picture alone on its line, a table label outside the `: caption` line, an equation label away from the closing `$$`, a section label not at the end of a heading). Every export names such text in its warnings and prints it as written.

# Front matter and appendix

`thesis-part:` takes a note of the folder out of the chapters. `abstract`, `declaration` and `preface` are **front matter**: they come before chapter 1, in the order of their names or of the top note's `order:`, with roman page numbers, so chapter 1 is page 1. `appendix` is an appendix chapter after the last chapter, lettered A, B, …, with figures A.1 and so on. Shale writes no wording of its own for the declaration; the text of the note is printed. In a single note the same is the class after a heading: `# Abstract {.abstract}`.

# Abbreviations, glossary and the lists

Two fenced blocks, usually in the top note, define the terms:

````
```abbreviations
pdf: PDF | Portable Document Format
```

```glossary
vault: vault | A folder of notes that Shale opens.
```
````

`@abbr:pdf` writes "Portable Document Format (PDF)" at its first use in the thesis and "PDF" after that, `[-@abbr:pdf]` is always the short form, and `@gls:vault` is the name of the glossary entry. The blocks themselves are not printed. These lines of their own print the lists where they stand, one entry for each term, and each list is also a line of the contents:

```
<!-- shale: list-of-abbreviations -->
<!-- shale: list-of-glossary -->
<!-- shale: list-of-figures -->
<!-- shale: list-of-tables -->
<!-- shale: bibliography -->
```

The export dialog has boxes for the lists of figures and tables (and, in the LaTeX dialog, for the abbreviations and the glossary) that print them after the contents when no marker does.

# The thesis bar

![[thesis-sample-bar.webp]]

Under the formatting toolbar a second row of buttons does all of the above: **Insert citation** and **Insert reference** list the keys and labels, **Label** gives a figure, table, equation or heading its label, **Insert** puts in a marker or a block, **Part** sets `thesis-part:`, **Captions** sets the caption positions, and **Formula…** opens the formula builder ([[Formulas and the formula builder]]). The bar is off at first and takes no room. It shows by itself in a note whose properties are a thesis's (`bibliography:`, `thesis-part:`, `float-numbering:` or `latex-template:`, in a book those of the top note), as in the sample. For other notes switch it on with **Show thesis toolbar** (Settings → Editor, [[Settings reference]]) or, for one tab, with **Thesis tools** in the note's ⋯ menu. Every button has a key (**Alt+Shift+T**, **P** and **C** open the Insert, Part and Captions menus for the keyboard; [[Keyboard shortcuts]]). All of it is in [[Editor#The thesis bar]].

# Reading and checking

The reading view ([[Reading view]]) draws the thesis as an export does: citations as the style writes them, references as "Figure 3.1", numbered captions and equation numbers, the labels hidden. The list of references belongs to the book, so a chapter shows it only where a `<!-- shale: bibliography -->` line stands. Keys and labels that do not resolve are red in the editor, and **Settings → Vault** says what the bibliography file holds and which keys the open note cites that it lacks.

# Exporting

Right-click the folder in the file list and choose **Export to PDF…** ([[PDF#A folder as one PDF]]); for one note, use the note's ⋯ menu. The dialog's **Engine** says which program writes the file. If you export the thesis's own folder note (the one with `bibliography:` or `latex-template:`), the dialog exports the whole thesis, with its reading order; the box **Only this note** exports just that note, which is only a title page. A single chapter exported on its own through a template gets the title page of the thesis ([[PDF#A folder through a LaTeX template]]).

- **The built-in PDF** needs no TeX. It formats the citations, numbers the floats per chapter, puts the front matter first with roman page numbers, links references and citations, and prints the lists at their markers. It is the quick check, and it shows warnings (a key or label that does not resolve) after the export. The fields of **Fonts** set the text, heading and code fonts for the whole book ([[PDF#Fonts of an export]]).
- **LaTeX template**, with a TeX Live that the setup of Settings → Add-ons → LaTeX installs ([[PDF]]), writes biblatex, `cleveref` and `glossaries-extra` and compiles with LuaLaTeX and biber until the numbers are stable. Choose the **Template set** by where you study: **Thesis (KOMA-Script)**, Shale's own set, for a thesis at any university (kinds *Thesis (book)* for a long thesis and *Thesis (report)* for a shorter one; nothing to download, no logo, fields title, subtitle, author, supervisor, institution and date, see [[PDF#The thesis set]]), or **TU Darmstadt** if you are there (the TUDa-CI kinds, with the university's logo that the setup asks for). The set decides the layout; the notes do not change.

![[export-dialog-thesis-set.webp]]

- **Typst** makes the book with the **Typst** add-on ([[Add-ons]]), with no TeX Live: the **Thesis** template for a long thesis, **Article** for a shorter one. The chapters, parts, front matter, appendix, labels, citations and the bibliography are the same as above; one bibliography is printed for the whole book, also when a thesis of its own sits inside a bigger book ([[PDF#Typst export: a note or a folder without TeX]]).

- **Word** exports a single note, **⋯ → Export to Word…** ([[Import#Export to Word]]): pandoc formats the citations with the same `.bib` and style and Shale writes the numbers, captions and references as text.
- **The site** ([[Publishing a vault]]) writes the same citations, numbers and bibliography into the pages of the notes.

# Limits

- The bibliography is a BibLaTeX or BibTeX `.bib` file (Zotero with Better BibTeX, JabRef and Citavi export one); there is no CSL-JSON. One file, or a list, for the whole thesis. A book whose top note names none, in a vault with no default, uses the only `.bib` file of its folder; the export dialog says which one it picked.
- Numbers and references are text. In Word they are not fields, so Word does not update them; change the note and export again.
- A book is exported as one document to PDF and LaTeX; Word and the site take one note at a time, so a chapter there is numbered by itself and a reference to a label that is in another note does not resolve.
- A note of a book shows in the editor, the reading view, the outline and the link preview the numbers the exports print: a heading in the second chapter is "2.1" on the screen and in the PDF, and the chapter's title line carries the chapter's number. The outline and the link preview of a chapter show the same numbers, so a heading has one number everywhere. A note that stands alone is numbered from 1.
- Reference words exist in German and English; any other language gets English. A thesis in another language needs a template set that sets its own words.
- The five citation styles are the ones Shale ships. A university's own style needs a `.csl` file for Word and a biblatex style for LaTeX.
- A thesis folder inside a bigger book (the guide, a handbook) is a book of its own, because its folder note has `bibliography:`, `thesis-part:` or `latex-template:`. The bigger book's PDF leaves it out, so its citations and bibliography do not mix with the other book's; the export dialog has a box **Include the books of their own as parts** that prints it inside as a part with its own front matter, appendix and bibliography at the end of the part, in the built-in PDF and in the LaTeX export alike. Inside the part, a label (`@sec:intro`) and a citation key link to the book's own place, also when another book has the same one. The box writes the property `print-include-books: true` into the bigger book's folder note (and removes it when the box is off again), so the editor and the reading view number the part's notes (`2.1`, an appendix `A`) as that export prints them. This guide's own PDF has no thesis sample for that reason.
- Shale does not check your thesis against the rules of your university (margins, page limits, the wording of the declaration). The sample's title page, layout and fonts are those of the chosen set.

#userguide #editor #thesis
