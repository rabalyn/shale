---
features:
  - "Command palette"
created: 2026-12-10T12:00:00+01:00
---
Back to [[Start here]]. Every key is listed in [[Keyboard shortcuts]]; the [[Glossary]] names the feature.

Press **Ctrl+Shift+P** (**Cmd+Shift+P** on a Mac) and a box opens in the middle of the window: a text field on top and a list of
commands below it. Type a few letters of a command's name or of its group (`sett`, `new note`), and the list keeps what fits,
the best match first. **Enter** runs the selected command and closes the box; **Esc** closes it without running anything,
and the keyboard goes back to where it was. Ctrl+Shift+P again closes it too.

# What is in the list

- **Every global action** of Settings → Keybindings (the ones with the group *Global*: the quick switcher, the settings, the
  panes and tabs, the notifications, and so on), each with the key it has *now* at the right: a key you changed shows, an
  action with no key shows none and still runs from here. This is the place to find an action whose key you forgot, or one
  you never bound.
- **The commands that features add** (templates, capture, add-ons). A command can be limited to where it makes sense, so it is only
  listed when a note is open, when the editor has the keyboard, when text is selected, or when a folder is known.
  Among Shale's own commands, **Insert group…** (when the editor has the keyboard) puts a contact group at the cursor: its link, or all its
  people as a group block, with tick boxes if you like ([[Tags and people]]). **Tick a to-do…** ticks a to-do of any note
  without opening it ([[Tasks]]).
- With an empty field, the commands you used **last come first** (up to ten, the newest first), then the rest by group.
  The list of the last ones is kept on this computer, in the local state of the vault, so it does not travel with your notes.

# Keys in the box

| Keys | What it does |
|---|---|
| Down / Up, Ctrl+J / Ctrl+K | A line down / up (the list stops at its ends) |
| Ctrl+Shift+J / Ctrl+Shift+K | The first line of the next / previous group |
| Enter | Run the selected command |
| Esc | Close the box |

These are the *list window* actions of Settings → Keybindings (`list.next`, `list.prev`, `list.next_group`, `list.prev_group`,
`list.open`, `list.close`), so you can change them there. While the box is open no other shortcut of Shale works, as in any dialog.

# Questions in the same box

A command that needs an answer asks it in the box instead of opening a dialog: a line of **text** (a default is selected, so
typing replaces it), a **choice** from a list you filter by typing, or a **folder** of your vault (the vault's top level first as `/`;
folders that start with a dot and the add-ons folder are not listed). Press Enter to answer and go on to the next question; every
step works by keyboard, a click on a line answers as Enter does. **Esc cancels the whole thing**, and nothing is written until the last
answer.

# New note: Ctrl+N

**Ctrl+N** (the *New note* action) asks two questions in this box. First the **name** of the note: leave it empty for "Untitled"
(a name that is taken gets a number, "Untitled 1", and a `/` in it is not a path). Then the **folder**: it starts at the folder of the
note you have open, else the folder selected in the file list, else the top of the vault, so **Ctrl+N, Enter, Enter** makes an
"Untitled" next to the note you are reading. The note opens with the cursor in it. **Esc** at either question makes nothing, and
while the box is open Ctrl+N does nothing. The *New note* button and menu entry of the file list, a link to a note that is not there yet
and a new drawing make their note in the folder at hand without asking (see [[Notes and links]]).

# The focus timer's key

Ctrl+Shift+P used to start the [[Focus timer]]. It starts the palette now; the timer's key is **Ctrl+Alt+P** (none on Windows, where
Ctrl+Alt plus a character is AltGr: start it from the command palette, or give it a key).

#userguide #keys
