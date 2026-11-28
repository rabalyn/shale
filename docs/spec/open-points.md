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
| OPEN-001 | Accept ADRs 0002–0006 as a whole, or one by one? | All are *Proposed*. |
| ~~OPEN-002~~ | ~~Conflict handling: conflict copy (proposed) or a merge view later?~~ | Decided 2026-11-14 by the owner's acceptance of [ADR-0003](../decisions/0003-data-safety.md): a conflict copy (DATA-003). A merge view could still build on it later. |
| ~~OPEN-003~~ | ~~Offer "fix this link" for red path links whose name exists elsewhere (after LINK-010 turns them red)?~~ | Decided 2026-11-14: links are fixed automatically, without asking, whenever the target is unambiguous; "Fix link" is offered only where it is not (LINK-012). |
| OPEN-004 | Should the media folder (`z_media/<YYYY>/<MM>/`) become a vault setting? | Today it is fixed; Obsidian users may expect their attachment folder. |
| OPEN-005 | Symbolic links in vaults: follow or show? | VAULT-007/008. Following needs loop and escape guards. |
| OPEN-006 | inotify file watching instead of 3 s polling? | Narrows the conflict window and saves work on big vaults; not a replacement for DATA-003. |
| ~~OPEN-007~~ | ~~Platform policy: Linux only, or keep the macOS/Windows code paths alive (and test them)?~~ | Decided 2026-11-15 by the owner: Linux, macOS and Windows are supported; macOS and Windows are tested on GitHub for every commit of `main` (BUILD-005, BUILD-016, FORGE-003; raba/shale#52, raba/shale#53). |
| OPEN-008 | Trash: restore from within Shale, and empty it after N days? | VAULT-019 records the origin first. |
| ~~OPEN-009~~ | ~~`.excalidraw.md` (Obsidian Excalidraw plugin) files: support or document as unsupported?~~ | Decided 2026-11-14: supported (DRAW-007, DRAW-008). Links and pictures inside them: OPEN-014. |
| ~~OPEN-014~~ | ~~Count `[[links]]` in drawings' texts as links, and show pictures embedded in plugin drawings?~~ | Decided 2026-11-14: yes, canvases included; canvases are read-only except that a rename fixes their links (decided 2026-11-27, EDIT-190; DRAW-016, DRAW-017, DRAW-018). |
| OPEN-010 | Calendar: moving events by dragging; ~~showing a reminder when it is due (reminders are stored and edited, CAL-013, but Shale does not ring)~~ (decided by [ADR-0046](../decisions/0046-notification-center.md) / #798: reminders ring in the app as notifications, NOTIF-081 to NOTIF-086); still open: moving events by dragging. | Backlog from IMPLEMENTATION.md. Single-occurrence edits (CAL-007) and editing reminders were done 2026-11-15. |
| OPEN-011 | Module restructuring (feature folders, splitting `ShaleApp`): do it along the way (proposed) or as one dedicated change? | ADR-0006 §6. |
| OPEN-012 | Add a test that checks spec IDs against test names (every ID used or marked `untested`)? | Prevents spec drift ([ADR-0001](../decisions/0001-spec-driven-development.md) §5). |
| OPEN-013 | Rename/move rewrites links in notes on disk while an open, dirty buffer of the same note exists — which wins? | Related to DATA-003; needs a test either way. |
| ~~OPEN-015~~ | ~~Mail: support OAuth2 in the first phase or later?~~ | Decided 2026-11-14: phase 1 ([ADR-0007](../decisions/0007-mail-client.md) §7). |
| ~~OPEN-016~~ | ~~Mail: big attachments with the message or on demand?~~ | Decided 2026-11-14: with the message. |
| ~~OPEN-017~~ | ~~Mail: index decrypted mails?~~ | Decided 2026-11-14: yes, after typed consent (ADR-0007 §6). |
| ~~OPEN-018~~ | ~~Release signing: which tool, where the key lives, who signs?~~ | Decided 2026-11-15 by the owner (raba/shale#24): keyless GitHub artifact attestations through Sigstore, made by the release workflow; no key (BUILD-014). |
| ~~OPEN-019~~ | ~~Wipe secrets from memory: passwords, OAuth2 refresh/access tokens and client secrets are plain `String`s that stay in freed memory and can end up in swap or core dumps. Use `zeroize`/`secrecy` (or own wrappers) for secrets from the dialog to the keyring call, and see which copies egui text fields keep.~~ | Decided 2026-11-15: `Secret` type, mlock, zeroize, release builds not dumpable (SEC-014 to SEC-020, raba/shale#25). |
| OPEN-020 | A system keyring on macOS (Keychain) and Windows (Credential Manager). | Decided and done (raba/shale#26): SEC-024 (Keychain), SEC-025 (Credential Manager); SEC-003, SEC-011, SEC-021 reworded. |
| OPEN-021 | Should pictures and PDFs go into Git LFS too (ADR-0015 starts with audio and video only)? | Pictures are often small and diffed by nobody; big scans and PDFs grow the history like videos. A size threshold is not possible with `.gitattributes` (patterns only). |
| OPEN-022 | How is a note chosen for the Hugo site export (SITE-002, #630)? | Decided (#630): publishing rules in the vault's settings (SITE-051 to SITE-059): include all notes, folders or tags; exclude folders and tags win; private note types need an explicit tick; a note's `publish:` property wins over every rule. Way to the server: a push of the generated tree to a publish remote of its own (SITE-062 to SITE-072); SITE-060 and SITE-061 are retired. |
| OPEN-023 | **Matrix sending (#847, CHAT-509): how long is the undo window?** Options: 3 s, 5 s, 10 s. | **Recommended 5 s** as the default, settable from 0 (off) to 30 s. Long enough to see a slip, short enough that a message does not feel stuck; the setting is `chat_send_undo_seconds`. |
| OPEN-024 | **Matrix sending (#847, CHAT-508): Enter or Ctrl+Enter sends by default?** Options: Enter sends (Shift+Enter a new line), as most chat apps; Ctrl+Enter sends (Enter a new line), as a note editor. | **Recommended Ctrl+Enter** as the default: the owner's guard is accidental sends, and Shale's box is also a Markdown editor where Enter is often a new line (lists, code); the setting `chat_send_key` offers the other one in one click. |
| OPEN-025 | **Matrix sending (#847, CHAT-507): is the preview a toggle or side by side?** Options: a toggle that shows the preview in place of the text field (or below it); the preview always beside the field. | **Recommended a toggle (a Preview button, off by default) that shows the preview below the field** while on. Side by side halves a narrow chat column (CHAT-162 keeps the room at a fifth of the window); a strip below keeps the text in view and costs nothing when off. |
| OPEN-026 | **Matrix sending (#847, CHAT-516): which devices get the key of an encrypted message by default?** Options: all devices (SDK default, Element's legacy mode); stop when a verified person has an unsigned device or a new identity; cross-signed devices only (MSC4153's recommendation); verified devices only. The SDK reports no error when a device is left out, it only gets `m.room_key.withheld` (`m.unverified`) and cannot read. | **Recommended cross-signed devices only (`IdentityBasedStrategy`).** The owner's concern is leaks, and an unsigned device of another person is the one an attacker adds; the cost is that someone on an old client without cross-signing cannot read (the withheld note tells them why, CHAT-310, and the box warns). "All devices" is the choice if the owner puts readability first. |
| OPEN-027 | **Matrix sending (#847, CHAT-504): does a Markdown pipe table go out as `<table>`?** The spec allows `table`, `thead`, `tbody`, `tr`, `th`, `td` in the subset, but not every client draws them (some show the plain text only). | **Recommended yes**, with `body` holding the pipe text so a client that ignores the HTML still reads a table of sorts; Shale's own drawing of received tables (CHAT-506) is a prerequisite and is added in 2a if missing. |
| OPEN-028 | **Matrix sending (#847, CHAT-519 to CHAT-521): where does the emoji table come from?** Options: the crate `emojis` 0.9 (Unicode's list and GitHub's gemoji shortcodes; `(MIT OR Apache-2.0) AND Unicode-3.0`; already in the tree through `matrix-sdk-ui`); a data file of our own generated from Unicode's `emoji-test.txt` and gemoji (a build step, more work, no new crate); another crate. | **Recommended `emojis`**, after the licence is checked by hand (no tool does it today): it has the shortcodes, groups and skin tones, and adds a direct dependency that is already compiled. Left open until the owner agrees the licence. |
| OPEN-029 | **Matrix sending (#847, CHAT-523): are edit and delete of own messages in phase 2?** The issue says later. | **Recommended not in phase 2**: edit needs the SDK's `Timeline::edit` and a way to show "(edited)" in the box's history, delete is `Timeline::redact` and meets the purge of CHAT-443…CHAT-450; both are a separate issue after sending works. |
| OPEN-030 | **Matrix sending (#847, CHAT-523): replies, thread replies and reactions?** The issue lists none of them; `Timeline::send` would make a reply in a thread's timeline by itself. | **Recommended not in phase 2**: top-level text and files only. A reply is the next step (the thread's panel then gets the same box, since `Timeline::send` on a thread's timeline threads the message), reactions after that. |

## Backlog carried over from IMPLEMENTATION.md (still open after checking)

Editor: blockquote continuation, indent width setting, live preview hiding syntax,
auto-pairing brackets, find and replace in a note, spell check, paste images. Links: block
links (`#^id`), heading scroll in reading view, hover previews. Tasks: priorities, recurring
tasks, grouping. Graph: colour groups, filters, Barnes–Hut. Drawings: SVG/PDF pictures, frames, groups,
elbow arrows, labels on arrows, rotation handles, PNG/SVG export, copy/paste between drawings.
Other: command palette, daily notes, templates, split panes, packaging (.desktop,
Flatpak).
