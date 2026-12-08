---
features:
  - "Linked notes and the graph"
---
![[graph.png]]

![[graph-drag.webm]]

The right sidebar shows, for the open note: **backlinks** (who links here), **unlinked
mentions** (the note's name in plain text)mentions** (the note's name or one of its aliases in plain text, [[Notes and links]]), **outgoing links**, the **outline** (headings shown formatted and numbered, as in the editor; a click scrolls to the heading, in the editor or the reading view, see [[Notes and links]]) and a **local
graph**. The **vault graph** (ribbon) shows the notes: red dots are missing notes (links
nobody wrote yet) and green ones are drawings. Links in drawings count too ([[Drawings]]).

**A big vault shows its 500 most linked notes.** The line above the graph then says how many are hidden ("500 most linked of 1500 notes · 737 links" in place of "500 notes · 737 links"), and **Show all 1500** draws every note; the same button, now **Show only the 500 most linked**, goes back. The local graph in the side panel has the same limit (your open note always stays, and its direct neighbours come before farther notes) and a small "+N hidden" at its lower left. Show-all is a choice of the graph tab, not a setting.

**Leave a note out of the graph.** A person that every ticket links to ties all tickets together, and the local graph of one ticket then shows them all. Right-click the dot of such a note and choose **Leave out of the graph**: the note and its links are gone from the vault graph and from the local graph, so nothing is reached through it either, and it no longer counts for the 500 most linked. This works for missing notes and drawings too. The open note of a local graph always stays. The line above the graph then has a button **2 left out** (the line wraps in a narrow pane): its menu lists the notes, each with **Bring back**, and **Show all again**. The graph in the side panel has no such line: right-click its empty area for the same list. The list belongs to the vault (it is in `.shale/settings.json`, so git sync takes it to your other computers); renaming or moving the note or its folder in Shale keeps it on the list.

**The graph comes to rest.** The dots move for a few seconds after the graph opens and then stand still (Shale then draws nothing more and uses no processor time for it); dragging a dot warms it up for a moment. Typing in a note, or saving it, does not move the graph; a new link, a new note or a rename moves it only a little, and the dots that were there keep their places.

**The side panels wait for you to pause.** While you type, the outline, the list of links, the counts of the status bar (characters, words, open tasks) and the local graph catch up about 0.3 seconds after your last key, and at most twice a second if you type without stopping; the text, the cursor, scrolling and the highlighted section of the outline never wait. They update at once when you click, open another note or tab, or when anything else changes in the vault. A click on an entry of the outline that was made a moment ago still goes to that heading in the note as it is now; if you renamed or deleted the heading in that moment, nothing moves and the outline shows the note as it is.

The outline also shows **where you are**: the entry of the section in view (the last heading at or above the top of the visible text) is highlighted, in the selection colour with a bar at its left edge, in the editor and in the [[Reading view]], and changes while you scroll. Above the first heading nothing is highlighted. A long outline scrolls by itself to keep that entry in view, but stays where it is while you scroll it yourself. After a click on an entry, that entry stays the highlighted one, also for a short last section that cannot scroll up to the top of the view, until you scroll the note. With several panes side by side, the outline follows the pane you are in.

Try it: this note is linked from [[Start here]], and it links to [[Tasks]], [[Drawings]] and
[[Window layout]]. Open the graph and find it.

Notes and drawings that nothing links to are listed in [[Unlinked notes]].

How to arrange the panels: [[Window layout]].

A Graph tab comes back after a restart with its switches (missing notes, orphans, show all), see [[Tabs]]. The notes left out are kept with the vault, see above.

#userguide #graph
