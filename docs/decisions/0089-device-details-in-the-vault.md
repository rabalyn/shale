# ADR-0089: The details of a device are kept once in the vault, one file per device, beside its drawings

- **Status**: Proposed (2026-12-28). The owner's go for the behaviour is on #1734 ("ok, lets build it like this and check out how it feels and behaves specced like this"); the points under "Decided while writing" wait for their word
- **Date**: 2026-12-28
- **Specs**: SHAPE-081 to SHAPE-096 ([`docs/spec/shapes.md`](../spec/shapes.md)); DATA-003, DATA-004, DATA-013, DATA-022, VAULT-004, VAULT-017, VAULT-035 ([`docs/spec/vault-and-files.md`](../spec/vault-and-files.md)); SYNC-008, SYNC-009
- **Issues**: #1736 (this decision), #1734 (the epic), #1737 and #1738 (an inventory such as NetBox on top), #1427 (the shapes)
- **Builds on**: [ADR-0082](0082-shape-catalogue.md)

## Context

A person who plans a room draws the same device in several drawings: the room, the signals, the network. Its name, room, serial number,
tags, addresses and VLANs belong to the device and not to one picture of it. The owner wants this to work fully without any other
system, wants one place for each device, and wants no copy of an inventory in the vault. No data may be lost or made inconsistent,
above all when a vault is used on two computers, through git, a synced folder or a network share.

## Decision

1. **One readable TOML file per device**, `.shale/devices/<id>.toml`, with a random id. Own fields are defined in `.shale/device-fields.toml`.
2. **The drawing holds the id and nothing else of it**, in the label of the device, whatever the format of the drawing (SHAPE-097, SHAPE-098). The name on the shape stays in the drawing, because the picture needs it.
3. **The details are written before the drawing**, both through the safe write of the vault. A drawing that points to missing details says so and changes nothing.
4. **Details are never removed by the way**: not when a shape or a drawing is deleted, not when a device is replaced, and not by closing the vault. Only "Delete details" does it, into the trash.
5. **A device has one home.** When an inventory takes it over, the file keeps the address there and the values the inventory did not get. The core knows inventories in general and none by name.

## Alternatives

- **The details in each drawing.** The copies drift apart, and a drawing given away would carry serial numbers and addresses. This was the first proposal on #1734 and was dropped there.
- **A note per device.** For devices of an inventory it was turned down by the owner: a second place on every computer. For devices of the vault it would mix free text with fields that Shale rewrites, and put hundreds of notes into the lists and the search.
- **One file for all devices.** Simple to read, but two computers that each add a device change the same place: git makes a conflict of it, and a synced folder a conflict of the whole file, so the changes of all other devices would have to be sorted by hand. A merge of Shale's own would help in git sync only.
- **A database.** Not readable, not mergeable, against the rule that a vault is files.

## Consequences

- Changes to different devices never conflict, with every way of syncing, and git sync needs no new merge code. Two changes of one device give a conflict copy that Shale shows field by field.
- Many small files: they are read in the background, cached, and read again only when one changed. The limits are in SHAPE-084.
- `.shale/` now holds content a person made by hand, own shapes included. The option of VAULT-035 that deletes `.shale/` for good has to leave it alone (SHAPE-096); that comes with this work, not after it.
- A drawing alone, without its vault, has no details. That is wanted (SHAPE-095).

## Decided while writing, owner to confirm

One file per device; the details are no step of the drawing's undo (SHAPE-088); the name's home is the details (SHAPE-091); details outlive the drawing (SHAPE-092); a replaced device is another device unless the person says it is the same (SHAPE-093).
