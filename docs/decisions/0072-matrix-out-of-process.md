# ADR-0072: Matrix out of process: the Matrix backend becomes the add-on `shale-addon-matrix`, the chat UI stays in the core

- **Status**: Proposed (2026-12-12; the open points below are marked "owner decision pending")
- **Date**: 2026-12-12
- **Specs**: EXT-160 to EXT-189 reserved, EXT-160 to EXT-185 used ([`docs/spec/addon-api.md`](../spec/addon-api.md), section "Matrix out of process", all SHOULD BE)
- **Issues**: #1021 (this work); #1118 (size of the base `shale`); #1045 (one crate per add-on); #1044 (add-ons apart); #1046 (sandboxes for Windows and macOS); #1019 and #1031 (AppContainer data folder); #1130 (helper size, later); #1142 (accounts once per app); #1103 (Matrix env test on CI)
- **Builds on**: [ADR-0056](0056-addon-api-source-protocol.md) (add-on API, decisions 3, 5 and 12), [ADR-0055](0055-confinement-at-the-program-chokepoint.md) (confinement), [ADR-0064](0064-network-allowlist-and-socket-relay.md) (allowlist), [ADR-0065](0065-one-connection-broker.md) (one broker)
- **Amends, if accepted**: ADR-0056 on secrets ("no secret to an add-on"): one narrow, named exception (point 1)

## Context

Matrix is built into `shale` behind the cargo feature `matrix` (on by default). It is the largest single piece of the binary.
Measured on the shipped `dist` build (#1118, 2026-12-08): `shale` is 155.7 MB unpacked (about 85.8 MB without Matrix and Typst together);
**Matrix alone is 44.1 MB unpacked and 18.1 MB gzip**; 152 crates leave with the feature (`matrix_sdk` 13.6 MiB, `_crypto`
5.8, `_ui` 5.7, `_sqlite` 5.6). A helper carries its own std, tokio, serde, SQLite and TLS, so it is estimated at 46 to 50 MB
unpacked (19 to 20 MB gzip; to be measured with `scripts/size-report.sh`, BUILD-067 to BUILD-069). The gain is for people
who do not install the add-on, and until #1046 only on Linux. It fits the owner's goals: the base `shale` as small as
possible (#1118), and no speed for size (BUILD-070).

**The seams already exist.** `src/chat/` (about 23.6k lines: data model, view, composer, trust and sign-in UI, the archive
that writes notes, notifications) has **no SDK types** and is always compiled. It talks to the backend through two plain
traits in `src/chat/mod.rs` and `backend.rs`: `ChatSource` (`command(ChatCommand)`, `poll() -> Vec<ChatUpdate>`) and
`RealBackend` (`account(AccountCmd)`, `poll_accounts() -> Vec<AccountEvent>`, `connect(..)`). `src/matrix/` (24 files,
11.2k lines, of which 5.7k are tests) is the only code that touches matrix-sdk. There are 55 `cfg(feature = "matrix")`
lines in 19 files, plus `MatrixSecret` in `secrets.rs`, the Data usage sizes, the CLI `matrix-*` and the redirect question.

**The protocol lacks the chat surface.** `shale-source-protocol` v1 has the room collection kind, list diffs (EXT-011),
blob handles (EXT-025), flow steps with `ConfirmEmoji` and `OpenUrlAndWait`, `net/connect` and `http/request`, `usage`.
It has no typed chat payload, no timeline open or paginate, no chat commands, no trust steps, no media by handle and no
way to hand the OAuth `code` to the add-on.

**Network and secrets are the hard part.** Zammad (the first add-on) has no network at all (EXT-107) and never sees a
credential (EXT-018, EXT-094): the host adds the token to `http/request`. matrix-sdk cannot work that way: it does the
OAuth token exchange and refresh itself, signs its own requests, uploads and downloads large bodies, and keeps the E2EE
store encrypted with a passphrase it must hold. Moving the HTTP and the crypto I/O into the host would be a rewrite of the
SDK's job, which is not feasible.

## Fixed parts (not open)

1. **The chat UI stays core.** Shale draws all UI (ADR-0056). `src/chat/`, the archive, notifications and `fake.rs` (the
   demo account) stay; the base `shale` keeps the chat view. Only `src/matrix/` leaves, into `crates/shale-addon-matrix`
   (library plus the helper `shale-source-matrix`, own tokio runtime). EXT-075's "chat and matrix, one add-on" is
   corrected accordingly.
2. **The host maps, the UI does not change.** A generic `ProtocolChatBackend: RealBackend` and `ProtocolChatSource:
   ChatSource` in the host translate `ChatCommand`, `ChatUpdate`, `AccountCmd` and `AccountEvent` to the protocol. The
   traits and the UI are untouched.
3. **Protocol 1.2, additive**: typed chat payloads (the `EventItem` model as serde types, no I/O); the timeline as a
   collection per (room, thread) with `chat/open`, `chat/close`, `chat/paginate`; one typed `chat/command` request with its
   answers as `changes` and notifications; trust and verification steps (devices, SAS through `ConfirmEmoji`, recovery key,
   key backup); media and uploads **by blob handle** in the host spool (no `Vec<u8>` on the wire); an **OAuth code step**
   that hands the redirect once, to this add-on only; run-time host grants (point 2). Day dividers are drawn host-side from
   `ts`; a local echo that changes id is sent as remove plus insert in one batch; per-frame work reads no add-on file
   (EXT-155) and the tests assert no wall-clock times.
4. **Store migration is a rename, never a copy while open.** `<data>/shale/matrix/<id>/` moves to
   `<data>/shale/addons/matrix/<account>/` once and automatically (like EXT-108) when no client of that account is open;
   the device keys, and so the verification, survive. Old keyring names migrate to `shale-addon/matrix/<account>/..`.
   Tested on a real account in the env stack.
5. **Offline data.** Search, notifications and the archive need chat data while the helper is stopped. The **archive notes
   are the offline copy** (they are notes in the vault); the host index of EXT-011 holds the room list and summaries. The
   timeline itself is not kept by the host.
6. **No `cfg(matrix)` in the core afterwards**, guarded by a test (`tests/matrix_feature.rs` becomes a rule of
   `tests/addon_crates.rs`); the vendored `ruma-*` pin and the E0275 workaround (#840) go with the crate; the emoji table
   used by the composer stays core.

## Open points (all owner decision pending)

### Point 1: secrets (owner decision pending)

matrix-sdk must hold the access and refresh tokens and the store key in the helper's memory.

- **A. The helper holds its own session tokens and store key** (a narrow, named exception to "no secret to an add-on").
  The host keeps them in the add-on keyring layer (EXT-049) and hands the two values to the helper at `account/open`,
  never logged, never in a note, only to the add-on of that name. The recovery key typed in the window reaches the helper
  once, as a one-shot secret. The sign-in password still stays in the host (EXT-094); only the OAuth `code` or the SSO
  `loginToken` goes to the helper, once. **Recommended**: it is the only option that keeps matrix-sdk.
- **B. The host terminates HTTP and signs requests.** The token never leaves the host, but the E2EE and sync I/O of the SDK
  would be rewritten. Not feasible.
- **C. Stay in process.** No exception, no size gain: this is the status quo.

### Point 2: transport (owner decision pending)

- **A. matrix-sdk over a host-opened stream**: `ClientBuilder::http_client` takes a reqwest client with a custom connector
  that yields a `net/connect` stream (kind `tls`); the host resolves, checks and pins (ADR-0065), the helper has no network
  and no resolver. Hosts that appear at run time (delegation `.well-known`, the account service, media hosts) get on the
  account's list through a run-time grant that the host's broker checks with its normal rules (SEC-065, SEC-066).
  **Recommended, if the spike works**; the **L0 spike decides** (a connector that yields a protocol-channel stream, TLS
  done by whom, tokio and SQLite inside the Linux sandbox).
- **B. Fallback: the helper gets its own network, limited to the account's hosts** (an ADR-0065 exception, named and
  visible like git over https): loses the broker's checks for the helper. Only if the spike fails, and then with an
  amendment to ADR-0065.
- **C. An in-helper loopback proxy** feeding `net/connect`: rejected (needs loopback in the sandbox; Windows refuses it,
  ADR-0065 section 3).
- `http/request` does not fit: sync is fine, but uploads and media need large bodies, and the host would have to add
  `Authorization` that the SDK refreshes itself.

### Point 3: Windows and macOS (owner decision pending)

- **A. In process until #1046** (the Zammad precedent, EXT-107). On those two systems the SDK stays linked (no size gain
  there) as a dependency of `shale` on `cfg(any(windows, macos))`, with a second tokio thread (CHAT-003 keeps one
  current-thread runtime for the rest). **Recommended.**
- **B. Wait**: Matrix stays built in everywhere until #1019, #1031 and #1046 are done.

### Point 4: installed by default or opt-in (owner decision pending)

- **A. Opt-in**: a person who wants Matrix installs the add-on (Settings, Add-ons); the first-start prompt does not offer
  it. Full size gain. **Recommended.**
- **B. Default-installed** (offered at first start, like other first-party add-ons): the first run is easier, the
  download is the same, and the base package carries or fetches the helper.

### Point 5: CLI and process model (owner decision pending)

- **CLI `matrix-versions|signin|signout|whoami|accounts`** (used by `tools/matrix-seed` and env tests): **A. keep them as modes of
  the helper binary** (recommended), B. drop them and seed through the protocol.
- **One helper for all accounts** (**A**, recommended: EXT-001 says one process per extension, today's hub is one runtime,
  and it keeps #1142's "accounts once per app") or **B. one helper per account** (isolation per account, more memory,
  against EXT-001).

## Decision (recommended; Proposed until the owner answers)

Move `src/matrix/` into `crates/shale-addon-matrix` as an add-on that runs out of process on Linux and in process on
Windows and macOS until #1046; keep the chat UI in the core; add protocol 1.2 with the surface above; give the helper
its session secret as one named exception (point 1 A); use host-opened `tls` streams with run-time grants (point 2 A)
if the spike L0 proves them, otherwise ask for the ADR-0065 exception (point 2 B); opt-in install; CLI as helper modes;
one helper for all accounts.

Lanes (the spec rows name them): **L0** spike and this ADR, blocks all; **L1** protocol crate; **L2** host core
(`ProtocolChatBackend`, secret handover and migration, dynamic grants, data usage, accounts settings) and **L3** helper
crate in parallel after L1; **L4** remove the cfg sites and add the guard; **L5** env tests (the Matrix stack is the
persistent homelab Synapse, not podman, CHAT-009; the suite runs in process and through the real helper); **L6** user
guide, changelog, screenshots, README and FEATURES.

## Consequences

- The base `shale` loses 44.1 MB unpacked (18.1 MB gzip) once Matrix is an add-on, on Linux; Windows and macOS gain
  nothing until #1046. The add-on download is about as large as the saved part plus its own runtime.
- One named secret exception makes the add-on a more trusted program than Zammad. It stays confined (data folder only,
  no network of its own under point 2 A), and the exception is written in EXT-018's amendment, not left implicit.
- The host gains a generic chat protocol backend; a second chat add-on is possible later without UI work.
- Another crate to build and test in CI (#1045: landings test the affected crates); macOS and Windows compile it in
  process; the `matrix_env` suite stays homelab-only (#1103).
- Risks: a failed spike (point 2 B), seccomp and AppContainer limits for tokio and SQLite WAL in the data folder, and big
  rooms through JSON lines (batching, media through the spool).
- In-flight chat issues (#1142, #1144, #1186, #1214, #1227) touch chat code: they land first or merge into the lanes.
