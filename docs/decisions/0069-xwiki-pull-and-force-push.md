# ADR-0069: Pull from the XWiki home folder, and a force push

- **Status**: Accepted (owner decisions of 2026-12-11 on #1173)
- **Date**: 2026-12-11
- **Specs**: [XWIKI-110 and following, XWIKI-150 to XWIKI-155, XWIKI-179 to XWIKI-188](../spec/xwiki-export.md) (all `SHOULD BE`); changes XWIKI-005 and amends XWIKI-093
- **Issues**: rabalyn/shale#1173 (the epic), #1174 (note bar), #1175 (session cookie), #1176 (pull), #1177 (reader), #1178 (conflicts), #1179 (force push), #1180 (source contribution point); #1146 (the XWiki export becomes an add-on), #1172 (default-flavor test stack)
- **Amends**: [ADR-0062](0062-xwiki-export.md) (the export is one way) and [ADR-0068](0068-note-templates-and-capture.md) decision 7 (no raw `xwiki` block), for content that came from the wiki only
- **Builds on**: [ADR-0056](0056-addon-api-source-protocol.md) (the add-on API)

## Context

Shale pushes notes to a stock XWiki (ADR-0062) and never reads anything back. That held while the vault was the only
place where the docs are written. It does not hold in the office: a colleague fixes a typo in the wiki, and that fix has
no way back into the notes; a page refused because it changed in the wiki (XWIKI-003) can only be settled by deleting
the page in the wiki; and the pages other people wrote below our home folder cannot be edited from Shale at all. The owner
asked on 2026-12-11 for a pull, and for a way to overwrite on purpose.

A pull is more dangerous than a push. A push only reads the vault; a pull **writes notes**, from a server that anybody
with an account may edit, in a syntax (XWiki 2.1) that has macros, scripts and HTML that Markdown cannot say.

## Decision

1. **A pull reads only pages at or below the configured home**, the target of XWIKI-054 (for example
   `Main / Areas / Team Media`), recursively through nested pages, with the attachments of those pages. Never a parent, a
   sibling or another team's page, and a link to a page outside stays a link and is never followed. The check is made on
   the page references after unescaping and is made again on what the server answers, so a listing that returns too much
   is cut by Shale, not trusted (XWIKI-110). *Why:* the office XWiki holds other teams' pages that this vault was never
   given; the home is the one place the owner agreed to mirror, and a rule that Shale itself checks cannot be
   widened by a wrong server answer or a hostile link.
2. **Shale has its own XWiki 2.1 to Markdown reader**, with **protected blocks**. It reads exactly what Shale's writer
   makes (a golden round trip), the common syntax of hand-written pages, and keeps everything Markdown cannot express
   (an unknown macro, `{{html}}`, a script, a `(% %)` that is no layout) **verbatim in a fenced block that a push
   sends back unchanged**, so that a pull and a push never damage a page. *Amendment to ADR-0068 decision 7:* "no raw
   `xwiki` block" stays true for notes that people write: a fenced block of the language `xwiki` is a code block
   (XWIKI-093). The protected block is a **different thing** with a different name, ` ```xwiki-protected `, and the
   writer sends it as XWiki syntax **only** when the stored base of that note (the file Shale itself keeps in `.shale/`,
   XWIKI-114) lists that exact block by its hash. A block of that name that was typed into a note, pasted from another
   note, or edited, is not in the base and is a code block (or refused, XWIKI-126). So the reasons of ADR-0068 (the script
   macros stay out of what people author, the writer makes no broken page from a typo) still hold, and the one new path
   brings back only text the wiki already had, unchanged, byte for byte. The trust is in Shale's own stored base, not in a
   marker inside the note, which anybody can write.
3. **The code is built after the XWiki export is an add-on (#1146), inside it**, with a **source contribution point**
   in the add-on API (#1180) that is agreed with the add-ons lead first: an add-on today contributes sinks (EXT-132 to
   EXT-142); a pull needs a **source** that reads back into the vault, writes notes only through the core (never to the
   disk itself), keeps a stored base per entry, and shows conflicts through a core UI. The spec rows are written now
   (they hold whichever way the code is built); the code is not started before the contribution point exists. *Why:*
   writing the pull into the core now and moving it later is the double work the extraction (#810) is there to avoid,
   and a source that may write notes is the part of the API that must be designed once.
4. **Foreign pages** (pages Shale did not make, below the home) are pulled into the home folder as notes marked
   `xwiki-origin: foreign` in their front matter. Their **first push goes only through the force dialog** (decision 8):
   XWIKI-003 refuses a page Shale did not make, and that stays the rule for the plain push. *Why:* the pages are
   colleagues' work; a note edited by mistake must not overwrite it, and the dialog shows what would change.
5. **A pull runs only on command**: a button, a palette command, the CLI `shale pull xwiki`. Never in the background,
   never on opening a vault, never on a timer. *Why:* a pull changes notes the person may have open; it must happen when
   they expect it, as a push does (XWIKI-046), and the HTTP with a session cookie stays an act of the person.
6. **A page deleted in the wiki never deletes a note.** It is reported, the note is greyed and keeps its text and its
   stored base; what to do with it is the person's. The next push refuses to recreate it silently (it is a page that was
   deleted and made again, XWIKI-003); only the force dialog does. *Why:* the same reason as XWIKI-004, the other way
   round: a deleted page may be a slip, and a note is the only copy that stays.
7. **A page changed on both sides is a conflict and nothing is written.** A side-by-side view offers three choices,
   take the wiki's, keep mine, merge by hand (XWIKI-128); nothing is overwritten without a choice. *Why:* the base makes
   the conflict visible (three-way), and a merge that is wrong in silence loses a colleague's fix.
8. **A force push is an opt-in dialog per page.** Pages that a push refuses (changed in the wiki, foreign, or deleted in
   the wiki) can be overwritten only through a dialog that lists them with a diff of the wiki text before and after;
   nothing is ticked by default; the overwritten version stays in the page's history in the XWiki (XWIKI-129,
   XWIKI-130). There is no flag that forces from the command line. *Why:* XWIKI-003 said "there is no option that
   overwrites"; the owner now wants one, so it is made hard to do by accident and visible to undo.
9. **Order of work:** the note bar and the cookie button first (#1174, #1175, with the templates batch of ADR-0068),
   then the reader, the pull, the conflict view and the force push (#1177, #1176, #1178, #1179), the code after the
   add-on extraction.

**Setup** (addition of 2026-12-11, owner request). When the export (later the add-on) is set up, a **dry fetch** runs first,
once the home folder, the target and the connection check are in place: read-only, it lists what exists at or below the
target (the scope of decision 1) and asks whether to fetch it, with "Fetch all" (conflicts left out and listed),
"Choose…" (nothing ticked) and "Not now". Nothing is fetched without the answer; a vault that already holds pushed notes
gets the same dialog (unchanged pages shown as "already here"). The CLI prints the same list with `pull xwiki --dry-run`
The same dry fetch can also be started from "Fetch from the XWiki…" in the context menu of the home folder, the palette and Settings: three entries, one function (XWIKI-154); the folder entry exists on every folder below the home too, narrowing the scope to that folder's page and below, never widening it (XWIKI-155). (XWIKI-150 to XWIKI-155, #1176). *Why:* a first pull can bring hundreds of pages into a vault; the person sees the size and
the clashes before a single note is written.

**Amendment of 2026-12-15 (owner, #1179 and #1414; decision 8).** The force dialog is built first, before the pull, and it is **one window with the
review of the linked notes** (XWIKI-179 to XWIKI-188): what it shows is asked from the add-on in a read-only review (EXT-328), the confirmation carries
what was seen (EXT-329), and the save is the guarded save of XWIKI-173 with the seen version and date, so a page that changes again between the window
and the save is not written and is shown anew. It does not wait for the reader (#1177): until then the diff shows the XWiki text of both sides, what is on
the page now against what Shale would write. The conflict view (#1178) and the pull (#1176) stay as decided. *Why:* a dialog that shows a page and then
sends a plain `PUT` would overwrite whatever a colleague saved in between; the product's first rule is no data at risk, in the vault and in the wiki. The
command line still has no flag that forces; it lists the plain-text links and the pages that are not up to date as warnings (XWIKI-185).

## Alternatives considered

- **Pull the rendered HTML through Shale's `html_markdown` importer.** Rejected. It is what a reader gets, not what
  the page says: macros and layouts become their output (a `{{toc/}}` becomes a copy of a table of contents, a
  `{{include}}` the text of another page), what Markdown cannot say is lost, and a push of that note would write the
  lost page back. It damages exactly the pages we push back, and has no round trip.
- **XWiki's Markdown syntax extension** (the page is stored as Markdown and read as Markdown). Rejected. It is a contrib
  extension, not in the default flavor, and the office's admins add no extension (ADR-0062): it cannot be asked of
  them. A reader for the stock 2.1 syntax needs nothing on the server.
- **A background pull** (on a timer, or when a vault opens). Rejected (decision 5): it writes notes under the person's
  hands and spends a session cookie they did not hand over for that moment.
- **A raw `xwiki` block for everything the reader cannot read** (the rejected idea of ADR-0068). Rejected again: a block
  that anybody can type is the way scripts get into a page. The protected block is accepted only against Shale's stored
  base (decision 2).
- **Pull the whole space, or the parents too, for context.** Rejected (decision 1): it reads pages the vault was not
  given and brings another team's text into this vault.

## Consequences

- XWIKI-005 ("no pull-back") is replaced by the rows of XWIKI-110 and following when they become `IS NOW`; XWIKI-093
  stays and gets a pointer to XWIKI-125.
- The stored base is new per-vault state (XWIKI-114) beside `.shale/xwiki-state.json`; the file list and the status
  file (XWIKI-097) gain no new state except the one for a page gone from the wiki (XWIKI-119).
- A pull is the first code in the XWiki export that writes notes. It runs with the rules of the other importers
  (SEC-041, SEC-042, SEC-056, SEC-059, SEC-079) and is fuzzed like them (DEV-121).
- The code waits for #1146 and #1180; until then the spec is the agreement.
