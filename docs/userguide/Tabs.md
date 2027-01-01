---
features:
  - "Tabs"
  - "Panes side by side"
created: 2026-11-16T18:29:35+01:00
---
![[tab-pinned-menu.webp]]

- Drag a tab left or right to reorder it; a marker shows where it will land. A click without
  moving just selects the tab; the ✕ or a middle click closes it.
- Right-click a tab and choose **Pin tab** (or **Unpin tab**): pinned tabs move to the far
  left, show a small pin and keep their order. A pinned tab is never replaced: whatever you open while it is the open tab
  (an import, a link, a search result, the quick switcher, a file in the tree, back and forward) opens in a
  new tab, and the pinned tab keeps its note; Back in that new tab returns to the pinned tab. A pinned Chat tab is the exception for rooms: it pins the chat, so another room (from its list, the Chat pane of the sidebar, a notification or a search hit, and Back and Forward between rooms) is shown inside it. Pinned tabs can still be closed.
- Without the mouse: the menu key (Menu or Shift+F10) on the tab with the keyboard opens the same menu as a right click, and the command palette has **Pin or unpin tab**, **Move tab left** and **Move tab right** for the open tab. These have no keys of their own until you set them (see [[Keyboard shortcuts]]).
- Ctrl+PageUp / Ctrl+PageDown switch to the previous / next tab of the focused pane, in the order of the tab bar (pinned tabs first), after the last comes the first (on macOS Cmd+Opt+← / Cmd+Opt+→ only, because Cmd+Opt+H would hide the other apps and Cmd+Tab is the system's; Ctrl+Tab is the alternate view, see [[Keyboard shortcuts]]). **Ctrl+Shift+T** opens the tab you closed last in this pane again, at its place (up to 20 closed tabs are remembered until you quit).
- Right-click a tab and choose **Open in split right**, or press Ctrl+\, to open it in a new
  **pane** to the right: the middle area can hold any number of panes side by side, each with its
  own tab bar, tabs and back / forward history.
- The pane with the focus has an accent line under its tab bar. Click into a pane, or press
  F6 / Shift+F6 to move the focus. Opening a note or link, the quick switcher, new
  notes, closing tabs, previous / next tab, back / forward and the reading view all act on the
  focused pane; renaming or moving a file updates the tabs of every pane.
- Keys that change, send or delete something act only in the pane with the focus: with mail, a post or a
  drawing open in another pane, click into it first.
- Ctrl+1 to Ctrl+9 put the keyboard in the first to ninth pane in screen order (a number without a pane does nothing), Ctrl+0 in the
  left sidebar (the file list). With Vim-style editing, **Space w h** and **Space w l** walk one place to the left / right, like vim's window moves:
  from a pane into the pane on its left and from the first pane into the left sidebar, from the sidebar into the first pane and on
  to the right; **Space w j** / **Space w k** go to the next / previous pane. The keyboard lands in the editor of the pane's open note.
- The right sidebar is reached with the command palette's **Keyboard into the right sidebar** (no key of its own until you set one); Ctrl+1 leads back. On the tag list Ctrl+0 puts the keyboard on the first tag; ↑ / ↓ move, Enter searches for it.
- By keyboard: the actions **Pane wider / narrower**, **Left sidebar wider / narrower** and **Right sidebar wider / narrower** (no keys of their own until you set them).
- Drag the border between two panes to change their widths (a pane is never narrower than 240
  points). Closing the last tab of a pane, or Ctrl+Shift+W (macOS: Cmd+Shift+W), closes the pane; the last pane stays.
  After closing a tab or a pane the keyboard goes into the editor of the open note of the focused
  pane, so no key is lost.
- The panes and the order of all open tabs (notes, drawings, Feeds, Mail, Calendar, Tasks, Graph, Unlinked notes and Settings-file tabs; an empty tab is not kept) and which are pinned, the open tab of each pane, the focused pane and the widths come back at
  the next start (they are kept in `.shale/state.json`, see [[Vault settings]]).
- Each note also comes back as you left it: the cursor or selection, how far it was scrolled and whether it was in the
  reading view, in every pane and also for tabs that were not the open one (they get their place when
  you switch to them). A Mail tab comes back on the folder and the message you had open (the default folder if it is gone), a Calendar tab on the mode and the day you looked at, a Tasks tab with its filter, a Graph tab with its switches and an Unlinked notes tab with its switch and sort. Nothing is asked when they come back: the mail view opens the way it does when you open it yourself. If the note got shorter in the meantime, the cursor goes to its end. Shale writes this every few
  seconds while you work and when it closes, so even a crash loses at most a few seconds.

Back to [[Start here]]; Feeds tabs are in [[Feeds]].

#userguide #tabs
