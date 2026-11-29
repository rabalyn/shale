// Shared parts of the extension tests: two web servers (two origins), the browser with the extension loaded and a
// native host stand-in, and the two ways to save a page that a test can use. No network beyond the loopback.
import { chromium } from "playwright-core";
import { createHash } from "node:crypto";
import { cpSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import zlib from "node:zlib";

const here = dirname(fileURLToPath(import.meta.url));
export const EXTENSION_DIR = process.env.SHALE_EXTENSION_DIR || join(here, "..", "..", "extension");
export const HOST_NAME = "app.shale.clipper";

/** The ID Chromium gives an extension with this manifest `key`: 16 bytes of the SHA-256 of the key, as a-p. */
export function idOfKey(key) {
  const digest = createHash("sha256").update(Buffer.from(key, "base64")).digest().subarray(0, 16);
  return [...digest].map((b) => "abcdefghijklmnop"[b >> 4] + "abcdefghijklmnop"[b & 15]).join("");
}

// ------------------------------------------------------------------------------------------ the servers

/** A valid PNG of one colour. */
export function png(width = 8, height = 8, rgb = [200, 60, 60]) {
  const crc = (buf) => {
    const out = Buffer.alloc(4);
    out.writeUInt32BE(zlib.crc32(buf) >>> 0);
    return out;
  };
  const chunk = (type, data) => {
    const len = Buffer.alloc(4);
    len.writeUInt32BE(data.length);
    const body = Buffer.concat([Buffer.from(type), data]);
    return Buffer.concat([len, body, crc(body)]);
  };
  const head = Buffer.alloc(13);
  head.writeUInt32BE(width, 0);
  head.writeUInt32BE(height, 4);
  head[8] = 8; // bit depth
  head[9] = 2; // RGB
  const row = Buffer.concat([Buffer.from([0]), Buffer.from(Array.from({ length: width }, () => rgb).flat())]);
  const raw = Buffer.concat(Array.from({ length: height }, () => row));
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", head),
    chunk("IDAT", zlib.deflateSync(raw)),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

/** Two servers on the loopback: `self` (http://127.0.0.1:<port>) serves the pages of pages/ and `other`
 *  (http://localhost:<port>) is a second origin. Both serve /img/<name>.png: `cors-*` with
 *  `Access-Control-Allow-Origin: *`, `private-*` only to a request with the cookie `session=1`, `huge-*` 11 MB. Every
 *  request is recorded in `log` ({origin, path, dest, cookie}), so a test can say what was asked for. */
export async function startServers() {
  const log = [];
  const servers = [];
  const origins = {};
  const handler = (name) => (req, res) => {
    const url = new URL(req.url, "http://x");
    log.push({ origin: name, path: url.pathname, dest: req.headers["sec-fetch-dest"] || "", cookie: req.headers.cookie || "" });
    if (url.pathname.startsWith("/img/")) {
      const file = url.pathname.slice(5);
      const headers = { "content-type": "image/png", "cache-control": "no-store" };
      if (file.startsWith("missing-")) {
        res.writeHead(404, headers).end();
        return;
      }
      if (file.startsWith("cors-")) headers["access-control-allow-origin"] = "*";
      if (file.startsWith("private-") && !/(^|; )session=1/.test(req.headers.cookie || "")) {
        res.writeHead(403, headers).end();
        return;
      }
      const body = file.startsWith("huge-") ? Buffer.concat([png(8, 8), Buffer.alloc(11 * 1024 * 1024)]) : png(8 + (file.length % 7), 8);
      res.writeHead(200, headers).end(body);
      return;
    }
    if (url.pathname === "/cookie") {
      res.writeHead(200, { "set-cookie": "session=1; Path=/; SameSite=None; Secure", "content-type": "text/plain" }).end("ok");
      return;
    }
    const names = readdirSync(join(here, "pages"));
    const file = url.pathname.slice(1);
    if (!names.includes(file)) {
      res.writeHead(404).end("not found");
      return;
    }
    const html = readFileSync(join(here, "pages", file), "utf8").replaceAll("{{SELF}}", origins.self).replaceAll("{{OTHER}}", origins.other).replaceAll("{{DATAPNG}}", png(8, 8, [10, 200, 10]).toString("base64"));
    res.writeHead(200, { "content-type": file.endsWith(".html") ? "text/html; charset=utf-8" : "text/plain" }).end(html);
  };
  for (const [name, host] of [["self", "127.0.0.1"], ["other", "localhost"]]) {
    const server = createServer(handler(name));
    await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
    origins[name] = `http://${host}:${server.address().port}`;
    servers.push(server);
  }
  return {
    self: origins.self,
    other: origins.other,
    log,
    close: () => Promise.all(servers.map((s) => new Promise((resolve) => s.close(resolve)))),
  };
}

// ------------------------------------------------------------------------------------------ the browser

/** Start Chromium with the extension. `hostPermissions` is added to a copy of the manifest, because a test cannot click
 *  the toolbar button that gives the extension a tab (activeTab): "readable" is the page's own origin only,
 *  "all" is every site (what the person's all-sites permission gives, CLIP-042). `host: false` installs no native
 *  host. The folder of the stand-in host is `hostDir` (received.jsonl, reply.json). */
export async function launch({ images = "readable", content = "page", host = true, pageOrigin }) {
  const root = mkdtempSync(join(tmpdir(), "shale-ext-"));
  const extension = join(root, "extension");
  cpSync(EXTENSION_DIR, extension, { recursive: true });
  const manifestPath = join(extension, "manifest.json");
  const manifest = JSON.parse(readFileSync(manifestPath, "utf8"));
  manifest.host_permissions = images === "all" ? ["<all_urls>"] : [`${pageOrigin.replace(/:\d+$/, "")}/*`];
  writeFileSync(manifestPath, JSON.stringify(manifest));
  const id = idOfKey(manifest.key);

  const profile = join(root, "profile");
  const hostDir = join(root, "host");
  mkdirSync(hostDir);
  const installHost = () => {
    mkdirSync(join(profile, "NativeMessagingHosts"), { recursive: true });
    writeFileSync(
      join(profile, "NativeMessagingHosts", `${HOST_NAME}.json`),
      JSON.stringify({ name: HOST_NAME, description: "test stand-in", path: join(here, "host-stub.mjs"), type: "stdio", allowed_origins: [`chrome-extension://${id}/`] }),
    );
  };
  if (host) installHost();
  const context = await chromium.launchPersistentContext(profile, {
    channel: "chromium",
    headless: true,
    args: [`--disable-extensions-except=${extension}`, `--load-extension=${extension}`],
    env: { ...process.env, SHALE_STUB_DIR: hostDir },
  });
  const worker = context.serviceWorkers()[0] || (await context.waitForEvent("serviceworker"));
  const loaded = new URL(worker.url()).host;
  if (loaded !== id) throw new Error(`the extension has ID ${loaded}, the key of its manifest says ${id}`);

  // "all" is the person's choice of the mode "all images" on the settings page, with the permission of the manifest copy
  if (images === "all") await worker.evaluate(() => kvSet("mode", "all"));
  // what a page save takes (CLIP-078): the extension's own default is the article; the tests that are not about it
  // save the whole page, as they always did, and a test of the article says `content: "article"`
  if (content !== "default") await worker.evaluate((c) => kvSet("content", c), content);

  const all = () => {
    try {
      return readFileSync(join(hostDir, "received.jsonl"), "utf8").trim().split("\n").filter(Boolean).map((l) => JSON.parse(l));
    } catch (e) {
      return [];
    }
  };
  // the popup and the settings page ask `hello` on their own (CLIP-060): `received` is what the tests of a save count,
  // `hellos` the greetings
  const received = () => all().filter((r) => r.message.type !== "hello");
  const hellos = () => all().filter((r) => r.message.type === "hello");

  // an extension that is just installed opens its settings page (CLIP-050): `firstTab` is that tab. It stays open (a
  // browser that has closed it sends no cookie of a test to a second site any more); its `hello` is not a clip
  let firstTab = null;
  for (let i = 0; i < 100 && !firstTab; i++) {
    firstTab = context.pages().find((p) => p.url().startsWith(`chrome-extension://${id}/settings.html`)) || null;
    if (!firstTab) await new Promise((resolve) => setTimeout(resolve, 50));
  }
  const tabId = (page) => worker.evaluate(async (url) => (await chrome.tabs.query({})).find((t) => t.url === url).id, page.url());

  return {
    context,
    worker,
    id,
    received,
    hellos,
    firstTab,
    installHost,
    setReply: (reply) => writeFileSync(join(hostDir, "reply.json"), JSON.stringify(reply)),
    tabId,
    /** The walker's result for a page, through the same injection a save uses (`content`: "page" or "article", CLIP-078;
     *  the library of the article is injected only for an article, as a save does). */
    capture: async (page, scope = "page", content = "page") =>
      worker.evaluate(
        async ({ tab, s, c }) => {
          await chrome.scripting.executeScript({ target: { tabId: tab }, files: c === "article" ? ["vendor/Readability.js", "capture.js"] : ["capture.js"] });
          const [r] = await chrome.scripting.executeScript({ target: { tabId: tab }, func: (x, y) => globalThis.shaleCapture(x, y), args: [s, c] });
          return r.result;
        },
        { tab: await tabId(page), s: scope, c: content },
      ),
    /** Press an entry of the popup (opened in a tab of its own for the page) and return what it says. */
    clip: async (page, entry) => {
      const popup = await context.newPage();
      await popup.goto(`chrome-extension://${id}/popup.html?tab=${await tabId(page)}`);
      await popup.locator(`#${entry}:not([disabled])`).waitFor();
      await popup.click(`#${entry}`);
      await popup.waitForFunction(() => {
        const t = document.getElementById("result").textContent;
        return t !== "" && t !== "Saving…";
      });
      const text = await popup.textContent("#result");
      await popup.close();
      return text;
    },
    close: async () => {
      await context.close();
      rmSync(root, { recursive: true, force: true });
    },
  };
}
