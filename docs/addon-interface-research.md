# Source add-ons: research for a stable add-on interface

Research for #810 (add-on / extension API) and #842 (sources as optional plugins), 2026-11-28.
No code is changed. This is the input for an ADR.

**Update 2026-12-01.** The owner decided the open points (ADR-0056, section "Decisions of 2026-12-01"; #810). Where this report
disagrees, the ADR wins. In short: helper programs only (no WASM tier, no native libraries); extensions may describe panels
declaratively that Shale draws; no `secret/get` in v1 (the host opens connections first); on macOS helpers only inside the app
bundle; vault access only through the core, granted per extension and folder; v1 covers sources, engines and sinks (Typst
moves out); first-party only; the OS sandboxes ship with the first extension; Flatpak is planned for. The installable
package is called an **extension** in user-facing text (this report keeps "add-on" as written on 2026-11-28); the vault folder
stays `addons/` (ADR-0058). Sections 4.3, 4.5, 4.6, 5 and 6 below are marked where they are superseded.

Five research passes went into it:
- an inventory of mail and calendar (with Zammad, #834);
- an inventory of Matrix/chat, Mastodon/Bluesky, git sync and site publish;
- an inventory of the host's boundaries and services;
- a survey of plugin systems elsewhere;
- a security and feasibility check of WASM, helper processes and native libraries.

## 1. Short answer

1. **The interface is a protocol, not an ABI.**
   - Each source add-on is its own executable, `shale-source-<id>`. The host starts it, supervises it and talks to it over stdio.
   - They speak a versioned *Shale Source Protocol* (SSP): JSON-RPC 2.0, one JSON object per line, as the instance socket already does.
   - The protocol is versioned on its own, apart from the Shale version. A `hello` handshake carries the protocol range and a list of features.
   - One Rust crate, `shale-source-protocol`, holds the types. An in-process transport of the same protocol lets us build and test the interface before any source leaves the binary.
2. **Shale draws all UI.**
   - Add-ons supply data and *declarative* contributions: a settings schema, sign-in flows, actions, compose forms and (decided 2026-12-01) declarative panels of lists, text, buttons and fields that Shale draws. They never draw egui (no process can do that anyway) and get no webview.
   - The host draws **family views**: messages, events, conversations, posts, tickets. Each family has a typed payload in a standard format where one exists:
     - RFC 5322 for messages;
     - iCalendar for events;
     - vCard for contacts;
     - JSON shapes we define for posts, chat events and tickets.
   - An unknown family still gets a generic list, detail view, search and notifications.
3. **Shale keeps the dangerous powers.**
   - These stay with the host: the keyring, OAuth with its loopback listener, the browser, GPG, and **every write to the vault**.
   - Archive and import go through the existing import pipeline and its consent rules.
   - Add-ons get only a private data folder and handles (account, secret, blob).
4. **Each add-on owns its data; the host keeps a projection.**
   - The add-on holds the authoritative store (its SQLite, the Matrix crypto store, the `.eml` files).
   - The host keeps an index of envelopes and search text, so search, lists and notifications work offline and while the helper is stopped.
   - Sync is batched and token-based. This avoids the central-database failure of KDE Akonadi.
5. **Superseded 2026-12-01: no WASM tier and no third parties for now; native libraries never.** (The original proposal follows.)
   - Third-party sources come later as WASI 0.3 components in wasmtime, on the *same* protocol semantics (a WIT world). They get network access only to hosts the manifest names.
   - That is not feasible for our own stack today: matrix-sdk, aws-lc-rs and IMAP STARTTLS do not run on WASI, and wasi-tls is Phase 1.
   - Native dynamic libraries (C ABI, abi_stable, stabby) are ruled out: no isolation, no stable Rust ABI, two tokio runtimes.

## 2. What the inventory found

### 2.1 Binary size: the goal of #842 is mostly Matrix and Typst

| Source | Heavy crates that would leave the core | Size share |
|---|---|---|
| Matrix | matrix-sdk, -base, -ui, tokio, futures-util, ruma-* (vendored) | large; **not measured**: `docs/size-report.md` is built without `--features matrix` |
| Typst (not a source) | typst, typst-layout, typst-pdf (+125 packages) | +41 MB (ADR-0053) |
| Mail | `lettre` (builder only), `rustls` and `rustls-platform-verifier` (mail and Matrix only) | small: hand-written IMAP/SMTP, about 33k lines of code in `shale` |
| CalDAV | none (`curl`, `roxmltree` stay) | small: about 12k lines |
| Mastodon / Bluesky | none (`curl` via `calendar::dav`) | small |

Consequences:
- Moving mail, CalDAV and social out of the binary is about **choice, isolation and crash safety**, not size.
- Separate helpers *grow* the total download: each one carries its own std, TLS and SQLite. That is fine, because people install only what they use, but it has to be said plainly in the ADR.
- **First step: measure.** Run `scripts/size-report.sh` with `--features matrix`, and once each with and without `typst`, then compare by crate.

### 2.2 The core depends on the sources, not only the other way round

Generic services live inside source modules today and must move to the core before any source can leave (the HTTP client moved in #868; the OAuth listener and PKCE, the small helpers, the secrets layer, HTML to Markdown and the image cache moved in #984, EXT-040; the clock follows in #985):

| Service | Where it lives now | Other users |
|---|---|---|
| HTTP client (system `curl`, URL and redirect policy, size caps) | `calendar::dav::request_*`, `check_url`, `Origin` | social, gitsync wizard, link preview, mail OAuth, opener |
| Clock and time zones, frozen test clock | `time` (moved in #985, EXT-041; was `calendar::time`) | ~30 files |
| OAuth loopback listener, PKCE, `sha256` | `mail::oauth::Loopback` | Matrix sign-in, clipper |
| `random_hex`, `base64_*`, `today_string`, `display_name` | `mail::*` | gitsync, clipper, update/sshsig, vault trash, import |
| Calendar types inside the secrets layer | `secrets.rs:23` | config |
| HTML to Markdown, image cache, `fnv` | `social::markup`, `social::images` | chat, clipper, web images |

### 2.3 Closed sets that every new source has to edit

These are compiled-in enums or `match` arms today. Each one becomes a registry keyed by a string id:
- search sources: `search_sources::Kind` (4 sources), the prefix letters, `search_all::Ctx`;
- notifications: `notify::Source` (6 sources) and `notify::Target`;
- caches: `data_usage::CacheId` (10 caches) and `Places`;
- views and the sidebar: `sidebar::Item`, `layout::View`, `RightPanel`, the arms in `panels.rs`, `Modal`;
- actions and keys: `app::Action::Open*`, `keys::Scope`/`Action`;
- saved tabs: `vault_state::Saved*`;
- settings: the typed `Config` fields, `settings/registry.rs`, `config/text.rs`;
- secrets: the per-source API (`mail_secret`, `MatrixSecret`, `social_*`, `shale-caldav`);
- commands: the CLI command table (14 entries, the count pinned by a test).

### 2.4 Seams that already exist and show the shape

- **The chat/Matrix split is the prototype.**
  - `src/chat/` has no SDK types. `ChatSource { command(), poll() }` and `RealBackend { account(), poll_accounts(), connect() }` take plain enums, and a `Waker` only asks the host to redraw.
  - The client runs on one thread with its own tokio runtime.
  - Going from this to stdio framing is mostly mechanical.
  - It still leaks in places:
    - about 25 `cfg(feature = "matrix")` sites outside `matrix/`;
    - the host knows the Matrix folder layout;
    - `MatrixSecret` is a host enum;
    - media is sent as `Vec<u8>`;
    - the timeline is a positional `VectorDiff` mirror.
- **`NoteIo`** (`chat/archive`) is the reverse seam: vault services for a source (create, edit, `save_media`, purge). It is the seed of a vault-write service.
- **Test and demo stand-ins:** `social::state::Source` (fake and demo), the mail `Connector`/`AuthFactory`/`SmtpConnector` factories, `chat::fake::DemoBackend`, `fake_server`, and the podman stacks.
- **Boundaries the host already has:**
  - the instance socket, JSON-RPC 2.0: line framing, 1 MiB per line, `hello` with `PROTOCOL = 1`, a peer-uid check;
  - the action table with typed `Placement`/`Tool`, a confirm gate and streamed progress;
  - `shale mcp` with protocol-version negotiation;
  - the clipper's spool-file-plus-ping pattern.

  What is missing: the host cannot call *out* to a helper, there are no subscriptions, and there is no identity per peer. Peer-uid cannot tell an add-on from the CLI.

### 2.5 Capabilities the interface has to cover

| Capability | Mail | CalDAV | Matrix | Social | Zammad (planned) |
|---|:-:|:-:|:-:|:-:|:-:|
| Accounts, sign-in flow (password, OAuth loopback, pasted code, app password, recovery key) | ✓ | ✓ | ✓ | ✓ | ✓ |
| Long-lived connections (IDLE, sync long-poll) | ✓ | | ✓ | | |
| Incremental sync with tokens | ✓ | ✓ (ctag, sync-token) | ✓ | ✓ (cursors) | ✓ |
| Collections (folders, calendars, rooms, feeds, queues) | ✓ | ✓ | ✓ | ✓ | ✓ |
| Ordered live diffs of a list (timeline) | | | ✓ | ✓ (gaps) | |
| Writes to the server (send, move, flag, PUT/DELETE, react, post, trust) | ✓ | ✓ | ✓ | ✓ | ✓ |
| Outbox, undo window, drafts | ✓ | | (planned, #847) | scheduled posts | |
| Large blobs (attachments, media, `.eml`, `.ics`) | ✓ | ✓ | ✓ (decrypted) | ✓ | ✓ |
| Search contribution | ✓ (FTS5) | | ✓ (loaded messages) | ✓ (FTS5) | ✓ |
| Notifications without message text | ✓ | ✓ (alarms) | ✓ (push rules) | ✓ | ✓ |
| Archive or import into the vault, with consent | ✓ (import) | ✓ (import) | ✓ (archive, purge) | ✓ (save) | ✓ (one note per ticket) |
| Contacts and address-book matching | ✓ | ✓ (attendees) | | | ✓ |
| External programs | gpg, gpgsm | | | ffmpeg | |
| Background tasks with cancel, shown in the busy list | ✓ | ✓ | (only progress) | ✓ | ✓ |
| Data usage and clearing | ✓ | ✓ | ✓ | ✓ | ✓ |
| Headless CLI command | `mail fetch` | | `matrix-versions` | | |
| Deep links from notes and notifications | ✓ | ✓ | ✓ | ✓ | ✓ |

## 3. What other projects teach (prior art)

| System | Boundary | Lesson for Shale |
|---|---|---|
| Zed | WASM component, WIT frozen per version (`since_vX`), with a host shim for each old version | Old interfaces stay alive through host-side adapters. Extensions have no UI. Capabilities are declared in the manifest. |
| VS Code | one out-of-process extension host; declarative contribution points; webviews | The host draws from manifests. Proposed API is kept out of the store. There is no permission model, so the store gets malware. |
| KDE Akonadi → Sink | resources run as processes and feed a central SQL server | Failure: a central database plus chatty per-item IPC. The successor gives each resource its own store. |
| GNOME EDS | backends in subprocesses over D-Bus, with standard payloads (vCard, iCal) | Use standard payload formats and keep an account registry. |
| Thunderbird | XUL internals replaced by MailExtensions | Never expose internals as API. Its API is still too narrow to add a new protocol, so authors went back to hacks. |
| Nushell | Rust plugins over stdio, with a `Hello{version, features}` handshake | The handshake design is good. Tying the protocol version to the app's minor version churns every plugin. |
| LSP / MCP | JSON-RPC with capability negotiation | One host serves old and new peers. The host draws, the server supplies data. |
| Obsidian | in-process JS, no sandbox, only review | A sandbox cannot be added later. Choose the boundary now. |
| libpurple | in-process C ABI | The ABI froze the domain model for 10 years, then forced a complete rewrite. |
| mautrix bridgev2 | a connector interface (`LoginProcess` as a step machine) | Sign-in is a step machine: input, open a URL and wait, show a code or QR, confirm emoji, done. |

## 4. The proposed interface

### 4.1 Transport and lifecycle

- **Process model.** The host starts `shale-source-<id>` with stdio pipes. There is one process per add-on, with all its accounts inside it.
  - It starts lazily, on the first account or a view being opened.
  - A heartbeat runs, and the helper is restarted with backoff. A crash loop shows a banner and leaves the editor running.
  - An idle helper is stopped when nothing needs it (no long-lived connection).
- **Framing.** JSON-RPC 2.0, one JSON object per line, with the same limits as the instance socket.
  - **Blobs are never message payloads.** They pass as *handles* to files in the add-on's own folder or a host-owned spool (the clipper pattern), with a size and hash.
  - **Owner:** JSON (debuggable, matches MCP and the socket) or CBOR. Recommendation: JSON for v1.
- **Handshake.** `ssp/hello{protocol:["1.0"], features:[…], addon:{id, version, manifest_hash}}`. Both sides send it, and the highest common major wins.
  - A feature is used only when both sides list it. Unknown fields and enum values are ignored, and every enum has an `other` arm.
- **Both directions.**
  - Host to add-on: requests (`sync`, `fetch`, `invoke`, `search`, …).
  - Add-on to host: notifications (`changes`, `progress`, `notify`) and requests to host services (`secret/get`, `oauth/start`, `blob/put`, `vault/propose`, `net/connect` later).
  - The host checks every incoming message as untrusted input: schema, sizes, and ids that belong to this add-on.

### 4.2 The data model (all add-on ids are opaque strings)

```
Manifest   id, version, ssp range, families[], capabilities{network, oauth, programs, notify, archive, compose…},
           settings schema, actions[], target triples
Account    id, display, status(ok | auth_needed | offline | error), login Flow; secrets are host keyring handles
Collection id, account, kind(mailbox|calendar|room|feed|queue|addressbook|…), name, parent, counts,
           caps(read, write, create), sync token (held by the add-on)
Item       id, collection, family, envelope{title, authors, participants, snippet, times{created, updated,
           start, end}, flags{unread, starred, …}, thread_key, reply_to, tags}, body ref, attachments[blob handles]
           family payload: rfc5322 | icalendar | vcard | post | chat-event | ticket | other(json)
Changes    batched {upserts[envelope], deletes[id], reset?, new_token}; ordered list diffs for timelines
Flow       steps: Input(fields) | OpenUrlAndWait (host loopback) | ShowCode | ShowQr | ConfirmEmoji | Done | Failed
Action     id, label, applies_to(family, flags), params schema, destructive, undoable → Result | Flow | Undo token
Compose    compose_schema(family, context) → form; send(draft) with outbox semantics held by the host
Search     add-on pushes text with the envelopes → host index; optional remote_search(query)
Notify     {item, urgency, group}, never message text; the host applies DND and per-source policy
Archive    export(item, opts) → Markdown + front matter + blob handles; the host writes and links back
           (ADR-0032 thread properties, shale://source/<id>/<item>)
Usage      usage() → [{cache id, label, bytes}], clear(cache id)
Task       progress{key, label, step, cancellable}; the host shows it in the busy list; tasks/cancel
```

### 4.3 What the core keeps and offers

- **Secrets broker.** The keyring is namespaced per add-on: `shale-addon/<id>/<account>/<name>`.
  - An add-on can read only its own entries, and only through a handle bound to the account.
  - The host runs OAuth (loopback listener, PKCE, refresh) and hands out only short-lived access tokens.
  - GPG stays host-side, as `crypto/sign|encrypt|decrypt` requests.
  - Superseded 2026-12-01: there is no `secret/get` in v1. The host opens the connections (TLS, IMAP, ...) before the first extension ships, so no extension gets a password (see 4.5, step 5).
- **Vault access.** The add-on never reads or writes the vault.
  - It *proposes* items, and the host's import pipeline decides with the existing consent rules: personal-data checks (#835, #836), the git-sync folders, purge and ADR-0047.
  - Decided 2026-12-01: vault access is needed (link and attach notes) and goes only through the core: the extension asks the usual way (search, link picker, "attach a note") and the core hands over the chosen note or file. The person grants it once per extension, optionally limited to folders, and revokes it in Settings.
- **Family views, drawn by the host.** Message list and reader, calendar month/week/day, conversation timeline, feed timeline, ticket card. This UI code is in the core today anyway.
  - The views can grow by feature flags such as `reactions`, `threads` and `polls`, which the add-on announces in its capabilities.
- **Host-owned index per add-on.** An FTS5 database written by the host from `changes`. It replaces the mail index file and `PostIndex` being read directly, and gives the search worker one generic path.
- **Registries instead of enums.** The registries from 2.3, keyed by `<addon-id>/<name>`, each with a settings section per add-on (a typed schema, stored as `[addons.<id>]` in `config.toml`).

### 4.4 Versioning rules

- The protocol package is versioned `ssp MAJOR.MINOR`, independent of Shale's version.
- Within a major only additive changes are allowed: new optional fields, methods and features.
- Each major is a frozen snapshot in the crate (`v1/`, `v2/`). The host keeps an adapter for the previous major for at least 12 months or 2 Shale minor releases, whichever is longer, and shows a deprecation warning.
- Experimental features use an `x-` prefix, are allowed only in dev builds, and are refused at install.
- A **conformance kit** in the SDK:
  - a fake host, so an add-on can be tested alone;
  - the existing podman stacks (mail-env, caldav-env, the Matrix stack);
  - a "fake source" for the host side.

  This follows DEV-004/005.

### 4.5 Security layers (built up over time)

1. **v1, every OS: process isolation.**
   - A helper crash does not reach the editor, and the helper gets no long-lived secrets where avoidable. On Windows a job object with kill-on-close.
   - The helper starts with a cleaned environment and its own data folder `<data>/shale/addons/<id>/`.
2. **Linux:** Landlock limits the filesystem to the add-on's folder plus read-only system paths, and limits TCP to the manifest's *ports* (Landlock ABI 4+; it can only do ports, not host names). A seccomp filter blocks ptrace, `process_vm_*` and similar.
3. **Windows:** AppContainer/LPAC with `internetClient` (crate `rappct`).
4. **macOS:** only a helper inheriting the app's sandbox is documented. A stricter Seatbelt profile works but is deprecated.
   - Today's ad-hoc signing (ADR-0023) is enough for helpers inside the app bundle. Decided 2026-12-01: no Developer ID for now, so on macOS helpers ship only inside the app bundle.
   - Decided 2026-12-01: the Landlock, AppContainer and Seatbelt sandboxes ship with the first extension, not later.
5. **Later: per-host network limits.** The helper has no network at all, and the host opens sockets only to hosts in the manifest (or the account's own server). It hands over the connected socket (SCM_RIGHTS, WSADuplicateSocket) or proxies the bytes.
   - This is also when the host can do SASL XOAUTH2 or bearer headers itself, so the add-on never sees a token.
6. **Superseded 2026-12-01 (no third-party tier): WASM.** Host-implemented `wasi:sockets`/`wasi:http`/`wasi-tls` with per-host grants, the private folder as the only preopen, and no programs.

**Threat model in brief**

| Threat | Main defence | What remains |
|---|---|---|
| Malicious third-party add-on | WASM sandbox, no vault, broker tokens, network only to manifest hosts, a signed manifest with a prompt whenever an update widens it | It can leak the data of its own account to an allowed host |
| Compromised update or registry server | owner key held offline, signed data binds id, version, platform and manifest hash, an expiring index whose version only goes up, fail closed | Theft of the owner key: rotate through a release signed by the old key (ADR-0037) |
| Bug in a first-party parser (MIME, IMAP, C code in aws-lc or sqlite) | the process sandbox, the host checking every message, restart | What one process can reach on macOS before Seatbelt |

### 4.6 Packages, signing and installation

- **Packages.** An add-on is `shale-addon-<id>-<ver>-<os>-<arch>.tar.gz` (a single `.wasm` later) with a `manifest.toml`, a `.sha256` and an SSHSIG `.sig`.
  - The signature reuses `src/update/sshsig.rs` with the namespace `shale-addon/<id>/<ver>/<target>`, the same way ADR-0037 puts the file name into `shale-release/<file>`.
  - The signing script runs on the owner's machine after `gh attestation verify`, like `sign-release.sh`.
- **Index.** A signed `addons.json` with a `version` that only goes up, an `expires` date and the sha256 of each package. A lower version or an expired index is refused. This is the small form of TUF; a full TUF repository (`tough`) comes only with outside authors.
- **First-party add-ons** are built and released together with Shale, from the same tag. The installer in Settings offers them as an option.
  - The auto-updater updates installed add-ons together with the app. A host that is not compatible keeps the old add-on version.
- **Flatpak** (decided 2026-12-01: plan for it). A Flatpak build offers extensions as Flatpak extensions and the in-app installer is switched off; the installer design leaves room for it. Installing is only from the signed index (no files, no URLs), only the owner's key signs, and extensions update with the app.
- **A vault that needs a missing add-on.** Archived notes are plain Markdown and keep working. Deep links (`shale://source/<id>/…`) and saved tabs show "needs add-on X" with an install button. No data is lost.

### 4.7 Licence (GPL-3.0-or-later, ADR-0024)

- First-party add-ons are GPL anyway.
- Whether a third-party add-on that talks over pipes is a separate program depends on how intimate the exchange is (GPL FAQ, "plug-ins"), so it is a grey area.
- Decided 2026-12-01: the SDK and protocol crate are GPL-3.0-or-later like Shale; first-party only.

## 5. Migration order

The core changes come first. They pay off even if no source ever leaves:

0. **Measure** (decided 2026-12-01: not required before acceptance, it comes later). The size report with `--features matrix`, and with and without `typst`, compared by crate (#842).
1. **Move the generic services out of the sources into the core** (table 2.2): `net::http` (the curl layer), `time`, `auth::oauth`, the small helpers, and a namespaced secrets API.
2. **Turn the closed sets into registries** (2.3), still with the built-in sources registered from inside the binary.
3. **Write the `shale-source-protocol` crate and a host runtime with an in-process transport.**
   - Move the chat/Matrix seam onto it first. It already has the shape, so the `cfg(feature = "matrix")` sites disappear from the core.
   - The sources still run in the same binary, but only through the protocol.
4. **Matrix out of process** (`shale-source-matrix`): the biggest size gain, and its own tokio.
5. **Mastodon/Bluesky**: small and HTTP only. This tests the `post` family and the generic views.
6. **CalDAV**: tests the `icalendar` family, writes and the conflict rules (If-Match).
7. **Mail**: the biggest piece. It tests IDLE, the outbox and undo, GPG through the host, and the move of the index.
8. **New sources are written against the protocol from the start.**
   - Zammad (#834) is now being planned *in the core* (branches `claude/zammad-phase0-834` and `claude/zammad-client-834`).
   - Decided 2026-12-01: Zammad lands in the core as built, and is then the first source moved onto the protocol, before Matrix.
9. **Dropped 2026-12-01: the third-party WASM tier.** (It was: once WASI 0.3 Rust guests are stable and wasi-tls has reached Phase 2.)

Typst, LaTeX and git are not sources. They are the *engine* (export) and *sink* (sync, publish) kinds. Decided 2026-12-01: v1 covers sources, engines and sinks, so Typst and the LaTeX templates (engines), git sync and the site publish (sinks) move out too, on the same transport and package rules. Mermaid (ADR-0057) is a core exception and stays built in. Also decided: host-opened connections come before the first extension, which moves step 1's "namespaced secrets API" out of the plan.

## 6. Decisions for the owner

All answered on 2026-12-01; the full list of the 20 answers is in ADR-0056, "Decisions of 2026-12-01". The nine questions of this report:

1. Boundary: helper programs only; no WASM tier, no native libraries.
2. Protocol format: JSON lines.
3. Who draws: Shale, with declarative panels an extension may describe (no drawing code, no webview).
4. Search: a host index per extension plus an optional `remote_search`.
5. Secrets: wait for host-opened connections; no `secret/get` in v1.
6. macOS: no Developer ID; helpers only inside the app bundle.
7. Zammad: in the core as built, then the first source on the protocol.
8. Licence: GPL-3.0-or-later; first-party only.
9. Vault read access: needed, through the core only, granted per extension and folder.

## Sources

The external sources are cited in the research passes. The main ones:
- WASI 0.3: <https://bytecodealliance.org/articles/WASI-0.3>, <https://wasi.dev/releases/wasi-p3>
- wasip2 Tier 2: <https://blog.rust-lang.org/2024/11/26/wasip2-tier-2/>
- wasi-tls: <https://github.com/WebAssembly/wasi-tls/issues/13>, <https://docs.wasmtime.dev/api/wasmtime_wasi_tls/index.html>
- matrix-sdk-sqlite: <https://docs.rs/crate/matrix-sdk-sqlite/latest/source>
- Landlock: <https://docs.kernel.org/7.2/userspace-api/landlock.html>
- flatpak-spawn: <https://man.archlinux.org/man/flatpak-spawn.1.en>
- macOS helper sandbox: <https://developer.apple.com/forums/thread/706390>
- rappct: <https://docs.rs/crate/rappct/0.13.3/source/README.md>
- TUF: <https://theupdateframework.io/security/>, <https://github.com/awslabs/tough>, <https://osv.dev/vulnerability/CVE-2025-2887>
- Zed extensions: <https://zed.dev/blog/zed-decoded-extensions>, <https://zed.dev/docs/extensions/capabilities>
- VS Code: <https://code.visualstudio.com/api/references/contribution-points>, <https://code.visualstudio.com/api/advanced-topics/using-proposed-api>
- Akonadi: <https://community.kde.org/KDE_PIM/Akonadi/Architecture>, <https://community.kde.org/KDE_PIM/Akonadi_Next>
- EDS: <https://gnome.pages.gitlab.gnome.org/evolution-data-server/libebackend/class.SubprocessFactory.html>
- Thunderbird: <https://developer.thunderbird.net/add-ons/updating/historical-overview>
- Nushell: <https://www.nushell.sh/contributor-book/plugin_protocol_reference.html>
- MCP: <https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle>
- Obsidian: <https://obsidian.md/help/plugin-security>
- libpurple 3: <https://docs.imfreedom.org/purple3/migrating.html>
- mautrix bridgev2: <https://mau.fi/blog/2024-h1-mautrix-updates/>
- Extism: <https://extism.org/docs/concepts/manifest>
