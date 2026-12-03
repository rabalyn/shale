# Spec: the extension API and the Shale Source Protocol (EXT)

**IS NOW** = true of the code today · **SHOULD BE** = agreed target. Format: [ADR-0001](../decisions/0001-spec-driven-development.md).
Design: [ADR-0056](../decisions/0056-addon-api-source-protocol.md) (**Proposed**; the owner answered its 20 questions on 2026-12-01, and the rows follow those answers; the owner accepts the record separately).
Report: [`docs/addon-interface-research.md`](../addon-interface-research.md). Issue: #810; related: #842, #662, #870, #834.
Every row is **provisional** until ADR-0056 is Accepted. Built so far: the crate `crates/shale-source-protocol` (#991: framing, versions, the data model, the in-process transport, the fakes); the host runtime (#992: `src/extension/`, the process and the in-process link, the handshake, the checks, the supervision); it is built and tested but the app does not start an extension until step 4 (the first real extension, ADR-0056), so the IS NOW rows below say what the code does, not that the app runs extensions today; the host's services and views are not (#810).
The installable package is an **extension** (user-facing text: Settings → Extensions); the vault folder stays `addons/`.
Not to be confused with the `ADDON-*` rows of [ADR-0058](../decisions/0058-addons-folder.md) ([`addons.md`](addons.md): the addons folder in a vault, where a
source's notes land; there "addon" is the content of a source). The two fit: the host writes what an extension proposes into that folder.

## Process and framing (EXT-001 to EXT-008)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| EXT-001 | A first-party extension (a source, an engine or a sink) is a helper executable `shale-source-<id>` that the host starts with stdio pipes and supervises; there is one process per extension, with all its accounts inside it. There is no WASM tier and no native dynamic library. (#810) | IS NOW | `src/extension/host.rs`, `src/extension/launch.rs` | `src/extension/tests.rs::ext_001_*` |
| EXT-002 | An extension starts lazily (the first account or view that needs it), is restarted with backoff when it dies, shows a banner after a crash loop and never stops the editor; an idle extension with no long-lived connection is stopped. (#810) | SHOULD BE | `src/extension/host.rs`, `src/extension/supervise.rs` | `src/extension/tests.rs::ext_002_*` (the host side: lazy start, heartbeat, restart with backoff, the crash-loop status, the idle stop; the banner that draws `Status::CrashLoop` is UI and not built, so the row stays SHOULD BE) |
| EXT-003 | The wire is JSON lines: JSON-RPC 2.0, one JSON object per line, in both directions, with the line limit of the instance socket (1 MiB); a blob is never a message payload but a handle to a file with a size and a hash. (#810) | IS NOW | `crates/shale-source-protocol/src/framing.rs`, `crates/shale-source-protocol/src/v1/methods.rs` | `crates/shale-source-protocol/src/framing.rs::ext_003_*`, `crates/shale-source-protocol/src/v1/methods.rs::ext_003_*` |
| EXT-004 | Both sides send `ssp/hello` with the protocol versions they speak, a feature list and the extension's id, version and manifest hash; the highest common major wins, a feature is used only when both list it, unknown fields and enum values are ignored, and every enum has an `other` arm. (#810) | IS NOW | `crates/shale-source-protocol/src/v1/hello.rs`, `crates/shale-source-protocol/src/v1/model.rs` | `crates/shale-source-protocol/src/v1/hello.rs::ext_004_*`, `crates/shale-source-protocol/src/testing.rs::ext_004_no_common_major_fails_on_both_sides`, `crates/shale-source-protocol/src/v1/model.rs::ext_010_unknown_fields_are_ignored` |
| EXT-005 | The host treats every incoming message as untrusted: schema, sizes, and that every id belongs to this extension are checked, and a message that fails is dropped and counted, never acted on. (#810) | IS NOW | `src/extension/check.rs`, `src/extension/host.rs`, `crates/shale-source-protocol/src/validate.rs` | `src/extension/tests.rs::ext_005_*` |
| EXT-006 | The protocol has its own `MAJOR.MINOR`, apart from Shale's version; inside a major only additive changes are made, each major is a frozen snapshot in the crate, and the host keeps an adapter for the previous major for 12 months or two Shale minors, whichever is longer, with a deprecation warning. (#810) | SHOULD BE | `crates/shale-source-protocol/src/v1/`, `addons/host.rs` | `v1::hello::tests::ext_006_*` (the crate side only: the version type and the frozen `v1`; the host adapter for the previous major is not built) |
| EXT-007 | An experimental feature is named `x-...`, works only in a development build and is refused when a package is installed. (#810) | IS NOW | `src/extension/check.rs`, `src/extension/host.rs` | `src/extension/tests.rs::ext_007_*` (an `x-` feature outside a development build is dropped from the negotiated set; the extension is not refused as a whole) |
| EXT-008 | An in-process transport carries the same protocol, so a source can run through the protocol inside the binary before it leaves it, and a fake host and a fake source test each side alone. (#810) | IS NOW | `crates/shale-source-protocol/src/transport.rs`, `crates/shale-source-protocol/src/testing.rs` | `crates/shale-source-protocol/src/transport.rs::ext_008_*`, `crates/shale-source-protocol/src/testing.rs::ext_008_*` |

## The data model (EXT-009 to EXT-016)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| EXT-009 | A manifest names the extension's id, version, protocol range, families, capabilities (network, oauth, programs, notify, archive, compose), settings schema, actions and target triples. (#810) | IS NOW | `crates/shale-source-protocol/src/v1/model.rs` | `crates/shale-source-protocol/src/v1/model.rs::ext_009_*` |
| EXT-010 | An account, a collection and an item are opaque ids owned by the extension; an item has a family, an envelope (title, authors, snippet, times, flags, thread key, tags), a body reference and blob handles, and a family payload (RFC 5322, iCalendar, vCard, post, chat event, ticket, document, or other JSON). (#810) | IS NOW | `crates/shale-source-protocol/src/v1/model.rs` | `crates/shale-source-protocol/src/v1/model.rs::ext_010_*` |
| EXT-011 | Sync is batched and token-based: `changes` carries upserts, deletes, an optional reset and a new token (held by the extension); a timeline sends ordered list diffs. (#810) | IS NOW | `crates/shale-source-protocol/src/v1/sync.rs` | `crates/shale-source-protocol/src/v1/sync.rs::ext_011_*` |
| EXT-012 | Signing in is a step machine (input, open a URL and wait, show a code, show a QR code, confirm emoji, done, failed); the host draws every step and runs the loopback listener. (#810) | SHOULD BE | `shale-source-protocol`, `addons/flow.rs` | `v1::flow::tests::ext_012_*` (the types only; the host draws the steps and runs the listener) |
| EXT-013 | Actions, compose forms and settings are declared as schemas in the manifest; the host draws them, a destructive action is confirmed by the host, and an undoable action returns an undo token. (#810) | SHOULD BE | `crates/shale-source-protocol`, `addons/actions.rs` | `crates/shale-source-protocol/src/v1/model.rs::ext_009_*` (the `Action` type only; the host draws and confirms it) |
| EXT-014 | A notification from an extension names an item, an urgency and a group and carries no message text; the host applies do-not-disturb and the per-source policy. (#810) | SHOULD BE | `crates/shale-source-protocol`, `addons/notify.rs` | `v1::services::tests::ext_014_*` (the type only) |
| EXT-015 | A long task reports progress with a key, a label, a step and whether it can be cancelled; the host shows it in the busy list and `tasks/cancel` stops it (JOB-001). (#810) | SHOULD BE | `crates/shale-source-protocol`, `addons/tasks.rs` | `v1::services::tests::ext_015_*` (the type only) |
| EXT-016 | An extension reports its caches (id, label, bytes) and clears one on request, so data usage lists them (USE). (#810) | SHOULD BE | `crates/shale-source-protocol`, `addons/usage.rs` | `v1::services::tests::ext_016_*` (the type only) |

## The host's powers (EXT-017 to EXT-024)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| EXT-017 | The host draws every view of an extension in a family view (message, event, conversation, post, ticket, document), and an unknown family still gets a generic list, detail, search and notifications; an extension may also describe a **panel** declaratively (lists, text, buttons, fields) that the host draws with its own widgets, keymap and theme; an extension never runs drawing code and never gets a webview. (#810) | SHOULD BE | `addons/views.rs` | — |
| EXT-018 | An extension never gets a password: there is no `secret/get` in v1; the host opens the connections (TLS, IMAP, HTTP, ...) and hands the extension an open stream or authenticates itself, and this exists before the first extension ships; keyring entries are the host's. (#810) | SHOULD BE | `addons/secrets.rs` | — |
| EXT-019 | OAuth, GPG and the browser are run by the host (`oauth/start`, `crypto/*` requests); an extension never starts them itself. (#810) | SHOULD BE | `addons/host.rs` | — |
| EXT-020 | An extension never opens or writes vault files itself; it proposes items (`vault/propose`) and the host's import pipeline, with its consent rules and the personal-data checks, decides and writes, below the addons folder of ADR-0058 and with its path checks; the first write per extension asks, and the grant of EXT-033 then covers later ones. (#810) | SHOULD BE | `addons/vault.rs` | — |
| EXT-021 | The host keeps a search and list index per extension, written from `changes`, so lists, search and notifications work offline and while the extension is stopped; an extension may add `remote_search`. (#810) | SHOULD BE | `addons/index.rs` | — |
| EXT-022 | An extension's own store is in `<data>/shale/addons/<id>/`, device-local, never in the vault; the extension starts with a cleaned environment and that folder as its working directory. (#810) | IS NOW | `src/extension/launch.rs` | `src/extension/tests.rs::ext_022_*` |
| EXT-023 | The closed sets that list sources (search kinds, notification sources and targets, cache ids, sidebar items and views, saved tabs, typed settings, per-source secrets) are registries keyed by `<addon-id>/<name>`, each extension's settings being a typed section `[addons.<id>]` of `config.toml`. (#810, #842) | SHOULD BE | `registry/` | — |
| EXT-024 | A contribution point `link_assist` lets an extension's `remote_search` feed `[[` completion behind a prefix its manifest declares, next to the search-picker kind registry; when two extensions declare the same prefix the second still installs and the person picks another prefix for it, changeable in Settings. (#810, #870) | SHOULD BE | `addons/link_assist.rs` | — |

## The document family (EXT-025)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| EXT-025 | The `document` family is a stored file with title, created date, correspondent, type and tags; the host fetches its blob and writes it into the vault, and an `upload` action takes a host-provided blob handle, so the extension never reads the vault; writing a fetched document into the vault needs consent like mail import (the first write per extension asks, then the grant covers it). (#810, #870) | SHOULD BE | `shale-source-protocol`, `addons/vault.rs` | `v1::model::tests::ext_025_*` (the types only; the host side is not built) |

## Packages and installing (EXT-026 to EXT-030)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| EXT-026 | A package is `shale-addon-<id>-<ver>-<os>-<arch>.tar.gz` with `manifest.toml`, a `.sha256` and an SSHSIG `.sig` in the namespace `shale-addon/<id>/<ver>/<target>`; a package whose checksum or signature fails is deleted and not installed; only the owner's key signs packages (first-party only, no third-party extensions for now). (#810) | SHOULD BE | `addons/package.rs`, `update/sshsig.rs` | — |
| EXT-027 | A signed `addons.json` lists the packages with their sha256; its version only goes up and it expires, and a lower version or an expired one is refused; Settings → Extensions installs, updates and removes only packages of this index, never a file or a URL. (#810) | SHOULD BE | `addons/index_file.rs` | — |
| EXT-028 | A package whose update widens the manifest's capabilities asks the user again before it is installed. (#810) | SHOULD BE | `addons/package.rs` | — |
| EXT-029 | A vault records the extensions it uses in a `requires` list in `.shale/settings.json`, so a second device offers them; a vault that needs an extension that is not installed keeps its notes as plain Markdown, a deep link or a saved tab shows "needs extension X" with an install button, nothing installs without a click, and nothing is lost. (#810) | SHOULD BE | `addons/missing.rs` | — |
| EXT-030 | First-party extensions are built from the same tag as Shale and update together with the app; a host that is not compatible with a newer extension keeps the old one. (#810, UPD) | SHOULD BE | `update/` | — |

## Security, grants and scope (EXT-031 to EXT-039)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| EXT-031 | The OS sandboxes ship with the first extension: on Linux Landlock (its folder plus read-only system paths) and a seccomp filter, on Windows an AppContainer inside a job object with kill-on-close, on macOS Seatbelt; process isolation alone is not enough. (#810) | SHOULD BE | `addons/sandbox/` | — |
| EXT-032 | Only first-party extensions run: only the owner's key signs packages, and there is no WASM component tier and no native dynamic library of any kind. (#810) | SHOULD BE | `addons/package.rs` | — |
| EXT-033 | Vault access goes only through the core: an extension asks for notes or files the usual way (search, link picker, "attach a note") and the core hands over the chosen one; the person grants this once per extension, optionally limited to folders, and revokes it in Settings. (#810) | SHOULD BE | `addons/vault.rs`, `settings/` | — |
| EXT-034 | The v1 scope is sources, engines and sinks: Typst and the LaTeX templates are engines, git sync and the site publish are sinks, and they move out as extensions on the same transport and package rules. (#810) | SHOULD BE | `addons/host.rs` | — |
| EXT-035 | Mermaid (ADR-0057) is a core exception: it is always built in, has no cargo feature and is never an extension. (#810, #738) | SHOULD BE | `mermaid/` | — |
| EXT-036 | On macOS the first-party helpers ship only inside the app bundle (ad-hoc signing, ADR-0023) and update with the app; separate extension downloads exist only on Linux and Windows. (#810) | SHOULD BE | `addons/package.rs`, `update/` | — |
| EXT-037 | The installer sits behind a trait, so a Flatpak build can offer extensions as Flatpak extensions and switch the in-app installer off. (#810) | SHOULD BE | `addons/package.rs` | — |
| EXT-038 | The folder below the addons folder for a new extension comes from its manifest as the default, and the person can rename it in Settings. (#810, ADR-0058) | SHOULD BE | `addons/mod.rs`, `settings/` | — |
| EXT-039 | User-facing text calls an installable package an "extension" (Settings → Extensions); the vault folder `addons/` and the package and index file names keep their names. (#810) | SHOULD BE | `settings/` | — |
