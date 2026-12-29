# ADR-0091: Shared lists and records: an add-on says what a thing is, the core draws it, keeps the changes and asks

- **Status**: Proposed (2026-12-29). Not built. What the owner agreed is marked *owner*; points marked *orchestrator* are ours, owner to confirm.
- **Date**: 2026-12-29
- **Issues**: #1776 (the epic), #1780 (reading), #1782 (icon packs), #1783 (the view), #1781 (KitchenOwl); related: #1230 (texts), #1738 (writing to an inventory), #1743
- **Specs**: EXT-561 to EXT-576 ([`docs/spec/addon-api.md`](../spec/addon-api.md)), KOW-001 to KOW-023 ([`docs/spec/kitchenowl.md`](../spec/kitchenowl.md)). They cover reading and icon packs. The rows for writing and for records come before the code of their steps, with the decisions below as their frame.
- **Builds on**: [ADR-0003](0003-data-safety.md) (data safety), [ADR-0056](0056-addon-api-source-protocol.md) (the protocol), [ADR-0085](0085-link-sources-and-cards.md) (links, cards, read only), [ADR-0087](0087-addon-state-on-the-device.md) (state on the computer), [ADR-0088](0088-inventories.md) (writing with approval), [ADR-0090](0090-loose-coupling.md) (loose coupling), [ADR-0092](0092-texts-of-add-ons.md) (texts of add-ons)

## Context

Shale should offer the shopping lists and recipes of KitchenOwl, a self-hosted app, so that a list or a recipe can be updated quickly without leaving the notes. The add-on should offer everything KitchenOwl offers.

Nothing in the protocol fits. A panel (`v1/panel.rs`) has texts, buttons and fields, but no ticks, sections or keyboard selection. A family of notes would write a list that changes many times a day into the vault. A view made only for KitchenOwl would bind the core to one server, and the next list service would need another one.

Facts about KitchenOwl 0.9.1, tried on a local server on 2026-12-29, that shaped the rules:

- No version, no `ETag`, no "changed since": reading a list again means reading it whole, and the last writer wins.
- Adding a thing that is on the list already answers "ok" and drops the new amount.
- An amount is one free text ("2x", "0,5 l", "a handful").
- The token for programs never expires and may do everything the person may.
- A list for four people is small: all lists of a household are about 1 kB, 640 known items 216 kB.

## Decision

1. **Two general parts instead of a view for one server** (*owner*): **shared lists** and, later, **records** (recipes, expenses, members). An add-on says what a thing *is*; the core decides how it looks, moves and is asked about. So all add-ons look and work alike, and growing the panel into a language for layouts isn't needed.
2. **What a list is.** A *group* (a household, a team) has lists. A list has sections in an order and entries. An entry has a name, an amount, a section, a state (open or done) and, where known, who added it and when, and a picture by name. Nothing in it is a word of KitchenOwl.
3. **An amount is a number with a unit, or a text** (ADR-0092), and always carries the text of the server as it stands. A text that isn't understood completely stays a text. So the core can write "0,5 l" in German and later add up, and never changes what it doesn't understand.
4. **Reading is whole and bounded.** One request reads whole lists, there is no index and no sync job. The core asks while a list is in view and never when nothing is open. The last state read is kept on this computer for looking at it without a connection, never in the vault, and is never the base of a write.
5. **The first step can't write.** The manifest says `read_only`, and the broker lets only `GET` through (EXT-442).
6. **How writing will work** (rows with step 2):
   - Adding, ticking off and changing an amount go out **at once, with undo** (*owner*). Deleting, and saving a record, always ask first (*owner*).
   - The core, not the add-on, writes each change to disk **before** it is sent: one small file for each change, on this computer. It is never dropped because of its age or because the server refused it; it stays in a list that can be seen, with the reason.
   - Each change carries the value the person saw. The add-on looks at the server's value right before it writes. If that is different, nothing is written and both values are shown.
   - **A change is one field** (*owner*): the add-on sends what the person changed and nothing else, because other apps use the same server. Where a server takes only the whole thing, the add-on reads it, changes it, compares and sends it. Reading, refreshing, drawing and tidying up never write, and undo writes only while the server still has what Shale wrote.
   - A lost answer is *not known*, never *failed*. The add-on looks first; what would double when sent twice isn't sent again without the person.
   - The manifest names every method and form of address that may write, and the core refuses all others. This is needed because a token may be able to do more than the add-on should. It is the mechanism of EXT-552 and EXT-553, made once for both.
   - **The limit stays and is said:** where a server has no conditional write, a moment remains between look and write, and another app can overwrite Shale's change.
7. **Records** (rows with step 3): the add-on declares its kinds with their fields, using the sorts of value of ADR-0092, and the core draws them as a list, a week or sums, and as a form. Until then no row promises anything about them.
8. **Pictures of an add-on are data** (*owner*: the item pictures of KitchenOwl come from Tabler Icons with own drawings). A package may bring an *icon pack*: lines on a grid of 24 by 24, as path data. The core reads neither a font nor an SVG file from an add-on. A picture always stands beside a name, takes the colour of the theme and the size of the text, and an unknown one is a neutral sign. **The name is the server's, the picture only ours** (*owner*): the core never exchanges, fills in or corrects a name, and the pack says which pictures only stand in, so that a chooser can say what others will see.
9. **One entry in the ribbon for each add-on with lists** (*orchestrator*), with the name and picture of its manifest, not one for "all lists". Its records come into the same tree later. The quick box of step 2 knows the lists of all add-ons.

## What knows what (ADR-0090)

| Part | Knows | Does not know |
|---|---|---|
| List model of the core (a base module) | groups, lists, sections, entries, amounts, states, and how they compare | add-ons, accounts, HTTP, notes, windows, KitchenOwl |
| List view, side bar, later the quick box | the list model; an interface "a place that has lists" that answers reads | who is behind the place, the protocol |
| Adapter in `src/extension/` | the protocol and that interface | the view, names of add-ons |
| Icon module (shared, below lists and callouts) | path data, a rectangle, a colour | add-ons, lists, callouts |
| Protocol crate | the wire types and their checks, no I/O | Shale, KitchenOwl |
| Add-on `kitchenowl` | KitchenOwl's API, the protocol | files, the vault, windows, the token |

The core has no name, address, text or rule of KitchenOwl. A test with a made-up add-on, which has other groups and no amounts, proves that the lists work without it.

**No tight coupling is planned.** One existing place is touched: the reader and painter of path data in `src/callout/icons.rs` move to a shared module, so that lists don't use callouts. The shapes and exports of callouts stay as they are.

## Consequences

- Step 1 takes longer than a view for one server, and the next list service needs only an add-on.
- The core keeps a copy of the lists on the computer. It is listed in Data usage and goes with the account.
- A list that changes elsewhere is up to the refresh time old while it is in view. Updates that arrive by themselves come in step 2.
- Our pictures and those in KitchenOwl's own app look different; the name of the picture is the same on both sides, and the chooser shows it (KOW-003).
- People in one household use Shale and the official apps together (*owner*: "100% compliant"; KOW-001 to KOW-011). The official app sends a whole item when one field is changed, so it can undo a change made in Shale; that is said, not hidden.

## Alternatives considered

1. **A view only for KitchenOwl.** Rejected by the owner's choice of general parts, and by ADR-0090.
2. **Lists as notes with tick boxes, synced both ways.** Rejected: the server has no versions, so each sync would have to guess, and a list that changes all day fills the history. Taking lines of a note onto a list, on request, comes in step 2.
3. **A free layout from the add-on.** Rejected: each add-on would look different, and keyboard, states and large text would be solved again each time.
4. **Tasks (VTODO) as the model.** Rejected: a shopping list has amounts and sections and no dates; the two overlap only in the tick.
5. **A font or SVG files as icon pack.** Rejected: both need a large reader for data from outside. Path data is a few commands with numbers.
6. **The add-on keeps the waiting changes itself.** Rejected: the core writes and checks first, and every writing add-on needs the same.

## Tests

Work is counted, never timed (DEV-130): requests for each opened view, none with nothing open. The model is tested without an add-on, the protocol with a made-up one, the add-on with a fake server and then against the real one of `tests/kitchenowl-env/` (DEV-242).
