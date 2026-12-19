# Two GitHub issues (rabalyn/shale), filed 2026-12-19

---

## #1564: Show in the editor when a link points to a file in a private space

A note that is published can link to a file that lies in a "private space":
- in a folder that the site's rules exclude (SITE-055);
- linked only from a note with `publish: false`;
- linked from a note of a private kind (`type: email`, …).

The site export only holds such a file back when a note of a private kind links to it (ADDON-036). A file that only
excluded notes link to is published as soon as a published note links to it, for example through raw HTML such as
`<video src="Private/photo.png">`. This is intended: an active link shows intent. But the person may not notice that the
target lies in a private space.

Proposal: the editor marks such a link, with a small mark or tooltip next to it: "points to a file in a private space
(excluded folder / not published note): it will be published with this note". The link is not blocked, and nothing
changes in the export. The person can check the link and remove it.

To decide in the spec:
- which places count as private spaces: excluded folders, excluded tags, `publish: false`, private kinds;
- whether the publish dialog lists such links too.

Found while merging `dev/person-colours-3` into the trial batch (tests `site_107_*` in `html_addr_export_tests.rs` and
`site_106_*` in `scope_tests.rs`).

---

## #1565: Indenting an item of a numbered list does not renumber the items after it

Steps:
1. Write a numbered list with three items: `1. a`, `2. b`, `3. c`.
2. Put the cursor on `b` and indent it (Tab).

Expected: `b` becomes item 1 of a nested list, and `c` is renumbered to `2.`.
Actual: `c` keeps its old number `3.`. The numbers after the indented item are not updated. Outdenting has the same
effect.

This is being fixed together with the docx_028 list work in the person-colours merge; this issue tracks it and gets the
spec row and the test.
