# ADR-0047: Purging deleted chat messages: a holding window, a rewrite of the local history, an opt-in force-push of the synced one

- **Status**: Accepted (2026-11-28; the owner's decisions on #827 and #828, epic #764)
- **Date**: 2026-11-28
- **Specs**: CHAT-443 to CHAT-450 ([`docs/spec/chat.md`](../spec/chat.md)), SYNC-084 ([`docs/spec/vault-and-files.md`](../spec/vault-and-files.md)); CHAT-440 changes
- **Issues**: #828 (this), #827 (the archive follows the server), epic #764
- **Amends**: [ADR-0008](0008-git-sync.md) (SYNC-012: "never force-push" gets one exception), [ADR-0028](0028-file-history.md) (a snapshot leaves held notes out; a history can be rewritten)
- **Builds on**: [ADR-0003](0003-data-safety.md) (the window's way of writing a note), [ADR-0005](0005-where-state-lives.md) (device-local and synced state), [ADR-0045](0045-matrix-client.md) (the Matrix client and its archive)

## Context

Shale archives decrypted chats as plain notes (CHAT-400…CHAT-442). When someone deletes a message in Matrix
(a redaction), the archive turns the block into "Message deleted" (CHAT-440), but the text had been written to
the note before: into the file history (ADR-0028, a snapshot of every saved note), into the sync commits, into
the undo journal, the trash, a saved file in `z_media/`, and through git into every other device and the server.
The owner first accepted that ("like an edit"), then reversed it: "sometimes passwords are shared. deleted
messages go from vault and git and everything."

Git cannot forget. Removing text from a history that other clones have means rewriting commits, which changes
every later commit id, which means a force-push, which SYNC-012 forbids, and which makes every other clone
diverge. The decision is how much of that to do, when, and who must agree.

## Decision

1. **Avoid the problem first: a holding window** (CHAT-443). Archive notes (`type: chat-*`) and the `z_media/`
   files they link are left out of the file history's snapshots and of the sync commits until they were unchanged
   for 24 hours (a setting; 0 switches it off). They are excluded by path in the commit step, not by `.gitignore`.
   Most deletions of a shared password come within minutes, so the text never enters any history and nothing has
   to be rewritten. The cost: for that time the archive exists only in the vault folder (a Syncthing or Nextcloud
   copy and an OS backup still see it).
2. **Always purge Shale's own stores, without asking** (CHAT-444, CHAT-445). The one function that handles a
   deletion also deletes the saved file (when no other note links it), drops the undo steps of the note, scrubs
   the copies in `.trash/`, forgets the quote of a reply, and empties the clipboard when it holds the text.
3. **Rewrite the history that never left the device without asking** (CHAT-446): the file history outside the vault
   (ADR-0028) and commits of a vault's own `.git` that no remote has. Every version of the note is rewritten with
   git's plumbing (`commit-tree`), the block replaced by the same function that the live note uses; descendants get
   new ids; reflogs are expired and the repository is collected (`gc --prune=now`). It is told **by event id, note
   path and file paths, never by the text**, so no secret is written down to find it. Runs are queued on the device
   and batched (at most once an hour, or on request), never during a sync, never blocking the window (CHAT-447).
4. **Rewrite the synced history only with consent, each time** (CHAT-448). A setting, off by default, turned on by a
   typed sentence; every run shows how many commits it rewrites and where it pushes, and asks. The push is
   `--force-with-lease` on the remote commit the question was about, so nothing is pushed if the remote moved. If
   anything fails the refs are put back as they were.
5. **Other devices take the rewrite in themselves** (CHAT-449). The rewrite commits a marker `.shale/rewrites.json`
   (ids of the rewrites and what they removed: paths and event ids). A device that fetches a branch whose marker it
   has not applied scrubs its files, rebases its unsynced commits onto the rewritten branch (when that cannot be done
   it commits its files on top of it), scrubs the replayed commits and collects the old objects. It never drops work
   of its own, and never merges the old history back.
6. **What cannot be guaranteed is said** (CHAT-450): in the question, the settings and the user guide.

## Consequences

- SYNC-012 has one exception, SYNC-084: a force-push with a lease, only for this purge, only with the typed setting
  and a yes for that run.
- A rewrite is not undone by a later sync: the old objects are collected locally and the device that did it asked
  the person. A device that is offline keeps the old history until its next sync, and one that has no Shale keeps it
  for good; the settings say so.
- The holding window delays the first commit of a chat note by 24 hours. A chat note that a remote device also has
  (two devices archive one room) is committed before a merge (a merge never overwrites an uncommitted file).
- The marker names the note and the event id of a deleted message, not its text. Anyone who reads the repository
  learns that a message was deleted, not what it said.
- Tests run only against local temporary repositories (two clones of a bare repository are two devices), never
  against a real remote.

## Alternatives considered

- **No purge, the earlier text stays in the file history like an edit** (the first decision): rejected by the owner,
  because of passwords.
- **Rewrite with `git filter-repo` or `git filter-branch`**: not installed with git, and a filter by content would
  need the secret text to be kept until the filter has run. The plumbing rewrite is a few hundred lines and keeps
  authors, dates and messages.
- **A purge of the synced history that is not opt-in**: a force-push changes every commit id for every clone; the
  owner decided that this needs a typed consent and a yes for each run.
- **Excluding chat notes with `.gitignore`**: would hide them from the history for good and from other devices; the
  holding window only delays them.
