# ADR-0088: Inventories: an add-on offers rooms, devices and cables to the drawing editor, and writes single approved changes

- **Status**: Accepted (*owner*, 2026-12-28: "ok, lets build it like this and check out how it feels and behaves specced like this"). Points marked *orchestrator* are decided by the orchestrator, owner to confirm. Not built yet.
- **Date**: 2026-12-28
- **Issues**: #1734 (the epic), #1737 (reading), #1738 (writing); related: #1736 (device details without an inventory), #1427 (shapes)
- **Specs**: EXT-540 to EXT-560 ([`docs/spec/addon-api.md`](../spec/addon-api.md)), NBX-021 to NBX-041 ([`docs/spec/netbox.md`](../spec/netbox.md)), DEV-239 ([`docs/spec/engineering.md`](../spec/engineering.md))
- **Builds on**: [ADR-0003](0003-data-safety.md), [ADR-0056](0056-addon-api-source-protocol.md), [ADR-0082](0082-shape-catalogue.md), [ADR-0085](0085-link-sources-and-cards.md) (whose decision 9, read only, gets one narrow exception here), [ADR-0086](0086-changes-that-wait-for-an-answer.md), [ADR-0087](0087-addon-state-on-the-device.md)

## Context

Plans of rooms are drawn in Shale, and the same devices are documented in NetBox. The owner wants to drag rooms and devices from NetBox into a drawing, to compare the two, and to write what the drawing knows better back to NetBox. An inventory may hold thousands of devices, documented unevenly: some rooms completely, some from a bulk import with bare names, some half.

What the owner decided:

- Everything works fully without NetBox. NetBox only adds to it.
- A device documented in NetBox has its details only there. Shale keeps no second copy and syncs nothing by itself.
- Every difference is asked, in both directions, for the selection the person made.
- Deleting in the inventory from within Shale is possible, with an approval by hand (2026-12-28).
- New objects are "planned"; HDMI, audio and similar sockets are rear ports of the type "other"; which level is a building, floor or room is asked once for each account; drafts lie in the vault, also in a synced one (2026-12-28).

Facts from NetBox 4.7.7 (source and documentation, read 2026-12-28) that shaped the rules:

- An answer about **one** object has a weak `ETag` made from the time of its last change, and `If-Match` is checked under a lock (from 4.6 on). Lists and changes of several objects have none.
- A new device gets the ports its type has at that moment. Ports a type gets later do not reach the devices that exist.
- Asset tags are unique, serial numbers are not. A device's name is unique for site and tenant, ignoring case, and may be missing.
- `OPTIONS` on a list names the choices of its fields, and has a part for `POST` only when the token may write and its user may add such an object.
- There is no kind of port or cable for HDMI, audio, loudspeakers or DMX.
- Deleting a device deletes its ports and their IP addresses with it, but leaves its cables with one end.

## Decision

1. **A general inventory, not NetBox, in the core.** The add-on answers requests for places, objects, partners, completions, addresses and the way of a cable. Another system can be added without touching Shale (EXT-540).
2. **The same kinds and fields for the vault's own details and for every inventory** (EXT-541). So there is one side panel, and a device moves from the vault to an inventory without a translation.
3. **The drawing keeps one web address for each device**, as links do (ADR-0085, decision 2). It works in a browser, needs no account name, and is one thing to leave out of an export. It is hostile input, so it is only compared with the accounts and never fetched. A cable needs none, its two ends tell it. A device made in Shale has its details in the vault until it is made in the inventory; the details then point to the new home, so no drawing is rewritten (SHAPE-094).
4. **Reading is done on request and for many objects at once.** No sync, no index. The last values are kept on this computer only, for looking at them offline (EXT-550).
5. **Writing is a second feature with a permission of its own, for each account, off at first.** The limit is the host's, not a promise of the add-on: the broker lets one `POST`, `PATCH` or `DELETE` pass for one approved step and nothing else; deleting has a second switch, and `PUT` can't even be declared (EXT-552, EXT-553).
6. **One step is one object is one request.** NetBox can change many objects at once, but then all or none, without `If-Match`, and an answer that gets lost would leave all of them unknown. One at a time costs more requests and gives each change a check, a result and a place to go on from.
7. **The approved old value is what is checked, not the time of the last change.** Otherwise a change of an unrelated field would stop every write. `If-Match` closes the moment between the check and the write. Where the server has no `ETag`, the check directly before the write is all there is, and Shale says so.
8. **A lost answer is unknown, not failed.** Shale looks for the object before it sends the step again (EXT-556). That needs something that makes an object the one; for each kind NBX-035 says what.
9. **Drafts are files in the vault, one for each object** (EXT-557), for the reasons of ADR-0086: git has nothing to merge, and they are there on the other computer. Approvals are not kept: they count for one run on one computer.
10. **A deletion is started by the person, never proposed because something is missing in a drawing**, and approved one by one after Shale has shown what goes with it (EXT-559, NBX-041). The first version of this decision was that nothing is ever deleted; the owner changed it on 2026-12-28.

## Consequences

- A vault that is synced to a server carries the drafts, with names and addresses of devices, until they are written or discarded. The guide says so.
- Changing 40 devices is 40 steps and at least 80 requests. They run one after the other for an account; the list shows the progress and can be stopped at any step.
- Equal changes of several objects are approved with one tick in a group row that opens to the single objects (*owner*, 2026-12-28); every other change has a row of its own (EXT-554).
- Taking back a write brings the old values back. It doesn't remove what was made new and can't bring back what was deleted.
- Without an `ETag` two people who write the same field in the same moment can still overwrite each other. NetBox's change log holds both values.

## Alternatives considered

1. **A copy of the inventory in the vault with a sync.** Rejected by the owner: a second place that drifts, and too costly for thousands of devices.
2. **The details of each device in the drawing file.** Rejected: one device stands in several drawings, and its values would go wherever the drawing goes.
3. **A device note in the vault as the master.** Rejected by the owner, for the same reason as 1.
4. **NetBox built into Shale.** Rejected: ADR-0085, alternative 2, and EXT-141.
5. **Changes of many objects in one request.** Rejected, see decision 6. Reading does use them.
6. **GraphQL for reading.** Rejected as in ADR-0085: it can be switched off on the server.
7. **`If-Match` with the `ETag` of the time of the compare.** Rejected, see decision 7: it would refuse for any change of the object, also of a field nobody asked about.

## Tests

Requests and steps are counted, never timed (DEV-130). The helper runs against a fake NetBox that can cut the connection before and after it took a request, answer `412`, leave the `ETag` out and give fewer rows than asked. The podman suite uses uneven data (DEV-239), a token without the right to delete, and a second person who changes a value in between (NBX-040).
