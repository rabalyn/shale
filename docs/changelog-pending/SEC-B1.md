### Changed

- **Git hardening**: Shale runs no hook, file system monitor or signing program of a repository: every git call it makes sets `core.fsmonitor`, `core.hooksPath`, `commit.gpgsign` and `core.untrackedCache` itself. Whether a folder's own `.git` is used is now kept in Shale's data folder for that very `.git`, not inside it, so **a vault whose repository was accepted before is asked once again** ("Use git sync?"). The question shows the address of `origin` and lists the settings and hooks that start programs. Until it is answered, and after "Don't sync", no git runs in that `.git` and the versions of the notes are kept outside the vault; Settings → Sync has "Review and use it…" to decide again (SEC-029, SYNC-076).
- **Publishing asks once for an address**: the publish address comes with the vault's settings, so Shale asks on this computer before it first publishes to an address, and `shale publish site` stops until it is repeated with `--confirm-target`. Typing the address in Settings → Publishing counts as the answer (SEC-030).

### Fixed

- A committed `.lfsconfig` that names another server than `origin`, or an `http` address, no longer moves the upload and download of media files; an address with an access token as its user name is refused and shown as `***` (SEC-031).
- Git gets a saved sign-in token only from the Shale that started that git run: the helper git asks no longer reads the keyring itself, it asks the running Shale over a private channel with a one-run key, so another program that starts it gets nothing (SEC-054, SEC-055).
