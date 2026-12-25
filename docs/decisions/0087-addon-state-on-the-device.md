# ADR-0087: What an add-on keeps on the computer goes over the protocol

- **Status**: Accepted (*owner*: add-ons write nothing to the disk, Matrix keeps its databases, #1395; the answers to the open questions below: decided by the owner 2026-12-23)
- **Date**: 2026-12-23
- **Issue**: #1395
- **Specs**: EXT-480 to EXT-491 ([`docs/spec/addon-api.md`](../spec/addon-api.md))
- **Builds on**: [ADR-0003](0003-data-safety.md), [ADR-0058](0058-addon-packaging-and-capabilities.md)

## Context

Zammad and Matrix are the only add-ons that keep files. Zammad keeps sync points, the people of its tickets and the list of
tickets the retention deleted; Matrix keeps its account list, its OAuth client ids, its removal notes and the SDK's databases.
`vault/state` (EXT-103) does not fit: a value is at most 4 KiB, it lies in the vault and travels with it, and this state is
the computer's own and holds personal data.

## Decision

**1. A method `device/state`, feature `device-state`.** The manifest declares each document: `[[state]]` with `id`, `kind`
(`data` or `cache`) and `max_size`. An undeclared document is refused.

**2. A document is a map from key to JSON value**, per add-on, account and, where the run has one, vault. `read` comes in pages;
`write` takes `set` and `remove` in one message.

**3. The core writes it** to `<data>/shale/addon-state/<id>/<account>-<vault>/<document>.json`, through `fsutil`, whole or not at
all, readable by the owner only, and answers only after the write. No helper's policy names the folder.

**4. Damaged is never read as empty.** The file is kept as `.broken-<date>`. A `cache` then starts empty, with a line in the log.
A `data` document answers `damaged` at every start until the person decides.

**5. Only the SDK's databases stay the add-on's own**, declared with `[storage]` in the manifest and shown at the installation.
Without `[storage]` a helper has no folder it can write.

**6. That folder is watched** (EXT-493): the sandbox keeps the helper inside it, the watcher says when what is inside can do harm, and
stops the helper without deleting or moving anything. It cannot tell who wrote a file, so a file nobody declared first only gives a
message; three that appear during one run stop the add-on. The limit of the size cannot yet be changed by the person.

## Open questions, with the answers taken here (decided by the owner 2026-12-23)

1. Damaged `people` or `retired` of Zammad: the sync of that account stops until the person decides. Nothing is lost and no
   deleted ticket comes back.
2. The old Zammad files are removed once the copy is verified: they hold names and addresses.
3. The size shown for Matrix is 1 GiB.
4. A document is at most 64 MiB.
5. The link check of the spool goes first (done, EXT-482).

## Existing installations

The core reads the old file without following a link and parses it (damaged: it stays, and nothing starts empty), writes the new
document, reads it back and compares, and only then removes the old file. Interrupted anywhere, the next start does it again.
Where both exist and differ, nothing is removed. A package too old to name `device-state` is not started, before anything is
taken over.

The one exception to "it stays" is Zammad's old sync points, which are a cache: a file that is damaged, of a newer format or
too large is kept as `.broken-<date>` and the sync starts without it. An old file is read up to twice the size of its
document, because the older add-on wrote it indented; a `data` file that still does not fit stays, and the message names it.

Only a folder that is not there holds no old files. When the folder of a removed account's files cannot be listed or a file in
it cannot be removed, the core says so, keeps a note that the account is forgotten, and removes the files later (at the add-on's
next start, or before a document of that account is used); they are never taken over.

The window waits for none of this. A start that has something of an older version to deal with (in doubt it has) does it on a
thread, one per add-on, and the add-on is *preparing* until then: nothing is started twice, a stop drops the start, syncs wait
their turn. An account removed meanwhile is noted on the disk at once and forgotten when the thread is done, so a takeover
cannot bring it back, also after a quit. A quit does not wait for the thread; every step of it leaves the old or the new whole.

## A known limit

The retention saves the retired ids before it deletes the notes. After a crash between the two, a note that is then kept is not
updated until the next retention run.

## Alternatives

- **Whole files over the protocol**: Zammad's people file grows by about 800 bytes a ticket and would pass one message. Rejected.
- **`vault/state`**: see Context. Rejected.
- **The old folder stays writable for an old add-on**: it would undo the rule. Rejected.

## Consequences

The core can forget an account, clear a cache and report the size itself, also while the add-on is off. Going back to an older
Shale after the move makes Zammad fetch everything again, and tickets the retention deleted come back; this is said in the
changelog of the step that moves them.
