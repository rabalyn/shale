// The Firefox side of `ext-env.sh setup` (CLIP-076): fetches the pinned release Firefox (ESR) and the pinned geckodriver
// into ./firefox/ (not committed), each checked against the SHA-256 in firefox-pins.json before anything is unpacked.
// The only part of the Firefox run that needs the network; `ext-env.sh test` runs with none. Run in the image, which has
// python3 (its `tarfile` unpacks the .tar.xz: the image has no `xz` binary).
import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const pins = JSON.parse(readFileSync(join(here, "firefox-pins.json"), "utf8"));
const platform = { x64: "linux-x86_64", arm64: "linux-aarch64" }[process.arch];
if (!platform) throw new Error(`no pinned Firefox for ${process.arch}`);
const out = join(here, "firefox");
const stamp = join(out, "installed.json");
const want = JSON.stringify({ firefox: pins.firefox.version, geckodriver: pins.geckodriver.version, platform });
if (existsSync(stamp) && readFileSync(stamp, "utf8") === want) {
  console.log(`Firefox ${pins.firefox.version} and geckodriver ${pins.geckodriver.version} are there already.`);
  process.exit(0);
}
rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });

async function get(what, url, sha256, file) {
  const response = await fetch(url, { redirect: "follow" });
  if (!response.ok) throw new Error(`${what}: ${url} answered ${response.status}`);
  const bytes = Buffer.from(await response.arrayBuffer());
  const got = createHash("sha256").update(bytes).digest("hex");
  if (got !== sha256) throw new Error(`${what}: SHA-256 is ${got}, the pin says ${sha256}`);
  writeFileSync(file, bytes);
}

const ffFile = join(out, "firefox.tar.xz");
await get("Firefox", pins.firefox.url.replace("{platform}", platform), pins.firefox.sha256[platform], ffFile);
execFileSync("python3", ["-I", "-c", "import sys,tarfile;tarfile.open(sys.argv[1]).extractall(sys.argv[2],filter='data')", ffFile, out]);
rmSync(ffFile);
const gdFile = join(out, "geckodriver.tar.gz");
await get("geckodriver", pins.geckodriver.url.replace("{platform}", pins.geckodriver.platform[platform]), pins.geckodriver.sha256[platform], gdFile);
execFileSync("tar", ["-xzf", gdFile, "-C", out, "geckodriver"]);
rmSync(gdFile);
writeFileSync(stamp, want);
console.log(`Fetched Firefox ${pins.firefox.version} and geckodriver ${pins.geckodriver.version} (${platform}).`);
