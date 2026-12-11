# DokuWiki → Shale → XWiki: evaluation (#864)

Written 2026-11-29 on `claude/xwiki-export-research-864`, before any decision. Nothing is specified or
built yet. This note sets out the options and the questions for the owner. Sources are linked where a fact
was checked against official docs or source code (xwiki.org, extensions.xwiki.org, GitHub
xwiki/xwiki-platform and xwiki/xwiki-docker, dokuwiki.org). Points marked *(unsure)* were not checked.

**The goal.** The office moved to XWiki, and all DokuWiki content has to move there. From then on the
docs are written in a Shale vault on the owner's device and pushed to XWiki with one command or button,
so there is one place to update them. **Constraint:** the XWiki server gets no extensions. Only what a
stock *XWiki Standard* install ships may be used.

## In short

- **It works with a stock XWiki.** The REST API is part of the core and is on by default. It creates and
  updates pages (nested pages included), uploads attachments, lists children and returns each page's
  version, modified date and modifier. It needs no server change.
- **Markdown is not stock on XWiki.** The Markdown syntax is a contrib extension. Shale must therefore
  write **XWiki 2.1 syntax** (`xwiki/2.1`). That syntax and its bundled macros cover almost all of Shale's
  Markdown: `{{code}}`, `{{info}}`/`{{warning}}`/`{{error}}`/`{{success}}` for callouts, `{{toc}}`,
  `{{footnote}}`, `{{box}}`, tables and images. Two gaps remain:
  - Math has no stock macro, because `{{formula}}` became an extension in 14.7. Formulas go up as SVG
    attachments, which Shale already makes (ADR-0042).
  - Task lists have no syntax; they become ☐/☑ list items.
- **Login is the real risk.** Without extensions, the only built-in way a program can log in is **HTTP
  Basic over HTTPS** (or a session cookie). API tokens, LDAP and OIDC are all extensions.
  - If the office logs in with SSO only, colleagues have no XWiki password, and Basic fails for them.
  - The fix is a local XWiki account (or a local password) for whoever pushes. That is a one-time
    admin action, not a new dependency.
- **The writer is the main work.** Shale has no Markdown parser crate and no HTTP crate.
  - The XWiki writer would follow `src/pdf/typst/writer.rs`.
  - HTTP would reuse the curl-based client in `src/calendar/dav.rs`. It already does Basic auth,
    keeps credentials on stdin and checks for HTTPS; it would be moved to a neutral module.
  - Choosing notes, privacy, link resolution and media selection would reuse `src/site_export/`
    (publishing rules SITE-051…059, privacy SITE-001…010).
- **Recommendation: one path, DokuWiki → Shale → XWiki.** Import the DokuWiki `data/` folder into a
  vault once, with Shale's own converter. Then the regular XWiki export does the migration as its first
  push.
  - The migration then exercises the same code that runs every day afterwards.
  - The admin only hands over a tarball, and nothing has to be installed anywhere.
  - The alternative (below) is worth it only if the DokuWiki page history must survive in XWiki.

## The two ways to do the migration

| | A: DokuWiki → Shale → XWiki (recommended) | B: DokuWiki → XWiki directly, then XWiki → Shale |
|---|---|---|
| How | Shale reads a tar of DokuWiki's `data/` (pages, media, meta), converts DokuWiki syntax to Markdown into a vault folder, then the first export pushes everything | XWiki's own [DokuWiki importer](https://extensions.xwiki.org/xwiki/bin/view/Extension/DokuWiki/Text/) runs on a **throwaway local XWiki in a container** (it is an extension, so not on the office server) and makes a XAR; the admin imports the XAR once |
| Server changes | none | none, but the admin must do a XAR import (needs wiki admin right) |
| History | only the current text (attic could be read later) | can carry page history |
| Getting the docs into the vault | done by the import itself | needs a second converter, XWiki 2.1 → Markdown |
| Code to write | DokuWiki reader + XWiki writer | XWiki reader + XWiki writer, plus a container recipe |

Under B, Shale would also need a reader for XWiki's own syntax, a much larger language than DokuWiki's.
So B costs more, unless history is a requirement.

## XWiki side (stock only)

Versions as of 2026-11: LTS 17.10.15, stable 18.9.0 ([download page](https://www.xwiki.org/xwiki/bin/view/Download/)).

**Writing pages.** Source: the [REST API docs](https://www.xwiki.org/xwiki/bin/view/Documentation/UserGuide/Features/XWikiRESTfulAPI).
- The call is `PUT /rest/wikis/{wiki}/spaces/A/spaces/B/pages/WebHome` with an XML `<page>` body
  (`title`, `syntax`=`xwiki/2.1`, `content`, `comment`). It answers 201 when the page was made and 202
  when it was updated.
- A folder note becomes `…/spaces/Folder/pages/WebHome`, and a plain note becomes
  `…/spaces/Folder/spaces/Note/pages/WebHome` (nested pages).
- `minorRevision=true` saves the change as a minor version.
- A PUT with an XML body needs no CSRF form token. Since 14.10.8, only POST with
  form or plain-text bodies does.

**Attachments.** `PUT …/pages/{page}/attachments/{name}` with the raw bytes; it answers 201 or 202.

**Deleting and listing.**
- `DELETE` moves a page to the recycle bin.
- `GET …/children?hierarchy=nestedpages` lists child pages (16.4+). List calls return at most 1000
  items, so page through them with `start`/`number`.

**Edits made in XWiki.**
- There is no ETag or `If-Match`.
- Shale stores the version it pushed for each page. Before each PUT it reads the page and compares the
  versions. If someone changed the page in XWiki, Shale refuses and shows the difference instead of
  overwriting.
- A page someone holds open in the XWiki editor answers **412**; Shale reports that and retries later.
- Every PUT makes a new version, so pages whose content has not changed (same hash) are skipped.

**Marking pages Shale owns.** XWiki has no stock "managed externally" flag. The options are a tag
(`PUT …/tags`, stock), a `{{info}}` banner at the top ("edited in Shale, changes here will be
refused"), and the version comment. Shale replaces only pages it made, as the site export does with
SITE-014.

**Names.**
- The page name goes into the URL, and the title is sent separately. In references,
  `. : \ / @ ^` are escaped with a backslash.
- Names should avoid `/`, because Tomcat may refuse `%2F` *(unsure)*. Shale needs its own name
  mapping with collision hashes, like `site_export/slug.rs`.

**XAR packages.**
- A XAR is a zip with one `<xwikidoc>` XML file per page. Importing one is stock but needs wiki admin
  right ([import docs](https://www.xwiki.org/xwiki/bin/view/documentation/xs/admin/imports/import-xwiki-pages/)).
- It is useful only for an admin bulk import (option B). The day-to-day path is REST under the
  owner's own account.

**Login.**
- Without extensions, a program can log in only with Basic auth over HTTPS or a session cookie.
- Tokens come with the OIDC "Token Authenticator" extension, and LDAP and OIDC logins are extensions
  too.
- With OIDC, `oidc.tryLocal=true` is the default, so local accounts keep working beside SSO.
- Reusing a browser cookie is fragile: `xwiki.authentication.useip` ties cookies to the IP address.

## DokuWiki side

**What to read.** A tar of `data/pages` (text), `data/media`, `data/meta` (`.changes` gives authors and
dates) and `conf/`. From `conf/`, `local.php` gives `fnencode` and the start page name,
`interwiki.conf` the interwiki links, and `plugins.local.php` the plugins in use.
- No API is needed. The remote API is off by default, and JSON-RPC came only in the 2024-02-06 release.
- Sources: [dirlayout](https://www.dokuwiki.org/devel:dirlayout), [pagename](https://www.dokuwiki.org/pagename),
  [fnencode](https://www.dokuwiki.org/config:fnencode).

**Names.**
- Page IDs are lowercase, with `:` between namespaces, and accents removed (`deaccent`).
- `ns/start.txt` and `ns/ns.txt` are the start page of a namespace, so they become folder notes.
- The title is the page's first heading.

**Syntax.** Most of it maps one to one. Notes on the rest:
- Headings use `======` for level 1 down to `==` for level 5 (the count is inverted).
- `//italic//`, `''mono''`, `[[ns:page|text]]` with relative `.:`/`..:` targets, and `{{ns:img.png?200|caption}}`
  map directly.
- In tables, `^` marks a header cell, `|` a plain cell and `:::` a rowspan.
- Lists are indented with two spaces.
- `<code>`/`<file>` become fenced blocks, and `((footnotes))` become `[^n]`.
- **No clean Markdown form:** underline, colspan and rowspan (these become an HTML table), image
  alignment (set by spaces inside `{{ }}`), `~~NOTOC~~` and PHP blocks.

**Plugins.**
- Known ones get a mapping:
  - wrap/note → callout;
  - tag → `tags:`;
  - folded → `<details>`;
  - mermaid → a fenced block.
- Unknown ones are kept as text and listed in an import report, never dropped silently.

**Prior work.**
- Pandoc reads DokuWiki and is useful as a cross-check in tests, not as a runtime dependency.
- XWiki's DokuWiki filter is LGPL-2.1, so its tests are a GPL-compatible source of ideas for test cases.

## How it fits into Shale (from a read of the code)

- **New modules**:
  - `src/xwiki_export/`: a writer to XWiki 2.1, names, links, callouts, math, a plan with dry run,
    REST, a background job and the CLI.
  - `src/dokuwiki_import/` (since #1147 the add-on `crates/shale-addon-dokuwiki/`, on the importer point `src/importers/`): scanning, syntax, names, media, and hand-off to `import::import`. It
    writes into a hidden temp folder that is renamed into place, as `import/docx.rs` does.
- **Reused**:
  - `site_export::plan::chosen_notes` and `rules.rs` (which notes, private types);
  - from `body.rs`, link resolution, media selection and unpublished links written as plain text;
  - `markdown::export_embeds::expand` and `export_prep::prepare_for_export`;
  - `callout::model`;
  - the math and drawing SVGs;
  - `secrets.rs` for an `xwiki_*` keyring entry per server and user;
  - `vault_state.rs` for an `xwiki` block in `.shale/settings.json` (target URL, wiki, root space,
    rules).
- **Commands**: `shale export xwiki --dry-run`, `shale publish xwiki` and `shale import dokuwiki <tar|dir>`
  (CLI-0xx rows).
- **Specs**:
  - a new `docs/spec/xwiki-export.md` with prefix `XWIKI`;
  - `DOKU` rows for the importer (in `features.md` next to IMP, or a file of their own);
  - an ADR for "XWiki via stock REST, writing XWiki 2.1, curl as the HTTP client".
- **Tests**:
  - golden Markdown → XWiki 2.1 pairs and property tests for escaping and names;
  - committed DokuWiki fixture `data/` folders. These cover both `fnencode` settings, start pages,
    relative links, colspan/rowspan, wrap/tag/include, image alignment and a deleted page.
  - a podman stack `tests/xwiki-env/` with `xwiki:17.10.x-postgres-tomcat` plus postgres;
    `xwiki.superadminpassword` in a seeded `xwiki.cfg` logs in as `superadmin`, and the setup polls
    `GET /rest/` until it is up. This is a heavy JVM image that takes minutes to start, so it is a suite
    of its own in `env-tests.sh`.

## Questions for the owner

1. **Login:** how do people log in to the office XWiki? Local accounts, LDAP or SSO/OIDC? Can you get
   (or do you already have) an XWiki password that works with Basic auth?
2. **Version:** which XWiki version runs in the office? (`GET /rest/` shows it.)
3. **Who edits where:** after the move, is the vault the only source, or will colleagues also edit
   pages in XWiki? This decides what happens on a conflict: refuse and report (proposed), overwrite,
   or pull the change back into the note.
4. **Migration:** is the current DokuWiki text enough (option A), or must page history move to XWiki
   (option B, which needs an admin XAR import)?
5. **DokuWiki handover:** can the admin give a tar of `data/` (pages, media, meta) and `conf/`? Which
   plugins does the wiki use?
6. **Target:** one XWiki space per vault (for example `Docs`), or several vault folders to several
   spaces? Should Shale ever delete pages in XWiki whose note was deleted (into the recycle bin), or
   only report them?
