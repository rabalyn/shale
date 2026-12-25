# Findings of the recording session

The ledger of every bug or gap found while recording the guide videos (#1351). The columns, the kinds and the pattern review are described in [RECORDING-PLAN.md](RECORDING-PLAN.md#the-findings-ledger-owner-request-2026-12-14). Add one row per finding when its issue is opened, and complete the row when its fix is merged.

| Issue | Domain | Recipe / step | Kind | Severity | Symptom | Area | Root cause | Why tests missed it | Guard | Fixed in |
|-------|--------|---------------|------|----------|---------|------|------------|---------------------|-------|----------|
| #1355 | 6 | `tuda-thesis` (tuda-thesis-20261214-195447) | `text` | minor | The export dialog of a single note says its order and template "are not used", though its export uses its `latex-template:` | `src/pdf/book.rs` | The warning was worded for the folder export but is also shown for a note's own export | `spec-gap` | `unit` | `claude/folder-note-warning-1355` |
| #1650 | templates | `templates-tour` (templates-tour-20261225-003918) | `data` | major | Hand-typed front matter in a new note ends up below a block of `created`/`modified`, so a template typed by hand is not one | auto-save and the timestamps of a note | the save added the dates in front of a `---` that nothing closed yet (`note_props::stamp`) | `spec-gap` | `unit` | `claude/typed-front-matter-1650` (0ede4881a) |
| #1652 | search | `search-and-filter-form` (search-and-filter-form-20261225-030101) | `layout` | minor | The value field of a "property is" filter is cut off at the default width of the sidebar | filter form in the search panel | not looked at yet | `test-gap` | | open |
| #1653 | boards | `todo-list-and-kanban` (todo-list-and-kanban-20261225-031430) | `data` | minor | A board note opened as text warns "no level 1 heading" and offers to move the headings up, which would undo the lanes | heading check | not looked at yet | `spec-gap` | | open |
