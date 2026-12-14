# ADR-0077: One SDK for every add-on, two classes of add-ons, a soft version until the extractions settle

- **Status**: Accepted (owner, 2026-12-13; macOS third-party install is the one open question)
- **Date**: 2026-12-13
- **Specs**: EXT-250 to EXT-266 ([`docs/spec/addon-api.md`](../spec/addon-api.md), all SHOULD BE). Rows this ADR amends (done on acceptance, each row carries a note): EXT-072 and EXT-073 (the "no general shared util crate" wording), EXT-006 (the version is fixed only at the freeze), EXT-027 (no install from a file or a URL: changes for third-party only), EXT-030 (the same-tag rule holds for first-class add-ons only)
- **Issues**: #1269 (this decision); #1021 (Matrix extraction, done first), #1237, #1254 (CardDAV), #1239 (LaTeX templates), #1253 (People), #1255 (LDAP), #1024 (Mail), #1022 (Mastodon, Bluesky), #1026 (sinks), #810 (the add-on epic), #993, #1250, #1019, #1046 (the OS sandboxes)
- **Builds on**: [ADR-0055](0055-confinement-at-the-program-chokepoint.md) (confinement at the program chokepoint), [ADR-0056](0056-addon-api-source-protocol.md) (the protocol; amended: "First-party only", decision 8), [ADR-0064](0064-network-allowlist-and-socket-relay.md) (network allowlist), [ADR-0065](0065-one-connection-broker.md) (one connection broker)
- **Related**: ADR-0074 and ADR-0075 are reserved for other work; [ADR-0073](0073-engine-contribution-point.md) and [ADR-0076](0076-people-identities.md) are the two newest add-on decisions

## Context

Six add-ons speak protocol v1 through `shale-source-protocol`: Zammad, CalDAV, XWiki, DokuWiki, Typst, and Matrix (on its branch, #1021). Each writes its own add-on side. Counted with `wc -l` on this branch:

- **The request loop** (`server.rs`): five copies of 190 to 292 lines (Zammad 292, CalDAV 274, DokuWiki 216, Typst 202, XWiki 190), and a sixth of 148 lines for Matrix on its branch.
- **The `Host` trait** (`host.rs`): three near-identical copies (Zammad 39, CalDAV 18, XWiki 39 lines): `call`, `notify`, `cancelled`.
- **The fake host** for tests: three copies (Zammad 404, CalDAV 205, XWiki 436 lines), plus Matrix's `fake.rs` (322 lines on its branch).
- **The fake server**: two copies (Zammad 339, CalDAV 380 lines).

That is about 3,000 duplicated lines, and a fix to the add-on side of the protocol (a cancel, a retry wait, a framing detail) has to be made in each add-on. The shared code that exists is in `shale-source-protocol`, which EXT-072 and EXT-073 allow to hold the wire contract and pure data helpers, and say there is "no general shared util crate".

The protocol crate has grown beyond the wire contract. Next to `framing`, `v1`, `transport` and `validate` it holds domain helpers that only some add-ons use: `ical` (1,133 lines), `dav` (374 plus 88 lines of XML), `tzrule` (322) and `people` (36), by EXT-190, EXT-191, EXT-099 and EXT-114. The crate is 4,084 lines in total, so an add-on that needs none of these still compiles them.

The version is not one number. `ProtocolVersion::CURRENT` is 1.0, and every add-on announces 1.1 with the nine features of `feature::V1_1`; `sinks`, `engines` and `importers` are loose features that "have no minor of their own" (`v1/hello.rs`). More features will come with the planned extractions.

ADR-0056 decision 8 says: "First-party only: only the owner's key signs packages; no third-party extensions for now." EXT-027 lists only packages of the signed index and says there is no install from a file or a URL.

## Decision

Decided by the owner, 2026-12-13:

1. **Two classes of add-ons.**
   - **First-class**: built by the Shale project, signed with the owner's release key, listed in the signed index (EXT-026, EXT-027), trusted. Nothing changes for them (EXT-030: built from the same tag as Shale).
   - **Second-class (third-party)**: installable through Shale from a list of add-ons that gives each one's download location. A downloader in Shale fetches it and plugs it in like a first-class add-on, with a clear warning that it is third-party code, not tested by the Shale project.
   This amends ADR-0056's "First-party only".
2. **An add-on SDK crate, `shale-addon-sdk`, is allowed.** It loosens the "no general shared util crate" wording of EXT-072 and EXT-073, on the owner's condition:
   - it is **compiled into each add-on's own helper executable**, never a shared library loaded at run time (EXT-001 has no dylibs);
   - it covers **only the add-on side of the protocol**, so that a hijacked add-on process gains nothing through it that the add-on did not already have: no host power, no secret, no host code;
   - **the host never depends on it** (owner, 2026-12-13: the goal stands; until #1046 Windows runs the add-ons in process and so links the SDK through them; Linux and macOS, since #1046, link no add-on crate);
   - it depends on **no Shale crate except `shale-source-protocol`**.
   Contents: the request loop and dispatch on stdio, typed `Host` calls, cancellation and retry waits, a manifest builder, one shared fake host, and a conformance test kit every add-on runs.
3. **Split `shale-source-protocol`** into the wire contract and the domain helpers, several small crates, one per domain, used only by the add-ons that need them. By their dependencies in the code: `shale-tzrule` (leaf), `shale-ical` (uses the date helpers of `tzrule`), `shale-dav` (uses `ical::utc_stamp`) and `shale-people` (leaf). Each add-on depends only on the ones it uses (decided by the owner 2026-12-13). The contract crate keeps EXT-076 (it does no I/O).
4. **The version stays soft** while the planned extractions (CardDAV #1237 and #1254, People #1253, LDAP #1255, Mail #1024, Mastodon and Bluesky #1022, sinks #1026, LaTeX templates #1239) find what is missing. Changes may break during that time, because first-class add-ons are built from the same tag as Shale (EXT-030). The version is fixed when those are done: then EXT-006 applies and the loose feature flags (`sinks`, `engines`, `importers`) fold into a numbered version. Only then comes the developer guide for outside developers. **Third-party support is built after the freeze, not before** (decided by the owner 2026-12-13).
5. **Order.** This work comes after the Matrix extraction (#1021) and before every other add-on work, so later add-ons start from the common base. All six add-ons (Zammad, CalDAV, XWiki, DokuWiki, Typst, Matrix) move onto the SDK.

### Why the SDK is safe (decision 2)

The boundary that protects the host is the process and its sandbox (ADR-0055), the allowlist (ADR-0064) and the broker (ADR-0065), none of which the SDK touches. A hijacked add-on already controls its own process, so code that lives in the same process and only speaks the add-on's half of the protocol gives it nothing new. The rules that keep it so:

- the SDK has no `secret`, no file or vault access, no network of its own, and no way to open a connection except the protocol's `net/connect` and `http/request` that the host grants (EXT-018);
- the host cannot be confused by it, because the host validates every incoming message (EXT-005) and never links the SDK, so a bug in the SDK cannot become a bug of the host;
- a guard test checks the dependency list (only `shale-source-protocol`, `serde`, `serde_json`) and the SDK's source for I/O the add-on side does not need.

6. **The SDK's version follows Shale's version until the freeze** (decided by the owner 2026-12-13).
7. **No third-party install before the freeze** (decided by the owner 2026-12-13). The downloader, the install and everything else of third-party support are built after the freeze. A third-party add-on is installed by pasting a release link (a GitHub release or similar) into Shale. There is no owner-signed third-party directory: the only trust anchor is the owner's signing key, which the signing process of the GitHub release builds uses. A public catalogue may come later: a GitHub repo that lists add-ons, one entry per add-on, added by pull request. Shale shows a listed add-on as first-class only when it verifies, on the fly, the owner-key signature of that package. A hijacked catalogue can list things but can never make one first-class.
8. **A third-party id is a UUIDv7** (decided by the owner 2026-12-13). Its embedded timestamp must not be older than the add-on's first release date minus one week, and not later than that release. The author chooses the timestamp, so this is a sanity check, not proof. First-class add-ons keep their short ids, which are reserved.
9. **A known add-ons map** (decided by the owner 2026-12-13): a local file per device that records, for each installed add-on, its id, name, source link, author key fingerprint and first-seen date. Shale warns when a known add-on (same source link or name) shows up with a different UUID, or a known UUID shows up with another key or source. An id change is seen only as abuse.
10. **The downloader is shown on every system** (decided by the owner 2026-12-13). Where the platform's OS sandbox is not built, the install is refused with the reason. The sandboxes of the other platforms are being worked on now.

11. **Key rotation** (decided by the owner 2026-12-13). A third-party author signs with SSHSIG, checked by the same verifier as `update/sshsig.rs` (no new crate). Shale pins the key at first install. A rotation is a statement in the new release, signed by the old key, that names the new key. A lost key means a reinstall, shown with a strong warning in the known add-ons map. No server infrastructure is needed.
12. **Kinds** (decided by the owner 2026-12-13). After the freeze a third-party add-on may be any of the four kinds: source, importer, engine or sink. An engine or a sink needs an extra consent at install and when it is widened, naming exactly which notes or folders it receives, because those kinds get vault content and a sink sends it away.

### Third-party trust rules

Each rule rests on what the code and ADRs already enforce. All six rules are decided by the owner (2026-12-13).

1. **Always out of process, always in the OS sandbox.** A third-party add-on never runs in process (EXT-178, on the Matrix branch #1021, lets Matrix do that on Windows and macOS, first-class only); where the platform's sandbox is not built yet (#993, #1250, #1019, #1046), the install is refused on that platform with the reason (decision 10). Reason: process isolation alone is not enough (ADR-0056 decision 12).
2. **A warning and a lasting mark.** The install names it as third-party, untested code and needs a click; the row in Settings → Add-ons and every view it draws carry a "third-party" mark for good. Reason: consent per EXT-020 and EXT-028, and a person should always know whose code is on screen.
3. **Id namespace** (decision 8, decision 9). A third-party id is a UUIDv7 with the timestamp check; it can never be a first-class id, and the two classes cannot replace each other's package. The known add-ons map warns on a changed id, key or source. Reason: EXT-081 keys the program folder and the state by id, so a clash would let one class overwrite the other.
4. **Integrity** (decision 11). The package has a sha256, and the author's SSHSIG key is pinned at first install; an update signed by another key is refused, except a rotation signed by the old key. Reason: the same check as EXT-026, with the author's key in place of the owner's.
5. **The source** (decision 7). A pasted release link; later possibly a public catalogue repo. Being listed means "found", not "tested", and the catalogue never makes an add-on first-class: only a package that verifies against the owner's key is. EXT-027 ("no install from a file or a URL") changes for third-party add-ons only, when this ADR is accepted.
6. **No third-party install before the freeze** (decision 7). An outside developer should not build against a protocol that may still break. The downloader is built after the freeze and tested against a test add-on.

What a third-party add-on gets is exactly what a first-class one gets: no secret (EXT-018), only the hosts of its manifest (ADR-0064), connections only through the broker (ADR-0065), consent for what it writes (EXT-020), and a capability widening asks again (EXT-028). Third-party status removes nothing from the host's checks and adds the rules above.

## Consequences

- About 3,000 duplicated lines go: the add-on side of the protocol is written, fixed and tested once. A new add-on starts from the SDK and its conformance kit.
- The conformance kit makes "speaks the protocol correctly" a test every add-on runs, first-class and third-party alike; a third-party author can run it before submitting.
- The protocol crate shrinks to the wire contract; an add-on that needs no calendar code no longer compiles it. A pure helper still lives outside the host's reach (EXT-073's second kind), only in its own crate.
- The soft version costs nothing for first-class add-ons (same tag as Shale, EXT-030) but means no outside developer can rely on the API yet; that is why the public directory and the developer guide wait for the freeze.
- Work order: ADR accepted, SDK and the conformance kit, protocol split, the six add-ons moved one by one (each keeps its tests green), the other extractions, the freeze (EXT-006, the guide), and only then the downloader, the install and the third-party rules.
- Rows amended on acceptance: EXT-072 and EXT-073 (name the SDK as allowed under its boundary), EXT-006 (applies from the freeze), EXT-027 (a second list for third-party), EXT-030 (same-tag rule for first-class only). Each carries a note naming this ADR.
- The risk of a shared SDK is one bug in every add-on; that is the price of fixing it in one place, and the fix lands in every add-on at the next release, as all first-class add-ons update with the app.

## Open questions

1. **macOS.** Third-party install there is decided when the macOS sandbox is done.
