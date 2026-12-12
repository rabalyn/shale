---
features:
  - "Linked notes and the graph"
created: 2026-11-16T18:29:35+01:00
---
![[graph.webp]]

![[graph-drag.webm]]

The right sidebar shows, for the open note: **backlinks** (who links here), **unlinked
mentions** (the note's name in plain text)mentions** (the note's name or one of its aliases in plain text, [[Notes and links]]), **outgoing links**, the **outline** (headings shown formatted and numbered, as in the editor; a click scrolls to the heading, in the editor or the reading view, see [[Notes and links]]) and a **local
graph**. The **vault graph** (ribbon) shows the notes: red dots are missing notes (links
nobody wrote yet) and green ones are drawings. Links in drawings count too ([[Drawings]]).

**A big vault shows its 500 most linked notes** (in the year rings: its 500 newest notes; the most linked ones are in the force layout). The line above the graph then says how many are hidden ("500 most linked of 1500 notes · 737 links" in place of "500 notes · 737 links"), and **Show all 1500** draws every note; the same button, now **Show only the 500 most linked**, goes back. The local graph in the side panel has the same limit (your open note always stays, and its direct neighbours come before farther notes) and a small "+N hidden" at its lower left. Show-all is a choice of the graph tab, not a setting.

**Leave a note out of the graph.** A person that every ticket links to ties all tickets together, and the local graph of one ticket then shows them all. Right-click the dot of such a note and choose **Leave out of the graph**: the note and its links are gone from the vault graph and from the local graph, so nothing is reached through it either, and it no longer counts for the 500 most linked. This works for missing notes and drawings too. The open note of a local graph always stays. The line above the graph then has a button **2 left out** (the line wraps in a narrow pane): its menu lists the notes, each with **Bring back**, and **Show all again**. The graph in the side panel has no such line: right-click its empty area for the same list. The list belongs to the vault (it is in `.shale/settings.json`, so git sync takes it to your other computers); renaming or moving the note or its folder in Shale keeps it on the list.

**Year rings: a second layout.** The menu **Layout** above the graph (in the side panel's graph: right-click its empty area) switches from the notes that push each other apart to **Year rings**: every calendar year is a ring, divided into the twelve months, with January at the top and clockwise, and the newest year is the innermost ring, so where a note lies tells you when it was made. The date is the day written in the note's `created:` property (the day as you wrote it, whatever the time zone), or the `YYMMDD_` at the start of its name; the date a file was copied is no date. Notes without a date, such as contacts, lie in a spiral beside the middle and in no ring. The notes of this guide carry the day they were written in `created:`, so its year rings show them; in a vault where no note has a date, the graph says so. In the graph of the open note the open note itself lies in the middle. A ring is as wide as its fullest month needs; many notes of one month lie side by side in the order of their days. Years without notes have no ring, only a wider gap with a thin line for each of them. The dots do not move, so dragging a dot pans the view; click and hover work as always, and the lines between notes are faint until you point at a dot. The choice belongs to the vault (it is in `.shale/settings.json`), so your other computers draw the same graph.

![[graph-rings.webp]]

**Where a note you point at lies.** When you point at a dot, or when a note is open, its year ring gets a quiet tint of the accent colour, its month a little more, and the year on the ring is written in the accent colour: you see at once when the note was made. In the graph at the side the open note lies in the middle and its year is lit all the same (nothing is lit when that year has no ring in the picture). Notes made by an import (mails, events, web clips, chat notes) are on the day written in their `date:` or `start:`, so a mail from 2019 stays on its ring of 2019 even if you edit it today.

**Filter the graph.** The button **Filter** above the graph (in the side panel's graph: right-click its empty area, then **Filter**) opens a small panel that stays open while you click: one switch for each **year** that occurs in the vault (with how many notes it has), twelve for the **months**, one for the notes **without a date**, and **All** and **None** for years and months. A year or month that is off takes its notes and their links out of the graph, in both layouts; in the rings a year that is off closes its ring, a month that is off stays empty where it is, so a place still always means the same month. Clicking the year written on a ring switches it off. The filter comes before the limit of 500 notes: filter to one year and you see every note of that year.

The panel also lists the **notes with the most links** (10 by default, you can change the number) with their number of links and a tick box each. That is where the colleague or customer every ticket links to is found: untick the note and it, and its links, are gone from the graph (it is the list of the notes left out, and the button **N left out** brings it back as well); it stays in the list, unticked, so you can tick it again there.

In the year rings, **Limit the links of a busy note** keeps the picture readable: a note with more than 20 links draws only its 10 newest ones (the newest by the date of the note at the other end), both numbers are yours and the limit can be switched off. The line above the graph says how many links are hidden (“41 notes · 214 links, 180 hidden”). Point at a note to see all its links; the open note of the graph in the side panel always shows all of them. All of this is kept with the vault, see [[Settings reference]].

![[graph-rings-filter.webp]]

**Weeks and days, and a month to look at.** Zoom into the year rings (the wheel, or a pinch) and a month that has grown wide enough is divided into its calendar weeks, each with its number (“W7”, KW in German), and further in into its days, each with its number. The lines and numbers fade in as the month widens on the screen, so the picture never fills up with writing that cannot be read; the side panel's small graph follows the same rule by itself. Weeks start on Monday and are numbered as ISO 8601 says (week 1 holds the first Thursday of the year); if you set **Weeks start on Monday** off in Settings → Calendar, they start on Sunday and week 1 is the week that holds 1 January. A week that spans two months is cut at the month border, because the month is the unit of a ring, and each part keeps its week's number; a part too narrow for a number stays without one.

A click on a part of a ring that is a month (also one with no note in it) shows **only that month of that year** and zooms to it, so you see its weeks at once. The button above the graph then reads **Filter: March 2025** (the side panel's graph writes “filter: March 2025” at its lower left). Press **Esc** while the pointer is over the graph, click the empty middle or the space outside the rings, or use **Show all months** in the Filter panel to see everything again. A click on a week or a day does nothing yet. The month is kept in the vault's `graph_filter` like the other switches ([[Settings reference]]).

**Follow the open note.** The graph tab has a **pin** button in its line (hover it: “Follow the open note”). Switched on, the graph moves to a note when you open it, in any pane, and puts it in the middle, where it is lit as usual (in the year rings its ring and month); it does not change the filter or the zoom, moves once and then rests. Switched off, which is how it starts, the graph stays as you left it while you browse your notes, so you can keep a view. A note that the graph does not show (left out, filtered away) moves nothing. **Show all** next to it fits everything in the view again and clears the month of a click on a ring; the switches of the filter stay. The pin is kept with the vault (`graph_follow`, [[Settings reference]]). The small graph in the side panel is built round the open note anyway and has no pin.

**Several graph views.** The graph is not one picture any more: every graph tab is a *graph view* with its own layout, filter and follow pin, and the side panel's graph is a view of its own (named “Side panel”). The button **View: <name>** above the graph holds the name (type another one: it is the title of the tab), **New graph view** (also in the command palette) and **Save now**. Closing a tab does not delete the view: it stays saved and is listed under **Open**.

**Sync, pull and push.** The menu **Sync** (in the side panel's graph: right-click its empty area, then **Sync**) lists the other open graph views by name. **Pull** takes that view's filter and layout into this one, **Push** sends this one's to it. The zoom, the position, the pin and the list of notes left out are not copied. The numbers of the filter (how many of the most linked notes, the limit on the links) are the vault's and the same in every view ([[Settings reference]]).

**Saved views and their history.** Each view is saved in the vault, in `.shale/graphs/`, so it comes along when the vault syncs. It is saved a moment after you change something, and at once with **Ctrl+S** (Cmd+S) while its tab is the open one. The menu **Open** lists the saved views, each with **Forget**, which deletes its saved file; its **History** submenu lists the last 20 versions of the view you are in with the time of each, and a click on one takes it back.

**The graph comes to rest.** The dots move for a few seconds after the graph opens and then stand still (Shale then draws nothing more and uses no processor time for it); dragging a dot warms it up for a moment. Typing in a note, or saving it, does not move the graph; a new link, a new note or a rename moves it only a little, and the dots that were there keep their places.

**The side panels wait for you to pause.** While you type, the outline, the list of links, the counts of the status bar (characters, words, open tasks) and the local graph catch up about 0.3 seconds after your last key, and at most twice a second if you type without stopping; the text, the cursor, scrolling and the highlighted section of the outline never wait. They update at once when you click, open another note or tab, or when anything else changes in the vault. A click on an entry of the outline that was made a moment ago still goes to that heading in the note as it is now; if you renamed or deleted the heading in that moment, nothing moves and the outline shows the note as it is.

The outline also shows **where you are**: the entry of the section in view (the last heading at or above the top of the visible text) is highlighted, in the selection colour with a bar at its left edge, in the editor and in the [[Reading view]], and changes while you scroll. Above the first heading nothing is highlighted. A long outline scrolls by itself to keep that entry in view, but stays where it is while you scroll it yourself. After a click on an entry, that entry stays the highlighted one, also for a short last section that cannot scroll up to the top of the view, until you scroll the note. With several panes side by side, the outline follows the pane you are in.

Try it: this note is linked from [[Start here]], and it links to [[Tasks]], [[Drawings]] and
[[Window layout]]. Open the graph and find it.

Notes and drawings that nothing links to are listed in [[Unlinked notes]].

How to arrange the panels: [[Window layout]].

A Graph tab comes back after a restart with its switches (missing notes, orphans, show all), see [[Tabs]]. The notes left out are kept with the vault, see above.

#userguide #graph
