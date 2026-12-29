# ADR-0062: Export to a stock XWiki through its REST API, in XWiki 2.1 syntax

- **Status**: Accepted (owner decisions of 2026-12-01 on #864); the login method was decided on 2026-12-03 (OPEN-023, the amendment at the end)
- **Date**: 2026-12-01
- **Specs**: [XWIKI-001 to XWIKI-052](../spec/xwiki-export.md), IMP-088 to IMP-098 (the DokuWiki import), DEV-100 (the test stack)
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
   into a vault (IMP-088 to IMP-098), and the regular export does the migration as its first push, so the migration runs
   the code that runs every day after it. The page history does not move; the current text is enough. The alternative (XWiki's
   own DokuWiki importer on a throw-away XWiki, then a XAR import by an admin, then a reader for XWiki syntax) costs more
   and is worth it only if the history must survive.
2. **The transport is the REST API**, written with `PUT` of an XML `<page>` and of attachments, read with `GET`. No XAR, no
   script, no extension, and no cookie but the login of the amendment at the end (XWIKI-020). A page is `…/spaces/A/spaces/B/pages/WebHome`, so a folder of the vault is a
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
   keyring like the other accounts' (XWIKI-010, XWIKI-011). **Amended 2026-12-03, see the end:** this is the login of the kind `basic`; a wiki behind an identity provider uses a browser session cookie. *Original text:* open (OPEN-023): if the office signs in with SSO only,
   its people have no XWiki password, and Basic fails; the owner finds out whether a local password can be had (a local
   account, or a local password for the existing one: a one-time admin action, not a new dependency). If it cannot, the
   login method needs a new decision and this ADR is amended.
10. **The tests run against a real stock XWiki**, in a podman stack (`tests/xwiki-env/`, DEV-100), pinned to the office's version, 18.4.8 (the owner's answer of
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
- **A cookie from the browser**: fragile (`useip`), and a secret that is harder to keep than a password. (Taken up again, as the login for SSO wikis, by the amendment of 2026-12-03.)

## Amendment 2026-12-03: the login by a pasted browser session (OPEN-023)

**Decision (owner, 2026-12-03, #869).** There are two kinds of login, chosen by the vault's `xwiki.login` setting: `basic` (the default, decision 9 above) and `cookie`. With `cookie`, the person signs in to the wiki in the browser and **pastes the session cookies** (`JSESSIONID`, and XWiki's remember-me cookies when there are any) into Shale. Shale keeps them in the keyring only, sends them as the `Cookie` header with the `XWiki-Form-Token` header on every write, checks before any write that the session is still a signed-in user's and says "sign in again" when it is not (XWIKI-047 to XWIKI-052).

**Why Basic is out for the target wiki.** The owner's wiki (XWiki 18.4.8) sends people to a company identity provider. Nobody has an XWiki password there, and HTTP Basic is checked by the wiki's configured authenticator, which with SSO has no password to compare. A stock XWiki has no personal API token (tokens are part of the OAuth2/OIDC *Provider* extension, a server change the admins do not make), and the OIDC *Authenticator* does not accept a bearer token on REST. A technical account would be cleaner, but the admin is not reachable. What a program can use without any server change is what the browser has after the sign-in: the session. Basic stays for the test stack and for wikis that have XWiki's own login form (LDAP authenticator included), and is the default so that vaults from before this amendment keep working.

**The security trade-off.** A pasted cookie is **a session of the person in this wiki only**: it is not the directory password, so a leak does not open the person's mail or VPN, which a password through Basic (the LDAP case) would. But it is a full session: whoever has it can read and write as the person in the wiki until it ends, and it ends only when the wiki's session timeout runs out or the person signs out. So:
- the cookie is a `Secret` in the keyring, an entry of its own per server, and never in the vault's settings (they travel with the vault), the state file, a log, a debug output, an error message or a command line; it reaches curl on standard input like the password, and `http_curl` never sends it to another server (XWIKI-047, XWIKI-048);
- a pasted line is cleaned to `name=value` pairs and refuses line breaks and control characters, so nothing else can ride along as a header (XWIKI-048);
- the Settings page and the user guide say that the session ends and must be pasted again, and that the cookie is as good as a login until then (XWIKI-051);
- an expired session is **detected, not guessed at**: a stock XWiki answers a dead session as a guest, who may read, so a read cannot tell, but the REST API puts the `XWiki-User` header on a request of a signed-in user and leaves it out for a guest. The check reads that header before any write, and the run stops with one message (XWIKI-050). A write is protected by XWiki's form token against forged requests, which the client takes from a signed-in `GET` and sends back (XWIKI-049).

**Costs.** The person pastes the cookie again each time the wiki ends the session (hours to days, the wiki's setting); there is no way to renew it from Shale. The cookie names depend on the wiki's configuration; Shale accepts any cookie pairs and does not know which ones the wiki needs. A wiki that ties the session to the client address (`xwiki.authentication.useip`) works only from the address of the browser that signed in. A browser extension that hands the cookie over (a `cookies` permission for one host) was considered and left for later: it widens the extension for a convenience.

**Not decided here.** Whether the Basic check should also use the `XWiki-User` header to prove a password before the first write (it would: a wrong password is a guest too); it is a possible follow-up, not part of this amendment.

## Amendment 2026-12-16: one fixed `{{html}}`, the player of an embedded video (#1195, XWIKI-146)

Decision 3 says a raw `{{html}}` is never written. That stays true of **anything a note's text could shape**: HTML a person types, an `xwiki` block and a protected block are still text or code (XWIKI-037, XWIKI-093, XWIKI-126). One exception is added, because a stock XWiki has no video macro and `[[image:clip.mp4]]` renders an `<img>` that cannot play: **the embed of a video file** (`mp4`, `m4v`, `webm`, `ogv`, `mov`) is written as a fixed `{{html}}<video controls …><source …><a …>name</a></video>{{/html}}` on one line. It was tried by hand on XWiki 18.4.8 and 18.10.0 as a user **without** the script right: the html macro's cleaner keeps `video`, `source`, `controls`, `preload` and `style="max-width:100%"` and strips scripts and event attributes, so no right and no extension is needed.

Why it is safe: the template is fixed; of the note only the attachment's file name goes in, escaped as HTML text (`& < > " '`, also `{ } |` and control characters as character references) and the download path is percent-encoded, so a name cannot end the macro, end a table cell or add an element; nothing a person writes in a note reaches the macro raw. The path is root-relative (the server's own path and `/bin/download/…`), so no host name is written. Limits and what is unproven are in XWIKI-146.
