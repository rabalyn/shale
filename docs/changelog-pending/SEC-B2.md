### Security

- **Hardened the purge of deleted chat messages**: the paths of a redaction are validated (notes of the vault, files below `z_media/` and `.trash/`, no links followed), a rewrite marker from a remote is taken in only when its history really lost what it names, and deleting a message removes only the file Shale saved for it and never one that other notes, boards or links name (SEC-032, SEC-033).
