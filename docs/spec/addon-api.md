# Spec: the add-on API and the Shale Source Protocol (EXT)

**IS NOW** = true of the code today · **SHOULD BE** = agreed target. Format: [ADR-0001](../decisions/0001-spec-driven-development.md).
Design: [ADR-0056](../decisions/0056-addon-api-source-protocol.md) (**Proposed**, nothing is decided until the owner answers its questions).
Report: [`docs/addon-interface-research.md`](../addon-interface-research.md). Issue: #810; related: #842, #662, #870, #834.
Every row is SHOULD BE and **provisional** until ADR-0056 is Accepted; nothing of this is built.
Not to be confused with the `ADDON-*` rows of ADR-0055 (the addons folder in a vault, where a source's notes land; there "addon" is the
content of a source, on the batch branch `dev/batch-2026-11-28`). The two fit: the host writes what an add-on proposes into that folder.

## Process and framing (EXT-001 to EXT-008)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| EXT-001 | A first-party source add-on is an executable `shale-source-<id>` that the host starts with stdio pipes and supervises; there is one process per add-on, with all its accounts inside it. (#810) | SHOULD BE | `addons/host.rs` | — |
| EXT-002 | An add-on starts lazily (the first account or view that needs it), is restarted with backoff when it dies, shows a banner after a crash loop and never stops the editor; an idle add-on with no long-lived connection is stopped. (#810) | SHOULD BE | `addons/host.rs` | — |
| EXT-003 | The wire is JSON-RPC 2.0, one JSON object per line, in both directions, with the line limit of the instance socket (1 MiB); a blob is never a message payload but a handle to a file with a size and a hash. (#810) | SHOULD BE | `shale-source-protocol` | — |
| EXT-004 | Both sides send `ssp/hello` with the protocol versions they speak, a feature list and the add-on's id, version and manifest hash; the highest common major wins, a feature is used only when both list it, unknown fields and enum values are ignored, and every enum has an `other` arm. (#810) | SHOULD BE | `shale-source-protocol` | — |
| EXT-005 | The host treats every incoming message as untrusted: schema, sizes, and that every id belongs to this add-on are checked, and a message that fails is dropped and counted, never acted on. (#810) | SHOULD BE | `addons/host.rs` | — |
| EXT-006 | The protocol has its own `MAJOR.MINOR`, apart from Shale's version; inside a major only additive changes are made, each major is a frozen snapshot in the crate, and the host keeps an adapter for the previous major for 12 months or two Shale minors, whichever is longer, with a deprecation warning. (#810) | SHOULD BE | `shale-source-protocol` | — |
| EXT-007 | An experimental feature is named `x-...`, works only in a development build and is refused when a package is installed. (#810) | SHOULD BE | `addons/host.rs` | — |
| EXT-008 | An in-process transport carries the same protocol, so a source can run through the protocol inside the binary before it leaves it, and a fake host and a fake source test each side alone. (#810) | SHOULD BE | `shale-source-protocol` | — |

## The data model (EXT-009 to EXT-016)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| EXT-009 | A manifest names the add-on's id, version, protocol range, families, capabilities (network, oauth, programs, notify, archive, compose), settings schema, actions and target triples. (#810) | SHOULD BE | `shale-source-protocol` | — |
| EXT-010 | An account, a collection and an item are opaque ids owned by the add-on; an item has a family, an envelope (title, authors, snippet, times, flags, thread key, tags), a body reference and blob handles, and a family payload (RFC 5322, iCalendar, vCard, post, chat event, ticket, document, or other JSON). (#810) | SHOULD BE | `shale-source-protocol` | — |
| EXT-011 | Sync is batched and token-based: `changes` carries upserts, deletes, an optional reset and a new token (held by the add-on); a timeline sends ordered list diffs. (#810) | SHOULD BE | `shale-source-protocol` | — |
| EXT-012 | Signing in is a step machine (input, open a URL and wait, show a code, show a QR code, confirm emoji, done, failed); the host draws every step and runs the loopback listener. (#810) | SHOULD BE | `shale-source-protocol`, `addons/flow.rs` | — |
| EXT-013 | Actions, compose forms and settings are declared as schemas in the manifest; the host draws them, a destructive action is confirmed by the host, and an undoable action returns an undo token. (#810) | SHOULD BE | `addons/actions.rs` | — |
| EXT-014 | A notification from an add-on names an item, an urgency and a group and carries no message text; the host applies do-not-disturb and the per-source policy. (#810) | SHOULD BE | `addons/notify.rs` | — |
| EXT-015 | A long task reports progress with a key, a label, a step and whether it can be cancelled; the host shows it in the busy list and `tasks/cancel` stops it (JOB-001). (#810) | SHOULD BE | `addons/tasks.rs` | — |
| EXT-016 | An add-on reports its caches (id, label, bytes) and clears one on request, so data usage lists them (USE). (#810) | SHOULD BE | `addons/usage.rs` | — |

## The host's powers (EXT-017 to EXT-024)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| EXT-017 | The host draws every view of an add-on in a family view (message, event, conversation, post, ticket, document); an add-on never draws UI, and an unknown family still gets a generic list, detail, search and notifications. (#810) | SHOULD BE | `addons/views.rs` | — |
| EXT-018 | The keyring entries of an add-on are namespaced `shale-addon/<id>/<account>/<name>`; an add-on reads only its own entries, only through a handle bound to the account, and OAuth tokens it receives are short-lived. (#810) | SHOULD BE | `addons/secrets.rs` | — |
| EXT-019 | OAuth, GPG and the browser are run by the host (`oauth/start`, `crypto/*` requests); an add-on never starts them itself. (#810) | SHOULD BE | `addons/host.rs` | — |
| EXT-020 | An add-on never reads or writes the vault; it proposes items (`vault/propose`) and the host's import pipeline, with its consent rules and the personal-data checks, decides and writes, below the addons folder of ADR-0055 and with its path checks. (#810) | SHOULD BE | `addons/vault.rs` | — |
| EXT-021 | The host keeps a search and list index per add-on, written from `changes`, so lists, search and notifications work offline and while the add-on is stopped; an add-on may add `remote_search`. (#810) | SHOULD BE | `addons/index.rs` | — |
| EXT-022 | An add-on's own store is in `<data>/shale/addons/<id>/`, device-local, never in the vault; the add-on starts with a cleaned environment and that folder as its working directory. (#810) | SHOULD BE | `addons/host.rs` | — |
| EXT-023 | The closed sets that list sources (search kinds, notification sources and targets, cache ids, sidebar items and views, saved tabs, typed settings, per-source secrets) are registries keyed by `<addon-id>/<name>`, each add-on's settings being a typed section `[addons.<id>]` of `config.toml`. (#810, #842) | SHOULD BE | `registry/` | — |
| EXT-024 | A contribution point `link_assist` lets an add-on's `remote_search` feed `[[` completion behind a prefix its manifest declares, next to the search-picker kind registry. (#810, #870) | SHOULD BE | `addons/link_assist.rs` | — |

## The document family (EXT-025)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| EXT-025 | The `document` family is a stored file with title, created date, correspondent, type and tags; the host fetches its blob and writes it into the vault, and an `upload` action takes a host-provided blob handle, so the add-on never reads the vault. (#810, #870) | SHOULD BE | `shale-source-protocol`, `addons/vault.rs` | — |

## Packages and installing (EXT-026 to EXT-030)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| EXT-026 | A package is `shale-addon-<id>-<ver>-<os>-<arch>.tar.gz` with `manifest.toml`, a `.sha256` and an SSHSIG `.sig` in the namespace `shale-addon/<id>/<ver>/<target>`; a package whose checksum or signature fails is deleted and not installed. (#810) | SHOULD BE | `addons/package.rs`, `update/sshsig.rs` | — |
| EXT-027 | A signed `addons.json` lists the packages with their sha256; its version only goes up and it expires, and a lower version or an expired one is refused. (#810) | SHOULD BE | `addons/index_file.rs` | — |
| EXT-028 | A package whose update widens the manifest's capabilities asks the user again before it is installed. (#810) | SHOULD BE | `addons/package.rs` | — |
| EXT-029 | A vault that needs an add-on that is not installed keeps its notes as plain Markdown; a deep link or a saved tab shows "needs add-on X" with an install button, and nothing is lost. (#810) | SHOULD BE | `addons/missing.rs` | — |
| EXT-030 | First-party add-ons are built from the same tag as Shale; the updater updates installed add-ons with the app, and a host that is not compatible with a newer add-on keeps the old one. (#810, UPD) | SHOULD BE | `update/` | — |

## Security layers (EXT-031 to EXT-032)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| EXT-031 | On Linux an add-on runs under Landlock (its folder plus read-only system paths, TCP ports from the manifest) and a seccomp filter; on Windows it runs in a job object with kill-on-close, later an AppContainer; macOS is decided by ADR-0056 question 6. (#810) | SHOULD BE | `addons/sandbox/` | — |
| EXT-032 | Third-party add-ons, when allowed, are WASI components on the same protocol semantics with network access only to hosts their manifest names and the add-on's folder as the only preopen; native dynamic libraries are never loaded. (#810) | SHOULD BE | `addons/wasm.rs` | — |
