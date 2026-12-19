# Handoff: where the contribution stands (2026-12-19)

Everything is pushed to GitHub (`rabalyn/shale`), and nothing is left only on the old machine. The other notes in this
branch:
- [owner-note-person-colours.md](owner-note-person-colours.md): the decisions taken and the points left for the owner;
- [issue-drafts.md](issue-drafts.md): the text of #1564 and #1565, both filed.

## Branches

| Branch | Commit | State | Next |
|---|---|---|---|
| `trial/batch-0.9.0` | `76e85b72f` | The owner's `dev/person-colours-3` merged in and made to build. fmt and clippy are clean for the whole workspace and all targets. Rounds 1–3 (decisions, forge pieces, test-lock, docx, #1565) are in. | See "Open on the trial" below. |
| `wip/colours-load-app` | `6d56d8e87` | On top of the trial: four small edits for the app tests that fail under load (a recovery folder per test window, held clocks). Not yet verified under load. | Verify, then merge into the trial. |
| `wip/colours-load-rest` | `5bfbdea61` | On top of the trial: 14 files (media, pdf, secrets/keyring, xwiki, git install, mermaid, social). The agent was stopped right after its build, so nothing was tested. | Review every change, finish, verify, merge. |
| `claude/attendee-comma-1558` | `ec9d500c9` | #1558 fix, on the old trial tip `63fcbc478`. | Merge into the trial, test. |
| `claude/mastodon-scope-text-1469` | `d80b20eae` | #1469 fix, same base. | Same. |
| `claude/unlinked-templates-1357` | `b1e0d0813` | #1357 fix, same base. | Same. |
| `claude/sync-indicator-1560` | `ff4f18ce0` | #1560 fix, on `f9f0ddaa6`. | Same; the busy-indicator screenshot is stale. |
| `claude/forge-detail-wrap-1562` | `0dd4b6545` | #1562 fix, written against the trial's forge code before the merge. Its `break_anywhere` change touches the shared `ui_text::rich_text`. | Port onto the merged forge code. |
| `claude/forge-label-join-1563` | `a1e281a57` | #1563 fix (labels joined with OR, with a switch to AND), same as #1562. | Port onto the merged forge code. |

All issues stay open: #1182, #1357, #1469, #1558, #1560, #1562, #1563, #1564 and #1565. The owner closes them.

## Open on the trial

1. **Tests that fail only under full parallel load (DEV-130).** The last full run had 41; all pass with 4 threads. The
   causes:
   - **Recovery notice** (`wip/colours-load-app`): a shared recovery folder made every later test window paint the
     DATA-011 notice over the bottom left (lay_038 ×10, edit_147/150, vault_044).
   - **Autosave** (`wip/colours-load-app`): the 0.8 s autosave ran on the real clock in the program-end, close-hold
     and template tests.
   - **Media, pdf, mail keyring, xwiki, git install, mermaid, social, pdf tex:** `wip/colours-load-rest`, unfinished.
     The mail keyring tests and ext_141 may share a process-global keyring.
2. **Screenshots.** `docs/screenshots/regen.sh mail-attach-private` is needed: the recipe has no picture, so dev_007
   fails. Also regenerate `busy-indicator` and the pictures that show person colours (new palette).
3. **Owner points** in the owner note, chiefly:
   - EXT-289: the last proposal of a key decides;
   - TPL-096: `1. c` after indenting a and b;
   - the 41 load tests.
4. **Not run yet:** the full workspace run on `76e85b72f` (only targeted tests per part, plus fmt and clippy of the
   whole), and the podman env tests.

## How to check, on the new machine

- Build: `cargo test --workspace --locked --no-run`.
- Run: `scripts/test-lock.sh run -- cargo test --workspace --locked --no-fail-fast`.
- Load: four agents compiling at once ran a 62 GB machine out of memory. Keep it to two builds at `CARGO_BUILD_JOBS=4`.
- Then rerun the failures with `--test-threads 4`, to tell the load-only ones apart.
