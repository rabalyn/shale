# Homework templates: what Shale's kind model would need (#707, #706)

Two templates of Overleaf's [homework tag](https://www.overleaf.com/latex/templates/tagged/homework),
read from their template pages (licence, main source, commands; the page's public PDF is
`<template URL>.pdf`). No fixtures: the model cannot express them yet.

## 1. UPenn CS HW Template

- Page: <https://www.overleaf.com/latex/templates/upenn-cs-hw-template/vbwrvfqctqdx>
  (Jake Hart, Sanjeev Khanna and the Penn Algorithms course staffs), licence LPPL 1.3c, main file `sample.tex`.
- The class file (`cisXXX.cls`, one per course) is not on the page and the source zip needs a login; no
  GitHub or CTAN copy was found. So it cannot be fetched by a fixture; only the PDF can be compared.
- Commands: `\HWauthor{name}{email}` (two arguments), `\HWno{1}`, `\HWcourse{CIS XXX}`,
  repeatable `\HWpartner{name}` (one line per partner), `\maketitle`, then per problem `\HWproblem`
  and per part `\HWsubproblem`.

What the kind model needs:

| Need | Why the model lacks it |
|---|---|
| **Heading to command mapping** | `mapping` has `book`, `article`, `beamer`; here `#` or `##` must become `\HWproblem` (no argument, the class numbers it) and `###` `\HWsubproblem`. A `[mapping.commands]` table (`level = "HWproblem"`) with a flag "title as argument or not". |
| **Repeatable fields** | `\HWpartner` once per partner; the note needs a YAML list (`partner: [A, B]`) and a field flag `repeat = true` that writes one command per item. |
| **Multi-value fields** | `\HWauthor{name}{email}`: a field with `command` and an argument list (`args = ["author", "email"]`), or a wrapper `.sty`, as the catalogue does today. |
| **Class per course** | `class = "cisXXX"` is a per-course name; a setting of the set (like `{accent}`) would do. |

## 2. Structured General Purpose Assignment (Ted Pavlic, LaTeXTemplates.com)

- Page: <https://www.overleaf.com/latex/templates/structured-general-purpose-assignment/grcxyrjnbsdh>,
  licence CC BY 4.0, main file `assignment_1.tex`. The same template is on GitHub, for example
  [jdavis/latex-homework-template](https://github.com/jdavis/latex-homework-template) (`homework.tex`);
  there is no class: everything is in the `.tex` file's preamble (`article` with `fancyhdr`, `lastpage`, `extramarks`).
- Metadata is `\newcommand{\hmwkTitle}{…}`, `\hmwkDueDate`, `\hmwkClass`, `\hmwkClassTime`, `\hmwkClassInstructor`,
  `\hmwkAuthorName`: redefinitions of zero-argument variables, not setters, and no `\maketitle`: the title is a
  `\title`/`\author`/`\date` triple built from them and the headers/footers use them.
- Body: `\begin{homeworkProblem}[Name] … \end{homeworkProblem}` per problem (an environment, an optional
  argument), `\begin{homeworkSection}{(a)} … \end{homeworkSection}` per part, `\problemAnswer{…}` framed answers.

What the kind model needs:

| Need | Why the model lacks it |
|---|---|
| **Heading to environment mapping** | A `#` heading (and its text up to the next one) must become `\begin{homeworkProblem}[title] … \end{homeworkProblem}`; `##` becomes `homeworkSection`. The writer closes a section by heading, not by environment. |
| **A "problem" block in Markdown** | Answers are boxed (`\problemAnswer`): a Markdown convention (a callout `> [!answer]`, or a fenced block) must map to a command or environment of the kind. |
| **Preamble-only templates** | The "template" is a file to `\input` or paste, not a class or package: a set would ship `homework.sty` made from its preamble (as the catalogue does for the HsH example). |
| **Variables instead of setters** | `\renewcommand{\hmwkTitle}{…}` is needed; a field option `define = "renew"` (use `\renewcommand` / `\def` instead of `\command{value}`). |
| **Header/footer from the same fields** | Already fine once the variables are set. |

## Common to both

1. A field flag `repeat` (list in front matter, one command per item).
2. A field `args` (several arguments from several keys) or `define = "renew"` for variable-style metadata.
3. Heading levels mapped to commands or environments per kind (`[[headings]] level = 1, command = "…", environment = "…", optional_title = true`).
4. A starter note that carries the problem layout (`## Problem 1`, `### (a)`) with placeholders: the starter generator of #707 must read the heading map to write it.
