# ADR-0051: Typed properties: widgets for the front matter, edited in place, the YAML kept as written

- **Status**: Accepted (2026-11-27; built in four phases, all rows IS NOW)
- **Date**: 2026-11-27
- **Specs**: EDIT-178 to EDIT-183 and EDIT-187, all IS NOW ([`docs/spec/links-and-editor.md`](../spec/links-and-editor.md))
- **Issues**: #742
- **Builds on**: [ADR-0001](0001-spec-driven-development.md) (spec-driven), EDIT-060 to EDIT-063 and
  EDIT-081 to EDIT-084 (the card and the folded front matter), ADR-0034 (`created`, `modified`,
  `priority`), ADR-0044 (a change of the note that the window makes goes through its normal save)

## Context

Obsidian shows the front matter as **typed fields**: a checkbox, a date picker, chips for a list,
a number, a text, edited in place, with the type chosen per property name. In Shale the
properties are read-only: the reading view draws a card (EDIT-063), the editor folds the front
matter and the raw lines are the only way to edit (EDIT-081, EDIT-084). The only code that writes a
property is `note_props::set_property` (for `created`, `modified`, `priority`, VAULT-045 to 047).
`markdown::front_matter_values` reads scalars, flow lists and block lists with their quotes removed
(EDIT-067) and nothing more: no dates, no numbers, no nesting.

People who use Shale as a drop-in replacement for an Obsidian vault expect to tick a box or pick a
date without opening YAML, and expect that Shale never rewrites the YAML they wrote.

## Decision (proposed)

1. **Types.** `PropType` is `Text`, `List`, `Number`, `Checkbox`, `Date` or `DateTime` (Obsidian's
   six; its `tags` and `aliases` are lists). A property's type is the **declared** type of its name
   in the vault, else the type **inferred** from its value: `true` / `false` is a checkbox, a number
   (`12`, `-3.5`, no leading zero but `0`) is a number, `YYYY-MM-DD` is a date, an ISO date with
   a time is a date and time, a YAML list (flow or block) is a list, the rest is text. A value that
   does not fit its declared type (`due: soon` as a date) is shown and edited as text and is not
   changed. Nested maps and multi-line text blocks are shown as read-only text.
2. **Where declared types live** (owner decision 2026-11-27): Shale **reads**
   Obsidian's `.obsidian/types.json` (`{"types": {"due": "date"}}`, one type per name for the
   whole vault) when it is there, and keeps its own declarations, for names Obsidian does not have,
   in the vault's device-independent settings (ADR-0005, the `property_types` table of `.shale/settings.json`), never in `.obsidian/`. A type chosen in
   Shale for a name that `types.json` already types is **not** written back to it: Shale never edits
   another program's settings file. No other place is read or written for types.
3. **The YAML stays as written.** A change writes **only the lines of the changed key**: the same
   key spelling and case, the same place in the front matter, the same line ends (`\r\n` or `\n`),
   every other line byte for byte, comments and blank lines included. A list keeps its form (flow
   `[a, b]` stays flow, a block list stays a block list, an empty one becomes `[]`). A text value is
   quoted only when YAML needs it (`: `, ` #`, a leading `[ { & * ! | > ' " % @` or backtick, or when
   it would read as another type: `"true"`, `"2026-11-12"`, `"12"`). One function does it
   (`properties::write`), tested by a property test: *change one key, and everything else is
   identical*. A note without front matter gets one, as `set_property` does.
4. **The card is the field editor.** The reading view's card (EDIT-063) gets an **Edit** toggle
   (pencil) that turns each row into its widget: a checkbox; a number field; a one-line text
   field; chips for a list (✕ on each, a field to add; Enter or comma adds, Backspace on an empty
   field takes the last one back); a date field with a small month picker (the calendar module's
   date logic, one click on a day) and a time field for a date and time. A row has a type button
   (the six types) and a menu (delete). **Add property** at the end: a name field with completion
   from the names of the vault's notes, then the type. Links `[[x]]` in a text or list value are
   links as in the body (LINK-001). The kinds of card (mail, event, Word import) keep their
   look; their keys are editable through **All properties** (EDIT-063), which shows every row.
5. **A change is an edit of the note.** The card sends `ReaderAction::SetProperty { key, value }`
   (a new action like the task box's); the window applies `properties::write` to the text of the open
   note buffer, as one undo step, and the normal save writes it (ADR-0044 §4 does the same for a
   fold mark). A note that cannot be written still shows the change and says it was not saved. Editing
   a property updates `modified:` like any other edit of the note (owner decision 2026-11-27): the
   stamp (VAULT-046) is set as for any other change of the note's text.
6. **The Edit toggle is on both cards** (owner decision 2026-11-27): the reading view's card and the
   editor's folded card (EDIT-081, EDIT-084), which is drawn in the text box by the folding code
   (EDIT-071, `fold_ui.rs`). The raw lines stay the editor's way to the text; the toggle is a second way
   to the same change, and both write through `properties::write`. A card changed in the editor edits the
   note's text in the buffer (one undo step); the editor draws the card again from the new text.
7. **Not in this decision:** a vault-wide properties view or a table over properties (that is the
   Bases of #744), renaming a property in every note, Dataview inline fields (`key:: value`), and
   YAML anchors and nested maps.

## Phases

1. **Model and writer** (no UI): `PropType`, inference, `properties::value_of`, `properties::write`,
   the round-trip property test, `types.json` reading. Spec EDIT-178, EDIT-179, EDIT-183.
2. **The card edits**: Edit toggle, checkbox, number, text and list widgets, `SetProperty`, undo.
   EDIT-180.
3. **Dates**: the date and time widgets. EDIT-181.
4. **Add, delete, type menu, name completion**; the toggle on the editor's folded card. EDIT-182, EDIT-187.

Each phase lands with its tests, its user guide section and its changelog entry.

## Tests

Parser and writer: every type and every inference rule, a value that does not fit, quoting
rules, `\r\n` notes, a note with no front matter, block and flow lists, comments kept, a property
test that changes one key of a generated front matter and compares every other byte. UI: a click on a
checkbox flips only that line in the buffer; a chip is added and removed; a date picked writes
`YYYY-MM-DD`; Ctrl+Z undoes one change; a read-only note says it was not saved.

## Consequences

- The card gains a state (Edit on or off, per note, not saved) and a write path: the first place in
  the reading view that edits the note's text, besides the task boxes and the fold marks.
- `types.json` makes types shared with Obsidian, which is the point, but a name typed differently
  in Shale and Obsidian shows the Obsidian type: documented, not hidden.
- The writer is the risk: a bug there damages a user's front matter. Hence the property test, the
  rule that only one key's lines change, and that nothing is ever rewritten when the value did not change.

## Decisions of the owner (2026-11-27)

1. Declared types: read `.obsidian/types.json`, keep Shale's own in the vault settings, never write `types.json`.
2. A card edit updates `modified:` like any other edit.
3. The Edit toggle is on the reading view's card and on the editor's folded card.
4. Dates are always ISO (`2026-11-12`, `2026-11-12T14:30`); a date written another way is shown as text and left alone.
5. Go to build (2026-11-27): four phases, each on a branch of its own, the last turns this ADR into Accepted.
