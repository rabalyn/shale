# Thesis (KOMA-Script)

This folder is a *template set* of Shale: two document kinds for a thesis, set with the KOMA-Script
classes that come with every TeX distribution. It is for people who write a thesis outside the
TU Darmstadt (for the university's own look, import the TU Darmstadt templates). Shale ships it, so
importing it needs no download. It is part of your vault, so it is synced and backed up with your notes.

| What | Where |
|---|---|
| The title page fields (`shale-thesis.sty`) | `tex/` |
| The document kinds `thesis-book` (class `scrbook`) and `thesis-report` (class `scrreprt`) | `kinds/<kind>.toml` |
| Where the set came from and its version | `set.toml` |
| Your choices | `settings.toml` |

## The kinds

- **Thesis (book)** is for a long thesis: `\frontmatter` with roman page numbers, `\mainmatter` from
  chapter 1 (page 1) and `\appendix` with lettered chapters.
- **Thesis (report)** is the same for a shorter one (`scrreprt`): the same page numbers and appendix.

Both have a title page with the title, the subtitle, the author, the date, the supervisor and the
institution (the fields of the export dialog, or the properties `title`, `subtitle`, `author`,
`supervisor`, `institution` and `date` of the note). The abstract, the declaration and the preface are
notes of your thesis with `thesis-part: abstract`, `declaration` or `preface`; the appendix is
`thesis-part: appendix`. Shale writes no text of its own: the wording of a declaration is yours.
References between chapters, figures, tables and equations read "Chapter 2", "Figure 2.1" or
"Kapitel 2", "Abbildung 2.1" by the language of the thesis; citations and the bibliography are
`biblatex` with `biber`; abbreviations and the glossary are `glossaries-extra`.

## Your choices (`settings.toml`)

| Key | What it does |
|---|---|
| `language` | `en` or `de`: the language of the documents (babel, the names of chapters and figures) |
| `author` | the author when a note names none |
| `citation_style` | `numeric`, `authoryear`, `alphabetic`, `ieee` or `apa` (a note or the export dialog may choose another) |
| `table_caption`, `figure_caption` | `above` or `below`: where the caption stands (tables above and figures below is the usual rule; your institute may ask for all captions below) |
| `font`, `font_sans`, `font_mono` | the fonts: a family name of TeX Live or the vault, or a font file of the vault. This set uses XCharter and Roboto; empty is the Latin Modern of KOMA-Script |

Changing the files of this folder changes how your theses look. **Update set** in Settings → LaTeX →
Template sets writes the files of Shale's version again (the old ones go to the vault's trash) and
keeps `settings.toml`.
