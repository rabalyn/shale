---
title: Diagrams
language: en
features:
  - Diagrams (Mermaid)
created: 2026-12-01T17:53:15+01:00
---
A fenced block whose language is `mermaid` is a **diagram**, as in Obsidian: a flowchart, a state diagram, a pie chart, a sequence diagram, a class diagram or an ER diagram written as text. The **reading view** ([[Reading view]]) and the editor's Markdown preview show the picture instead of the block; the text stays the text of the note and nothing is written to the vault when a diagram is drawn. Back to [[Start here]]; the code block itself is described in [[Editor]].

![[diagram-flowchart.webp]]

# What is drawn

| Type | First line | Notes |
|---|---|---|
| Flowchart | `flowchart TD` or `graph LR` (`TD`, `TB`, `LR`, `RL`, `BT`) | node shapes, edge kinds and labels, subgraphs, `classDef`, `class`, `style` and `linkStyle` |
| State diagram | `stateDiagram-v2` | states, transitions with labels, start and end, notes |
| Pie chart | `pie` | a title, slices with their share in per cent and a legend |
| Sequence diagram | `sequenceDiagram` | participants, messages, activations, notes, `alt`, `opt`, `loop` and `par` frames, `autonumber` |
| Class diagram | `classDiagram` | classes with their members, inheritance, composition, dependency, cardinalities |
| ER diagram | `erDiagram` | entities with attributes and keys, the relations with their crow's feet |

Every other kind of Mermaid diagram (Gantt, mind map, timeline, Git graph and the rest) stays its code block for now: the renderer built into Shale does not draw them yet, and a diagram shown as code is better than one drawn wrong. They are wanted later.

Shale draws a diagram with a renderer of its own, not with Mermaid itself, so the picture is close to what Mermaid (in Obsidian or on GitHub) draws but not identical: the layout, the spacing and the line routes can differ a little.

```mermaid
flowchart LR
    Write[Write a note] --> Link{Link it?}
    Link -->|yes| Graph[(Graph)]
    Link -->|no| Keep[Keep it loose]
```

That block is the demo: here in the reading view it is a picture. Press **Show code** under a diagram to see its text, **Show diagram** to go back.

![[diagram-state.webp]]

![[diagram-pie.webp]]

![[diagram-sequence.webp]]

![[diagram-class.webp]]

![[diagram-er.webp]]

# Colours

A diagram uses the colours of the theme you have on ([[Themes]]), light or dark, and is drawn again when you change the theme. The slices of a pie chart have a palette of Shale's own. A block can choose its own with Mermaid's directive on its first line:

```
%%{init: {"theme": "dark", "themeVariables": {"primaryColor": "#ffcc00"}}}%%
```

`theme` is one of `default`, `neutral`, `dark`, `forest` or `base`; the `themeVariables` that Shale reads are `primaryColor`, `primaryTextColor`, `primaryBorderColor`, `lineColor`, `secondaryColor`, `tertiaryColor`, `background`, `noteBkgColor`, `noteTextColor`, the cluster and actor colours and `pie1` to `pie12`. A value that is not a colour is ignored. `classDef`, `class`, `style` and `linkStyle` colour single nodes and edges.

# When a diagram is not drawn

A diagram that Shale cannot draw stays the **code block**, with one line under it that says why. It is never an error and never stops you from reading the note:

- **A syntax error**, or a diagram with nothing in it.
- **Too big.** Flowcharts, state, class and ER diagrams are drawn up to **200 nodes and 120 edges**; a sequence diagram up to 60 participants and 1000 messages; a pie chart up to 200 slices; a block up to 64 KiB of text. Laying out a big graph grows fast, so a diagram over a limit is not tried.
- **Too slow.** The drawing is made by a helper process of Shale's own that is confined like every program Shale starts (it reads only the system and its fonts, writes only its font cache and has no network), and it is stopped after **2 seconds**.
- **A gap of the renderer.** Shale's renderer cannot draw these yet, so a diagram that uses them is shown as code instead of being drawn wrong: the sequence messages `-x`, `--x`, `-)` and `--)`, the invisible link `~~~` of a flowchart and the class annotation `<<interface>>`.

Two differences from Mermaid are not detected, the diagram is still the right diagram: an arrow written `->` in a sequence diagram is drawn like `->>` (with an arrowhead), and an `actor` is drawn as a box like a `participant`. A link (`click`, `href`) of a diagram is never followed and a script in it never runs.

A diagram is close to Mermaid's own drawing, not identical: the layout is Shale's renderer's, and the text is measured with the fonts of your system, so a long label can be a little different on another computer. The font files the renderer measured with are copied to a cache folder of Shale's own, which you can see and clear under Settings → Data → Data usage ([[Data usage and caches]], "Mermaid fonts"); it is made again when needed.

# In the editor

With the **Markdown preview** on ([[Editor]]), the editor draws a diagram in place of its block while the cursor is somewhere else, as it draws a table as a grid; put the cursor in the block (a click on the diagram does it) and you see and edit the code. While a diagram is being drawn, when it cannot be drawn (the line that says why stands in the row of the opening fence) and while its closing fence is not typed yet, you see the code. A diagram in a **list item**, a **callout** or a **quote** is drawn the same way, in the reading view and in the editor; a table cell cannot hold a block, so there is none. The search finds the words of a diagram as the text of the note they are.

# In exports

- **PDF** (the built-in one): a diagram is printed as **vector** drawing and real text, not as a picture, so it stays sharp at any zoom. It is as big as it is on screen, made smaller to fit the width of the text and the height of the page, and it is always in the light colours of the paper, whatever theme you use. Its labels use the font of the PDF.
- **Site** ([[Publishing a vault]]): each diagram is written as an **SVG file** below `media/diagrams/` (its name comes from a hash of the diagram, so it does not change between exports), and the page shows it as an image with the diagram's code as its alt text. It needs no JavaScript, is drawn in the light colours on a white card in a dark page too, and a link of the diagram is never part of the file.
- One export reads at most 256 MiB of diagram pictures; a diagram over that is named in the warnings. A stopped export writes nothing.
- A diagram that cannot be drawn is printed or published as its **code block**, and the export's warnings name the note and say why, as the line under the block does on screen.
- **LaTeX**: a diagram is a **one-page PDF** of vector drawing and text, written next to the `.tex` (`diagram-<hash>.pdf`) and included with `\includegraphics`, as wide as it is on screen and no wider than the text. The labels are part of the picture, never of the TeX.
- **Typst**: a diagram is an **SVG file** that the document shows as an image, as wide as it is on paper and no wider than the text.
- **Word**: a diagram is a **PNG picture** (two pixels for each unit of the diagram, so it stays sharp on a dense screen), on a transparent ground in the light colours, as wide as it is on screen and no wider than the text of the page. Word needs pandoc as before; the picture is made by Shale.
- A **book** or a folder export does the same for each note of it, with any engine.
- A diagram that cannot be drawn is the code block in these too, with the line "Not drawn as a diagram: why." under it.

# draw.io files

With the **draw.io** add-on installed ([[Add-ons]]) a `.drawio`, `.dio` or `.drawio.xml` file opens in a tab of its own, and you can change it there:

To make one, use **New draw.io diagram**: in the file list, in a folder's menu, in the ribbon or in the command palette. **Insert new draw.io diagram here**, in the ⋯ menu of a note, also puts `![[Diagram.drawio]]` at the end of the note. The file is named like a new drawing, and no existing file is replaced.

**Bringing a diagram over from draw.io.** The web editor saves an export as `Name.drawio.xml` or `Name.xml`. Drop the file on Shale, or use Import ([[Import]]): a `.drawio`, `.dio` or `.drawio.xml` file is copied into the media folder as it is, without a note, and opened. A `.xml` file that holds a diagram stays a text file; its tab says so and offers **Open as diagram**, which makes a copy named `Name.drawio` next to it and opens the copy. The `.xml` file itself is not changed.

- **Move** a box by dragging it, **resize** it by dragging one of the four corners of the selected one.
- **Edit text**: double click an item, or select it and press **Edit text**. Ctrl+Enter or a click elsewhere keeps what you typed, Escape drops it. A text with formatting of its own cannot be changed here.
- **Style**: the fill, line and text colours, the line width, the text size, dashed or solid lines.
- **Insert shape**: a rectangle, a rounded rectangle, an ellipse, a rhombus or a text, in the middle of what you see.
- **Connect**: select an item, press **Connect** and click the other one.
- **Delete** (also the Delete key) removes the selected item. **Undo** and **Redo** work as in a drawing.

What the file locks (a cell or a layer) cannot be changed, and a new shape goes to a layer that is shown and not locked. A file that names another encoding than UTF-8 is shown and not changed. A page with a very large amount of text or pictures shows a part of it and says so.

Edits are saved after a short rest, or at once with **Save**. Only what you changed is rewritten; the rest of the file stays as it was. When the file holds something Shale did not write, a copy of it goes into the vault's trash before the first change. When another program changed the file meanwhile, its version stays and yours is written next to it as a conflict copy. When a change cannot be saved, the file stays as it was, and closing the tab or quitting asks first; kept changes are offered again the next time you open the diagram. A text that is not taken (too long, or with characters a diagram cannot hold) stays in its field with the reason: your other changes are saved all the same, and closing asks. Kept changes of a file that was renamed meanwhile are offered for the new file, with the old path named; when the folder of the old file is not there, the offer says so, and the changes stay kept for the old file too.

`.drawio.svg` and `.drawio.png` files are shown, not changed. Links in diagrams are not rewritten when you rename a note: the message of the rename names the diagrams that still point at the old name.
