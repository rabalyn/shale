### Fixed

- **Tests that bind a Unix socket work under a long `TMPDIR`** (#1249): the folder of such a test is a short one below `/tmp` when the temp folder (macOS: `/var/folders/…/T/`) would make the socket path longer than `sun_path` allows.
