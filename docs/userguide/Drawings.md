---
features:
  - "Drawings"
created: 2026-11-16T18:29:35+01:00
---
![[drawing.webp]]

Hand-drawn style sketches, saved as standard `.excalidraw` files. The drawing on
[[Start here]] is one: [[How notes connect.excalidraw]].

# Draw

- Tools on keys 1 to 0: hand, select, rectangle, diamond, ellipse, arrow, line, pen, text,
  eraser.
- The style panel sets stroke and fill colours, fill style, stroke width, outline pattern,
  sloppiness, corners, label font, size, colour, background and alignment, opacity, and the
  order of shapes.
- Double-click a shape, line or arrow to label it (Enter does the same for the selected one); the label of a line or arrow rides along in the middle of it when it moves. Lines and arrows snap to shapes and follow them when shapes move.
  Hold Shift to keep lines at 45 degree steps.
- Select several shapes (Shift+click, or drag a frame around them) and drag a corner of the box
  around them: every shape, line, arrow, scribble and text in it scales from the opposite corner.
  Undo takes the whole resize back in one step. A single line or arrow is changed by its ends.
- **Groups:** select two or more elements and press `Ctrl+G` to group them, `Ctrl+Shift+G` to
  ungroup (`Cmd` on macOS). A click then takes the whole group; a double-click goes into it, one
  level each time, so you can move or edit a single part, and a click outside (or Esc) leaves it.
  Groups made in Excalidraw or in Obsidian are kept.
- Text you type into a text box or a label is saved while the box is still open, like every other change, so you do not have to click away first. The box stays open and Esc still closes it; one undo takes the whole text back.
- "Auto arrange" untangles a diagram; "Spread out" and "Pull together" change the spacing.
- Insert a new drawing from the note menu, or embed one with `![[Name.excalidraw]]`.

# Links inside drawings

Type `[[` in a label or text for note suggestions, `[[p ` for people and `[!` for the file
picker. The last entry of the `[[` list, "+ Create “name”", makes the note at once (named as in a note, with the date prefix when that setting is on) and the link in the text points at it. A shape with a link gets a small ↗; click it (or Ctrl+click the shape) to open the
note, Shift for a new tab. The linked note lists the drawing under Backlinks, and the graph
shows the connection ([[Graph and backlinks]]).

# Obsidian files

- Drawings of the Obsidian Excalidraw plugin (`.excalidraw.md`) open in the drawing editor and
  are saved in the plugin's own format, so Obsidian keeps reading them.
- Pictures inside drawings show up, also in embedded drawings and in PDF export. A picture of an Obsidian drawing (`.excalidraw.md`) may live outside the vault; **Copy outside media into the vault** in the drawing's ⋯ menu copies it into the media folder and points the drawing at the copy, leaving the rest of the file as it was.

## Obsidian canvases

![[canvas.webp]]

`.canvas` files open in the drawing view with cards, groups, file and web cards and labelled
arrows. A file card that names a note shows the note's **title and its first lines** (the section,
when the card names a heading), and a card that names a picture shows the **picture**; a click on a
card follows its link. Cards are drawn in the order of the file, the first one lowest. Opening one asks
whether to convert it:

![[canvas-convert.webp]]

**Convert** makes an editable `Name.excalidraw.md` next to it; **Open read-only** just shows
it. Shale never edits a canvas, with one exception: when you rename or move a note that a
canvas links to (and "update links" is on), the canvas's file cards and the `[[links]]` in its text
cards and in the labels of its groups and arrows follow, as in Obsidian, and the message counts the canvas among the files with new links. Only those
names change; every other byte of the canvas file stays as it was. Settings → **Drawings** ("Convert Obsidian
canvases … instead of asking") skips the question. "Dark drawing canvas" is on the same page, which
the page **Excalidraw** below Settings → Add-ons leads to as well.

## Diagrams of an add-on (view only)

An add-on can bring a **file format** of diagrams to Shale (say, the add-on of another drawing program). Its files open in
their own tab: the pages as tabs (or a menu when there are many), zoom with the buttons or **+**, **-** and **0**, **Page up**
and **Page down** for the page before and after, **Layers** to show or hide a layer in this tab (the file does not change),
and the notes of the add-on about what it could not show (those about the file, and, apart, those about the page you are on). **Open in …** opens the file in the program the add-on names, and
**Reload** reads it again; Shale also reads it again by itself when it changes on disk, and keeps the page, the zoom and the
layers you chose. Hover shows a shape's tooltip and link, a click follows the link (a page of the diagram, a web or mail
address, a note of the vault).

This tab is **view only**: Shale never writes, renames or deletes the file of a diagram from it. Without the add-on (or
with it switched off) a file of such a format shows a note with the button that fits, and a picture such as `Name.format.png`
stays a picture. The page is drawn by Shale itself; the add-on only reads the file.

### In notes and in exports

Write `![[Plan.drawio]]` in a note to show the **first page** of a diagram, or `![[Plan.drawio#Page name]]` for the first page
with that name; a page that is not there is said in words in its place. The size works as it does for a picture: `![[Plan.drawio|400]]`
(a width) or `![[Plan.drawio|400x300]]`. In the editor and in the reading view a click on the diagram opens its tab at that page,
and so does a link `[[Plan.drawio#Page name]]`. A file such as `Plan.drawio.png` goes the same way while the add-on is on (the
longest ending decides), and is the picture it is while it is off. The pages are read by the add-on once for each version of the file
(Shale keeps what it read in memory, never in your vault, and reads the file again when it changes), and a note with many diagrams only holds a bounded number of them at once,
so a long note stays quick.

The **PDF** export, the **LaTeX** export and the **site** export show the diagram as well: as a picture in the PDF, as a PNG next to the
`.tex`, and as an SVG file on the site (a link in a shape that is a plain web address stays a link). If a diagram cannot be had, the export
says so in its report ("The diagram … is not in the export: …") and goes on. The other exports do not show drawings and do not show diagrams
either. None of this writes, moves or deletes the file of the diagram.
**The links and texts of a diagram count.** A `[[note]]` in a text of a diagram, or a link on a shape that names a note or a
file of your vault, shows up like a link in a drawing: the note lists the diagram under its backlinks (with the text of the shape
and the name of its page), the graph draws the line (a note that does not exist yet as a red dot), the **Outgoing** panel of an
open diagram lists its links, and the search finds a diagram by the words in it; clicking such a result, or the line under the backlinks, opens the diagram **at the page** the words are on. The first time, Shale asks the add-on for them
in the background, a few files at a time, and keeps the answer in its own cache folder (never in your vault), so the next start
asks again only for what changed. If you switch the add-on off, its diagrams leave these lists. Shale **does not change a
diagram**: when you rename or move a note, the links inside diagrams are not updated, and the message after the rename names the
diagrams that still point to the old name.

(Screenshot: not made yet.)

#userguide #drawings
