---
created: 2026-11-26T00:29:03+01:00
---
The **formula builder** is a dialog for writing and changing formulas without typing every command. It shows the formula as you build it, offers the symbols and structures Shale can typeset, and writes the result into the note as TeX between dollar signs or as a picture file. Back to [[Start here]]; how formulas are typeset is in [[Editor]].

![[formula-builder.webp]]

# Opening the builder

The button **Σ Formula…** of the thesis bar (see [[Editor]], "The thesis bar") opens it. It works on the note, or on the table cell you are editing, as the other buttons of the bar do. The action is `note.formula`; it has no key at first, so bind one in Settings → Keybindings (scope Note view, see [[Keyboard shortcuts]]) if you want it on the keyboard.

What the dialog starts with depends on where the cursor was:

- **In a formula** (`$…$`, `$$…$$` or a ```` ```math ```` block): its TeX is in the field and the toggle is as that formula was, inline or display.
- **On the embed of a formula SVG** (`![[…svg]]`, see below): the TeX stored in that file is in the field, and the toggle is as it was made.
- **Anywhere else**: the field is empty, or holds the text you had selected, and the toggle says inline.

Esc and **Cancel** close it and change nothing. While it is open the keys of the note do not act.

# The field, the preview and the toggle

The **TeX** field holds the formula. Below it, a large **preview** shows it as the editor and the PDF will show it: it is the same typesetting, not a second one. When Shale cannot typeset the formula, the preview names the reason ("the command \foo is not supported", braces that do not match) while you type, as the editor does when you point at a formula it cannot set.

**Inline** and **Display** choose how it is written: inline sits in the line of text (`$…$`), display stands on lines of its own (`$$…$$`). Display formulas are set larger, with the limits of sums and integrals above and below.

# Symbols and structures

The **Symbols** tabs hold Relations, Operators (with the big operators and the named functions such as `\sin` and `\lim`), Arrows, Greek and Other. Each tile is drawn by Shale's own typesetter, so only what Shale can render is offered; point at a tile to see its command. A click inserts the command at the cursor of the field, or in place of the selected text.

The **Structures** put a whole shape into the field: fraction, square root and root with an index, subscript and superscript, sum, integral, limit, round, square and curly brackets and bars (`\left…\right`), the matrices `matrix`, `pmatrix` and `bmatrix`, `cases`, accents (hat, bar, vector, dot, tilde, overline), `\text` and the alphabets `\mathbb`, `\mathbf` and `\mathcal`. Each tile shows its shape with a sample in it (a double-struck R for `\mathbb`, an x with a hat for the hat), so the alphabets and the accents can be told apart; a click inserts the shape with its placeholders.

**What formulas can say.** Shale typesets the TeX that Obsidian notes use (MathJax's amsmath and amssymb): besides fractions, roots, scripts, matrices and the Greek and symbol commands, it draws `\mathfrak`, `\mathsf`, `\mathtt`, `\boldsymbol`, `\displaystyle`, `\big`…`\Bigg` and `\middle`, `\overbrace` and `\underbrace` with their labels, `\widehat`, `\xrightarrow[under]{over}`, `\overset`, `\substack`, `\not\in`, `\pmod`, `\hspace`, `\boxed`, the environments `array`, `Bmatrix`, `Vmatrix`, `smallmatrix` and `align`, and many more symbols. `\color` is read but the text colour stays, and the columns of an `array` are all centred. A formula with something Shale does not draw (`\cancel`, `\mathop`, `\newcommand`, `\ce`) is shown as code, with the reason on hover. The full list is in `docs/math-support.md` of the Shale repository.

A structure leaves a **placeholder** (□) at each place that is still to fill. Selected text goes into the first one. After the insert the first placeholder is selected, so typing fills it; **Tab** selects the next placeholder and **Shift+Tab** the previous one. When none is left in that direction Tab moves the focus out of the field as it does in any dialog.

A formula with a placeholder left in it is a formula Shale cannot render: the preview shows its shape with boxes and says a placeholder is still to be filled. Fill them or delete them.

# Insert as LaTeX or as SVG

- **Insert as LaTeX** writes `$…$`, or `$$…$$` on lines of its own for display math, in place of the formula the dialog was opened on (a selection is replaced too). It is always allowed. When Shale cannot render the formula, a line says so: the formula is still written, and the LaTeX export may handle commands the editor does not know. In a table cell the formula goes into the cell, on one line.
- **Insert as SVG** writes the formula as a picture file (see below) and puts its embed `![[…svg]]` into the note: in the line of text for inline math, on a line of its own for display math. It is **only offered when Shale can render the formula**, because the picture is made by Shale's typesetter; a placeholder, an unknown command or a `$` in the TeX switch it off.

The primary button (the highlighted one, also **Ctrl+Enter**) is Insert as LaTeX, except when the dialog was opened on a formula SVG: then it is Insert as SVG. Each insert is **one undo step** of the note. The picture file is written first; when that fails (a read-only folder, a full disk) the dialog stays open with the reason and neither the note nor any file has changed.

# Formula SVGs

A formula SVG is a picture of a formula that any program can show (a slide, a web page, a drawing program), and that **holds its TeX inside the file**, so Shale can open it in the builder again. The file lives in the media folder and is named after the note it was made in and a number: `z_media/2026/11/261126_Thesis formula 1.svg`. A long note name is cut, never the ` formula 1.svg` at its end. When you **rename or move the note** (a folder too), its formula SVGs follow it: each file is renamed after the new note name, with the date and the number kept where that name is free, every link to it is updated, and the note named inside the file is the new one. A file you renamed yourself keeps its name (it still follows in what is stored inside it), and with the setting "Update links in other notes when renaming" off the names stay so that no embed breaks. An SVG that Shale did not make, or a formula SVG of another note, is never touched.

Shale shows the TeX and not the picture: the editor's preview, the [[Reading view]], table cells and the outline typeset what is stored in the file, in the colour of the theme. The picture is for the programs outside Shale (and has a light ink in a dark colour scheme). The exports use the TeX as math: see [[PDF]], [[Import]] and [[Publishing a vault]].

**A formula as a figure**: give the embed a figure label, `![[… formula 1.svg|Caption]]{#fig:formula}`, and the exports print it as a numbered figure with its caption ("Figure 3: Caption"). It is in the list of figures with its page, and `@fig:formula` finds it. Without a label it stays plain display math.

**Changing one**: put the cursor on its embed and open the builder. Insert as SVG **rewrites that file in place**, under the same name, so every note that embeds it shows the new formula; no second embed is written. Insert as LaTeX there replaces the embed with `$…$` and leaves the file. If another program changed the picture, or it was deleted, while the builder was open, nothing is written: the formula you typed stays in the dialog and the message says to copy it, close the window and open the picture again.

An SVG that Shale did not make (a drawing, a logo, a formula from another program) is an ordinary image: the builder does not open it and nothing in this note applies to it.

# Used in

Rewriting a formula SVG changes it in every note that embeds it, so when the builder is on one, a line at its top says where it is used: **3 uses in 2 notes** (every embed counts, also several in one note), or **Not used yet**. The line is a button. Click it and the **peek** (the same floating frame that opens on a card of a board, with an editor in it, see [[Boards]]) opens over the dialog on the note of the first use, scrolled to the embed with the embed selected.

The peek has **Previous** and **Next** buttons and says which use it shows: **Use 2 of 5**. They go through all uses in the order of the notes and, in a note, of the text, and wrap around at the ends. You can edit the note in the peek as in a tab. **Esc** closes the peek and leaves the builder as it was, with the TeX you typed; closing the builder closes the peek too. The line counts again when the peek closes.

# The right-click menu

A right click on a formula opens a small menu: in the editor's preview, in the [[Reading view]], in table cells (also in a cell you are editing, where the formula is the one under the pointer in the cell's text) and in the outline panel (on a formula drawn in a heading), on a `$…$`, a `$$…$$` and the embed of a formula SVG. A right click anywhere else in the text opens nothing new, and a left click on a heading in the outline still jumps to it.

- **Copy as text** puts the TeX with its dollar signs on the clipboard: `$x^2$` or `$$x^2$$`. For a formula SVG the signs follow its display setting (inline or display) as it was made.
- **Copy as image** puts a picture of the formula on the clipboard, four times the size of a formula SVG, in black ink, to paste into a slide or a drawing. When Shale is in a dark theme the picture has a white background, so the ink stays readable; in a light theme the background is transparent. For a formula Shale cannot typeset the item is greyed out, and pointing at it says why.
- **Edit formula…** opens the builder on that formula, as if the cursor were in it (see "Opening the builder"). From the reading view the note goes to its editor first, where the change shows. In a cell you are editing the builder writes into the cell; from the outline it opens on the formula in its heading.

The menu closes with a click elsewhere or Esc.

# Finding a formula in the search

The search over everything (see [[Search and pickers]]) finds a formula SVG by the TeX inside it: type `\alpha` or `x^2` and the file is listed under Notes, with its TeX (the found text marked) and "formula", the file name and "in 2 notes" or "not in a note". Under it come the notes that embed the file, each with the line of the embed. A click on the file opens it in the formula builder (Insert as SVG there rewrites the file, see "Formula SVGs"), a click on a note opens the note at the embed. A formula file that no note embeds is found too, and the count buttons of the search count these rows with the notes. A file that is not a formula SVG is not searched inside. A formula you change or add with the builder is found at once.

#userguide #editor #math
