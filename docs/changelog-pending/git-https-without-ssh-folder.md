### Changed

- **A git sync over https no longer gets your ssh folder**: git reads `~/.ssh` and the key files that `GIT_SSH_COMMAND` names only when the remote is reached over ssh, on Linux, macOS and Windows. Nothing changes for a remote over ssh, nor when your git configuration rewrites addresses with `insteadOf`.
