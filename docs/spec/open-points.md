# Open points and SHOULD BE work list

Questions that are not decided yet, and the SHOULD BE rules in the order the 2026-11-14 review
suggests doing them. When a point is decided it becomes an ADR or a spec rule and is struck out
here.

**Open work is tracked in the GitHub issues** (<https://github.com/rabalyn/shale/issues>,
FORGE-004, [ADR-0017](../decisions/0017-github-issues-forgejo-ci.md)). The table below is the
2026-11-14 review order, kept for history; new work goes into issues, not here.

## Suggested order of SHOULD BE work

| # | Spec IDs | What | Why first | ADR |
|---|---|---|---|---|
| 1 | ~~DATA-004~~ | ~~Atomic writes everywhere~~ (done, DATA-004 and DATA-010) | A crash mid-write is the only failure that destroys a whole note | [0003](../decisions/0003-data-safety.md) |
| 2 | ~~DATA-003, DATA-002~~ | ~~Conflict copy instead of silently overwriting outside changes; reload drawings too~~ (done) | Silent lost updates with Syncthing / git / a second editor | 0003 |
| 3 | ~~DATA-008, DATA-009~~ | ~~Unreadable notes read-only; never swallow write errors~~ (done) | First keystroke can destroy a non-UTF-8 file | 0003 |
| 4 | ~~VAULT-018~~ | One checked vault path type at every user input | Rename can move a note out of the vault | [0004](../decisions/0004-link-resolution-and-paths.md) |
| 5 | ~~VAULT-016, VAULT-013~~ | One link rewrite routine by resolution (folder rename included) | Rename corrupts path links and rewrites wrong links | 0004 |
| 6 | ~~LINK-010, LINK-008~~ | Explicit resolution rules, no silent name fallback, show ambiguity | Blue links that open the wrong note | 0004 |
| ~~7~~ | CFG-004…CFG-008, SYNC-* | ~~Config version, keep broken file, per-vault state into `.shale/`, integrated git sync~~ Done 2026-11-14 | One parse error wipes calendars; vaults behave the same on every machine | [0005](../decisions/0005-where-state-lives.md), [0008](../decisions/0008-git-sync.md) |
| 8 | ~~JOB-002~~ | ~~Panic-safe background jobs~~ (done) | Endless spinners | [0006](../decisions/0006-engineering-baseline.md) |
| 9 | ~~SEC-006~~ | ~~Allowlist for `xdg-open`~~ (done) | Server- and mail-supplied URLs/files opened unchecked | 0006 |
| 10 | ~~BUILD-004~~, BUILD-006 | ~~CI on PRs, clippy/fmt gates~~ (done), drop vendor/ | Zero-warnings rule enforced, security updates possible | 0006 |
| 11 | ~~PERF-001~~, ~~PERF-002~~ | ~~Cache derived data, fix O(n²) rescan~~ (done, #377, #378) | Big vaults | 0006 |
| 12 | — | Docs restructure | Stop drift | [0002](../decisions/0002-documentation-structure.md) |

## Open questions (not decided)

| ID | Question | Notes |
|---|---|---|
| ~~OPEN-001~~ | ~~Accept ADRs 0002–0006 as a whole, or one by one?~~ | Decided 2026-12-01 by the owner (#923): ADRs 0001 to 0012 and 0046 are accepted as a whole (ADR-0004 already was); the amendment notes stay (for example ADR-0012's by ADR-0045). |
| ~~OPEN-002~~ | ~~Conflict handling: conflict copy (proposed) or a merge view later?~~ | Decided 2026-11-14 by the owner's acceptance of [ADR-0003](../decisions/0003-data-safety.md): a conflict copy (DATA-003). A merge view could still build on it later. |
| ~~OPEN-003~~ | ~~Offer "fix this link" for red path links whose name exists elsewhere (after LINK-010 turns them red)?~~ | Decided 2026-11-14: links are fixed automatically, without asking, whenever the target is unambiguous; "Fix link" is offered only where it is not (LINK-012). |
| ~~OPEN-004~~ | ~~Should the media folder (`z_media/<YYYY>/<MM>/`) become a vault setting?~~ | Decided 2026-12-01 by the owner: the media folder becomes a vault setting (#924); done in VAULT-053, CFG-091, with Obsidian's attachment folder as a suggestion (VAULT-054). |
| ~~OPEN-005~~ | ~~Symbolic links in vaults: follow or show?~~ | Decided 2026-12-01 by the owner: symbolic links are shown, not followed (#925). |
| ~~OPEN-006~~ | ~~inotify file watching instead of 3 s polling?~~ | Decided 2026-12-01 by the owner: file watching with a slow-poll fallback (#926). |
| ~~OPEN-007~~ | ~~Platform policy: Linux only, or keep the macOS/Windows code paths alive (and test them)?~~ | Decided 2026-11-15 by the owner: Linux, macOS and Windows are supported; macOS and Windows are tested on GitHub for every commit of `main` (BUILD-005, BUILD-016, FORGE-003; raba/shale#52, raba/shale#53). |
| ~~OPEN-008~~ | ~~Trash: restore from within Shale, and empty it after N days?~~ | Decided 2026-12-01 by the owner: restore from the trash in Shale, and empty it automatically after 30 days (#927). |
| ~~OPEN-009~~ | ~~`.excalidraw.md` (Obsidian Excalidraw plugin) files: support or document as unsupported?~~ | Decided 2026-11-14: supported (DRAW-007, DRAW-008). Links and pictures inside them: OPEN-014. |
| ~~OPEN-014~~ | ~~Count `[[links]]` in drawings' texts as links, and show pictures embedded in plugin drawings?~~ | Decided 2026-11-14: yes, canvases included; canvases are read-only except that a rename fixes their links (decided 2026-11-27, EDIT-190; DRAW-016, DRAW-017, DRAW-018). |
| ~~OPEN-010~~ | ~~Calendar: moving events by dragging.~~ | Decided 2026-12-01 by the owner: events are moved and resized by dragging in the calendar views (#928); the reminder half was decided by ADR-0046 (NOTIF-081 to NOTIF-086). |
| ~~OPEN-011~~ | ~~Module restructuring (feature folders, splitting `ShaleApp`): do it along the way (proposed) or as one dedicated change?~~ | Decided 2026-12-01 by the owner (#923): restructure along the way (feature folders, sub-states), with no dedicated change. |
| ~~OPEN-012~~ | ~~Add a test that checks spec IDs against test names (every ID used or marked `untested`)?~~ | Decided 2026-12-01 by the owner: a test checks spec IDs against test names (#929). |
| ~~OPEN-013~~ | ~~Rename/move rewrites links in notes on disk while an open, dirty buffer of the same note exists — which wins?~~ | Decided 2026-12-01 by the owner (#923), by VAULT-016 (#591): unsaved typing is saved before a rename's rewrite, and if that fails the note is left as it is and reported. |
| ~~OPEN-015~~ | ~~Mail: support OAuth2 in the first phase or later?~~ | Decided 2026-11-14: phase 1 ([ADR-0007](../decisions/0007-mail-client.md) §7). |
| ~~OPEN-016~~ | ~~Mail: big attachments with the message or on demand?~~ | Decided 2026-11-14: with the message. |
| ~~OPEN-017~~ | ~~Mail: index decrypted mails?~~ | Decided 2026-11-14: yes, after typed consent (ADR-0007 §6). |
| ~~OPEN-018~~ | ~~Release signing: which tool, where the key lives, who signs?~~ | Decided 2026-11-15 by the owner (raba/shale#24): keyless GitHub artifact attestations through Sigstore, made by the release workflow; no key (BUILD-014). |
| ~~OPEN-019~~ | ~~Wipe secrets from memory: passwords, OAuth2 refresh/access tokens and client secrets are plain `String`s that stay in freed memory and can end up in swap or core dumps. Use `zeroize`/`secrecy` (or own wrappers) for secrets from the dialog to the keyring call, and see which copies egui text fields keep.~~ | Decided 2026-11-15: `Secret` type, mlock, zeroize, release builds not dumpable (SEC-014 to SEC-020, raba/shale#25). |
| OPEN-020 | A system keyring on macOS (Keychain) and Windows (Credential Manager). | Decided and done (raba/shale#26): SEC-024 (Keychain), SEC-025 (Credential Manager); SEC-003, SEC-011, SEC-021 reworded. |
| ~~OPEN-021~~ | ~~Should pictures and PDFs go into Git LFS too (ADR-0015 starts with audio and video only)?~~ | Decided 2026-12-01 by the owner: pictures and PDFs go into Git LFS too (#930). |
| OPEN-022 | How is a note chosen for the Hugo site export (SITE-002, #630)? | Decided (#630): publishing rules in the vault's settings (SITE-051 to SITE-059): include all notes, folders or tags; exclude folders and tags win; private note types need an explicit tick; a note's `publish:` property wins over every rule. Way to the server: a push of the generated tree to a publish remote of its own (SITE-062 to SITE-072); SITE-060 and SITE-061 are retired. |
| ~~OPEN-023~~ | ~~How does Shale log in to the office XWiki? (#864, #869, [ADR-0062](../decisions/0062-xwiki-export.md))~~ | Decided 2026-12-03 by the owner: the office XWiki has no local password (people sign in through a company identity provider), so HTTP Basic does not work there; the login is **a browser session cookie pasted into Shale** (option B of the lead's note): keyring only, sent as `Cookie` with the `XWiki-Form-Token` of a write, checked for expiry before any write, with "sign in again" when it has ended. Basic stays for the test stack and for wikis with XWiki's own login form. See the amendment of 2026-12-03 in ADR-0062 and XWIKI-047 to XWIKI-052. |
| ~~OPEN-024~~ | ~~Which XWiki version runs in the office? (#864)~~ | Decided 2026-12-02 by the owner: the office runs XWiki 18.4.8. The test stack is pinned to `xwiki:18.4.8-postgres-tomcat` (DEV-100, XWIKI-043); the tag exists at Docker Hub. |
| OPEN-025 | Should Shale edit text and source files (EDIT-202, #1002), not only show them? | Today a text file opens read-only with a button for the system's program. Editing would need a plain text editor mode (no Markdown rendering, tabs and indentation, save with the file's own line ends and encoding, the conflict rules of DATA-003) and a decision about large files. Not decided. |
| OPEN-026 | Who makes the pictures of a note for a sink: the formula, drawing and mermaid renders (EXT-134, #1113, #1146)? | The XWiki writer uses the core's Markdown parser, callouts, tables, `pdf::blocks`, the formula and drawing SVGs and `mermaid::png`. Either the host hands the helper extra `render` entries (the core keeps the renderers, the helper keeps the XWiki syntax), or the helper carries its own parser and renderers (a second copy of the rules, decision d forbids sharing code between add-ons). Blocks the move of #1146. |
| OPEN-027 | May an importer's Markdown keep a few inline HTML tags (`<u>`, `<sub>`, `<sup>`, `<details>`), or is all raw HTML escaped (EXT-147, EXT-116, IMP-092, #1147)? | `neutralise` escapes raw HTML, so IMP-092 and IMP-096 would change their output. An allow-list in the host widens SEC-041 a little. Blocks the move of #1147. |
| OPEN-028 | Should an importer ask for the write grant again for every new import folder (EXT-147, EXT-120 point 4, #1147)? | By the rule as it stands each import into a new folder asks, which is a dialog per import; the alternative is that the person's choice of the target folder in the import dialog is the consent for that run and stores nothing. |
| OPEN-029 | Does the file list get a badge for a sink's status per note ("In the XWiki: pushed", EXT-138, #1146)? | No such UI exists today; it is new drawing in the file list. If not, `status.json` only feeds the result and the note info. |

## Backlog carried over from IMPLEMENTATION.md (still open after checking)

Editor: blockquote continuation, indent width setting, live preview hiding syntax,
auto-pairing brackets, find and replace in a note, spell check, paste images. Links: block
links (`#^id`), heading scroll in reading view, hover previews. Tasks: priorities, recurring
tasks, grouping. Graph: colour groups, filters, Barnes–Hut. Drawings: SVG/PDF pictures, frames, groups,
elbow arrows, labels on arrows, rotation handles, PNG/SVG export, copy/paste between drawings.
Other: command palette, daily notes, templates, split panes, packaging (.desktop,
Flatpak).
