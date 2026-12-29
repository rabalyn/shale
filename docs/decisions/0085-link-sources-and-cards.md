# ADR-0085: Link sources and link cards: an add-on answers a search after `[[x ` and says what an address leads to; NetBox and Immich are the first two

- **Status**: Proposed (2026-12-22), built. The points marked *orchestrator* are decided by the orchestrator, owner to confirm; the questions at the end are the owner's.
- **Date**: 2026-12-22
- **Specs**: EXT-430 to EXT-452 and EXT-457 to EXT-459 ([`docs/spec/addon-api.md`](../spec/addon-api.md)), NBX-001 to NBX-010 ([`docs/spec/netbox.md`](../spec/netbox.md)), IMM-001 to IMM-012 ([`docs/spec/immich.md`](../spec/immich.md)); the status of each row is in those files
- **Issues**: #1584 (the shared part), #1585 (NetBox), #1586 (Immich); related: #1583 (menus that list the link sources), #1579, #1336
- **Builds on**: [ADR-0056](0056-addon-api-source-protocol.md) (the protocol, no secret to an add-on), [ADR-0063](0063-store-the-same-file-once.md) (the same file once), [ADR-0064](0064-network-allowlist-and-socket-relay.md) and [ADR-0065](0065-one-connection-broker.md) (the host sends every request), [ADR-0077](0077-addon-sdk-and-two-classes.md) (the SDK), [ADR-0081](0081-forge-accounts-addon.md) (links are plain https addresses)

## Context

The owner wants to link the things of a NetBox and the pictures of an Immich server from a note (`[[n `, `[[i `), to see what a link leads to when the pointer rests on it, and to download a picture of Immich.

Shale has two precedents. The forge add-on completes `[[g ` from an index that the host keeps (FRG-204, FRG-207). Paperless completes `[[d ` with a search on the server (built into Shale). An index does not fit here: a NetBox can hold hundreds of thousands of addresses and an Immich as many pictures, they change all day, and a copy of a network's documentation on every computer is a risk of its own. EXT-024 already names the missing piece, a remote search as the source of the list.

Facts from the official documentation, read 2026-12-22 (not tried against a server yet):

- NetBox has no REST endpoint for its search over everything, only `?q=` on each list. Its older tokens go as `Authorization: Token <token>`, the newer ones (`nbt_...`, since 4.5) as `Authorization: Bearer <token>`.
- Immich takes its key in the header `x-api-key`. Its two searches are `POST` requests that change nothing. Whether its reduced pictures still hold the place of the photo is not documented, and `size=fullsize` may return the original.
- Shale adds three kinds of credential today (`Token token=`, `Bearer`, `Basic`), and none of them fits an older NetBox token or Immich.

## Decision

1. **One protocol feature, `link-source`**, with three requests of the host: `link/search`, `link/card` and `link/file`. An add-on that has it needs no code in Shale of its own: the list, the card, the cache, the limits and the words for errors are the host's. NetBox and Immich have no view, no index, no sync and no notes.
2. **A link is a plain web link**, `[name](https://...)`, as in ADR-0081. It works without Shale and names its server. Nothing else is stored, no snapshot of the attributes either: they would be out of date and would go wherever the note goes.
3. **One registry entry per source** (name, icon, prefix), Paperless and the forges included. The typed list, the toolbar and the right-click menu (#1583, #1579) are made from it. The list can also be opened at a place in the text with a search field of its own: the note changes only on a pick, as one undo step, and selected text becomes the label. A source can offer something to insert ("Picture from Immich"), which is a download like any other. The menus themselves are not part of this work.
   **The letters are settings** (owner, 2026-12-22): `n` and `i` are only the defaults of the existing setting `link_prefix`. No text names a letter or a key that is fixed in the code; each shows what is set now, and a change works at once. So the key for Link or Download, fixed at Alt+Shift+L until now, becomes a definable action.
4. **`[[n ` and notes that begin with "n "** (*orchestrator*): the source's hits come first; below a line follow up to three notes whose names begin with what was typed, prefix included. So a note `n something` is found as before. Without the add-on nothing changes. `p`, `d` and `g` keep their behaviour; the prefix can be changed in the settings (EXT-024).
5. **Load on the server** (*orchestrator*): nothing is asked below 2 characters or before 300 ms without a key; one search is out per source and an answer for older text is dropped; at most 8 rows; the same text is not asked again for 60 s.
6. **Several accounts**: a search asks each account of the add-on, and a row names its account when there is more than one. An address belongs to the account whose server and path it begins with. The host decides that; the add-on is asked only for an address of the account and of a form that its manifest names (`card_paths`).
7. **The card is the frame of the note preview** (EDIT-033 to EDIT-037, EDIT-168): same delay, size, keys and way to close. Keyboard: Shift+K in Vim-style editing as for a note, and a new command "Preview the link at the cursor" that works without it and can have a key. Touch: a long press opens the right-click menu, whose Preview entry comes with #1579, part 2.
8. **The card is kept in memory only** (*orchestrator*): fresh for 5 minutes, then shown at once with its time while it is asked again. Offline, the last one is shown with its time. Without one the card says in words: offline, not found (deleted, or hidden from this key), not allowed, or the key was refused. The link opens in the browser in every case.
9. **Read only is a rule of the host, not a promise of the add-on**: the manifest says `read_only`, and the broker then refuses every method but `GET` and `HEAD`, except `POST` to the exact paths that the manifest lists (Immich's two searches). The person's own key should have no write permission either; the form says which it needs.
10. **Two new credential schemes**: `api-key` (header `x-api-key`) and `auth-token` (`Token <value>`, or `Bearer <value>` when the value begins with the manifest's `bearer_prefix`). The host adds them; they follow the rules of `Authorization` on a redirect (SEC-066): never to another server.
11. **A download is Shale's own write.** The add-on names a file; the host fetches it into the spool (EXT-101), looks at the bytes and not at the name or type the server says, limits size and dimensions, makes the file name and saves it with `media::save_bytes_deduped`: never over a file, the same file once. The placeholder in the note is the web link, so a failure or a cancel leaves a working link and no part of a file.
12. **Certificates** as everywhere (CALENV-003): there is no switch to skip the check; the CA of a home server is added to the system's store.
13. **The shared part stands alone** and is handed over before the two add-ons: the core wires any add-on that declares `link-source` from its manifest and is tested with a fixture add-on (EXT-448). An add-on has only its own page below Settings → Add-ons, none at the top level (owner, #1587).
14. **Size and location are two independent choices** (owner): original, 1024, 2048 or 4096 pixels, each with the location kept or removed (EXT-449 to EXT-452). Defaults 2048 and removed, settings of the add-on, changeable for one pick (*orchestrator*). Shale makes the picture itself from the original: the server's previews are too small for most sizes, and the read source of Immich does not show whether they carry a location. Removing works by an allow-list, not by looking for known places, because a location can also stand in maker notes, in XMP, in an embedded thumbnail or in the video behind a motion photo. The result is read again before it is saved; what can't be checked (HEIC, RAW, video) is refused, not saved. For HEIC and RAW, a reduced size without the location is made from the largest picture the server has: its full-size JPEG when the administrator switched that on (off by default), else the preview of 1440 pixels. No new crate: `image` reads and writes the blocks, `roxmltree` reads XMP, `kamadak-exif`, in the tree through Typst, checks. `little_exif` and `img-parts` were looked at: they edit single blocks and keep the rest, which is the wrong way round here.

## Questions for the owner

- **Q1. What "Download" of an Immich picture saves.** Answered by the owner on 2026-12-22: everything must be possible, the original or a reduced size, each with or without the location (decision 14).
- **Q2. Small pictures in the `[[i ` list and the card.** Yes, loaded while the list or card is open, kept in memory only and never written to disk (*owner*, 2026-12-23, #1600). They come through a request of their own, `link/picture`, with the bytes in the answer: a blob of `link/file` would be a file in the spool, which is on the disk. Rejected: the preview for the card (some hundred KB for a small space; the thumbnail serves both and is asked for once).

## Alternatives considered

1. **An index in the host like the forge add-on.** Rejected: see Context; the size, the age of the data and the copy on the disk.
2. **Building both into Shale, like Paperless.** Rejected: the owner wants add-ons, and `shale` stays small.
3. **A shale-only link (`netbox://...`).** Rejected in ADR-0081 for the forges, for the same reasons.
4. **GraphQL for one NetBox request instead of several.** Rejected for now: it can be switched off on the server.
5. **Writing the attributes into the note.** Rejected: out of date at once, and it spreads a network's data. The owner did not ask for it.

## Tests

Work is counted, never timed (DEV-130): requests per typed text, answers dropped, cache hits. The helpers run against fake servers of their own crates; a podman stack for each comes later, after the owner has agreed to the download of the images.

Pictures are tested with small files made for it with made-up coordinates, one for each combination and format, with the location in EXIF, in XMP only, in IPTC, in the thumbnail, in a maker note and after the end of the picture. For "original, location removed" the compressed picture data is compared byte for byte.
