---
thesis-part: preface
title: About this sample
created: 2026-11-26T15:24:01+01:00
---
# About this sample

This is a complete, very small thesis that is kept as a folder of notes. It is part of the user guide of Shale, whose note [[Writing a thesis]] explains every feature the sample uses. You can read it here, export it as a PDF or Word file, or copy the folder into your own vault and replace the text.

The folder holds one note per part. The top note, *Thesis sample*, has the properties of the whole thesis (title, author, the bibliography, the language and how figures are numbered) and the blocks of the abbreviations and the glossary. This note, the abstract and the declaration are front matter: their property `thesis-part:` takes them out of the chapters, so they come before chapter 1 with roman page numbers. *Appendix A* has `thesis-part: appendix` and comes after the last chapter, lettered A. The chapters are the three notes whose names start with a number, in the order of the property `order:` of the top note. The file `sample.bib` is the bibliography, and the picture is an ordinary picture of the vault.

The text of the chapters is the thesis; the paragraphs that start with "How this was written" are not. They say how the text above them looks in the note, and you take them out when you write your own.
