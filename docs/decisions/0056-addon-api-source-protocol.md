# ADR-0056: An extension API as a versioned Shale Source Protocol between the host and helper executables

- **Status**: Accepted (2026-12-01, owner decision on #810: the revised text of 0b641da41; the owner had answered the 20 open questions the same day, recorded at the end; code needs a separate go, decision 15)
- **Date**: 2026-12-01
- **Specs**: EXT-001 to EXT-039 ([`docs/spec/addon-api.md`](../spec/addon-api.md), all SHOULD BE)
- **Issues**: #810 (the epic); related: #842 (size and sources as optional plugins), #662 (the CLI and action layer), #705 (Typst), #729 (catalogue licences), #834 (Zammad), #870 (Paperless-ngx), #890 (the addons folder)
- **Report**: [`docs/addon-interface-research.md`](../addon-interface-research.md) (the inventory, the prior art, the threat model; written 2026-11-28)
- **Builds on**: [ADR-0001](0001-spec-driven-development.md), [ADR-0023](0023-auto-update.md) (updates), [ADR-0024](0024-gpl-licence.md) (GPL-3.0-or-later), [ADR-0037](0037-signed-release-files.md) (SSHSIG signed release files), [ADR-0050](0050-cli.md) (the instance socket and action layer), [ADR-0053](0053-typst-engine.md) (Typst built in, until this epic)
- **Related**: [ADR-0058](0058-addons-folder.md) (the addons folder in a vault; see "Relation to ADR-0058"), [ADR-0057](0057-mermaid-diagrams.md) (Mermaid, a core exception), [ADR-0054](0054-zammad-tickets.md) (Zammad)

## Context

Shale carries large optional features inside one binary: Matrix, mail (IMAP/SMTP), CalDAV, Mastodon,
Bluesky, Typst, LaTeX templates, git sync and the site publish. The owner (#810, 2026-11-27) wants them
mappable onto a generic extension API and shippable as separate packages (called **extensions** in user-facing text, decision 10), so that people choose which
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
3. **Out-of-process helper executables speaking a versioned protocol** (chosen). Isolation by
   process, crash safety, any language, reuses the JSON-RPC line framing of the instance socket
   (ADR-0050) and the action layer (#662). Costs a host runtime, a protocol crate and the
   registries.
4. **WASM components (WASI 0.3, wasmtime).** Would suit third parties (capability
   grants, one `.wasm` for every OS). Ruled out by the owner for now (first-party only, decision 1). Not feasible for our own stack today: matrix-sdk, aws-lc-rs and
   IMAP STARTTLS do not run on WASI, and `wasi-tls` is at Phase 1.

## Decision

Option 3, and nothing else: **helper programs over a protocol**. No WASM tier and no native dynamic
libraries. The owner's answers of 2026-12-01 (listed in "Decisions of 2026-12-01" below) shape it as
follows. In this record an installable package is an **extension** (a technical term; user-facing text says **add-on**, see "Decisions of 2026-12-04"); the vault folder `addons/` keeps its
name (ADR-0058).

1. **The Shale Source Protocol (SSP).** Each extension is an executable `shale-source-<id>` (the
   name is kept for engines and sinks too) that the host starts lazily and supervises (heartbeat,
   restart with backoff, a banner on a crash loop). They speak JSON-RPC 2.0, one JSON object per line
   (JSON lines; the limits of the instance socket), in both directions. The protocol is versioned
   (`MAJOR.MINOR`) apart from Shale's version; a `hello` carries the protocol range and a feature
   list, the highest common major wins, and a feature is used only when both sides list it. Within a
   major only additive changes are allowed; the host keeps an adapter for the previous major for
   **12 months or two minors, whichever is longer**. One crate, `shale-source-protocol`, holds the
   types and is GPL-3.0-or-later like Shale; an in-process transport of the same protocol lets the
   interface be built and tested before any source leaves the binary.
2. **Shale draws all UI; an extension may describe a panel declaratively.** An extension supplies data
   and declarative contributions: a settings schema, sign-in step flows, actions, compose forms, and
   **panels** (lists, text, buttons, fields) that Shale draws with its own widgets, keymap and theme.
   An extension never runs drawing code of its own and never gets a webview. The host draws the family
   views: message, event, conversation, post, ticket and (from #870) **document**. Payloads use standards
   where they exist (RFC 5322, iCalendar, vCard); an unknown family still gets a generic list, detail,
   search and notifications.
3. **The host keeps the dangerous powers:** OAuth with its loopback listener, GPG, the browser, the
   keyring and **every write to the vault**. **v1 has no `secret/get`: an extension never gets a
   password.** The host opens the connections (TLS, IMAP, HTTP, ...) and hands the extension an open
   stream or does the authentication itself, and this is built **before the first extension ships**
   (it is migration step 1). (Its transport is ADR-0065's protocol channel, accepted 2026-12-04, #1030.) Blobs never travel in messages; they pass as handles to files in a host
   spool. An `http/request` answer too big for one line (over 512 KiB) is kept in that spool too
   (feature `http-read`, EXT-110, owner decision 2026-12-04, #1020): the add-on reads only its own answer in chunks of at most
   512 KiB with `http/read {handle, offset}`, never a vault file.
4. **Vault access goes only through the core.** An extension never opens vault files itself. Where it
   must link to or attach notes (mail, Matrix), it asks the core the usual way (search, the link picker,
   "attach a note") and the core hands over the note or file the person chose. The person grants this
   **once per extension, optionally limited to folders**, and revokes it in Settings. What an extension
   writes into the vault it *proposes*; the import pipeline and its consent rules decide, and the first
   write per extension asks (the grant then covers later ones).
5. **Each extension owns its data; the host keeps an index.** The authoritative store (SQLite, the
   Matrix crypto store, `.eml` files) is the extension's, in `<data>/shale/addons/<id>/`. The host keeps
   a **search and list index per extension**, fed by batched, token-based `changes`, so lists, search
   and notifications work offline and while the helper is stopped; an extension may add `remote_search`.
6. **Scope of v1: sources, engines and sinks** (changed 2026-12-04, see below: git itself stays in the
   core, and site publish uses it). Sources (mail, CalDAV, Matrix, Mastodon, Bluesky,
   Zammad, Paperless-ngx), **engines** (Typst, the LaTeX templates) and **sinks** (git sync, site
   publish). Typst (ADR-0053) therefore moves out into an extension. **Exception, kept in the core for
   good: Mermaid** (ADR-0057) is a small pure-Rust renderer that the reading view and the editor preview
   need everywhere, so it is not an extension and has no cargo feature.
7. **Two additions from the Paperless-ngx work (#870):**
   - a **link-completion contribution point**: an extension's `remote_search` feeds `[[` completion
     behind a prefix (`link_assist`) its manifest declares. On a prefix clash the second extension still
     installs and the person picks another prefix for it, changeable in Settings;
   - a **document family**: a stored file with title, created date, correspondent, type and tags, fetched
     as a blob that the host writes into the vault (this needs consent like mail import: the first write
     per extension asks, then the grant covers it), and an `upload` action that takes a host-provided
     blob handle, so the extension never reads the vault.
8. **Packages and installing.** `shale-addon-<id>-<ver>-<os>-<arch>.tar.gz` with `manifest.toml`,
   `.sha256` and an SSHSIG `.sig` (`update/sshsig.rs`, namespace `shale-addon/<id>/<ver>/<target>`),
   listed in a signed `addons.json` whose version only goes up and that expires. **Index-only install:**
   Settings → Add-ons (changed 2026-12-04, was Extensions) lists the packages of the signed index; there is no install from a file or a URL.
   **First-party only:** only the owner's key signs packages; no third-party extensions for now.
   *(Amended by ADR-0077, 2026-12-13: after the freeze of the version a third-party class may be installed from a pasted release link; first-class stays signed by the owner's key alone.)*
   Extensions are built from the same tag as Shale and **update together with the app**.
9. **A vault that needs a missing extension.** Archived notes stay plain Markdown. Deep links
   (`shale://source/<id>/...`) and saved tabs show "needs extension X" with an install button. The
   vault records the extensions it uses in a **`requires` list** in `.shale/settings.json`, so a second
   device offers them. Nothing installs without a click.
10. **Naming (changed 2026-12-04, see below: user-facing text says "add-ons").** The installable packages
    were called **"extensions"** in user-facing text (Settings → Extensions) and in the specs and comments of this epic. The vault folder stays `addons/` (ADR-0058),
    and so do the package file names and the `addons.json` index. The folder below it for a new extension
    comes from the manifest as the default and the person can rename it in Settings.
11. **macOS.** There is no Apple Developer ID for now. On macOS the first-party helpers ship **only
    inside the app bundle** (ad-hoc signing as in ADR-0023); separate downloads exist only on Linux and
    Windows.
12. **Security layers.** Process isolation and a cleaned environment (every OS), **and the OS sandboxes
    ship with the first extension**, not later: Landlock (with seccomp) on Linux, AppContainer on
    Windows, Seatbelt on macOS. Process isolation alone is not enough. Host-opened network grants per
    host come with the host-opened connections of decision 3.
13. **Flatpak is planned for.** The installer is designed behind a trait so that a Flatpak build can
    offer extensions as Flatpak extensions and switch the in-app installer off (BUILD-025 is revisited
    when that build is made).
14. **Migration order** (each step pays off even if no source leaves):
    1. move the generic services (HTTP, time, OAuth, small helpers) into the core, and build the
       **host-opened connections** (no `secret/get`);
    2. turn the closed enums into registries;
    3. the protocol crate and a host runtime with an in-process transport, plus the sandboxes;
    4. **Zammad (#834) is the first source moved onto the protocol**, before Matrix (it lands in the core
       as built first, with batch `dev/batch-2026-11-28`);
    5. Matrix out of process;
    6. Mastodon and Bluesky;
    7. CalDAV;
    8. mail;
    9. Paperless-ngx (#870) and other new sources are written against the protocol from the start
       (changed 2026-12-04: it is being built in the core today, so this step moves the existing code,
       #1025);
    10. the engines (Typst, LaTeX templates) and sinks (git sync, XWiki export, site publish); the
       importer DokuWiki (changed 2026-12-04, see below). **The XWiki export (a sink, #1146) and the
       DokuWiki import (an importer, #1147) go first**, after the XWiki fixes #1052, #1111, #1112 and
       #1113, together with the add-on note templates (#1148); the rows are EXT-127 to EXT-148. Each
       source becomes its own crate in the step that moves it.

    There is **no size measurement before acceptance** (#842 measures later).
15. **No code until the owner gives the go** (#810). This record and its rows change no behaviour.

## Relation to ADR-0058 (the addons folder)

ADR-0058 (Accepted 2026-11-30, #890) puts **everything a source brings into a vault** below one folder,
`addons/` by default, in one dated layout. It is about **where notes and files land in the vault**; this
record is about **how an extension's code is packaged, started and talked to**. They fit together:

- The notes and files an extension proposes are written by the host into that source's folder below the
  vault's addons folder, with ADR-0058's checks (no escape, resolved paths, VAULT-026 names) applied by
  the host, not trusted to the extension. The folder name (`Mail`, `Zammad-Tickets`, ...) comes from the
  manifest as the default and the person can rename it in Settings.
- An extension's own store is **not** in the vault: `<data>/shale/addons/<id>/` (device-local, ADR-0005),
  so it is not synced, indexed or published.
- ADR-0058's rules for ignore, push check, publishing and personal data ("below the addons folder")
  then apply to extensions without per-extension code, which is the reason the two records agree.
- **One word for each thing** (decision 10). ADR-0058 calls the content of one source an "addon" (`ADDON-*`
  rows, the setting "addons folder"). The installable package is an **extension** (`EXT-*` rows), so the
  user guide uses "extension" for the package and "addons folder" only for the vault folder.

## Consequences

- **Good:** isolation and crash safety for parsers of hostile input (MIME, IMAP, Matrix); optional
  features become optional downloads; one place where new sources plug in; the rows of ADR-0058 hold
  for extensions without extra code; the protocol can be tested with a fake host and the existing podman
  stacks.
- **Cost:** a large refactor before any gain (steps 1 to 3 are most of the work); the total download
  *grows* (each helper carries its own std, TLS and SQLite); a protocol is a long promise (the
  versioning rules above are how it is kept); signing and packaging scripts; on macOS the helpers
  ship only inside the app bundle, so an extension there updates only with the app (decision 11); the
  three sandboxes all ship with the first extension.
- **Risk:** the closed sets (research 2.3) touch nearly every module; the order above makes each step a
  shippable refactor on its own. With no `secret/get` the host must open TLS, IMAP and
  similar connections itself before the first extension, which is real work (migration step 1).

## Decisions of 2026-12-01

The owner's answers to the 20 open questions (the "Owner decision" comment on #810, 2026-12-01). This
record was **Proposed** then and is Accepted now. Where an answer differs from the
recommendation, it says so.

1. **Boundary:** helper programs over the protocol, and nothing else. No WASM tier and no native dynamic
   libraries. (Changes the proposal: WASM for third parties is dropped.)
2. **Wire format:** JSON lines.
3. **Who draws:** an extension may describe a **panel declaratively** (lists, text, buttons, fields).
   Shale draws it with its own widgets, keymap and theme. Extensions never run drawing code of their own
   and never get a webview. (Changes the "host only" proposal.)
4. **Search:** the host keeps an index per extension, fed by its change stream, plus an optional
   `remote_search`.
5. **Secrets:** wait for host-opened connections. An extension never gets a password; there is no
   `secret/get` in v1, so the host opens the connections (TLS, IMAP, ...) before the first extension
   ships. (Changes the proposal: no scoped `secret/get` first.)
6. **macOS:** no Apple Developer ID for now. On macOS the first-party helpers ship only inside the app
   bundle (ad-hoc signing as in ADR-0023); separate downloads only on Linux and Windows. (Changes the
   proposal.)
7. **Zammad (#834):** land it in the core as built (with batch `dev/batch-2026-11-28`). Once the protocol
   exists, Zammad is the first source moved onto it, before Matrix.
8. **SDK licence:** GPL-3.0-or-later, like Shale.
9. **Vault access:** needed, because extensions must link to and attach notes (mail, Matrix). In v1 an
   extension asks the core for notes or files the usual way (search, link picker, "attach a note"), and
   the core hands over the chosen note or file. The person grants this once per extension, optionally
   limited to folders, and can revoke it in Settings. (Changes the "never" proposal.)
10. **Install and update:** a Settings page for the packages of the signed index. Extensions update
    together with the app. Install only from the signed index: no files, no URLs.
11. **Missing extension:** show "needs X" with an install button, and record the extensions a vault uses
    (a `requires` list in `.shale/settings.json`), so a second device offers them. Nothing installs
    without a click.
12. **Scope:** v1 covers sources, engines and sinks: Typst and the LaTeX templates (engines), git sync
    and site publish (sinks). Typst moves out as an engine too. (Changes the "sources only" proposal.)
13. **Paperless-ngx (#870):** (a) on a prefix clash the second extension installs and the person picks
    another prefix for it, changeable in Settings; (b) the document family as drawn; (c) writing a
    fetched document into the vault needs consent like mail import (the first write per extension asks,
    then the grant covers it).
14. **Compatibility window:** 12 months or two minor releases, whichever is longer.
15. **Measure first:** not required. This record can be accepted without the size report; the
    measurement (#842) comes later.
16. **Naming:** installable packages are called "extensions" in user-facing text (Settings →
    Extensions). The vault folder stays `addons/` (the owner's answer cites ADR-0055 for it; that record
    is now ADR-0058, #890).
17. **Sandbox:** the OS sandboxes ship with the first extension: Landlock on Linux, AppContainer on
    Windows, Seatbelt on macOS. Process isolation alone is not enough. (Changes the proposal.)
18. **Third parties:** first-party only for now. Only the owner's key signs packages.
19. **Flatpak:** plan for it. The installer design leaves room for a Flatpak build to use Flatpak
    extensions instead of the in-app installer. (Changes the "non-target" proposal.)
20. **Source folder names:** the default comes from the manifest, and the person can rename it in
    Settings.

Also decided with the Mermaid record (ADR-0057, #738): Mermaid stays in the core for good and is never
an extension.

## Decisions of 2026-12-04

The owner's decisions on #1044, #1045, #1026 and #1042. This record is **Accepted**. They change decisions 3, 6, 8, 10 and 14 above as marked there.

a. **Wording (replaces decision 10).** In user-facing text the installable packages are **add-ons**
   (Settings → Add-ons), matching the vault folder `addons/`, the package names `shale-addon-*` and
   `addons.json`. The web clipper (the browser extension, #427) is called the **browser extension**.
   This record's own prose may keep "extension" where it means the technical concept; user-facing text,
   settings and messages say "add-on". Decision 8's "Settings → Extensions" is now Settings → Add-ons.
b. **git is a core service.** File history (`src/history` uses `gitsync::history`), the PDF export, the
   vault state and others use git. The core keeps running git (confined), file history, the ignore
   rules, LFS pointers, the git lock (`hold_git`), credentials and askpass, trust, install and detect,
   and the **history purge** (`gitsync::purge`). Moving the purge into the git sync add-on later needs
   an argument for why the core may give up rewriting its own local history.
c. **git sync is an add-on** (a sink) built on the core git service, because people with NFS or NAS
   storage back up in other ways (#1026). **Site publish** is an add-on that uses the core git service,
   not git sync. **XWiki export** (ADR-0062, #864) and **DokuWiki import** are add-ons (a sink and an
   importer). Decision 6 (scope) and step 10 of decision 14 are adjusted accordingly.
   *Done (#1044 part 2):* the core module is `src/git/`, the add-on module `src/gitsync/` (the wizard, the sync with a remote and its schedule, move in and out; the local commit and the purge, with its one force push, stay core); the history purge uses the redaction registry of EXT-092 instead of `chat::archive`; EXT-070, EXT-071, EXT-093.
d. **No add-on depends on another add-on**, at run time or compile time (#1044). An add-on depends only
   on the core's API and on `shale-source-protocol`. There is no general shared util crate. Shared code
   is split three ways:
   - UI helpers live in the host only, since Shale draws all UI;
   - pure data and wire-format helpers (no I/O, no state) go into `shale-source-protocol`, which does no
     I/O and depends on no Shale crate (a guard test checks this), or stay in the host;
   - services with power or state go through the add-on API.

   Inside the binary a guard test keeps the add-on modules apart (EXT-075), and another scans the
   protocol crate for I/O (EXT-076).
e. **One crate per add-on**, with its own tests and test stacks. Landings test only the affected crates,
   except that a change to the core or the protocol, a release, and the weekly run test everything
   (#1045). Each source becomes a crate in the migration step that moves it.
f. **Paperless-ngx (step 9, #1025)** is being built in the core today, so step 9 moves the existing code
   rather than writing it fresh.
g. **ADR-0065 is accepted.** Decision 3's host-opened connections are its protocol-channel transport
   (#1030).
h. **Step 4, Zammad as the first add-on (#1020): the owner's twelve decisions.** Rows: EXT-094 to EXT-109.
   (1) The host keeps password fields and OAuth codes in the keyring and tells the add-on only that they
   are stored, for every add-on (EXT-094). (2) The host merges generically, the add-on never reads back
   the person's text (no `vault/read`): the add-on proposes the parts it owns, the host keeps the
   person's parts and the conflict copy of ZAM-037 to ZAM-039, in the core so mail, Paperless-ngx and
   the Matrix archive can reuse it (EXT-095 to EXT-098). (3) Notes keep `zammad-id` and `zammad-account`
   as declared identity keys, no rewrite (EXT-099). (4) The host owns `[[addons.<id>.accounts]]` from the
   manifest's schema, with a "list of records" field kind (EXT-104). (5) Retention: the add-on decides,
   the host carries out `vault/retire` (EXT-102). (6) Attachments: the host downloads into its spool, the
   add-on lists the files, the host writes them with media dedup and the shared-file rule (EXT-101).
   (7) The time zone is a POSIX TZ rule on the wire, `time/tzrule.rs` moves into the protocol crate
   (EXT-099). (8) The add-on sends HTML and the host converts it with the core's converter (EXT-100).
   (9) The env suite is on the host side, in process first, then the real helper in the Linux sandbox
   (EXT-109). (10) The move of an existing install is automatic (EXT-108). (11) Windows and macOS run
   Zammad in process until their sandboxes are verified, Linux out of process (EXT-107, #1046; *amended
   2026-12-14: macOS runs every add-on out of process under its Seatbelt profile, only Windows still in process*).
   (12) The helper ships next to the `shale` binary, crate `crates/shale-addon-<id>/`, package
   `shale-addon-<id>`, binary `shale-source-<id>` (EXT-106). Vault state and the scheduler are EXT-103
   and EXT-105.
i. **Family layouts and contacts (#1053, #1017, #1020), decided 2026-12-04.** The Zammad contacts move with
   Zammad into the add-on, and the add-on needs more than one kind of note for it. Rows: EXT-111 to EXT-117.
   (1) A manifest declares **several note layouts**, each a **family** with its own folder, identity,
   hash, frozen and owned keys and dating; `note_layout` stays as the main family so nothing existing
   changes, and the protocol feature `vault-families` carries the rest (EXT-111, EXT-112).
   (2) The **host** turns a reference to a note of a family into a link, when exactly one note matches, at
   the time it writes the note that holds the link; the add-on never sees a path (EXT-113, ZAM-056).
   (3) A family may be an **address book**: the host adds the book once and checks its folder on every use;
   no import and no add-on writes the keys of the matching (EXT-114, ZAM-060, ZAM-067).
   (4) **Matching is generic host code**, run after each add-on run and when an own note changes, on the
   computer that syncs; `user_id_field` is a field of the add-on's account, `own_id_property` is the
   `id_property` of an own address book, because the own notes belong to the person and to every source
   of contacts, not to one add-on (EXT-115, ZAM-063 to ZAM-065).
   (5) The **host makes every text an add-on proposes inert** (SEC-041, SEC-042): add-ons are untrusted,
   and the check lives once in the host, not in each crate (EXT-116). A retired or anonymized note loses
   its links to the add-on's family notes in the host (EXT-117).
   Why not a second add-on for the contacts: the contacts and the tickets share one account, one token and
   one sync run, and decision d forbids one add-on to depend on another.

## Decisions of 2026-12-06

The owner's decisions on #1067, the view of a ticket or queue source (EXT-121 to EXT-124, ZAM-059, ZAM-123).

a. **The tree view is a generic layout drawn by the host.** A family declares its grouping, date, state and
   filter keys in the manifest (an optional `view` table, no new protocol feature); Zammad is the first user.
b. **Two panes:** the items are inside the tree (account, group, year, month), the reading pane is beside it.
c. **The age is the time since the item was created,** not since its last update.
d. **The type of a state (open, pending, closed) is written into every ticket note.** Existing notes need one
   full run for it. The alternative was a list of states per account, which rewrites no note.
e. **The department of a ticket is its customer's,** read from the contact note.
