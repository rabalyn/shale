# ADR-0056: An add-on API as a versioned Shale Source Protocol between the host and helper executables

- **Status**: Proposed (2026-12-01; nothing is decided until the owner answers the questions at the end)
- **Date**: 2026-12-01
- **Specs**: EXT-001 to EXT-032 ([`docs/spec/addon-api.md`](../spec/addon-api.md), all SHOULD BE)
- **Issues**: #810 (the epic); related: #842 (size and sources as optional plugins), #662 (the CLI and action layer), #705 (Typst), #729 (catalogue licences), #834 (Zammad), #870 (Paperless-ngx), #890 (the addons folder)
- **Report**: [`docs/addon-interface-research.md`](../addon-interface-research.md) (the inventory, the prior art, the threat model; written 2026-11-28)
- **Builds on**: [ADR-0001](0001-spec-driven-development.md), [ADR-0023](0023-auto-update.md) (updates), [ADR-0024](0024-gpl-licence.md) (GPL-3.0-or-later), [ADR-0037](0037-signed-release-files.md) (SSHSIG signed release files), [ADR-0050](0050-cli.md) (the instance socket and action layer), [ADR-0053](0053-typst-engine.md) (Typst built in, until this epic)
- **Related**: ADR-0055 (the addons folder in a vault, `docs/decisions/0055-addons-folder.md` on the batch branch `dev/batch-2026-11-28`; see "Relation to ADR-0055")

## Context

Shale carries large optional features inside one binary: Matrix, mail (IMAP/SMTP), CalDAV, Mastodon,
Bluesky, Typst, LaTeX templates, git sync and the site publish. The owner (#810, 2026-11-27) wants them
mappable onto a generic add-on API and shippable as separate packages, so that people choose which
code they run. The research ([`docs/addon-interface-research.md`](../addon-interface-research.md))
found:

- Only Matrix and Typst bring heavy crates. Mail, CalDAV and social are hand-written on `curl` and
  rustls, so moving them out buys **isolation and choice**, not size (#842). The size of Matrix is not
  measured yet.
- The core depends on the sources: the HTTP layer, the clock, the OAuth loopback and small helpers live
  inside source modules (research 2.2). Nine closed enums list the sources (research 2.3).
- The chat/Matrix seam (`ChatSource`, `RealBackend`, a waker only) already has the shape of a protocol.
- A boundary cannot be sandboxed after the fact (Obsidian), and an ABI freezes the domain model
  (libpurple). The boundary must be chosen now.

## Options

1. **Cargo features with separate release builds.** Cheapest; no new code. People who want Matrix
   download another build; every combination is its own release. No isolation, no choice at runtime.
2. **Native dynamic libraries with a C ABI** (`abi_stable`, `stabby`). No isolation, no stable Rust ABI,
   two tokio runtimes in one process, a frozen domain model. Ruled out by the research.
3. **Out-of-process helper executables speaking a versioned protocol** (this proposal). Isolation by
   process, crash safety, any language, reuses the JSON-RPC line framing of the instance socket
   (ADR-0050) and the action layer (#662). Costs a host runtime, a protocol crate and the
   registries.
4. **WASM components (WASI 0.3, wasmtime).** The right boundary for third parties (capability
   grants, one `.wasm` for every OS). Not feasible for our own stack today: matrix-sdk, aws-lc-rs and
   IMAP STARTTLS do not run on WASI, and `wasi-tls` is at Phase 1.

## Decision (proposed)

Option 3 for first-party add-ons, option 4 later for third parties on the same semantics, never
option 2.

1. **The Shale Source Protocol (SSP).** Each source is an executable `shale-source-<id>` that the host
   starts lazily and supervises (heartbeat, restart with backoff, a banner on a crash loop). They speak
   JSON-RPC 2.0, one JSON object per line (the limits of the instance socket), in both directions. The
   protocol is versioned (`MAJOR.MINOR`) apart from Shale's version; a `hello` carries the protocol
   range and a feature list, the highest common major wins, and a feature is used only when both sides
   list it. Within a major only additive changes are allowed; the host keeps an adapter for the
   previous major for 12 months or two minors, whichever is longer. One crate, `shale-source-protocol`,
   holds the types; an in-process transport of the same protocol lets the interface be built and
   tested before any source leaves the binary.
2. **Shale draws all UI.** Add-ons supply data and declarative contributions (a settings schema, sign-in
   step flows, actions, compose forms). The host draws family views: message, event, conversation,
   post, ticket, and (from #870) **document**. Payloads use standards where they exist (RFC 5322,
   iCalendar, vCard); an unknown family still gets a generic list, detail, search and notifications.
3. **The host keeps the dangerous powers:** the keyring (namespaced `shale-addon/<id>/<account>/<name>`,
   readable only through a handle bound to the account), OAuth with its loopback listener, GPG, the
   browser, and **every write to the vault**. An add-on never reads or writes the vault: it *proposes*
   items, and the import pipeline and its consent rules decide. Blobs never travel in messages; they
   pass as handles to files in a host spool.
4. **Each add-on owns its data; the host keeps a projection.** The authoritative store (SQLite, the
   Matrix crypto store, `.eml` files) is the add-on's, in `<data>/shale/addons/<id>/`. The host keeps an
   index of envelopes and search text from batched, token-based `changes`, so lists, search and
   notifications work offline and while the helper is stopped.
5. **Two additions from the Paperless-ngx work (#870):**
   - a **link-completion contribution point**: an add-on's `remote_search` feeds `[[` completion behind
     a prefix (`link_assist`), next to the search-picker `Kind` registry;
   - a **document family**: a stored file with title, created date, correspondent, type and tags, fetched
     as a blob that the host writes into the vault, and an `upload` action that takes a host-provided
     blob handle, so the add-on never reads the vault.
6. **Packages.** `shale-addon-<id>-<ver>-<os>-<arch>.tar.gz` with `manifest.toml`, `.sha256` and an
   SSHSIG `.sig` (`update/sshsig.rs`, namespace `shale-addon/<id>/<ver>/<target>`), listed in a signed
   `addons.json` whose version only goes up and that expires. First-party add-ons are built from the
   same tag as Shale and updated with it.
7. **Security layers, built up over time:** process isolation and a cleaned environment first (every
   OS); Landlock and seccomp on Linux; AppContainer on Windows; host-opened, per-host network
   grants later; WASM for third parties.
8. **Migration order** (each step pays off even if no source leaves):
   0. measure the size (#842: `--features matrix`, with and without `typst`);
   1. move the generic services (HTTP, time, OAuth, small helpers, a namespaced secrets API) into the core;
   2. turn the closed enums into registries;
   3. the protocol crate and a host runtime with an in-process transport, chat/Matrix first;
   4. Matrix out of process;
   5. Mastodon and Bluesky;
   6. CalDAV;
   7. mail;
   8. new sources (Zammad, Paperless-ngx) are written against the protocol from the start, once 1 to 3 exist;
   9. the third-party WASM tier.

   Typst, LaTeX, git sync and the site publish are not sources (an *engine* and a *sink* kind); the
   transport and package rules can carry them later, the data model of this record is for sources only.
9. **No code until the owner gives the go** (#810). This record and its rows change no behaviour.

## Relation to ADR-0055 (the addons folder)

ADR-0055 (Accepted 2026-11-30, #890; on the batch branch `dev/batch-2026-11-28`, not landed when this
was written) puts **everything a source brings into a vault** below one folder, `addons/` by default,
in one dated layout. It is about **where notes and files land in the vault**; this record is about
**how a source's code is packaged, started and talked to**. They fit together:

- The notes and files an add-on proposes are written by the host into that source's folder below the
  vault's addons folder, with ADR-0055's checks (no escape, resolved paths, VAULT-026 names) applied by
  the host, not trusted to the add-on. The folder name (`Mail`, `Zammad-Tickets`, ...) would come from
  the manifest as the default (ADR-0055 1.3 lists the built-in ones).
- An add-on's own store is **not** in the vault: `<data>/shale/addons/<id>/` (device-local, ADR-0005),
  so it is not synced, indexed or published.
- ADR-0055's rules for ignore, push check, publishing and personal data ("below the addons folder")
  then apply to add-ons without per-add-on code, which is the reason the two records agree.
- **A word clash.** ADR-0055 calls the content of one source an "addon" (`ADDON-*` rows, the setting
  "addons folder"). This record calls the installable package an "add-on". The specs use different
  prefixes (`ADDON-` there, `EXT-` here) and the user guide must use one word for each; see question 16.

## Consequences

- **Good:** isolation and crash safety for parsers of hostile input (MIME, IMAP, Matrix); optional
  features become optional downloads; one place where new sources plug in; the rows of ADR-0055 hold
  for add-ons without extra code; the protocol can be tested with a fake host and the existing podman
  stacks.
- **Cost:** a large refactor before any gain (steps 1 to 3 are most of the work); the total download
  *grows* (each helper carries its own std, TLS and SQLite); a protocol is a long promise (the
  versioning rules above are how it is kept); signing and packaging scripts; macOS needs Developer ID
  and notarization for helpers downloaded apart from the app (question 6).
- **Risk:** the closed sets (research 2.3) touch nearly every module; the order above makes each step a
  shippable refactor on its own. IMAP LOGIN and the Matrix store key must reach the helper in v1 (the
  honest limit of the secrets broker, question 5).

## Open questions for the owner

Each is answerable; the recommendation is the research's.

1. **The boundary.** Helper executables for first-party add-ons, WASM components later for third
   parties, native dynamic libraries never: yes or no? (Recommended: yes.)
2. **The wire format of v1.** JSON lines (debuggable, matches the socket and MCP) or CBOR (smaller, binary
   blobs inline)? (Recommended: JSON.)
3. **Who draws.** Only the host draws, in family views, and add-ons never ship UI: yes or no? If no, which
   surface may an add-on draw (a panel, a webview)? (Recommended: host only.)
4. **Search and lists.** The host keeps a projection index per add-on fed by `changes` (works offline, one
   search path), or search is delegated to the add-on? (Recommended: host index, plus optional
   `remote_search`.)
5. **Secrets in v1.** Ship a scoped `secret/get` (the add-on sees its own IMAP password and store key) and
   move to host-opened connections later, or wait for host-opened connections before the first add-on
   release? (Recommended: scoped `secret/get` first.)
6. **macOS and separately downloaded helpers.** Buy Developer ID and notarize helpers, or ship the
   first-party helpers only inside the app bundle (today's ad-hoc signing, ADR-0023) and not as separate
   downloads on macOS? (Recommended: Developer ID before the first separate download.)
7. **Zammad (#834).** Finish it in the core now and move it onto the protocol later, or hold it as the
   first source written against the protocol (it then waits for migration steps 1 to 3)?
8. **Licence of the SDK and the `shale-source-protocol` crate.** GPL-3.0-or-later like Shale, GPL with a
   linking exception, or a permissive licence (MIT or Apache-2.0) so that proprietary third-party
   add-ons are possible? Are proprietary add-ons wanted at all?
9. **Vault read access.** Never, or a scoped read capability later (for example "attach a note to a mail"),
   granted per add-on and per folder?
10. **Discovery, install and update.** A Settings page "Add-ons" listing the packages of the signed index,
    with install, update and remove: yes? Are first-party add-ons updated together with the app
    (recommended) or independently? May a user add a package from a file or a URL (a developer mode), or
    only from the signed index?
11. **A vault that needs a missing add-on.** Archived notes stay plain Markdown. Deep links
    (`shale://source/<id>/...`) and saved tabs show "needs add-on X" with an install button
    (recommended). Should a vault also record the add-ons it uses (a `requires` list in
    `.shale/settings.json`) so that a second device offers to install them?
12. **Scope of the epic.** Sources only for now (recommended), or do the engine kind (Typst, LaTeX
    templates) and the sink kind (git sync, site publish) belong to the first protocol version? Does
    Typst (ADR-0053) move out at all, given that it is a library and not a source?
13. **Paperless-ngx (#870) contribution points.** (a) Is `link_assist` keyed by a prefix the add-on's
    manifest declares, and what happens on a clash between two add-ons (first installed wins, the user
    remaps, or the install is refused)? (b) Is the document family as drawn here enough: title, created
    date, correspondent, type, tags, a downloaded blob that the host writes into the vault, an `upload`
    action on a host blob handle? (c) May the host write a fetched document into the vault only after a
    consent step, as for mail import?
14. **The compatibility window.** Keep the previous protocol major for 12 months or two Shale minors,
    whichever is longer: agreed, or another period?
15. **Measure first.** Run the size report with `--features matrix` and with and without `typst` (migration
    step 0) before this record is Accepted, so the decision knows what leaves the binary?
16. **One word for each thing.** ADR-0055's "addon" is the content a source puts into a vault; this
    record's "add-on" is the installable package. Rename one in user-facing text (for example "source
    folders" for the first, or "extensions" for the second), or keep both and say so in the guide?
17. **Sandbox timeline.** Is process isolation plus a cleaned environment enough for the first release of
    an add-on, with Landlock and AppContainer as later work (recommended), or must the Linux and Windows
    sandboxes ship with the first one?
18. **Third parties.** Are third-party add-ons wanted at all? If so, who signs: only the owner's key
    (recommended at first), or also keys the user chooses to trust?
19. **Flatpak.** Stay a non-target (BUILD-025), so the in-app installer is on everywhere?
20. **Source folder names.** The default folder below the addons folder (ADR-0055 1.3) for a new
    add-on comes from its manifest, and the user may change it in Settings: agreed?
