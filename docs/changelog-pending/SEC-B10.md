### Fixed

- Shale no longer writes through a symbolic link or junction inside a vault: new notes, media, the trash, the vault's settings, the LFS attributes and conflict copies stop with an error instead of leaving the vault (SEC-047).
- Saved chats and undo histories are readable only by you, copies of files no longer carry special or group/other write permissions, a missing home folder no longer sends Shale's data to the shared temp folder, and site exports work in a new, uniquely named folder (SEC-048, SEC-049).
- Programs are no longer looked up in empty or relative `PATH` entries, and `secret-tool` receives its attributes after `--` (SEC-049).
