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
names change; every other byte of the canvas file stays as it was. Settings → Editor → Drawings ("Convert Obsidian
canvases … instead of asking") skips the question. "Dark drawing canvas" is in Appearance.

#userguide #drawings
