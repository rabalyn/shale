### Internal

- The sync's write paths are tested with failing writes (the fault hook of `shale-fsio`) and with a git that refuses `rebase --abort` or `merge-tree`: nothing is reset or replaced before the person's text is on disk, and the next run finishes. A purge that fails at any of its writes puts everything back (#1381).
