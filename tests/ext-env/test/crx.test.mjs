// The signed Chromium file of the extension (scripts/extension-crx.mjs, BUILD-048, #620): no browser, only node. A key made
// here, a stand-in zip, and the CRX3 read back byte by byte.
import assert from "node:assert/strict";
import { createPublicKey, createVerify, generateKeyPairSync } from "node:crypto";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, before, describe, test } from "node:test";
import { idOfKey } from "../lib.mjs";

const SCRIPT = process.env.SHALE_CRX_SCRIPT || join(import.meta.dirname, "..", "..", "..", "scripts", "extension-crx.mjs");
let dir;
let pem;
let publicDer;
const zip = Buffer.concat([Buffer.from("PK\x05\x06"), Buffer.alloc(18)]); // an empty zip: the script signs bytes, it does not read them

before(() => {
  dir = mkdtempSync(join(tmpdir(), "shale-crx-"));
  const { privateKey, publicKey } = generateKeyPairSync("rsa", { modulusLength: 2048 });
  pem = join(dir, "key.pem");
  writeFileSync(pem, privateKey.export({ type: "pkcs8", format: "pem" }), { mode: 0o600 });
  publicDer = publicKey.export({ type: "spki", format: "der" });
  writeFileSync(join(dir, "in.zip"), zip);
});
after(() => rmSync(dir, { recursive: true, force: true }));

const run = (...args) => spawnSync(process.execPath, [SCRIPT, ...args], { encoding: "utf8" });

/** The fields of one protobuf message: [{number, bytes}] (only wire type 2 is used by a CRX3 header). */
function fields(buf) {
  const out = [];
  let at = 0;
  const varint = () => {
    let n = 0;
    let shift = 0;
    for (;;) {
      const b = buf[at++];
      n += (b & 0x7f) * 2 ** shift;
      if (!(b & 0x80)) return n;
      shift += 7;
    }
  };
  while (at < buf.length) {
    const tag = varint();
    assert.equal(tag % 8, 2, "wire type 2");
    const len = varint();
    out.push({ number: (tag - 2) / 8, bytes: buf.subarray(at, at + len) });
    at += len;
  }
  return out;
}

describe("the CRX of the extension", () => {
  test("BUILD-048: the file is a CRX3 that holds the zip, the public key and a signature that verifies, and the ID is the one of the key", () => {
    const out = join(dir, "out.crx");
    const r = run(pem, join(dir, "in.zip"), out, publicDer.toString("base64"));
    assert.equal(r.status, 0, r.stderr);
    const crx = readFileSync(out);
    assert.equal(crx.subarray(0, 4).toString("latin1"), "Cr24");
    assert.equal(crx.readUInt32LE(4), 3);
    const headerLength = crx.readUInt32LE(8);
    const header = crx.subarray(12, 12 + headerLength);
    assert.ok(crx.subarray(12 + headerLength).equals(zip), "the zip follows the header unchanged");

    const top = fields(header);
    assert.deepEqual(top.map((f) => f.number), [2, 10000]);
    const proof = fields(top[0].bytes);
    assert.deepEqual(proof.map((f) => f.number), [1, 2]);
    assert.ok(proof[0].bytes.equals(publicDer), "the public key is the one of the private key");
    const signedHeaderData = top[1].bytes;
    const crxId = fields(signedHeaderData)[0].bytes;
    assert.equal(crxId.length, 16);

    // what is signed: a fixed text, the length and the data of the signed header, then the zip
    const length = Buffer.alloc(4);
    length.writeUInt32LE(signedHeaderData.length);
    const signed = Buffer.concat([Buffer.from("CRX3 SignedData\0", "latin1"), length, signedHeaderData, zip]);
    assert.ok(createVerify("sha256").update(signed).verify(createPublicKey({ key: proof[0].bytes, format: "der", type: "spki" }), proof[1].bytes));
    // a changed zip does not verify
    const changed = Buffer.concat([signed.subarray(0, signed.length - 1), Buffer.from([1])]);
    assert.ok(!createVerify("sha256").update(changed).verify(createPublicKey({ key: publicDer, format: "der", type: "spki" }), proof[1].bytes));

    // the ID of the extension is the same one a Chromium makes of the key (lib.mjs, tested against the real browser)
    const id = [...crxId].map((b) => "abcdefghijklmnop"[b >> 4] + "abcdefghijklmnop"[b & 15]).join("");
    assert.equal(id, idOfKey(publicDer.toString("base64")));
    assert.equal(r.stdout.trim(), id);
  });

  test("BUILD-048: a key that is not the pair of the key in the manifest is refused and nothing is written", () => {
    const { publicKey } = generateKeyPairSync("rsa", { modulusLength: 2048 });
    const other = publicKey.export({ type: "spki", format: "der" }).toString("base64");
    const out = join(dir, "refused.crx");
    const r = run(pem, join(dir, "in.zip"), out, other);
    assert.equal(r.status, 1);
    assert.match(r.stderr, /another ID/);
    assert.throws(() => readFileSync(out), /ENOENT/);
  });

  test("BUILD-048: a key that is not RSA is refused, and neither the key nor its path is printed", () => {
    const { privateKey } = generateKeyPairSync("ec", { namedCurve: "prime256v1" });
    const ec = join(dir, "ec.pem");
    writeFileSync(ec, privateKey.export({ type: "pkcs8", format: "pem" }), { mode: 0o600 });
    const r = run(ec, join(dir, "in.zip"), join(dir, "ec.crx"));
    assert.equal(r.status, 1);
    assert.match(r.stderr, /not an RSA key/);
    assert.ok(!r.stderr.includes("PRIVATE") && !r.stdout.includes("PRIVATE"));
    // and the success of the first test printed only the ID
    const ok = run(pem, join(dir, "in.zip"), join(dir, "ok.crx"));
    assert.ok(!ok.stdout.includes("PRIVATE") && !ok.stderr.includes("PRIVATE") && !ok.stdout.includes(pem));
  });

  test("BUILD-048: without arguments it says how it is used", () => {
    const r = run();
    assert.equal(r.status, 2);
    assert.match(r.stderr, /usage/);
  });
});
