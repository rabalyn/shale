---
features:
  - "To-do list across all notes"
created: 2026-11-16T18:29:35+01:00
---
![[tasks.webp]]

Every `- [ ] task` of every note appears in one list (the check-mark icon in the ribbon).
Tick a task there and it is saved in its note. Clicking the box of a task in the editor (`[ ]` in raw text) or the reading view
does the same. Back to [[Start here]].

- Filter by text or `#tag`, show done tasks, or only tasks with a due date.
- Besides `[ ]` and `[x]` the brackets may hold a custom mark, one punctuation character such as `?`, `!`, `-`, `/` or `>` (as in Obsidian themes): the item is a task, and ticking it keeps the mark and adds the done stamp of the Tasks plugin at the end of the line (`- [?] ask ✅ 2026-11-26`); unticking takes the stamp away, so the mark is never lost. A task is done when its mark is `x` or it has the stamp. `[-]` is a **cancelled** task: it is listed with the done tasks (*Show done*) and counted as done; `[/]` is **in progress**: it stays open and shows a ◐ in this list. Every other mark is just open. A letter or a number in the brackets is no mark.
- The checkboxes of template notes (the notes in `templates/notes/` and `templates/tex/`) are not listed or counted: they hold placeholders, no real to-dos.
- A due date is written `📅 2026-12-01` or `due:2026-12-01`.
- Lists continue on Enter, also to-dos, see [[Editor]].
- **Tick a to-do from anywhere**: the command "Tick a to-do…" of the [[Command palette]] lists the open to-dos, those with a due date first. Type to filter by text, tag or note name; the done ones then appear under "Done". Enter ticks the one selected (a done one is unticked) without leaving the note you are in, and the message has "Undo" to take it back. If the to-do was changed in the meantime so that it cannot be told apart, nothing is written and Shale says so. It has no key of its own; you can give it one ([[Keyboard shortcuts]]).

# Try it

These are real tasks, they are in the list of this guide:

- [ ] Tick this task in the task list and watch it change here #userguide
- [ ] Write a task with a due date of your own 📅 2099-12-31
- [x] Read about tasks

Next: [[Graph and backlinks]].

A Tasks tab comes back after a restart with its filter (text, Show done, Only with due date), see [[Tabs]].

#userguide #tasks
