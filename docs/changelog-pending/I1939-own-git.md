### Fixed

- **The deletion of a chat message is finished only when the vault's own `.git` folder is clean of it too** (#1939): in a vault with its own git repository, git could keep a copy of a chat note that no commit names. It was never uploaded. Shale now removes it when nothing in the repository uses it, and otherwise names it in the report of deleted messages.
