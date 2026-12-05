# ADR-0059: PDFs and pictures go to Git LFS too

- **Status**: Accepted (owner decision, 2026-12-01)
- **Date**: 2026-12-01
- **Specs**: SYNC-096, SYNC-097, SYNC-098 (and SYNC-017, SYNC-018, SITE-069 as amended)
- **Issues**: rabalyn/shale#930 (OPEN-021)
- **Amends**: [ADR-0015](0015-media-playback-and-storage.md) ("Storage: Git LFS", step B.3 and B.4)

## Context

ADR-0015 sends sounds and videos to Git LFS, because they are large and do not merge. Pictures and
PDFs are large too (photos, scans, screenshots), and every version of them stays in the history of
every clone. The owner decided on 2026-12-01 that they go to LFS as well. `.gitattributes` has no
size limit, so a rule by size ("only files over 1 MB") is not possible: all of them go, small
screenshots too.

Three questions were open: what happens to pictures already committed as plain files, what happens
to vaults that were set up before this change, and the SVG of the formula builder (ADR-0042).

## Decision

1. **The vault's block grows.** Shale's block in `.gitattributes` (ADR-0015 B.3) gets a line for
   `pdf` and for every picture extension Shale shows (`png`, `jpg`, `jpeg`, `webp`, `gif`, `bmp`),
   lower and upper case, besides the sounds and videos. One list in the code
   (`gitsync/lfs.rs`), the picture list is `media::IMAGE_EXTS`, so a new picture type added to the
   viewer is routed to LFS without a second edit.
2. **SVG stays plain git.** It is text: it diffs and merges, formula SVGs (VAULT-049, ADR-0042) are
   small and carry their TeX in `<metadata>`, and a pointer file would make them unreadable on a
   machine that did not download them.
3. **Existing plain files are left alone.** "Store pictures, PDFs and media with Git LFS" (ADR-0015 B.4) still
   renormalises only sounds and videos. Pictures and PDFs that are tracked as plain files stay
   so until they change: then the next sync stores the new version as a pointer. History is never
   rewritten (SYNC-012), and one commit that converts thousands of pictures is not a side effect of
   a button. A migration (`git lfs migrate import` and a force push, which Shale never does) is a
   manual step the user guide explains. A button that offers the conversion followed (#936, SYNC-100): one commit, no rewrite.
4. **Vaults set up before this change get the new lines with their next sync** (SYNC-098): before
   a sync commits, an out-of-date Shale block (and only that block) is rewritten. Without it, a
   vault that already stores sounds with LFS would keep committing new pictures as plain files
   until the person pressed the button again. The user's lines outside the block, and a vault with
   LFS lines of its own and no Shale block, are not touched.
5. **The repository of a published site keeps the media-only block** (SITE-069). A server that
   builds the site from the publish branch has no LFS smudge, so a picture there would be a pointer
   file on the web page.
6. **A PDF that is still a pointer file** says "Not downloaded (size) — Download" in the reading
   view, like a picture does (SYNC-020).

## Consequences

- Every machine that commits pictures needs git-lfs, as for media (the guard of ADR-0015 E now
  covers them): a missing git-lfs stops the sync before it commits.
- Other computers get pointers for the new pictures and PDFs, which are downloaded on demand or by
  the vault setting `sync.lfs_download = always`. Places that read a picture outside the viewers
  (the editor's PDF embed, exports, mail attachments) see the pointer until it is downloaded;
  handled in #935 (SYNC-099): one pointer check, "Not downloaded" in the editor, a left-out file and a warning in the exports, a refusal for mail, chat and import.
- A vault with many old plain pictures keeps them in the history; only new versions are small.
- The setting's name and the button's label said "media" first; since #936 they say "Store pictures, PDFs and media with Git LFS".

## Alternatives considered

- *Convert the tracked pictures and PDFs with the setup button.* Safe in principle, but a large and
  surprising commit, and every other computer then downloads pointers for all of them. Left to a
  later, explicit migration.
- *A size threshold.* Not expressible in `.gitattributes`; a pre-commit rule would be a second
  mechanism that Shale does not run (SEC-029).
- *SVG in LFS.* Rejected, see 2.
