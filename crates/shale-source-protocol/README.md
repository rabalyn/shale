# shale-source-protocol

The Shale Source Protocol (SSP): what Shale (the host) and an extension (a helper executable
`shale-source-<id>`) say to each other. Design: [ADR-0056](../../docs/decisions/0056-addon-api-source-protocol.md);
rules: [`docs/spec/addon-api.md`](../../docs/spec/addon-api.md) (EXT-003 to EXT-025). GPL-3.0-or-later.

- `framing`: JSON-RPC 2.0, one JSON object per line, at most 1 MiB; an over-long, non-UTF-8 or invalid line is an
  error value and never a panic.
- `v1`: the frozen snapshot of protocol major 1 (`ssp/hello` and its negotiation, the data model, the method names);
  the crate root re-exports the current major. Unknown fields are ignored and every enum has an `Other` arm.
  There is no `secret/get`: an extension never gets a password.
- `transport`: an `Endpoint` over any `Read + Write`, and `in_process()`, two endpoints in one process that carry the
  same lines as stdio.
- `validate`: the size and shape checks the host runs on what an extension sends.
- `testing`: `FakeHost` and `FakeSource`, to test each side alone.

Depends on `serde` and `serde_json` only, and never on Shale.
