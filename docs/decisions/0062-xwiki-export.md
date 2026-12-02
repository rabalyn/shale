# ADR-0062: Export to a stock XWiki through its REST API, in XWiki 2.1 syntax

- **Status**: Accepted (owner decisions of 2026-12-01 on #864); the login method is open (OPEN-023)
- **Date**: 2026-12-01
- **Specs**: [XWIKI-001 to XWIKI-046](../spec/xwiki-export.md), IMP-077 to IMP-087 (the DokuWiki import), DEV-098 (the test stack)
- **Issues**: rabalyn/shale#864 (research), #869 (export), #866 (DokuWiki import), #867 (test stack), #868 (HTTP client)
- **Research**: [xwiki-evaluation.md](../xwiki-evaluation.md)

## Context

The office moved from a DokuWiki to an XWiki. Its docs are to be written in a Shale vault on the owner's device and
pushed to the XWiki with one command, so there is one place to update them. The constraint is the XWiki's admins: they
add **no extension** to the server. Only what a stock XWiki Standard ships may be used: the REST API, the XWiki 2.1
syntax and its bundled macros, the XAR import. The research (#864) found that this is enough, and that the real risks are the
login and the conflicts with edits made in the XWiki.

## Decision

1. **The way is DokuWiki → Shale → XWiki** (option A of the research; owner decision). The DokuWiki's `data/` is imported once
   into a vault (IMP-077 to IMP-087), and the regular export does the migration as its first push, so the migration runs
   the code that runs every day after it. The page history does not move; the current text is enough. The alternative (XWiki's
   own DokuWiki importer on a throw-away XWiki, then a XAR import by an admin, then a reader for XWiki syntax) costs more
   and is worth it only if the history must survive.
2. **The transport is the REST API**, written with `PUT` of an XML `<page>` and of attachments, read with `GET`. No XAR, no
   script, no cookie, no extension (XWIKI-020). A page is `…/spaces/A/spaces/B/pages/WebHome`, so a folder of the vault is a
   nested page (XWIKI-021).
3. **The syntax is XWiki 2.1.** Markdown is a contrib extension of XWiki, so the stock server cannot show it. The writer is a
   walk over the note modelled on `pdf/typst/writer.rs` (XWIKI-030 to XWIKI-037); a callout is `{{info}}`, `{{success}}`, `{{warning}}` or
   `{{error}}`, a formula an SVG attachment (the `{{formula}}` macro is an extension since 14.7), a task item `☐`/`☑`. A
   raw `{{html}}` is never written (it needs rights an ordinary page lacks, and would put a note's script into the XWiki).
4. **One XWiki space per vault** (owner decision): the vault's folders are pages below it, Shale writes nowhere else
   (XWIKI-002). Two vaults on one server take two spaces.
5. **A page that changed in the XWiki since Shale's last push is refused and reported, never overwritten** (owner decision;
   XWIKI-003). The stock REST API has no ETag or `If-Match`, so Shale stores for each page the version the server answered
   when it pushed, and compares it with the version of a `GET` right before the next `PUT`. The check and the write are
   not one step, so a change in the second between them can still be lost; the XWiki keeps it as the earlier version of the
   page, which is why this is accepted and not locked. A page that exists and that Shale did not make is treated the same
   way. There is no pull-back of what a colleague wrote.
6. **Pages of deleted notes are only reported** (owner decision; XWIKI-004). Shale never sends `DELETE`.
7. **Which notes go** follows the Hugo site's publishing rules and privacy (SITE-001 to SITE-010, SITE-051 to SITE-059): the
   same code chooses the notes, with the XWiki's own switch and rules in the vault's settings and its own `xwiki:` property
   (XWIKI-001, XWIKI-040). Private note kinds go only when asked for.
8. **The HTTP client is the one every account feature uses**, `http_curl.rs` (#868): curl on the system, https only,
   credentials on standard input, no password along a redirect (SEC-001, SEC-002, SEC-051). The requests go one after the
   other; `429`/`503` are waited out up to three times; a `412` (the page is open in the editor) is reported and tried again
   at the next run (XWIKI-012).
9. **The login is HTTP Basic over HTTPS**, the only built-in way a program can sign in to a stock XWiki (tokens, LDAP and
   OIDC are extensions; a browser cookie is tied to the IP address by `xwiki.authentication.useip`). The password is in the
   keyring like the other accounts' (XWIKI-010, XWIKI-011). **Open (OPEN-023):** if the office signs in with SSO only,
   its people have no XWiki password, and Basic fails; the owner finds out whether a local password can be had (a local
   account, or a local password for the existing one: a one-time admin action, not a new dependency). If it cannot, the
   login method needs a new decision and this ADR is amended.
10. **The tests run against a real stock XWiki**, in a podman stack (`tests/xwiki-env/`, DEV-098), pinned to the office's version, 18.4.8 (the owner's answer of
    2026-12-02, OPEN-024: it started as the LTS 17.10.15).

## Consequences

- The export needs nothing of the server's admins but a local account that may edit the space.
- Colleagues may edit in the XWiki; their edits stay, and block the push of that page until someone decides (delete the
  page in the XWiki, or take the text over into the note). That is the price of a stock server with no conditional write.
- Every push makes a version of a page in the XWiki, so unchanged pages are skipped by hash (XWIKI-006).
- Tables lose their alignment, foldable callouts their fold, a formula is a picture; the report says so (XWIKI-037).
- A change of the HTTP client touches CalDAV, the forges, Zammad, the feeds and the site publisher alike, so it was moved
  first, unchanged, into its own module (#868).

## Alternatives considered

- **XAR import by an admin** (option B): carries the history but needs the wiki admin right, a throw-away XWiki with the
  DokuWiki importer extension, and a reader for XWiki syntax to get the text back into the vault.
- **The Markdown syntax extension on the server**: the admins add none.
- **API tokens, OIDC, LDAP**: all extensions.
- **Overwrite on a conflict, or pull the edit back into the note**: rejected by the owner (a person's work in the XWiki is
  not lost, and a three-way merge between two syntaxes has no good answer).
- **A cookie from the browser**: fragile (`useip`), and a secret that is harder to keep than a password.
