# shale-source-protocol

The Shale Source Protocol (SSP): what Shale (the host) and an extension (a helper executable
`shale-source-<id>`) say to each other. Design: [ADR-0056](../../docs/decisions/0056-addon-api-source-protocol.md);
rules: [`docs/spec/addon-api.md`](../../docs/spec/addon-api.md) (EXT-003 to EXT-025). GPL-3.0-or-later.

- `framing`: JSON-RPC 2.0, one JSON object per line, at most 1 MiB; an over-long, non-UTF-8 or invalid line is an
  error value and never a panic.
- `v1`: the frozen snapshot of protocol major 1 (`ssp/hello` and its negotiation, the data model, the method names);
  the crate root re-exports the current major. Unknown fields are ignored and every enum has an `Other` arm.
  There is no `secret/get`: an extension never gets a password.
- The domain helpers moved out into crates of their own (EXT-253): `shale-tzrule` (the POSIX TZ rule that carries the time zone
  on the wire, EXT-099, with the calendar arithmetic it needs), `shale-ical` (EXT-190), `shale-dav` (EXT-191) and `shale-people`
  (EXT-114). This crate uses only `shale-tzrule`, to check the zone rule of a sync.
- Protocol 1.1 (#1020): additive features named in `hello` (`feature::V1_1`): the manifest's `credential`, `note_layout` and
  `account_schema`, the layout proposal, `http/request` to a blob, `usage/prune`, `vault/list`, `vault/retire`, `vault/state`,
  and the sync params' vault id, zone and confirmation (EXT-094 to EXT-105).
- `feature::DEVICE_STATE` (`device-state`, EXT-485 to EXT-488, #1395): `device/state`, documents the host keeps on this computer
  for an add-on (`DeviceState`: read, write, forget, clear_cache, size), declared by the manifest's `[[state]]`.
- `feature::SHARED_LISTS_WRITE` (`shared-lists-write`, EXT-593 to EXT-597, #1797): `lists/write` makes one change and `lists/look` only reads its value of now (for an `add`, `done` and the look may name the `entry` they are about; optional, so older add-ons and hosts work as before); the manifest names
  every form of request that may write in `[[shared_lists.write]]`, and the host lets one such request out for each change.
- `feature::SYNC_PENDING` (`sync-pending`, EXT-289, #1390): `SyncParams::pending`, the proposals (`PendingProposal`: family and id, never a text) that the host accepted
  and has not written yet. An add-on that lists the feature proposes each of them again at this run whatever its sync point says; the host drops the entries
  that a clean run did not get proposed again. An add-on that does not list it is never sent the field.
- Protocol 1.2 (#1021, ADR-0072, EXT-162 to EXT-169): the chat, additive and used only when both sides list the names of
  `feature::V1_2` (`chat-timeline`, `chat-send`, `chat-trust`, `chat-media`, `session-secret`, `net-allow`; `ChatSupport::of`
  says which a negotiated pair has). `v1/chat.rs` has the typed payloads (`ChatEvent`, the room list), `v1/chat_timeline.rs` the
  timeline as a collection per (room, thread) with `TimelineBuilder` and `apply_order`, `v1/chat_cmd.rs` the requests
  (`chat/command`, `chat/trust`, media and archive by blob handle) and the notices, `v1/chat_session.rs` the OAuth redirect
  answer, the session secret and `net/allow`. Secrets show only a length in `Debug`, and a `ChatSecret` is wiped when it is dropped.
  `ChatCommandParams::connection` and `ChatNotification::connection` (EXT-165, #1532, both optional): the host numbers its connection on a
  command, and an add-on that knows the field returns the number unchanged on the notice that tells that command's outcome (`queued`,
  `not_sent`, `not_sent_in`, `file_queued`, `file_not_sent`, `edit_not_sent`), so the host can tell a late notice of an older connection from its own.
- `transport`: an `Endpoint` over any `Read + Write`, and `in_process()`, two endpoints in one process that carry the
  same lines as stdio.
- `validate`: the size and shape checks the host runs on what an extension sends.
- `testing`: `FakeHost` and `FakeSource`, to test each side alone.

Depends on `serde`, `serde_json`, `zeroize` and the leaf crate `shale-tzrule` only, and on no other Shale crate.
