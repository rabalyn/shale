#!/usr/bin/env node
// A stand-in for `shale --native-host` (CLIP-001) for the extension tests: the browser starts it as it starts the real
// host, with the origin of the extension as its argument. It reads one native-messaging message (4 bytes of length
// in the machine's byte order, then JSON), appends `{caller, message}` as one line to $SHALE_STUB_DIR/received.jsonl,
// and answers with $SHALE_STUB_DIR/reply.json when that file is there, else with an ok reply of the shape of
// CLIP-074. The real host is tested by Rust (src/clip/host_tests.rs, tests/native_host.rs); this one only lets the
// extension's side be tried end to end.
import { appendFileSync, existsSync, readFileSync } from "node:fs";
import { join } from "node:path";

const dir = process.env.SHALE_STUB_DIR;
const chunks = [];
let want = -1;

process.stdin.on("data", (chunk) => {
  chunks.push(chunk);
  const all = Buffer.concat(chunks);
  if (want < 0 && all.length >= 4) want = all.readUInt32LE(0);
  if (want >= 0 && all.length >= 4 + want) {
    answer(JSON.parse(all.subarray(4, 4 + want).toString("utf8")));
  }
});

function answer(message) {
  appendFileSync(join(dir, "received.jsonl"), JSON.stringify({ caller: process.argv.slice(2), message }) + "\n");
  const file = join(dir, "reply.json");
  const fallback = { ok: true, target: { vault: "Test vault", vault_id: "0".repeat(32), folder: "webclipper", missing: false }, rev: 0, show_import_dialog: true };
  // a hello also carries the known vaults (CLIP-074)
  if (message.type === "hello") fallback.vaults = [{ id: "0".repeat(32), name: "Test vault" }, { id: "1".repeat(32), name: "Second vault" }];
  const reply = existsSync(file) ? JSON.parse(readFileSync(file, "utf8")) : fallback;
  const body = Buffer.from(JSON.stringify(reply));
  const head = Buffer.alloc(4);
  head.writeUInt32LE(body.length, 0);
  process.stdout.write(Buffer.concat([head, body]), () => process.exit(0));
}
