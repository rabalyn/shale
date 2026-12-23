# ADR-0087: What an add-on keeps on the computer goes over the protocol

- **Status**: Proposed (*owner*: add-ons write nothing to the disk, Matrix keeps its databases, #1395; the answers to the open questions below: decided by the orchestrator, owner to confirm)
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

## Open questions, with the answers taken here (decided by the orchestrator, owner to confirm)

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

## Alternatives

- **Whole files over the protocol**: Zammad's people file grows by about 800 bytes a ticket and would pass one message. Rejected.
- **`vault/state`**: see Context. Rejected.
- **The old folder stays writable for an old add-on**: it would undo the rule. Rejected.

## Consequences

The core can forget an account, clear a cache and report the size itself, also while the add-on is off. Going back to an older
Shale after the move makes Zammad fetch everything again, and tickets the retention deleted come back; this is said in the
changelog of the step that moves them.
