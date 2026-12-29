### Internal

- The sync's write paths are tested with failing writes (the fault hook of `shale-fsio`) and with a git that refuses `rebase --abort` or `merge-tree`: nothing is reset or replaced before the person's text is on disk, and the next run finishes. A purge that fails at any of its writes puts everything back (#1381).
- Chat purge: when a first try to take a rewritten history in failed after the fetch, the next sync no longer merges the old history, with the deleted text, back in and pushes it; it takes the rewrite in (#1381).
- Chat purge: the tip of the remote that a device last finished taking in is kept in a note of the git folder that is moved on and never removed, so a try that failed after its fetch, or a `git fetch` by hand, is judged against the true earlier tip (a marker is still believed only when the remote's branch is no plain continuation, SEC-033) (#1381).
- Updated the negative control for the sync tests that keep the latest edit after a failed conflict resolution and recover it after a restart (#1432, #1381).
