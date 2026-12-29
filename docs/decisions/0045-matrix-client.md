# ADR-0045: The Matrix client: tokio on one thread, aws-lc-rs instead of ring, a cargo feature, a stack on the homelab

- **Status**: Accepted (2026-11-26; the owner's decisions on #758, epic #764); amended by [ADR-0072](0072-matrix-out-of-process.md) (2026-12-12): the client is no longer a cargo feature running on a tokio thread inside Shale but the Matrix add-on, a helper program behind the connection broker on Linux and in process on Windows and macOS until their sandboxes are verified (#1021)
- **Date**: 2026-11-26
- **Specs**: CHAT-001 to CHAT-009 ([`docs/spec/chat.md`](../spec/chat.md))
- **Issues**: #758 (groundwork), epic #764
- **Amends**: [ADR-0012](0012-social-feeds.md) ("no async runtime"), [ADR-0037](0037-signed-release-files.md) (the signature check uses `aws-lc-rs`, not `ring`)
- **Builds on**: [ADR-0006](0006-engineering-baseline.md) (background jobs, structure), [ADR-0001](0001-spec-driven-development.md)

## Context

Shale gets an embedded Matrix client with end-to-end encryption (epic #764; phase 1 is read-only). The
Matrix Rust SDK (`matrix-sdk`, with `vodozemac` for Olm and Megolm) is the only complete client library that
exists: writing the encryption, the sliding sync and the OAuth 2.0 sign-in ourselves is out of the question. It
brings things Shale did not have until now:

- **An async runtime.** The SDK is async through and through (`tokio`). ADR-0012 kept Shale light: "no async
  runtime and no TLS or OAuth crates"; since then Shale has grown its own TLS stack for mail (rustls, with `ring`) and
  OAuth, but nothing async.
- **A second crypto implementation.** `matrix-sdk` builds its HTTP client (`reqwest 0.13`) on rustls with the
  `aws-lc-rs` provider; Shale's rustls used `ring`. Two providers in one binary means two C/assembly code bases
  for the same primitives (AES-GCM, SHA-2, Ed25519, RSA, ECDSA), two sets of advisories, and a TLS stack whose
  provider depends on a feature flag that only one side sets.
- **Another SQLite user.** `matrix-sdk-sqlite` 0.20 needs `rusqlite ^0.41.1`; Cargo links one `libsqlite3-sys`,
  and Shale was on `rusqlite 0.42`.
- **Build time and size.** `matrix-sdk` and `ruma` are big crates.
- **A test stack that is heavy.** A real server with end-to-end encrypted rooms is Synapse behind the Matrix
  Authentication Service (MAS) with an identity provider (Keycloak): too much for one of the podman stacks of
  `tests/` that a landing starts.

## Decision

1. **tokio is allowed for Matrix, and only there, on one thread.** `src/matrix/` is the only code that uses
   `tokio`. `matrix::MatrixHandle::spawn` starts one std thread (`shale-matrix`) that runs a tokio
   **current-thread** runtime (what the SDK needs is a place to run its tasks while it waits for the network, so a
   multi-thread pool would only add threads that the "one thread" rule then has to explain; the SDK spawns its own
   tasks onto whatever runtime it is on). The window talks to it through two channels, the way it already
   talks to `jobs.rs` jobs: commands go in on an unbounded channel (a `send` never blocks), events come out on a
   std channel that the frame polls (`try_recv`), and the thread calls a `notify` function (a repaint request) after
   queuing one. Every command is a task of its own, so a slow server holds up nothing. Dropping the handle ends the
   thread, cancelling what is under way. Only the tokio features `rt` and `sync` are used by Shale's own code
   (`matrix-sdk` and `reqwest` add what they need). ADR-0012's sentence is amended: *Shale has no async runtime
   outside the Matrix thread.* Everything else (mail, feeds, CalDAV, jobs) stays on threads and blocking calls
   (ADR-0006 §3, `jobs.rs`).
2. **`ring` is replaced by `aws-lc-rs` across Shale, so one crypto implementation ships.** The rustls provider
   (`rustls` with `aws_lc_rs`, in `mail/imap_client.rs`, `mail/oauth.rs` and the mail tests), SHA-256 and SHA-512
   (`pdf/tex/archive.rs`, `site_export/`, `userguide.rs`, `update/sshsig.rs`), the Ed25519 check of update
   signatures (`aws_lc_rs::signature::{UnparsedPublicKey, ED25519}`: the same API shape as `ring`'s, and the same
   verification; every test of `update/sshsig.rs`, including the one against a real `ssh-keygen` signature, passes
   unchanged) and `rcgen` of the tests. After it `cargo tree -i ring` finds nothing, in the default build and with
   `--features matrix` (`Cargo.lock` still lists `ring` as an optional dependency of `rustls-webpki` and
   `quinn-proto`, which Cargo records for every feature of the crates it resolves; no build compiles it).
   Why aws-lc-rs and not the other way (the SDK on `ring`): `matrix-sdk`'s `rustls-aws-lc-rs` feature is the one
   its authors build and test, and `reqwest` 0.13 ships its `rustls` feature on aws-lc-rs; a `ring` provider would be
   the odd one out in the SDK's tree. The price is a C and assembly library (`aws-lc-sys`) instead of `ring`'s: it
   builds with a C compiler on Linux and macOS (`zig cc` in `scripts/cross-check.sh`), with `mingw-w64-gcc` for
   `x86_64-pc-windows-gnu`, and with the prebuilt NASM objects of `aws-lc-rs`'s `prebuilt-nasm` feature (on by default)
   for MSVC, so no NASM is needed. **FIPS is not a goal**: the `fips` feature of aws-lc-rs stays off.
3. **`rusqlite` 0.42 becomes 0.41.1.** Cargo cannot link two `libsqlite3-sys`, and `matrix-sdk-sqlite` needs
   `^0.41.1`. Shale's own use of `rusqlite` (mail store, search index) compiled and passed unchanged. The
   bundled SQLite stays.
4. **`matrix-sdk` 0.20 is behind the cargo feature `matrix`.** Features of the SDK, chosen on purpose and without
   defaults: `e2e-encryption`, `automatic-room-key-forwarding`, `sqlite` and `bundled-sqlite` (the stores, SQLite
   compiled in as `rusqlite` does), `rustls-aws-lc-rs` (TLS; no OpenSSL, no native-tls). OAuth 2.0 is part of the
   crate in 0.20 (the `experimental-oidc` feature of older versions is gone). `matrix-sdk-ui` 0.20
   (the sync service, the room list, the space service and the timelines, with its `rustls-aws-lc-rs` feature
   and no default features) joined with the Chat view (#761, CHAT-150), together with `futures-util` for its
   streams; `cargo tree -i ring` still finds nothing. One `MatrixHandle` serves all accounts (one thread, one
   runtime): the chat of each account is tasks on it, so a second account costs no thread. The feature is **off in a dev build** (the build
   time below) and **on** wherever something ships or is checked: the `dist` builds of
   `.github/workflows/build.yml`, the checks of `main-check.yml`, the Forgejo CI (clippy, build, test, coverage),
   `scripts/land.sh` (clippy and `cargo test --features matrix -- matrix:: chat::` on every landing, the release test
   with the feature) and `scripts/cross-check.sh` (clippy for Windows and macOS with and without it): CHAT-008.
5. **The test stack is on the homelab, not a podman stack in `tests/`.** An exception to DEV-005 ("external
   behaviour is tested against a real server in a podman test stack"). The stack (Synapse, MAS, Keycloak, with
   seeded end-to-end encrypted rooms) is deployed by gaia-ansible on `home-lab-lnx`, on the LAN only, at
   `matrix-test.home.rabalyn.de` (homeserver), `auth-test.home.rabalyn.de` (MAS) and `sso-test.home.rabalyn.de`
   (Keycloak). The owner wants one persistent stack for the tests *and* for trying the client by hand; seeding
   encrypted history and verified devices is slow, so starting a fresh one per landing is not an option. The cost: the tests
   that need it cannot run where the homelab is not reachable (CI on GitHub, other people's checkouts); they are
   ignored by default like the other real-server suites and are meant to skip with a note.
6. **Secrets never reach `Debug` or a log.** The commands and events are `Debug`; the ones that will carry a
   password, a token or a recovery key (#759, #760) implement `Debug` by hand without the value (CHAT-005).

## Measurements

Machine: the owner's workstation (28 cores, 31 GB RAM, Linux, cargo/rustc 1.100.0, `CARGO_BUILD_JOBS=8` through the
build-slot wrapper, other builds of other sessions running at the same time, so the absolute times are higher than on an idle
machine; compare the rows with each other). Clean = empty `target/`; incremental = `touch src/main.rs` and `cargo build`.

| Build (`--locked`, a fresh `CARGO_TARGET_DIR` each) | Clean | Incremental |
|---|---:|---:|
| dev, before (ring, rusqlite 0.42) | 2 min 57 s | 11.0 s |
| dev, after the switch (aws-lc-rs, rusqlite 0.41), no feature | 3 min 23 s | 18.6 s |
| dev, after, `--features matrix` | 5 min 14 s | 18.8 s |
| release, before (ring) | 2 min 45 s | |
| release, after, no feature | 2 min 52 s | |
| release, after, `--features matrix` | 5 min 01 s | |

| Release binary (`cargo build --release`: symbols stripped, no LTO) | Size |
|---|---:|
| before (ring) | 85.2 MB (81.2 MiB) |
| after, no feature | 87.3 MB (83.3 MiB), +2.1 MB for aws-lc-rs over ring |
| after, `--features matrix` | 117.4 MB (112.0 MiB), +30.1 MB (+34 %) for matrix-sdk, ruma, vodozemac and tokio |

How: `CARGO_BUILD_JOBS=8 ~/.cache/build-slot/build-slot.sh cargo build --locked [--release] [--features matrix]`, the time
is cargo's own "Finished in" line of one run; incremental is `touch src/main.rs` and the same command again. "Before" is
`dev/matrix` at `97a34cd0` exported with `git archive`, "after" is the change of #758. The runs were one after the other
while other sessions' builds shared the machine, so every number carries some noise (the incremental ones most:
11 s against 19 s is mostly load, not a slower link; the two "after" rows, 18.6 s and 18.8 s, show that the feature
costs nothing there). The shipped `dist` profile (fat LTO, one codegen unit, BUILD-044) was not built for this record: it
takes about four times as long, so its size with the feature is measured when the first release carries it.

What it means: **the feature costs a dev build about 1 min 50 s clean and nothing incrementally**, which is why it is off
by default; the **switch to aws-lc-rs costs about 25 s clean** (building the C library) and 2 MB; **the release binary grows
by about 30 MB** with the Matrix client, the price of the SDK, its encryption and its stores.

## Note 2026-11-28 (#843)

The owner turned the feature on by default (`default = ["typst", "matrix"]`), to be revisited when the sources are
pulled out as optional plugins to reduce the bundle size (epic #842). The text above records the decision as it was
made: where it says the feature is off in a dev build or needs `--features matrix`, read "on by default; `--no-default-features
--features typst` leaves it out". `scripts/land.sh`, `scripts/cross-check.sh` and the Forgejo CI keep one clippy check
of the build without the feature, so the `cfg(feature = "matrix")` gate stays sound.

## Consequences

- A dev build is as it was (the numbers above); a build with the feature is slower, and the release binary larger.
  `scripts/land.sh` and the CI build the feature, so a landing costs more build time (clippy and the matrix tests
  add a build of the whole crate with the feature).
- One advisory stream for crypto instead of two; `cargo audit` runs on the one lock file.
- A second place that the owner's homelab must be up for the Matrix real-server tests; nothing else depends on it.
- Anyone who builds with `--features matrix` needs a C compiler (and `mingw-w64-gcc` or `zig` to cross-check),
  which `ring` needed too.
- With the feature on, `decancer` (a dependency of the SDK) adds an `Add` impl for `String`, which makes `string + &other_string`
  stop compiling (the deref coercion needs one impl). Shale's code writes `string + other.as_str()` where it adds
  strings (a dozen places, mostly tests), and a new one fails clippy with `--features matrix` on every landing.
- Later pieces add commands and events to `src/matrix/` and a Chat view that owns a `MatrixHandle` (#759 to #762).
- The Chat view reads through `matrix-sdk-ui` and stays read-only (#761, CHAT-100, CHAT-150): its timelines track no
  read receipts, nothing is sent that a person did; the sync sends what end-to-end encryption needs. The SDK's types
  are read in one file (`src/matrix/chat_sdk.rs`) into plain ones, so the conversion onto the chat model is tested
  without a server (`chat_map.rs`). Spaces: 0.20 has a `SpaceService` that builds the space graph from the
  `m.space.child` state the sliding sync already delivers, so no `/hierarchy` request is needed for the rooms
  the account has joined. The `matrix_env` tests of the Chat view run as bob, whose new device cannot decrypt what was seeded
  before it existed (the recovery key of alice is #760's test); the CI runs the suite even where it finds no
  container engine (CHAT-242).
