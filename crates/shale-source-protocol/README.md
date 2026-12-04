# shale-source-protocol

The Shale Source Protocol (SSP): what Shale (the host) and an extension (a helper executable
`shale-source-<id>`) say to each other. Design: [ADR-0056](../../docs/decisions/0056-addon-api-source-protocol.md);
rules: [`docs/spec/addon-api.md`](../../docs/spec/addon-api.md) (EXT-003 to EXT-025). GPL-3.0-or-later.

- `framing`: JSON-RPC 2.0, one JSON object per line, at most 1 MiB; an over-long, non-UTF-8 or invalid line is an
  error value and never a panic.
- `v1`: the frozen snapshot of protocol major 1 (`ssp/hello` and its negotiation, the data model, the method names);
  the crate root re-exports the current major. Unknown fields are ignored and every enum has an `Other` arm.
  There is no `secret/get`: an extension never gets a password.
- `tzrule`: the POSIX TZ rule that carries the time zone on the wire (EXT-099), with the calendar arithmetic it needs; the
  core's `time.rs` imports it.
- Protocol 1.1 (#1020): additive features named in `hello` (`feature::V1_1`): the manifest's `credential`, `note_layout` and
  `account_schema`, the layout proposal, `http/request` to a blob, `usage/prune`, `vault/list`, `vault/retire`, `vault/state`,
  and the sync params' vault id, zone and confirmation (EXT-094 to EXT-105).
- `transport`: an `Endpoint` over any `Read + Write`, and `in_process()`, two endpoints in one process that carry the
  same lines as stdio.
- `validate`: the size and shape checks the host runs on what an extension sends.
- `testing`: `FakeHost` and `FakeSource`, to test each side alone.

Depends on `serde` and `serde_json` only, and never on Shale.
