---
features:
  - "Keyboard"
  - "Keymap: every shortcut on the keyboard"
created: 2026-11-16T18:29:35+01:00
---
Back to [[Start here]]. Editing keys are in [[Editor]], the settings window is in [[Settings reference]]. The [[Glossary]] lists every feature with its keys and the section of Settings → Keybindings that holds them.

![[keybindings.webp]]

To find an action, press **Ctrl+F** (or **/**) on the Keybindings tab and type part of its name or of
its keys, such as `reading`, `ctrl+p` or `F6`; the list keeps the actions that fit, hides the
groups with none, and says "No action matches" when nothing does. **Esc** clears the field. Change, Add, Clear and Reset
work on the rows shown, **Reset all** puts every action back, also those the filter hides. The
search at the top of Settings finds an action too and pulses its row, see [[Settings reference]].

![[keybindings-filter.webp]]

# Typing fast

Keys act in the order you press them. What you type right after a key that opens a field or a list
(such as `Space f f`, the quick switcher or `/`) goes into that field, also before it is on the screen.

# Where the keyboard is

**Tab** and **Shift+Tab** walk over the buttons, rows and fields; the one with the keyboard has a frame around it, and **Enter**
or **Space** does what a click would do. A click with the mouse leaves no frame.

A drop-down list opens the same way. **Tab** goes to its entries, **Enter** or **Space** takes one and closes the list, **Esc**
closes it without a change; in both cases the keyboard is back on the list's box.

The **Menu** key or **Shift+F10** opens the menu a right click would open, for the row or button that has the keyboard (in the
file list: the row the cursor is on). **↑** / **↓** move, **Enter** chooses, **Esc** closes the menu and leaves you where you
were. It works on folders and files, board cards, chat rooms, sidebar icons, calendar events, the vaults of the vault menu,
add-on trees, the versions of a note and mail.

# The keyboard

The **Keymap** tab shows the same keys on a drawn keyboard: open it with the keyboard icon of the ribbon (after Feeds) or with
**Ctrl+Shift+Y** (Cmd+Shift+Y on a Mac), or in Settings → Keybindings with the **Keyboard** switch above the list. Pick a
system (Linux, Windows or macOS, yours first), an ANSI or an ISO keyboard and a layer: none, Shift, Ctrl (Cmd), Alt (Option),
Ctrl+Shift, Alt+Shift, Ctrl+Alt, or click the modifier keys of the drawing, or hold them to look at their layer for a moment.
The chips on a key are coloured by the kind of action; **a hatched red key is one the system keeps**
for itself, a chip with an outline is a key you changed, a paler chip is a fixed key (text editing, vim, drawing), `»` is the
first key of a sequence such as `Space f f`. The legend switches a kind of action off, the **Where** buttons a place.
A key with one action gives its name two lines; with two, each has one, in a slightly smaller letter where that makes it fit. A
name that still does not fit ends in `…`: rest the pointer on the key to read the whole names.
Click a key to see all its actions on every layer, and **Change** to go to the row of an action in the list.

![[keymap-linux-ctrl.webp]]

# The keyboard layout

The shortcuts are bound to the letter or sign a key types, so the picture has to know your keyboard layout: the row **Layout**
above the keyboard (in the Keymap tab and in Settings → Keybindings → Keyboard) chooses US QWERTY, UK, German QWERTZ (also Swiss
German), French AZERTY, Spanish, Italian, Nordic (Swedish, Finnish, Norwegian, Danish) or US International, and the keyboard
changes to the shape those keyboards usually have (ISO, with the tall Enter and the key left of Z, or ANSI). It is a global
setting, saved only when it differs from your default: Shale starts with the layout of your system where it can read it
(on Windows the first keyboard layout of your user, on macOS the current input source, on Linux the KDE or GNOME setting or the X11 or console setting), otherwise with the layout of your language, otherwise US.
While Shale runs it follows the layout you switch to with the keys, where your system can tell it: on Windows and macOS always, on GNOME the one you used last; on KDE, Sway, Hyprland and other Linux desktops the layout of your settings stays until you choose another in the row **Layout**, which also stops the following.

Where a default shortcut sits on a key your layout types only with AltGr (a bracket or the backslash on a German, French, Spanish, Italian or Nordic keyboard), Shale uses another default there: Split right is **Ctrl+F6**, the next attachment of a mail is **N**, fold and unfold are **Ctrl+F8** and **Ctrl+F11**, and on a Mac Back and Forward are **Ctrl+Alt+Z** and **Ctrl+Alt+X**. A key you set yourself is never changed; choosing another layout in the Layout row changes these defaults with it.

With the system set to macOS, the German, French and UK keyboards are the Mac layouts: on a German Mac `[` is Option+5, on a French Mac it is Option+Shift+(, and the key panel says so (`⇧ Option` on the key). The other layouts use the PC table on a Mac.

Every action is on the key that types its letter or sign. On a German keyboard **Ctrl+Z** is on the key labelled Z (the key of Y
on a US keyboard), on a French one **Ctrl+A** is on the key labelled A, which is the key of Q on a US keyboard.
Where a layout does not type a sign with the key alone, the key has a **mark** in its corner and its panel has a line that says how to reach it:
**⇧** needs Shift (the digits of a French keyboard: Alt+1 is Alt+Shift+&), **AltGr** needs AltGr (Option on a Mac; `[` is AltGr+8 on a German keyboard),
**dead** is a dead key (press it, then Space). A red **✕ AltGr** means the shortcut can not be typed at all on Windows, where AltGr is
Ctrl+Alt: Ctrl+[ (Back) on a German keyboard is one of them, so choose another key for it in Settings → Keybindings.

![[keymap-layout-de-iso.webp|German QWERTZ, Ctrl layer|900]]

![[keymap-layout-fr-iso.webp|French AZERTY, Ctrl layer|900]]

![[keymap-layout-us-ansi.webp|US QWERTY, Ctrl layer|900]]

# The keyboard, layer by layer

Each system has its own keys (see below), so here is the keyboard for each of the three, one picture per layer of modifiers. Use the buttons, the dots or **← and →** under the pointer to go from layer to layer (see [[Reading view]]).

> [!carousel] Keyboard layers: Linux
> ![[keymap-linux-none.webp|No modifier|900]]
> ![[keymap-linux-shift.webp|Shift|900]]
> ![[keymap-linux-ctrl.webp|Ctrl|900]]
> ![[keymap-linux-alt.webp|Alt|900]]
> ![[keymap-linux-ctrl-shift.webp|Ctrl+Shift|900]]
> ![[keymap-linux-alt-shift.webp|Alt+Shift|900]]

> [!carousel] Keyboard layers: Windows
> ![[keymap-windows-none.webp|No modifier|900]]
> ![[keymap-windows-shift.webp|Shift|900]]
> ![[keymap-windows-ctrl.webp|Ctrl|900]]
> ![[keymap-windows-alt.webp|Alt|900]]
> ![[keymap-windows-ctrl-shift.webp|Ctrl+Shift|900]]
> ![[keymap-windows-alt-shift.webp|Alt+Shift|900]]

> [!carousel] Keyboard layers: macOS
> ![[keymap-macos-none.webp|No modifier|900]]
> ![[keymap-macos-shift.webp|Shift|900]]
> ![[keymap-macos-cmd.webp|Cmd|900]]
> ![[keymap-macos-option.webp|Option|900]]
> ![[keymap-macos-cmd-shift.webp|Cmd+Shift|900]]
> ![[keymap-macos-option-shift.webp|Option+Shift|900]]

The same keyboard as a web page (with the same choice of layout, which starts with the layout of your browser's language), where you can hold the modifiers on your own keyboard and paste your own `[keybindings]` to see your keys, is at https://rabalyn.github.io/shale/ and comes as one file, `shale-keymap-<version>.html`, with every release; the pictures are also in `docs/KEYMAP.md` of the source.

Ctrl is Cmd on macOS. No default key is one that the system reserves (the app menu's Cmd+H, Cmd+Tab, AltGr on Windows, the workspace keys of the Linux desktops), so macOS has other keys for some actions, named in the rows below; a key you set yourself is never refused for that reason. The keys below are the defaults of the shortcuts that can be changed in **Settings → Keybindings** (Change replaces the keys of an action, Add gives it one more, Clear leaves it without a key)
(everywhere, file list, search results, mail view, note view, the editor (text box has the keyboard), vim normal mode; a key that another action uses asks whether to overwrite it: Yes takes it from that action, No changes nothing; the exceptions are Ctrl+6, which is the alternate view in vim normal mode and the sixth pane everywhere else, Ctrl+B and Ctrl+F, which are the page keys in vim normal mode and the sidebar and the find bar everywhere else, and Ctrl+H if you give it to "keyboard one place to the left" (it stays Find and replace in the editor); the Keybindings tab says so under both rows).
Text editing keys and vim keys are fixed.

| Keys | Action |
|---|---|
| Ctrl+N | New note: asks the name, then the folder, in the command palette box (see [[Command palette]]) |
| Ctrl+P / Ctrl+O | Quick switcher (find or create a note) |
| Ctrl+Shift+O | Go to a heading of the open note: a list window of its headings, found by typing a few letters; Enter jumps to the heading and closes the window, Esc closes it (nothing happens with no note open) |
| Ctrl+Shift+T | Reopen the last closed tab of the focused pane, at its place and with its view (up to 20 closed tabs are kept in memory, none after a restart; nothing to reopen: nothing happens) |
| Ctrl+E | Edit / reading view |
| Ctrl+, | Settings |
| Ctrl+Shift+D | Data usage: what Shale keeps on disk, and its caches |
| Ctrl+Shift+Y | Keymap: the keyboard with every shortcut, by system and layer, in a tab (macOS: Cmd+Shift+Y); Change on a key goes to its row in Settings → Keybindings. Definable (Everywhere) |
| Ctrl+Shift+PageUp / Ctrl+Shift+PageDown | Previous / next mail of the thread of the note, by date (see [[Thread view]]) |
| (no key) | Show the shared lists (`global.shared_lists`, definable; again: those of the next add-on; the keys inside the lists are in [[Shared lists]]) |
| (no key) | Thread overview (`global.thread_overview`, definable in Settings → Keybindings; the command palette lists it): opens the Thread view in the right sidebar and gives it the keyboard (↑ ↓ move, Enter jumps, Esc returns to the note) |
| (no key) | Differing private notes (`global.differing_private_notes`, definable in Settings → Keybindings; the command palette lists it): the private notes another computer has newer or different (see [[Git sync]]) |
| (no key) | Preview the link at the cursor (`global.preview_link`, definable in Settings → Keybindings; the command palette lists it): the preview of Shift+K, with or without the vim-style keys, for a note, a web page or the card of an add-on |
| Ctrl+Shift+P | Command palette: a box with a list of commands, found by typing a few letters of the name or of its group (every Global action with its key, and the commands features add); ↓ ↑ or Ctrl+J / Ctrl+K a line, Ctrl+Shift+J / Ctrl+Shift+K a group, Enter runs, Esc closes; the ones you used last come first. A command that needs an answer asks it in the same box (Esc cancels it). Definable (Everywhere) |
| Ctrl+Alt+P / Ctrl+Shift+S | Focus timer: start the chosen preset, pause or go on / skip the phase that is on (see [[Focus timer]]; Esc skips a break while the overlay is up) Ctrl+Alt+P has no default key on Windows (Ctrl+Alt plus a character is AltGr there): start the timer from the command palette or give it a key in Settings → Keybindings. |
| F1 | Open the user guide (built into Shale, unpacked into its data folder and opened as a vault); also with a dialog open, such as Settings: the dialog closes first |
| Ctrl+S | Save now (notes also save automatically) |
| Ctrl+W | Close tab |
| Ctrl+Shift+F | Search notes, mail and posts |
| Ctrl+0, Ctrl+1, Ctrl+2, Ctrl+3, Ctrl+4, Ctrl+5, Ctrl+6, Ctrl+7, Ctrl+8, Ctrl+9 | The keyboard into the left sidebar (Ctrl+0, the file list) or into the Nth pane in screen order (a number without a pane does nothing); F6 / Shift+F6 cycle through the panes. In vim normal mode (and in every main view) Space w h / Space w l move it one place left / right through the panes and the sidebar, Space w j / Space w k focus the next / previous pane. The two actions "Keyboard one place to the left / right" are still definable and have no default key (Ctrl+H is Find and replace in the editor, Ctrl+L is free) |
| Ctrl+PageUp / Ctrl+PageDown | Previous / next tab of the focused pane in the order of the tab bar (from the last tab on to the first), wherever the keyboard is (macOS: Cmd+Opt+← / Cmd+Opt+→; Ctrl+Tab is the alternate view, below) |
| Ctrl+\ | Split right: open this tab in a new pane to the right (panes sit side by side, each with its own tabs) |
| F6 / Shift+F6 | Focus the next / previous pane |
| Ctrl+Shift+W | Close the pane with all its tabs (macOS: Cmd+Shift+W) |
| Ctrl+Shift+E | File list with the keyboard in it: j / k (or ↓ / ↑) next / previous file, Shift+J / Shift+K next / previous folder, l (or →) into the folder (opens it, or steps into it when it is open) and h (or ←) out of it (closes it, or goes to its parent), Space opens or closes a folder, Enter opens, Shift+I inserts a link to the file into the open note, Esc back |
| ↓ or Enter in the search box | Browse the results (notes, mail and posts): j / k (or ↓ / ↑) next / previous hit, Shift+J / Shift+K first hit of the next / previous file or group, Enter opens the hit, Esc back to the box |
| Ctrl+J / Ctrl+K in the search box | Choose the next / previous hit one by one, as in the pickers, while the box keeps the keyboard (typing goes on); Enter opens the chosen hit. Inside the list Shift+J / Shift+K go from file to file (Ctrl+J / Ctrl+K do it too) |
| Tab / Shift+Tab | In the search over everything (the sidebar search, in its box and while you browse the results, and the picker of Space f g): list only the next / previous source (Notes, Mail, Posts), then the default sources again. Not while the query starts with a prefix (`f:`, `m:`, `s:`). Both can be changed in Settings → Keybindings ("Search results", "List windows") |
| Ctrl+Shift+G | In the search over everything (the sidebar search box and the picker of Space f g): show or hide the filter form (the gear button) and put the keyboard in it. Can be changed in Settings → Keybindings ("Search results", "List windows") |
| Ctrl+Shift+M | Mail view (its keys are listed below) |
| Alt+← / Alt+→ | Back / forward (macOS: Cmd+[ / Cmd+], because Option+← / → move by word in text) |
| Alt+← / Alt+→ over a graph | With the pointer over the graph (the graph tab or the small graph of the side panel), the same keys and the mouse's back and forward buttons undo and redo the last change of the graph's filter instead of going back through your notes ([[Graph and backlinks]]) |
| Alt+B, Alt+I, Alt+S, Alt+H, Alt+C, Alt+Y, Alt+F, Alt+Shift+Y, Alt+Shift+F, Alt+E, Alt+U, Alt+O, Alt+T, Alt+Q, Alt+K, Alt+R, Alt+J, Alt+A, Alt+L, Alt+W, Alt+M, Alt+Shift+M, Alt+X | The buttons of the formatting toolbar of a note, each doing what a click on it does (the keyboard stays in the text and nothing is typed): Bold, Italic, Strikethrough, Highlight, Inline code, Highlight colour and Font colour (apply the current colour: the main part of the split button; Alt+Shift+Y and Alt+Shift+F open the palette, the ▾ part, where the digits 1 to 8 pick a swatch and 0 picks none, shown as ⇧Y and ⇧F while Alt is held), Heading level (opens its menu), Bullet list, Numbered list, Task, Quote, Code block, Horizontal rule, Table, Link to a note, Web link, Embed, Image carousel, Clear formatting. A key whose button is not there (reading view) or is greyed out (in a table cell) does nothing |
| Alt+Shift+I | Insert menu (note view): the list of the toolbar's **Insert** button with the keyboard in it, also while the toolbar is hidden. Arrows or Ctrl+J / Ctrl+K move, Enter inserts, → opens the callouts and templates, ← goes back, typing narrows, Esc closes and leaves the note as it was |
| Alt+Shift+K (no default key on macOS) | Link menu (note view, `note.link_menu`): the list of the toolbar's **Link** button with the keyboard in it, used like the Insert list |
| Alt+Shift+T, Alt+Shift+P, Alt+Shift+C (no default keys on macOS) | The **Insert**, **Part** and **Captions** menus of the thesis bar (`note.thesis_insert`, `note.thesis_part`, `note.thesis_captions`) as a list with the keyboard in it, used like the Insert list; while the bar is not shown the list opens at the cursor. Part opens only where a part can be set, none of them in a table cell |
| Alt+Shift+B, Alt+Shift+R, Alt+Shift+N, Alt+Shift+E (no default keys on macOS) | The other buttons of the thesis bar while it is shown: Insert citation (`note.cite`), Insert reference (`note.reference`), Label (`note.label`) and Formula… (`note.formula`, opens the formula builder) |
| (no key) | Show or hide the thesis bar for this tab: `note.thesis_bar`, a definable action of the scope Note view with no default key |
| Alt+Shift+M (no default key on macOS) | The image carousel button of the formatting toolbar (`note.carousel`), scope Note view |
| (no key) | The Callout button of the formatting toolbar, as a definable action of the scope Note view with no default key (Settings → Keybindings): `note.callout` (opens the menu of the 13 callout types, [[Callouts]]); it and the carousel button are off in a table cell |
| (no key) | Attendee list ([[Callouts#Attendee lists]]), a definable action of the scope Note view with no default key: `note.attendees` |
| (no key) | Tick a to-do of any note ([[Tasks]]), a definable action with no default key: `global.tick_task` |
| (no key) | Contact group ([[Tags and people#Contact groups]]), a definable action of the scope Note view with no default key: `note.group` |
| Ctrl+Shift+[ / Ctrl+Shift+] | Fold / unfold the block at the cursor (a heading section, quote, list item or list; again on a folded line folds the block around it); the cursor then goes to the block's first line. A keyboard sends the curly brackets for them, so Ctrl+Shift+{ and Ctrl+Shift+} are the same keys; where the brackets need AltGr (German, French, Spanish, Italian, Nordic layouts) the defaults are Ctrl+F8 and Ctrl+F11. In vim normal mode: `z c` folds, `z o` unfolds |
| Ctrl+K Ctrl+0 / Ctrl+K Ctrl+J | Fold all / unfold all blocks of the note (also in the reading view); a sequence of two chords, as in VS Code. In vim normal mode: `z Shift+M` folds all, `z Shift+R` unfolds all |
| Ctrl+Shift+C | Copy the code of the code block at the cursor (no fences, no newline at the end) |
| Ctrl+Alt+V (macOS: Cmd+Opt+V; Windows: no key, bind one in Settings → Keybindings) | Paste as Markdown: the web page on the clipboard (a selection copied in a browser) goes in at the cursor as Markdown, with headings, lists, tables, links, code and emphasis kept and scripts and styles dropped; a picture embedded in the page is saved to the media folder, any other picture stays a link. With no web page on the clipboard nothing is pasted and a message says so. Ctrl+Shift+V stays a plain paste. Can be changed in Settings → Keybindings; on Windows, where Ctrl+Alt+letter types characters on many layouts (AltGr), the action has no key until you bind one there |
| Ctrl+C | Copy the selected text, in the editor and in any view where you selected it with the mouse (macOS: Cmd+C). Right-click for Copy and Select all, see [[Reading view]] |
| Ctrl+F, F3 / Shift+F3 | Find in the open note: opens the find bar between the toolbar and the text (macOS: Cmd+F, and Cmd+G / Cmd+Shift+G because F3 is Mission Control); Enter or F3 goes to the next match, Shift+Enter or Shift+F3 to the previous one, Esc closes the bar and leaves the cursor on the match |
| Ctrl+H (macOS: Cmd+Opt+F) | Find and replace in the open note, only while the text box has the keyboard (the scope Editor): opens the find bar with a second row, the field Replace and the buttons Replace and Replace all. **Replace** (or Enter in the field) replaces the current match and goes to the next one; **Replace all** (Ctrl+Enter) replaces every match in one undo step, inside the selected lines when In selection (the `[ ]` button) is on. With Regular expression on, `$1`, `${name}`, `$&`, `$$`, `\n` and `\t` work in the replacement. Elsewhere (file list, reading view, a note that cannot be changed) Ctrl+H keeps putting the keyboard one place to the left |
| (no key) | The link under the title of an imported item, as a definable action of the scope Note view with no default key (Settings → Keybindings): `note.open_source` (Open the note's item in its source, for a Zammad ticket "Open in Zammad"; any other note says it has no address, [[Zammad]]) |
| Alt+V, Alt+P, Alt+D, Alt+N | The buttons of the view header and tab bar of a note: edit / reading view, Markdown preview, the ⋯ menu (opens it), New tab |
| Alt+1, Alt+2, Alt+3, Alt+4, Alt+5, Alt+6, Alt+7, Alt+8, Alt+9, Alt+0 | The ribbon items by position: the first ten icons of the ribbon, as shown (also after you reordered or removed some) |
| Ctrl+B or Alt+, / Alt+. | Show or hide the left sidebar (macOS: Cmd+B only) / the right sidebar |
| Hold Alt | A small badge with its key appears at the corner of each button that has an Alt key, in every view: these, the buttons of the open mail, and Back and Forward above a note (`←`, `→`). It follows a key you changed. On macOS, where Option+letter types characters, these actions, and the Alt keys of the open mail, have no key until you give them one in Settings → Keybindings (scope Note view, Mail view and Everywhere) |
| Ctrl+Shift+N | The capture menu: one key inserts a drop-in or captures ([[Templates]], `capture.open`) |
| (no key) | Notifications: open the newest unread one (`global.notify_open_newest`, Settings → Keybindings) |
| Ctrl+Shift+X | Notifications: open the next unread one, and round again (`global.notify_next`) |
| Ctrl+Shift+R | Notifications: dismiss all, the banners go and every notification is read (`global.notify_dismiss_all`) |
| Ctrl+Shift+H | Notifications: open the list of the bell with the keyboard in it, or close it (`global.notify_list`) |
| Ctrl+Shift+A | Notifications: switch do not disturb on or off (`global.notify_dnd`) |
| Ctrl+Tab (macOS: Cmd+Opt+6) | Alternate view, in every view (also mail and drawings, where Space is taken): swap with the view this tab showed just before; again: back. In vim normal mode Ctrl+6 does the same (vim's Ctrl+^); it is the key of pane 6 everywhere else |
| Space Tab | Vim-style editing, normal mode (not in the mail view, where Ctrl+Tab does it): back to the view this tab showed just before (note, calendar, Feeds, …); again: forward to this one |
| Space … | A started key sequence (e.g. `Space f`) shows in the status bar and is dropped after 1.5 s without a key |
| Space f f | In every main view (editor in normal mode, reading view, mail, calendar, Feeds, tasks, graph; not while a text field has the keyboard or a dialog is open; scope "Main views" in Settings → Keybindings): find a file by name (↓ / ↑ or Ctrl+J / Ctrl+K select, Enter opens it in this tab, Esc closes) |
| Space f g | In every main view (as Space f f): search the text of notes, mail and posts (`*` and `?` are wildcards; `f:` `m:` `s:` at the start look in notes, mail or posts only; results grouped with counts; ↓ / ↑ or Ctrl+J / Ctrl+K select, Enter opens the hit where it belongs, Esc closes) |
| Space Space | Check or uncheck the task: in the editor (vim normal mode) the task on the cursor's line; in the reading view and the task list the task row under the pointer; a line without a task changes nothing and says so. Not in insert mode or a text field. Definable (Settings → Keybindings, Main views) |
| Space b | In every main view (as Space f f): show the boards, the Kanban view of [[Boards]] (a main-area tab with a strip of every note that has `type: board`). Definable (Settings → Keybindings, Main views) |
| Shift+L / Shift+H (also Alt+Shift+→ / Alt+Shift+←) | In the board view, with a card selected: move the card to the next / previous lane, like a drop below the pinned cards of that lane; the card stays selected. Definable (Settings → Keybindings, Boards: `board.card_next_lane`, `board.card_prev_lane`) |
| Alt+Shift+L | **Switch link and download for this pick** (changeable in the keybindings; the line under the list shows your key). In the list of Paperless documents: the other one of link and download. In the `[!` file picker of a note: for this pick, a file from outside the vault is linked where it is instead of copied, or copied instead of linked (with the setting Ask, the first press means link). The last line of the picker shows what a pick does. After a pick with the setting Ask: C or Enter copy, L links, Esc goes back |
| Alt+Shift+S / Alt+Shift+G | While the list of a link source stands on Download: the next size of the picture / keep or remove its location, for this pick only (both changeable in the keybindings; the line under the list shows your keys) |
| ↓ or Ctrl+J, ↑ or Ctrl+K, Enter, Esc | In a picker window (Space f f, Space f g), the quick switcher (Ctrl+P) and the font list: next line, previous line, open, close. The hint between the search field and the list shows the keys as they are bound now; all four can be changed in Settings → Keybindings ("List windows"; a bare key must be an arrow, Enter, Esc or similar, as the field has the keyboard) |
| Page Down / Page Up | The editor: the cursor goes one page (the visible height less a line) down / up, in the same column, and the view scrolls with it so the cursor stays at the same place on the screen; at the end or start of the note it goes to the last or first line. Shift+Page Down / Page Up extend the selection. Works with wrapped lines, folded sections and the preview. A folded section is passed over and stays folded. In vim normal mode Ctrl+F / Ctrl+B do the same, Ctrl+D / Ctrl+U go half a page; they are definable (Settings → Keybindings, vim normal mode), and Ctrl+B and Ctrl+F there take the place of the sidebar and the find bar, which keep those keys everywhere else (the Keybindings tab says so under both rows): in vim normal mode find the text with F3, the command palette or `/`. Ctrl+Page Up / Page Down are the tab keys |
| Ctrl+O / Ctrl+I | Vim-style editing, normal mode: go back / forward in the jump list. `gg`, `G`, `:12`, `/`, `n` and `N` leave the place they came from on the list (100 places per note, one per line); a new jump after going back drops the places forward of it. In normal mode Ctrl+O is vim's and not the quick switcher's second key; in insert mode and everywhere else it opens the quick switcher. Definable (Settings → Keybindings, Vim-style editing, normal mode) |
| Alt+Enter | Follow the link under the cursor, as a click on it does, while the text of an editable note has the keyboard (the scope Editor). Definable (**Follow the link under the cursor**) |
| Shift+K | Vim-style editing, normal mode: preview the link under the cursor (a note as in the reading view, a web page's title and text; press it again to move the keyboard into the preview: j / k or ↓ / ↑ scroll, Enter opens the link like `gt`, Ctrl+Enter opens it in a new pane on the right, Shift+arrows resize the preview, Alt+arrows move it, Esc closes). Definable, e.g. as Space P |
| Alt+↑ / Alt+↓ | Move the current line |
| Tab / Shift+Tab | Indent lists or change heading levels |
| Shift+arrows | In a table cell edited in the grid: select a block of cells (formatting buttons and Delete / Backspace work on all of them; typing ends it) |

# Showing your keys in a recording

Start Shale with `--overlay keys` (also with `--record` or `--screenshot`, or in a window you share on screen) and the keys you press show as chips at the bottom right: `Ctrl+S`, `Esc`, `Space f f`. They fade after two seconds, and at most five stay. With vim-style editing on, a line shows the mode (NORMAL, INSERT, VISUAL, V-LINE) and the keys of a command while you type it (`2d3`); a finished command is one chip (`d2w`, `ci"`). What you type shows too, as one chip that grows while you type (the last 24 characters, with … in front when it is longer; spaces included) and fades two seconds after your last character. A named key or a chord (Enter, Backspace, `Ctrl+V` for a paste) is a chip of its own and ends the run, so the next typing starts a new chip; pasted text is not shown. With vim-style editing on, only what you type in insert mode shows as text; the keys of normal mode are commands. Nothing is shown while a password is typed.

# Mail view keys

In the mail view (Ctrl+Shift+M) one of the three panes (folders, message list, message) has the
keyboard; it has an accent-coloured frame. **h / l** move it out of / into the pane, one pane left / right (the folders, the list, the open message; the keys
"keyboard one place to the left / right", which have no default key now, go on from the folder pane into the left sidebar, and Ctrl+0 puts it there). Letters work
only while no text field has the keyboard. Every key can be changed in Settings → Keybindings
(scope Mail view); Enter and Esc are fixed.

| Keys | Action |
|---|---|
| j / ↓, k / ↑ | Next / previous: folder in the folder pane, message in the list, scroll in the message pane |
| Enter | Folder pane: go to the list; list: open the message (Drafts: open the draft; Outbox: show the mail) |
| Shift+J / Shift+K (also Ctrl+J / Ctrl+K) | Next / previous folder, from any pane |
| h / l | Out of / into the pane: the keyboard one pane to the left / right (folders, list, open message) |
| x | Mark the message for a selection (list); Space is the leader of Space f f / Space f g in the mail view too |
| / | Search mail (Esc leaves the field, ↓ or Enter go into the results) |
| t | Search all folders or only this one |
| i | Import to vault |
| u | Mark read or unread |
| s or f | Set or clear the flag |
| d or Delete | Delete (Trash: asks first); in Drafts and Outbox discard the draft or the record |
| Shift+D | Delete the local copy of a mail that was deleted on the server (the dimmed ones; asks first; the server and imported notes are not touched) |
| m | Move to a folder |
| c | Write a new mail |
| r, Shift+R, Shift+F | Reply, reply all, forward |
| Ctrl+R | Sync, or cancel the sync |
| a | Account settings |
| Shift+L | Load the open message (or the list of a folder that is not synced) from the server |
| ] | Select the next attachment (marked with ▸) |
| o, Shift+O | Open the selected attachment, save it to the vault |
| z | Take back a mail waiting in the outbox |
| e | Edit: open the draft, or take a mail of the outbox that was not sent back into the editor |
| Shift+S | Retry a mail of the outbox that was not sent (or send it again when it may have been sent) |
| Menu, Shift+F10 | Open the menu of the focused or selected row (↓ / ↑, in mail also j / k; Enter, Esc) |
| Shift+U | Show or hide the sent mails that are only on this computer (j / k, Enter = Upload again, d = Dismiss, Esc) |
| Esc | Step back: close the message, clear the search, clear the marks, dismiss a message |

## Under a dialog

While a dialog is open (Settings, an import, a confirmation, a wizard, …), Shale's shortcuts and the editor's keys do nothing. Esc closes the dialog, and its own keys work: Enter, Tab, typing in its fields and, in Settings → Keybindings, the key capture. Shortcuts of your system (screenshots, switching windows) are not affected.

#userguide #keys
