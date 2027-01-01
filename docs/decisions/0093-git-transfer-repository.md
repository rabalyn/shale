# ADR-0093: The git that talks to a server works in a repository of its own, never in the vault

- **Status**: Accepted (2026-12-30, *owner*: "yes, build it for all three"). Being built.
- **Date**: 2026-12-30
- **Issues**: #1807; related: #1250 (the connection broker on Windows), #1257 (ssh on Windows)
- **Specs**: SEC-121, SEC-122 ([`docs/spec/features.md`](../spec/features.md)), SYNC-251 to SYNC-254 ([`docs/spec/vault-and-files.md`](../spec/vault-and-files.md))
- **Builds on**: [ADR-0055](0055-confinement-at-the-program-chokepoint.md) (policies), [ADR-0065](0065-one-connection-broker.md) (the connection broker)

## Context

A sync ran `git fetch` and `git push` in the vault. That git needs the network and writes to `.git` and to the person's credential file. On Windows a program that writes outside the temporary folder can't be in the sandbox, and the connection broker only serves programs that are. So a sync over https failed there for every vault of a person (the tests had their vaults in the temporary folder and didn't see it).

The owner doesn't want a different design per system, and no weaker protection on one of them.

## Decision

A fetch or a push has three parts, the same on Linux, macOS and Windows.

1. **Prepare**, without a network. Shale makes a new repository in a private folder of this run. It writes the files itself: the positions of the branches, and the object folder of the vault as a place to read from. A local git in the vault says which settings count there, and Shale hands on the few that the way to the server needs.
2. **Transfer**, with the network and in the sandbox. Git works in that folder and may write nowhere else.
3. **Take over**, without a network. No git runs in the folder any more, its files are data. A local git in the vault reads each pack with `git index-pack`, checks that nothing is missing, and only then moves the positions, each from the value it had at the start. A name that git doesn't allow, or another boundary of a shallow history, refuses everything; only the tracking positions of the remote move.

**Logins.** That git gets no credential file and starts no credential helper. It asks Shale over the password channel. Shale answers only for the server of the run, asks the person's helpers with a local `git credential fill`, and tells them `approve` or `reject` afterwards, except for a login that Shale's own askpass gave a part of, which no helper hears of; a refused login that the `store` helper cannot remove from inside the sandbox is removed by Shale the way that helper does it (SEC-122).

## Consequences

- A sync of one commit takes about a quarter of a second longer (measured on Windows: 337 to 387 ms against 105 to 133 ms), and what is downloaded is on the disk twice until the run ends. So the folder of the run is in the person's cache folder: the temporary folder of many Linux systems is in the memory. On Windows the temporary folder is on the disk, in the person's profile, and it is used there.
- `git index-pack` is called without `--strict`: old vaults with harmless faults in their history (a wrong time zone) sync as before. A damaged pack is refused.
- On Windows the object files of the vault have a read permission for the length of the run.
- A vault that borrows objects of another repository isn't synced: the file that says so could name any folder.
- A credential helper has no network, as before on Linux and macOS (SEC-071). A login that ran out can't be renewed during a sync; the person signs in again.
- A proxy of git's own configuration (`http.proxy`, `core.gitProxy`) isn't handed on: the connection broker is the only way out, and it uses the system's proxy.

## Not chosen

- **The network git may write to `.git`**: it could write settings there that the next local git obeys.
- **A weaker rule on Windows alone**: it would be a second design, with less protection.
