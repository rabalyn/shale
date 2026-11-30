### Fixed

- **ssh works under the hiding of the desktop for every included system file**: a confined push or fetch over ssh no longer fails with "Bad owner or permissions" on a file that `/etc/ssh/ssh_config` includes outside `ssh_config.d` (SEC-060).
