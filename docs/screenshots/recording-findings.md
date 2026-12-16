# Findings of the recording session

The ledger of every bug or gap found while recording the guide videos (#1351). The columns, the kinds and the pattern review are described in [RECORDING-PLAN.md](RECORDING-PLAN.md#the-findings-ledger-owner-request-2026-12-14). Add one row per finding when its issue is opened, and complete the row when its fix is merged.

| Issue | Domain | Recipe / step | Kind | Severity | Symptom | Area | Root cause | Why tests missed it | Guard | Fixed in |
|-------|--------|---------------|------|----------|---------|------|------------|---------------------|-------|----------|
| #1355 | 6 | `tuda-thesis` (tuda-thesis-20261214-195447) | `text` | minor | The export dialog of a single note says its order and template "are not used", though its export uses its `latex-template:` | `src/pdf/book.rs` | The warning was worded for the folder export but is also shown for a note's own export | `spec-gap` | `unit` | `claude/folder-note-warning-1355` |
