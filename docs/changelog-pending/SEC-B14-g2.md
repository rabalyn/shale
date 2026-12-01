### Fixed

- **ssh works under the hiding of the desktop for every included system file**: a confined push or fetch over ssh no longer fails with "Bad owner or permissions" on a file that `/etc/ssh/ssh_config` includes outside `ssh_config.d` (SEC-060).
- **The copy of an included ssh file needs every folder above it to be safe**: a file counts as the system's only when it and every folder up to `/` is root's and not writable by group or others, as OpenSSH checks it (SEC-060).
