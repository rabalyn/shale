---
title: Introduction
created: 2026-11-26T15:24:01+01:00
---
# Introduction {#sec:intro}

A thesis is a long text with a short list of things that must stay consistent: chapters in a fixed order, figures and tables that the text points to, quotations from the literature, and a list of references at the end. Most of the work is not writing but keeping these in order. This sample shows how Shale does it from plain notes: every chapter is a note, the parts are written in a few plain conventions, and every number is worked out when the thesis is read or exported, never typed into the text.

> **How this was written.** The heading above ends in `{#sec:intro}`. That is a label: it gives the section a name that the text can use to refer to it, as it does in @sec:outline below. A label never shows in the reading view or in an export.

## Motivation {#sec:motivation}

Keeping the text and the machinery of a document together has a long tradition. @knuth1984 called it literate programming: a program is first of all a text for people [@knuth1984, p. 97]. A thesis wants the same, and the tools lie at two ends of one road. LaTeX gives full control over the result [@lamport1994], and plain Markdown gives a source that is readable as it stands [@gruber2004]. Writing methods that start from small notes argue that the finished text is the last step of a long habit and not a task of its own [see @ahrens2017].

> **How this was written.** A citation is the key of an entry of the bibliography in square brackets: `[@knuth1984]`. A locator follows after a comma, `[@knuth1984, p. 97]`, and a prefix stands before the key, `[see @ahrens2017]`. Several sources go in one bracket, separated by semicolons: `[@knuth1984; @lamport1994]`. When the author is the subject of the sentence, the key stands without brackets, as at the start of this section. A year alone, for a sentence that names the author itself, is `[-@knuth1984]`: Knuth's essay of [-@knuth1984] is the oldest source of the list. The keys come from the file `sample.bib`, which the top note names in its property `bibliography:`; while you type `[@` in the editor, Shale lists the keys.

## Research question {#sec:question}

The question of this sample is deliberately small: does writing in plain notes slow a writer down compared with a word processor? It is invented so that the sample has something to measure. The numbers in @tbl:summary and @fig:speed are made up and prove nothing about anybody.

## Outline {#sec:outline}

@sec:method describes how the writing speed is measured, with the formulas @eq:speed and @eq:stats. @sec:results reports the data in @tbl:summary and @fig:speed and discusses them, and the appendix, @sec:raw, lists the raw numbers. The thesis is written in plain notes and exported as a @abbr:pdf or, for the web, as a page in @abbr:html; the short forms [-@abbr:pdf] and [-@abbr:html] are all that is needed from here on.

> **How this was written.** A reference is the label of what it points to, with its kind in front: `@sec:method`, `@fig:speed`, `@tbl:summary`, `@eq:speed`. It is replaced by the word and the number in the language of the thesis ("Chapter 2", "Figure 3.1", "Table 3.1", "Equation (2.1)"; the property `language:` of the top note says which). The number alone, without the word, is `[-@fig:speed]`. Abbreviations are used in the same way, `@abbr:pdf`: the first one writes the long form with the short one in brackets, and every later one writes the short form. The abbreviations are defined in a block of the top note, and so is the glossary, whose entries are used as `@gls:vault`: a @gls:vault is where all these notes live, and every @gls:float of this thesis, a figure or a table with a caption, is numbered by chapter.
