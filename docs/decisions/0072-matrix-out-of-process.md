# ADR-0072: Matrix out of process: the Matrix backend becomes the add-on `shale-addon-matrix`, the chat UI stays in the core

- **Status**: Accepted (2026-12-12, owner decisions on #1021; decision 2 settled on 2026-12-13)
- **Date**: 2026-12-12
- **Specs**: EXT-160 to EXT-189 reserved, EXT-160 to EXT-185 used ([`docs/spec/addon-api.md`](../spec/addon-api.md), section "Matrix out of process", all SHOULD BE)
- **Issues**: #1021 (this work); #1118 (size of the base `shale`); #1045 (one crate per add-on); #1044 (add-ons apart); #1046 (sandboxes for Windows and macOS); #1019 and #1031 (AppContainer data folder); #1130 (helper size, later); #1142 (accounts once per app); #1103 (Matrix env test on CI)
- **Builds on**: [ADR-0056](0056-addon-api-source-protocol.md) (add-on API, decisions 3, 5 and 12), [ADR-0055](0055-confinement-at-the-program-chokepoint.md) (confinement), [ADR-0064](0064-network-allowlist-and-socket-relay.md) (allowlist), [ADR-0065](0065-one-connection-broker.md) (one broker)
- **Amends**: ADR-0056 on secrets ("no secret to an add-on"): one narrow, named exception (decision 1)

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
   that hands the redirect once, to this add-on only; run-time host grants (decision 2). Day dividers are drawn host-side from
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

## Decisions of the owner (2026-12-12)

The owner answered the five open points on 2026-12-12. The chosen option comes first; the others are in "Options".

1. **Secrets (M1): yes.** The helper holds its own session tokens and store key, as one named exception to "no secret to
   an add-on" (amends ADR-0056). The host keeps them in the add-on keyring layer (EXT-049) and hands the two values to the
   helper at `account/open`, never logged, never in a note, only to the add-on of that name. The recovery key typed in the
   window reaches the helper once, as a one-shot secret. The sign-in password stays in the host (EXT-094); only the OAuth
   `code` or the SSO `loginToken` goes to the helper, once.
2. **Transport (M2): "Own limited network"** (decided by the owner on 2026-12-13 on #1021; this is the fallback of the
   first answer of 2026-12-12). The Matrix helper opens its own network connections, **limited to the hosts of the
   account**: the homeserver, the account service (MAS, OAuth 2.0) and the media host. There is no patched reqwest,
   nothing is vendored for it, and there are no host-opened `net/connect` streams for Matrix. matrix-sdk keeps its stock
   reqwest and does its own TLS (see "How the limit is enforced"). It is a named, visible exception to ADR-0065
   section 3 ("an extension has no network"), shown in the UI like git over https. The first choice of 2026-12-12
   (matrix-sdk over host-opened `tls` streams through a custom reqwest connector, with run-time grants) is not used.
3. **Windows and macOS (M3): yes.** Matrix stays in process there until #1046 (the Zammad precedent, EXT-107): the SDK stays
   linked as a dependency of `shale` on `cfg(any(windows, macos))`, with a second tokio thread (CHAT-003 keeps one
   current-thread runtime for the rest). No size gain there until #1046.
   *Amended (#1046, 2026-12-14): macOS runs the helper out of process behind the broker, under the Seatbelt profile of EXT-079
   (run on macOS 27.2 arm64); only Windows keeps the in-process route, on `cfg(windows)`.*
4. **Install mode (M4, changed by the owner): the add-on is not installed by default.** Wherever Matrix would appear (the
   chat view, the accounts list, Settings, a `shale://` matrix link) Shale shows a note with a button, "Click here to open
   the install and setup of Matrix". The button opens the add-on's install and setup inside Shale. A `matrix-*` command run
   without the add-on prints the same hint plus the command that installs it and exits non-zero (exit 1, `Exit::Failed`:
   the CLI has no exit code for a missing add-on, and the stderr text says which add-on). The texts are i18n keys.
5. **CLI and process model (M4): the `matrix-versions|signin|signout|whoami|accounts` commands stay** (used by
   `tools/matrix-seed` and the env tests), as modes of the helper binary reachable through `shale`; **one helper serves all
   accounts** (EXT-001, today's hub is one runtime, #1142's "accounts once per app").

## Spike result (L0, EXT-160)

The spike's transport finding: matrix-sdk 0.20 cannot be given a host-opened stream through a custom reqwest connector
without a **patched reqwest** (a vendored fork to maintain next to the other vendored crates, BUILD-044). That is why the
owner chose the fallback of decision 2 on 2026-12-13 ("Own limited network"). Nothing of reqwest is patched or vendored for
Matrix.

## How the limit is enforced

What exists today (read in the code, 2026-12-13):

- **The sandbox limits only on/off and TCP ports, never hosts.** `Policy` has `network` and `ports` (`src/sandbox.rs:50-52`);
  Landlock ABI 4 allows connecting to the listed ports (`src/sandbox.rs:496-521`), the macOS profile lists ports
  (`src/sandbox.rs:694-708`), the AppContainer has the `internetClient` capability (`src/sandbox/appcontainer.rs:64-83`).
  `extension_helper(exe, data, network, ports)` (`src/sandbox/policies.rs:296-312`) is called as
  `extension_helper(exe, data, caps.network, &[])` (`src/extension/sandbox.rs:16`): `network: true` with no ports means **any
  host**. So the policy alone cannot do "only these hosts".
- **The connection broker limits hosts.** A confined program gets no network and no resolver (an empty network namespace)
  and one unix socket, the endpoint of `shale --broker` (`src/sandbox/policies/broker.rs:45-51`, `through`), created per
  sandbox with that sandbox's `Grant` (`src/broker/endpoint.rs:74`, `src/program/brokered.rs:83-119`,
  `src/program.rs:125-133` `confined_net_with`). The broker speaks strict SOCKS5 (`src/broker/socks.rs`), checks the host and
  port against the grant (`src/broker/session.rs:194`, `ctx.grant.check`), resolves once, checks and pins every address,
  and checks that the TLS ClientHello's `server_name` is the requested host (`src/broker/sni.rs`, SEC-074; domain
  fronting). Git, curl and ssh use it today (SEC-071).

The mechanism for the helper is the second one: the helper keeps `network: false`, gets the broker endpoint with a
`Grant` of the account's hosts, and its connector dials the broker's socket and asks for each host and port itself
(SOCKS5; `socks::connect` is the client half that `shale --relay` already uses). The broker, not the helper, resolves and
connects; a host outside the grant is refused (`NOT_ALLOWED`). **What does not exist yet:** extension helpers are not
started through `confined_net` (they use `extension_helper` directly); the helper's HTTP client has to dial a unix
socket (reqwest does not take a unix-socket SOCKS proxy, and a way to do this without patching reqwest must be shown
before L3 builds on it); and the broker's grant must be able to grow at run time (below). On Windows and macOS the
helper runs in process until #1046 (decision 3), so the same limit is a Shale-internal connector there, not a sandbox
rule.

**The list of hosts.** The grant starts with the homeserver of the account (from its address, or the delegation
`.well-known`), the account service (MAS, from the homeserver's OAuth metadata) and the media host (the homeserver, or
its configured media host). Hosts that appear while the account is open are added by a request of the helper to the host
(the protocol feature `net-allow`, EXT-172), which checks each one with the broker's normal rules (address
classification and pinning, SEC-065, SEC-066) before the broker's grant takes it. The list is shown in the UI.

**A redirect to another host.** The helper does not follow a redirect to a host that is not in the grant: the broker
answers `NOT_ALLOWED`, the request fails and the add-on is told why. A redirect to a host that is on the list may be
followed, and the `Authorization` header is dropped on a redirect to another host (as in SEC-066). A new host is only
ever added through the `net-allow` request, never by the redirect itself.

## Options (not chosen, kept for the record)

- **Secrets.** B: the host terminates HTTP and signs requests; the token never leaves the host, but the E2EE and sync I/O of
  the SDK would be rewritten (not feasible). C: stay in process; no exception, no size gain.
- **Transport.** Host-opened `net/connect` streams (kind `tls`) through a custom reqwest connector were the first
  choice; the spike showed a patched reqwest would be needed, so the owner chose the helper's own limited network
  (decision 2, 2026-12-13). An in-helper loopback proxy feeding `net/connect` is rejected (needs loopback in the sandbox; Windows refuses it,
  ADR-0065 section 3). `http/request` does not fit: uploads and media need large bodies, and the SDK refreshes its own
  `Authorization`.
- **Windows and macOS.** Wait: keep Matrix built in everywhere until #1019, #1031 and #1046 are done.
- **Install mode.** Default-installed, offered at first start (easier first run, but the base package carries or fetches
  the helper): rejected by the owner.
- **CLI.** Drop the commands and seed through the protocol: rejected. One helper per account (isolation per account, more
  memory, against EXT-001): rejected.

## Decision

Move `src/matrix/` into `crates/shale-addon-matrix` as an add-on that runs out of process on Linux and in process on
Windows and macOS until #1046; keep the chat UI in the core; add protocol 1.2 with the surface above; give the helper its
session secret as one named exception; give the helper its own network limited to the account's hosts (decision 2, owner
2026-12-13: "Own limited network"; no patched reqwest, no `net/connect` for Matrix); install on request, with the install note and button wherever
Matrix would appear; the CLI commands stay; one helper for all accounts.

Lanes (the spec rows name them): **L0** spike and this ADR (done), blocks all; **L1** protocol crate; **L2** host core
(`ProtocolChatBackend`, secret handover and migration, dynamic grants, data usage, accounts settings, the install note) and
**L3** helper crate in parallel after L1; **L4** remove the cfg sites and add the guard; **L5** env tests (the Matrix stack
is the persistent homelab Synapse, not podman, CHAT-009; the suite runs in process and through the real helper); **L6**
user guide, changelog, screenshots, README and FEATURES.

## Consequences

- The base `shale` loses 44.1 MB unpacked (18.1 MB gzip) once Matrix is an add-on, on Linux; Windows and macOS gain
  nothing until #1046. The add-on download is about as large as the saved part plus its own runtime.
- One named secret exception makes the add-on a more trusted program than Zammad. It stays confined (data folder only;
  its network is limited to the account's hosts, decision 2), and the exception is written in EXT-018's amendment, not left implicit.
- The helper is the first extension with a network of its own: ADR-0065 section 3 and SEC-078 get one named exception
  (EXT-173), shown in the UI. Content can leave for an allowed host (ADR-0065 5.8); a compromised helper holds the
  session tokens (decision 1) and can use them against the account's own hosts only.
- The host gains a generic chat protocol backend; a second chat add-on is possible later without UI work.
- Another crate to build and test in CI (#1045: landings test the affected crates); macOS and Windows compile it in
  process; the `matrix_env` suite stays homelab-only (#1103).
- Risks: the host limit is not built yet for an extension helper (see "How the limit is enforced": the sandbox alone
  limits ports, not hosts), and the helper needs a connector that dials the broker's socket (lane work, L2 and L3);
  redirects and run-time hosts (below); seccomp and AppContainer limits for tokio and SQLite WAL in the data folder, and big
  rooms through JSON lines (batching, media through the spool).
- In-flight chat issues (#1142, #1144, #1186, #1214, #1227) touch chat code: they land first or merge into the lanes.
