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
- Double-click a shape, line or arrow to label it (Enter does the same for the selected one); the label of a line or arrow rides along in the middle of it when it moves. Lines and arrows snap to shapes and follow them when shapes move or are resized, also arrows made in Excalidraw or the Obsidian plugin. On a device from a shape set, an end takes the nearest port.
  Hold Shift to keep lines at 45 degree steps.
- **Straight cables:** hold `Shift` while you drag a shape. It goes where its cable runs at 0, 45 or 90 degrees, and a thin line
  with the angle marks that cable. The shape holds there and slides along the straight line until you pull it clearly away; on the
  way a second cable can lock too, so both ends up straight. A pull along the first line frees only the second one. A drag with
  `Shift` on a shape that is not selected takes that shape alone (`Ctrl`+drag, `Cmd` on macOS, adds it to the selection and moves
  all of it); with a selection, the cables that leave it count. Without a cable the move keeps to 45 degree steps. Dragging the
  end of a cable with `Shift` straightens it the same way, and a port under the pointer still wins.
- **Straighten connection** (right-click menu, command palette, or a key you give it in the keymap) does it without dragging: it
  moves the selected shape by the least that makes its cable straight, then slides it along that cable a short way if a second
  cable gets straight there and no other shape is in the way. With one
  cable selected it moves the shape at its arrow end, else the one at its start. It is greyed, and says why, when no cable leaves
  the selection, when neither end of the cable is on a shape, and for an elbow arrow, which has right angles already.
- **Curves and bends** (lines and arrows that are not elbow arrows): a line with round edges is a curve. Select one line or
  arrow and it shows its points, with a small mark in the middle of each piece. Drag a point to move it, or drag a mark to pull
  out a new point. A point you let go on the straight line between its neighbours goes away, and `Shift` keeps a piece at 0, 45
  or 90 degrees. Without the mouse: `.` and `,` pick the next and the previous point, the arrow keys move it (with `Shift` in
  larger steps), `N` adds a point after it, `Delete` removes it and `Esc` lets it go. **Remove bends** (right-click menu,
  command palette, or a key you give it in the keymap) makes the selected cables straight again from end to end. Only the two
  ends of a cable attach to shapes. When a move takes both of those shapes the same way, the bends go along.
- What you select stands out along its own edge, in the accent colour; a group or a device gets one frame around the whole. A selected line or arrow comes to the front while it is selected and the ports it ends at are marked; a selected device shows its cables too, a little weaker. The order in the file does not change.
- **Coloured cables** (the button at the lower left, the right-click menu of the empty board, or the command palette) shows every cable in a colour of its own, so you can follow one through the drawing; cables at neighbouring ports and cables that cross get different colours. It only changes what you see: the file keeps its colours, a colour you set yourself stays, and a PDF export made while it is on has the colours.
- **One hue per kind of wiring** (the arrow beside *Coloured cables*, the same menu or the command palette) gives every cable a shade of the hue of its kind: picture red, picture over twisted pair orange, network green, fibre cyan, audio blue, control violet, USB yellow, power brown, anything else grey. The kind comes from the ports at its ends. A legend at the upper right names the hues in use; it is not exported. The button turns the last way on and off, and a drawing opened later begins with what you chose last. Settings → Drawings has the same choice, and the colour of each kind: one of nine colours by name, or one of your own, picked or typed as `#rrggbb`, with samples of the shades on the light and the dark canvas. Open drawings change at once; their files do not. The page says when two kinds look alike, and *Reset colours* brings the colours of before back.
- **Zoomed far out**, when the texts at the ports would be too small to read, a device from the shape
  library shows its picture and its name large instead. This is only how it looks: the file, what a
  click takes and what an export writes are the same at every zoom. **Signal way tints** (in the
  right-click menu, the command palette and the settings) switches the tints of the devices off on the
  screen; the marks stay, and the file keeps its colours.
- Select several shapes (Ctrl+click or Shift+click, Cmd on macOS, or drag a frame around them; a frame drawn with one of these keys adds to what is selected) and drag a corner of the box
  around them: every shape, line, arrow, scribble and text in it scales from the opposite corner.
  Undo takes the whole resize back in one step. A single line or arrow is changed by its ends.
- **Proportions:** a device from the shape library and a picture keep their width to height when you
  drag a corner; hold `Shift` to resize them freely. Other shapes are free, and keep their proportions
  with `Shift`. With several things selected, one device or picture is enough for all to keep them.
  A device resized freely stays a device: its ports stay round on their edges and its texts are not
  stretched. A device cannot be turned over, and it stops at the size where its smallest text is 4 points.
- **Groups:** select two or more elements and press `Ctrl+G` to group them, `Ctrl+Shift+G` to
  ungroup (`Cmd` on macOS). A click then takes the whole group; a double-click goes into it, one
  level each time, so you can move or edit a single part, and a click outside (or Esc) leaves it.
  A click on a group that is already selected goes one level in as well; dragging it still moves
  the whole group, and the box of the group stays visible, dimmed, around the part you are on.
  Groups made in Excalidraw or in Obsidian are kept. A device from the shape library is one thing:
  a click never goes into it, so click and drag moves all of it; only a double-click goes in.
  A device cannot be taken apart: Ungroup leaves its own group (with only devices selected it is
  off and says why). After a double-click you can select one part of it and change its text or
  look, but not move, resize, delete, erase, copy, group, reorder or arrange that part alone;
  select the whole device for that. A text of a device that you empty keeps its words.
- **Right-click** for a menu: on a selection Cut, Copy, Paste, Duplicate, Delete, Group, Ungroup, Select only this
  one, To front, To back, Style… (the style panel, by keyboard), Edit text, Connect… and, on a shape with a link, Open link; and on a single line or arrow what each of its ends looks
  like, and Update shapes; on the empty board Paste, Select all, Fit to view, Coloured cables, Signal way tints, Update shapes, Undo and Redo. Right-clicking
  something that is not selected selects it first. The menu key and `Shift+F10` open it too. A
  canvas that is only shown offers Fit to view, Coloured cables and Signal way tints.
- **By keyboard**: `Tab` goes through the board, the toolbar, the colour fields, the shape panel and the lines of the
  picker; the control that has the keyboard shows a frame, and `Enter` or `Space` does what a click does (on a shape of
  the panel it puts the shape into the drawing). `Esc` closes a menu and gives the keyboard back.
- **The style panel by keyboard.** With something selected, choose **Style…** in its menu (right click, the menu key
  or `Shift+F10`): the first control of the style panel has the keyboard. `Tab` and `Shift+Tab` go from control to
  control, `Enter` or `Space` chooses, the arrows move a slider, and `Esc` goes back to the drawing with the selection
  as it was (in an open list, `Esc` closes the list first). The line at the bottom names these keys.
- **The ring: going through the drawing by keyboard.** Click the board once, or reach it with `Tab`: now it has
  the keyboard, and a line at its lower edge names the keys that work. An arrow key puts a dashed **ring** with a name
  on the shape you selected last, else on the one in the middle of the view; more arrows go to the nearest shape that
  way. `Tab` and `Shift+Tab` go along the cables from there, then through everything else, so each thing is reached
  (a cable only by `Tab`). The ring alone changes nothing. `Enter` selects what is ringed; `Enter` again goes into a
  device or group, where the ring moves from part to part, or edits a text. `Space` adds the ringed one to the
  selection or takes it out. `Esc` goes back one level each time (the inside of a device, the selection, the ring), and
  without a ring `Tab` moves on to the toolbar and the style panel, also when something is selected with the
  pointer. The menu key opens the menu for what is selected, else for the ringed one.
  With nothing selected `Shift` with an arrow moves the view; `+`, `-` and `F` zoom and fit the drawing. A drawing
  that is only shown has the ring, its menu and these view keys.
- **Moving and resizing by keyboard.** With something selected, the arrows move it by 1 unit of the drawing, with
  `Shift` by 10. `Ctrl` (`Cmd` on macOS) with an arrow resizes it by 1, with `Shift` by 10, from its top left
  corner: right and down larger, left and up smaller. Cables stay attached and follow. What keeps its proportions
  under the pointer keeps them here, and nothing is turned over. A key you hold is one step for undo. A part of a
  device is not moved or resized on its own.
- **Connecting by keyboard.** `C` (**Connect…**, also in the right-click menu and the command palette) on one device or
  shape, selected or ringed, opens a list at the right. For a device you choose its port first, the free ones on top;
  with a port selected, and for a shape without ports, you go straight to the second list: where the cable goes. Ports
  that fit stand first, free ones before used ones; the others are grey, say why, and can still be chosen. Type to
  search by device, port and kind; rows with the same name are numbered from top to bottom, and the one you are on is
  outlined in the drawing. `Enter` makes the arrow, attached at both ends like a drawn one and as one step for undo.
  On a cable `C` asks which end, then for its new place; the other end stays. `Esc` goes one list back; `Esc` in the
  first list or a click beside it closes, and nothing is changed. A list also closes when the drawing changes.
- **New shapes by keyboard.** Choose the rectangle, diamond, ellipse, line, arrow or text tool with its key and press
  `Enter`: one of the standard size goes on free room beside what is selected, else beside the ringed one, else in the
  middle of the view. It is selected, the view goes to it, a text is typed at once, and the tool goes back to *Select*
  unless it is locked. It is one step for undo. Freehand drawing needs the pointer; so does the eraser, but `Delete`
  does what it does.
- **Copy, cut and paste** with `Ctrl+C`, `Ctrl+X` and `Ctrl+V` (`Cmd` on macOS), within a drawing,
  into another one, and from and to Excalidraw, with labels, groups and pictures. A paste lands at
  the pointer and is one undo step; arrows between the copied things stay attached. Cut deletes only
  once the clipboard has the content. Nothing that names your files goes along, and a device keeps
  its label. SVG pictures come along only within the running
  Shale, and pictures cannot yet be pasted into an Obsidian plugin drawing (`.excalidraw.md`).
  Whatever a paste leaves out is named in a message.
- **Bending a cable in Excalidraw.** When you drag a point in the middle of an attached arrow there, Excalidraw may attach
  an end to the shape next to the one it was on. Ports lie close together, so a cable can move to the neighbouring port
  without a message. Look at both ends afterwards, or bend cables in Shale, where the ends stay where they are.
- Text you type into a text box or a label is saved while the box is still open, like every other change, so you do not have to click away first. The box stays open and Esc still closes it; one undo takes the whole text back.
- "Auto arrange" untangles a diagram; "Spread out" and "Pull together" change the spacing.
- Insert a new drawing from the note menu, or embed one with `![[Name.excalidraw]]`.

# Shapes of devices

The button at the end of the tool bar, or **Shapes panel** in the command palette, opens a panel at
the right of the board. It lists the shapes of your shape libraries, which come from add-ons and from
`.shale/shapes` in the vault. Every line has a small picture, the name, a short description, the
ports with their type and direction, and the article number.

The **draw.io** add-on ([[Add-ons]]) brings the libraries Extron, IT, Audio, Lighting and Building. It is not
installed by default, and without it, or a library of your own, the panel is empty and says so. The shapes work in
Excalidraw drawings; you need no draw.io file for them.

- On the board every port says its label and type. Neighbouring ports that are alike get one heading,
  such as **HDMI out**, and only their numbers at the ports.
- Each device has a picture of its kind in its box. A mark at the upper left corner and a quiet tint
  say where it stands in the signal way: a triangle for a source, a diamond for what sits in between,
  a square for a sink, a plus for what supports the others. A device that can be either has neither.
- Click a shape to put it in the middle of the board, or drag it where you want it. One undo takes
  it back.
- Where a shape has several article numbers, choose one in its line.
- The search field takes words of the name, the family, the kind of port (`LAN` for a network port) and the article number.
  The boxes below it limit the list to one library, role or kind of port.
- Above the libraries stand the shapes **on this board**, the ones used last and your favourites.
  The star of a line marks a favourite. Every heading folds, and the box of a library switches it off.
- The arrow of a line opens the device page in your browser.
- Press `I` on the board to search at the pointer. **Enter** puts the shape there and **Esc** closes
  the search, and so does a click beside it. With nothing typed the shape used last comes first. A line
  names the article number that is put in, which is the one you chose in the panel.
- A library of a maker has a line **About these shapes** below its name. It opens the notice on
  trademarks and on where the data comes from: Shale and the library are independent of the maker,
  and the maker's documents apply. The tooltip of a shape names its source.
- A drawing that holds shapes of a maker names the maker and the web address in a line below the
  canvas, also where the library is not installed. A click on an address opens it. **About these
  shapes** at the end of the line (also a command in the command palette) shows the full notices.
  With the keyboard, Tab reaches each address and that link, Enter opens, Esc closes the window.
- An export of a drawing, or of a note or board that shows it, has that line below the drawing as
  text (PDF, LaTeX, website). **Notices of manufacturers** in the export dialog, or beside
  **Publish**, turns it off for this one export; it is on again the next time. On the command
  line, `export pdf`, `export site` and `publish site` take `--no-notices`. A long list goes on
  to further pages.
- A shape placed with an older Shale has no maker written in the drawing. Its maker and address then
  come from its library, on the canvas, in every export and on the command line, also while the
  library's add-on is switched off. If the library is not there or cannot be read, a sentence of its
  own says that the maker of its shapes is not known and names the library's folder. A library that
  names no maker names nobody.
- **Update shapes…** (in the right-click menu, or **Update shapes of a drawing** in the command
  palette) lets the devices that are already in a drawing take over a newer state of their shape,
  for example after a library got new ports. Nothing changes on its own. With devices selected it
  looks at those (a selected port or text counts as its device), else at all of them. A list says for each device what would change; ports that
  are no longer in the shape come first, and they keep their dot, text and cable. What you wrote
  or added yourself stays. The drawing also takes over the manufacturer the library names now. Where that is all, the list says
  what is done to the device's data, for example that only the manufacturer's name and web address are added to it, and that
  nothing you see on the device changes. A device whose library is missing or switched off is named with the
  reason. If an old drawing does not say which library a device is from and two have the shape,
  switch off one of them. The list is used by keys: **Up** and **Down** choose a device, **Space** ticks it, **P**
  leaves out the picture, **N** the new ports, **A** ticks all, **Enter** updates the ticked ones
  and **Esc** closes. A locked device is not ticked at first. One undo takes the whole update back.
  When every device already matches its shape, the menu entry is greyed and says so.
- An Obsidian canvas cannot keep a device. Convert it to a drawing first.

# Links inside drawings

Type `[[` in a label or text for note suggestions, `[[p ` for people and `[!` for the file
picker. The last entry of the `[[` list, "+ Create “name”", makes the note at once (named as in a note, with the date prefix when that setting is on) and the link in the text points at it. A shape with a link gets a small ↗; click it (or right-click the shape and pick **Open link**) to open the
note; Shift+click on the arrow opens a new tab. The linked note lists the drawing under Backlinks, and the graph
shows the connection ([[Graph and backlinks]]). The pictures of an Obsidian drawing
(`.excalidraw.md`) count the same way: rename or move one and the drawing still shows it.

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
