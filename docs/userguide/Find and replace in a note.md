---
features:
  - "Find and replace in a note"
created: 2026-11-26T22:27:00+01:00
---
Search the open note, count the matches and change them. Back to [[Start here]]; the other ways to search are in [[Search and pickers]], and the writing itself is in [[Editor]].

# The find bar

![[find-bar.webp]]

**Ctrl+F** (macOS: **Cmd+F**) opens the find bar between the toolbar and the text of the note, in the editor and in the reading view ([[Reading view]]). If one line of text is selected, it becomes the text to find. Every match is shaded behind the text, the current one stronger and with an outline, and the bar counts them: "3 of 12", "No matches", or the reason a regular expression is not valid.

- **Enter** or **F3** (macOS: **Cmd+G**) goes to the next match, **Shift+Enter** or **Shift+F3** (**Cmd+Shift+G**) to the previous one. After the last match comes the first.
- **Esc** closes the bar and leaves the cursor on the current match. **F3** with the bar closed opens it again and goes on.
- Each pane has a bar of its own, so two panes can search two notes, or the same note, independently.

# The options

Four buttons sit right of the field, all off at first. Hover one to see its name and state.

- **Match case** (`Aa`): by default a search ignores case.
- **Whole word** (`ab`): a match must not touch a letter, a digit or `_`.
- **Regular expression** (`.*`): the text is a pattern of the Rust `regex` crate, for example `\d{4}-\d\d` or `^# .*`. There is no look-around. An invalid pattern is named in the bar and nothing is shaded.
- **In selection** (`[ ]`): only inside the lines you selected. It is greyed out until you select more than one line. The range stays on the same words while you edit, and closing the bar ends it.

The first three are shared by all notes and panes and last until Shale closes. In the reading view the bar searches what you see: the text of a link but not its target, no `**` or `[[ ]]`, no hidden comments. So its count can differ from the editor's, which searches the Markdown source.

# Replace

**Ctrl+H** (macOS: **Cmd+Option+F**, because Cmd+H hides the app) adds a second row with the field **Replace** and the buttons **Replace** and **Replace all**.

- **Replace** (or **Enter** in the field) changes the current match and moves to the next one. A replacement is never searched again, so replacing `a` with `aa` does not loop.
- **Replace all** (or **Ctrl+Enter**) changes every match in **one undo step**: Ctrl+Z, or `u` in vim-style editing, brings back the whole text. The bar says "Replaced 5 matches".
- With **Regular expression** on, the replacement may use `$1` and `${1}` (a group), `${name}` (a named group, `(?P<name>…)`), `$&` or `$0` (the whole match), `$$` (a dollar sign), `\n` (a line break), `\t` (a tab) and `\\` (a backslash). Without it the replacement is plain text: a `$` is a dollar sign.

For example, `(\w+) (\w+)` replaced by `$2, $1` turns "John Smith" into "Smith, John".

There is no replace in the reading view, in a note that cannot be changed or while a table cell is being edited.

# Ctrl+H

Ctrl+H is **Find and replace** while the text of an editable note has the keyboard (the scope *Editor*), and does nothing elsewhere: the keyboard moves with Ctrl+0 to Ctrl+9 ([[Tabs]]). If you give "Keyboard one place to the left" the key Ctrl+H, the Keybindings tab shows both under the key, and in the editor Ctrl+H stays Find and replace. You can give either action another key; the four actions are `note.find`, `note.replace`, `note.find_next` and `note.find_prev` ([[Keyboard shortcuts]]).

# Vim-style editing

With vim-style editing on ([[Editor]]), `/`, `n` and `N` search the same way, ignoring case, but they keep their own last search and show no shading.
