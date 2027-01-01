### Fixed

- **Shale's own files also stay away from the place of a vault that is gone** (#1933): while the vault folder is away, empty or replaced, no undo history (which holds the text of notes, in plain text also for an encrypted vault), session state, import or export into the vault is written there, and nothing there is moved or removed. Histories and the session state are written when the vault is back. The command line does not yet tell an empty mount point from an empty vault.
