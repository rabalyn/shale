### Changed

- **Git sync checks what comes from the server before it gets into the vault** (#1807): the git that talks to the server works in a temporary folder of its own, on Linux, macOS and Windows alike. A damaged download is refused and the branches stay where they were. The server gets the login that your credential helper or Shale's keyring keeps for it, and only for the address of the sync. Publishing a site works the same way.
- **A vault that borrows its git data from another repository** (a clone made with `--shared` or `--reference`) is not synced any more; the message says how to give it its own copy (#1807).
- **When Shale has no password for a server, the sync setup says so** instead of saying that the server did not accept the sign-in (#1807).

### Fixed

- **Git sync over https works on Windows** for vaults in your own folders (#1807).
- **On Windows a sync no longer keeps other network actions from starting**: while git was signed in to a server, a download or a second sync could end with "the connection broker did not start" (#1807).
- **A password that the server refused is not tried again** at every sync (#1807).
