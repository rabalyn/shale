#!/usr/bin/env node
// Makes a signed Chromium extension file (CRX3) from a zip of the extension and a private key (BUILD-048, #620).
//   node scripts/extension-crx.mjs <private-key.pem> <extension.zip> <out.crx>
// No package: only node:crypto. The key is a file the owner gives from outside (scripts/extension-pack.sh passes
// $SHALE_EXTENSION_KEY); it is read here and never written or printed. The extension's ID is the first 16 bytes of
// the SHA-256 of the public key, so a CRX made with the key behind the `key` of the manifest has the ID that Shale's
// native-messaging manifests name (CLIP-013).
//
// The format: "Cr24", 3, the length of the header, the header (a protobuf: the public key and the signature of
// "CRX3 SignedData\0", the length of the signed header data, that data (the 16 bytes of the ID) and the zip, and the
// signed header data itself), then the zip.
import { createHash, createPrivateKey, createPublicKey, createSign, createVerify } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";

const [keyFile, zipFile, outFile, manifestKey] = process.argv.slice(2);
if (!keyFile || !zipFile || !outFile) {
  console.error("usage: node extension-crx.mjs <private-key.pem> <extension.zip> <out.crx> [<the key of the manifest, base64>]");
  process.exit(2);
}

const varint = (n) => {
  const out = [];
  while (n > 0x7f) {
    out.push((n & 0x7f) | 0x80);
    n = Math.floor(n / 128);
  }
  out.push(n);
  return Buffer.from(out);
};
/** A field of wire type 2 (bytes or a message). */
const field = (number, bytes) => Buffer.concat([varint(number * 8 + 2), varint(bytes.length), bytes]);
const le32 = (n) => {
  const b = Buffer.alloc(4);
  b.writeUInt32LE(n);
  return b;
};

const privateKey = createPrivateKey(readFileSync(keyFile));
if (privateKey.asymmetricKeyType !== "rsa") {
  console.error("the key is not an RSA key");
  process.exit(1);
}
const publicDer = createPublicKey(privateKey).export({ type: "spki", format: "der" });
// with the `key` of the manifest given: a key of another pair would make an extension with another ID
if (manifestKey !== undefined && publicDer.toString("base64") !== manifestKey) {
  console.error("this is not the private key of the `key` in the manifest: the extension would get another ID");
  process.exit(1);
}
const zip = readFileSync(zipFile);

const crxId = createHash("sha256").update(publicDer).digest().subarray(0, 16);
const signedHeaderData = field(1, crxId); // SignedData { crx_id = 1 }
const signedPart = Buffer.concat([Buffer.from("CRX3 SignedData\0", "latin1"), le32(signedHeaderData.length), signedHeaderData, zip]);
const signature = createSign("sha256").update(signedPart).sign(privateKey);

// CrxFileHeader { repeated AsymmetricKeyProof sha256_with_rsa = 2; bytes signed_header_data = 10000 }
const proof = Buffer.concat([field(1, publicDer), field(2, signature)]); // AsymmetricKeyProof { public_key = 1; signature = 2 }
const header = Buffer.concat([field(2, proof), field(10000, signedHeaderData)]);
const crx = Buffer.concat([Buffer.from("Cr24", "latin1"), le32(3), le32(header.length), header, zip]);

// check it the way a browser would: the signature over what the file holds, made by the key it names
const verify = createVerify("sha256").update(signedPart);
if (!verify.verify(createPublicKey({ key: publicDer, format: "der", type: "spki" }), signature)) {
  console.error("the signature does not verify");
  process.exit(1);
}
writeFileSync(outFile, crx);
console.log([...crxId].map((b) => "abcdefghijklmnop"[b >> 4] + "abcdefghijklmnop"[b & 15]).join(""));
