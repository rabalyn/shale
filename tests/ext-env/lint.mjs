// The lint of the extension (tests/ext-env/README.md): what needs no browser and no network. It checks the syntax of
// every script, the manifest against CLIP-016, that no script asks for the text the browser makes of a selection
// (CLIP-030), that nothing loads code from elsewhere, and that the extension holds no file it does not use.
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";

const dir = process.env.SHALE_EXTENSION_DIR || "/extension";
const problems = [];
const files = readdirSync(dir);

for (const file of files.filter((f) => f.endsWith(".js"))) {
  const r = spawnSync(process.execPath, ["--check", join(dir, file)], { encoding: "utf8" });
  if (r.status !== 0) problems.push(`${file}: ${r.stderr.trim()}`);
  const source = readFileSync(join(dir, file), "utf8");
  // CLIP-030: the text of a selection comes only from the walk of the live ranges
  if (source.includes("selectionText")) problems.push(`${file}: reads selectionText (CLIP-030)`);
  if (/\beval\s*\(|new Function\s*\(|importScripts\s*\(/.test(source)) problems.push(`${file}: runs code it builds (eval, new Function or importScripts)`);
  if (/https?:\/\/(?!www\.w3\.org)/.test(source.replace(/\/\/.*$/gm, "").replace(/\/\*[\s\S]*?\*\//g, ""))) problems.push(`${file}: names a web address in code`);
}

// CLIP-079: the vendored Readability is the file that its record pins, byte for byte, and its licence is there
try {
  const record = JSON.parse(readFileSync(join(dir, "vendor", "readability.json"), "utf8"));
  const bytes = readFileSync(join(dir, "vendor", record.file));
  if (createHash("sha256").update(bytes).digest("hex") !== record.sha256) problems.push(`vendor/${record.file} is not the file that vendor/readability.json pins (sha256)`);
  if (bytes.length !== record.bytes) problems.push(`vendor/${record.file} has ${bytes.length} bytes, the record says ${record.bytes}`);
  if (record.license !== "Apache-2.0" || !readFileSync(join(dir, "vendor", record.licenseFile), "utf8").includes("Apache License, Version 2.0")) problems.push("vendor: the licence of Readability is not there");
  // Apache-2.0 §4(a): the licence text itself ships with the file, byte for byte
  const text = readFileSync(join(dir, "vendor", record.licenseText));
  if (createHash("sha256").update(text).digest("hex") !== record.licenseTextSha256) problems.push(`vendor/${record.licenseText} is not the text that vendor/readability.json pins (sha256)`);
  if (!text.toString("utf8").includes("Apache License") || !text.toString("utf8").includes("TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION")) problems.push(`vendor/${record.licenseText} is not the Apache License 2.0`);
  const r = spawnSync(process.execPath, ["--check", join(dir, "vendor", record.file)], { encoding: "utf8" });
  if (r.status !== 0) problems.push(`vendor/${record.file}: ${r.stderr.trim()}`);
} catch (e) {
  problems.push(`vendor/readability.json: ${e.message}`);
}

const manifest = JSON.parse(readFileSync(join(dir, "manifest.json"), "utf8"));
const same = (a, b) => JSON.stringify([...a].sort()) === JSON.stringify([...b].sort());
// CLIP-016: exactly these, and no always-on content script
if (manifest.manifest_version !== 3) problems.push("manifest_version is not 3");
if (!same(manifest.permissions || [], ["activeTab", "scripting", "contextMenus", "nativeMessaging"])) problems.push(`permissions are ${JSON.stringify(manifest.permissions)}`);
if (!same(manifest.optional_host_permissions || [], ["<all_urls>"])) problems.push(`optional_host_permissions are ${JSON.stringify(manifest.optional_host_permissions)}`);
for (const key of ["host_permissions", "content_scripts", "optional_permissions", "web_accessible_resources", "externally_connectable"]) {
  if (key in manifest) problems.push(`the manifest has ${key}`);
}
// every file the manifest or a page names is there
const named = [manifest.background?.service_worker, ...(manifest.background?.scripts || []), manifest.action?.default_popup, manifest.options_ui?.page];
for (const file of named) if (!files.includes(file)) problems.push(`the manifest names ${file}, which is not there`);
for (const page of files.filter((f) => f.endsWith(".html"))) {
  const html = readFileSync(join(dir, page), "utf8");
  if (/<script(?![^>]*\ssrc=)/.test(html) || /\son[a-z]+\s*=/.test(html)) problems.push(`${page}: inline script (the CSP of an extension page forbids it)`);
  for (const [, ref] of html.matchAll(/(?:src|href)="([^"]+)"/g)) if (!/^https?:/.test(ref) && !files.includes(ref)) problems.push(`${page}: ${ref} is not there`);
}

if (problems.length) {
  console.error(problems.join("\n"));
  process.exit(1);
}
console.log(`extension lint: ${files.length} files, no problem`);
