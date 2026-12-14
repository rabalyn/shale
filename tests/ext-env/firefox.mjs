// The Firefox half of the extension tests (CLIP-076): a real release Firefox (ESR, pinned in firefox-pins.json, fetched
// by `ext-env.sh setup`) driven by geckodriver over the WebDriver protocol, with the extension installed as a temporary
// add-on (`POST /session/<id>/moz/addon/install`, the call behind Selenium's `installAddon(temporary=true)`). Playwright's own Firefox is
// a patched build that cannot load an extension, and `web-ext run` needs an npm tree of hundreds of packages and is
// made for developers; the WebDriver protocol is plain JSON over HTTP, so this file needs no package at all (node's
// `fetch`). Everything is on the loopback: geckodriver on 127.0.0.1, Firefox with no network.
//
// It offers what `lib.mjs` offers the tests that run in both browsers: `open`, `capture`, `clip`, `received`, `close`.
import { spawn } from "node:child_process";
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { EXTENSION_DIR, HOST_NAME } from "./lib.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const FIREFOX_DIR = join(here, "firefox");
const GECKO_ID = "web-clipper@shale.rabalyn.de";
// the address of the extension's pages is fixed by this pref, so a test can find them
const UUID = "5c1a7e2e-0f6b-4a63-9a53-2b1e6f0d1a11";

export const firefoxThere = () => {
  try {
    readFileSync(join(FIREFOX_DIR, "installed.json"));
    return true;
  } catch (e) {
    return false;
  }
};

// no WebDriver call may wait for ever: a call that does not answer fails the test (#872) instead of hanging the run
const CALL_TIMEOUT_MS = 60000;

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** A WebDriver (classic) session: the few commands the tests need. */
class Driver {
  constructor(base, session) {
    this.base = base;
    this.session = session;
  }
  async call(method, path, body) {
    const response = await fetch(`${this.base}${path}`, { method, headers: { "content-type": "application/json" }, body: body === undefined ? undefined : JSON.stringify(body), signal: AbortSignal.timeout(CALL_TIMEOUT_MS) });
    const json = await response.json();
    if (!response.ok) throw new Error(`${method} ${path}: ${json.value && json.value.error}: ${json.value && json.value.message}`);
    return json.value;
  }
  cmd(method, path, body) {
    return this.call(method, `/session/${this.session}${path}`, body ?? (method === "POST" ? {} : undefined));
  }
  /** Run `fn` (a function, called with `args`) in the current tab and return its result; `fn` may be async. A script that
   *  only reads is run again when its page was replaced or unloaded while it ran (a tab that is still loading); a script
   *  that acts (`once`, CLIP-095) is run once and fails then, because running it again could act twice. */
  async run(fn, ...args) {
    return this.exec(fn, args, true);
  }
  /** Like `run`, for a script with an effect (a button press that saves): never run again. */
  async once(fn, ...args) {
    return this.exec(fn, args, false);
  }
  async exec(fn, args, again) {
    const script = `const done = arguments[arguments.length - 1]; Promise.resolve((${fn.toString()})(...Array.prototype.slice.call(arguments, 0, -1))).then((v) => done({ ok: v === undefined ? null : v }), (e) => done({ err: String((e && e.message) || e) }));`;
    for (let attempt = 0; attempt < (again ? 20 : 1); attempt++) {
      let got;
      try {
        got = await this.cmd("POST", "/execute/async", { script, args });
      } catch (e) {
        // geckodriver answers "Document was unloaded" when the navigation of the tab (about:blank to the page that was asked
        // for) committed while the script ran (#872); only a script that reads is run again, any other error is real
        if (!again || !String(e.message).includes("Document was unloaded")) throw e;
        got = null;
      }
      // `null`: the page was replaced while the script ran
      if (got === null && again) {
        await sleep(100);
        continue;
      }
      if (got === null) throw new Error("the page was replaced while a script with an effect ran");
      if (got.err !== undefined) throw new Error(got.err);
      return got.ok;
    }
    throw new Error("the page kept being replaced while a script ran");
  }
}

/** Start geckodriver and Firefox with the extension installed. `pageOrigin` is the address of the test pages: its
 *  origin is given to the manifest copy as the host permission (as lib.mjs does, CLIP-041). */
export async function launchFirefox({ pageOrigin, content = "page", host = true }) {
  const root = mkdtempSync(join(tmpdir(), "shale-ext-ff-"));
  const home = join(root, "home");
  const hostDir = join(root, "host");
  mkdirSync(home);
  mkdirSync(hostDir);
  // the extension copy: the page's origin as a host permission, so no click is needed to get a tab
  const extension = join(root, "extension");
  cpSync(EXTENSION_DIR, extension, { recursive: true });
  const manifestPath = join(extension, "manifest.json");
  const manifest = JSON.parse(readFileSync(manifestPath, "utf8"));
  manifest.host_permissions = [`${pageOrigin.replace(/:\d+$/, "")}/*`];
  writeFileSync(manifestPath, JSON.stringify(manifest));
  if (host) {
    const dir = join(home, ".mozilla", "native-messaging-hosts");
    mkdirSync(dir, { recursive: true });
    writeFileSync(join(dir, `${HOST_NAME}.json`), JSON.stringify({ name: HOST_NAME, description: "test stand-in", path: join(here, "host-stub.mjs"), type: "stdio", allowed_extensions: [GECKO_ID] }));
  }

  const port = 20000 + Math.floor(Math.random() * 20000);
  const env = { ...process.env, HOME: home, MOZ_HEADLESS: "1", MOZ_DISABLE_CONTENT_SANDBOX: "1", SHALE_STUB_DIR: hostDir };
  const gecko = spawn(join(FIREFOX_DIR, "geckodriver"), ["--host", "127.0.0.1", "--port", String(port), "--binary", join(FIREFOX_DIR, "firefox", "firefox"), "--allow-hosts", "127.0.0.1", "localhost"], { env, stdio: ["ignore", "pipe", "pipe"] });
  let log = "";
  gecko.stdout.on("data", (d) => (log += d));
  gecko.stderr.on("data", (d) => (log += d));
  const base = `http://127.0.0.1:${port}`;
  for (let i = 0; ; i++) {
    try {
      if ((await fetch(`${base}/status`)).ok) break;
    } catch (e) {
      // not up yet
    }
    if (i > 100) throw new Error(`geckodriver did not start: ${log}`);
    await sleep(100);
  }
  const created = await new Driver(base, "").call("POST", "/session", {
    capabilities: {
      alwaysMatch: {
        browserName: "firefox",
        "moz:firefoxOptions": {
          args: ["-headless"],
          prefs: {
            "extensions.webextensions.uuids": JSON.stringify({ [GECKO_ID]: UUID }),
            "extensions.autoDisableScopes": 0,
            "xpinstall.signatures.required": false,
            "app.update.enabled": false,
            "datareporting.policy.dataSubmissionEnabled": false,
          },
        },
      },
    },
  });
  const driver = new Driver(base, created.value ? created.value.sessionId : created.sessionId);
  await driver.call("POST", `/session/${driver.session}/moz/addon/install`, { path: extension, temporary: true });
  const extBase = `moz-extension://${UUID}`;

  // WebDriver may not navigate to a moz-extension: address, but the install opens the settings page in a tab on its
  // own (CLIP-050), and a page of the extension is where the extension's API is reachable
  const handles = () => driver.cmd("GET", "/window/handles");
  const select = (handle) => driver.cmd("POST", "/window", { handle });
  const urlOf = async (handle) => {
    await select(handle);
    return driver.cmd("GET", "/url");
  };
  let extHandle = null;
  for (let i = 0; i < 200 && !extHandle; i++) {
    for (const h of await handles()) if ((await urlOf(h)).startsWith(`${extBase}/settings.html`)) extHandle = h;
    if (!extHandle) await sleep(50);
  }
  if (!extHandle) throw new Error("the extension did not open its settings page");
  // what a page save takes (CLIP-078): the extension's own default is the article; the tests that are not about it save the whole page
  if (content !== "default") {
    await select(extHandle);
    await driver.run((c) => browser.runtime.sendMessage({ type: "set_content", content: c }), content);
  }

  /** Open a new tab on `url` (a page of the extension is opened by the extension); returns its handle. */
  const openTab = async (url) => {
    const before = new Set(await handles());
    if (url.startsWith("moz-extension:")) {
      await select(extHandle);
      await driver.run((u) => browser.tabs.create({ url: u }), url);
    } else {
      await select(extHandle);
      const made = await driver.cmd("POST", "/window/new", { type: "tab" });
      await select(made.handle);
      await driver.cmd("POST", "/url", { url });
      return made.handle;
    }
    for (let i = 0; i < 200; i++) {
      const now = (await handles()).filter((h) => !before.has(h));
      if (now.length) return now[0];
      await sleep(50);
    }
    throw new Error("no new tab");
  };
  /** The id of the browser's tab that shows `url`, asked in the extension's page. */
  const tabId = async (handle) => {
    const url = await urlOf(handle);
    await select(extHandle);
    return driver.run(async (u) => (await browser.tabs.query({})).find((t) => t.url === u).id, url);
  };
  /** What `scripting.executeScript` answers to an injection of the walker, as the background script sees it. */
  const inject = async (page, scope, content = "page") => {
    const id = await tabId(page.handle);
    await select(extHandle);
    return driver.run(
      async (tab, s, c) => {
        await browser.scripting.executeScript({ target: { tabId: tab }, files: c === "article" ? ["vendor/Readability.js", "capture.js"] : ["capture.js"] });
        return browser.scripting.executeScript({ target: { tabId: tab }, func: (x, y) => globalThis.shaleCapture(x, y), args: [s, c] });
      },
      id,
      scope,
      content,
    );
  };

  const all = () => {
    try {
      return readFileSync(join(hostDir, "received.jsonl"), "utf8").trim().split("\n").filter(Boolean).map((l) => JSON.parse(l));
    } catch (e) {
      return [];
    }
  };

  return {
    driver,
    extBase,
    received: () => all().filter((r) => r.message.type !== "hello"),
    setReply: (reply) => writeFileSync(join(hostDir, "reply.json"), JSON.stringify(reply)),
    /** A page, opened in a tab of its own: `{handle, close}`. */
    open: async (url) => {
      const handle = await openTab(url);
      return {
        handle,
        close: async () => {
          await select(handle);
          await driver.cmd("DELETE", "/window");
        },
      };
    },
    /** The answer of the browser to the injection, whole (Firefox: `[{frameId, result}]` or `[{frameId, error}]`). */
    inject,
    /** The walker's result for a page, through the injection a save uses; throws what the injection reported. */
    capture: async (page, scope = "page", content = "page") => {
      const [r] = await inject(page, scope, content);
      if (r.error) throw new Error(`the walker threw: ${JSON.stringify(r.error)}`);
      return r.result;
    },
    /** Make the walker's own calls fail inside the extension's world of the page ("timing": the resource timing it
     *  reads for the pictures; "node": the visibility check of the element with the id `boom`). */
    patch: async (page, what) => {
      const id = await tabId(page.handle);
      await select(extHandle);
      await driver.run(
        async (tab, which) => {
          await browser.scripting.executeScript({
            target: { tabId: tab },
            func: (w) => {
              if (w === "timing") performance.getEntriesByType = () => { throw new Error("boom of the timing"); };
              else Element.prototype.checkVisibility = function () { if (this.id === "boom") throw new Error("boom of the node"); return true; };
            },
            args: [which],
          });
        },
        id,
        what,
      );
    },
    /** Press an entry of the popup (opened in a tab of its own for the page) and return what it says. */
    clip: async (page, entry) => {
      const id = await tabId(page.handle);
      const popup = await openTab(`${extBase}/popup.html?tab=${id}`);
      await select(popup);
      // the new tab shows about:blank until the popup's page is loaded. A script started in that first document is
      // unloaded by the navigation ("Document was unloaded", #872), so the address is awaited here, with a command that runs
      // no script; then the popup's own document, its result line, is awaited in the page
      for (let i = 0; ; i++) {
        const url = await driver.cmd("GET", "/url");
        if (url.startsWith(`${extBase}/popup.html`)) break;
        if (i > 200) throw new Error(`the popup did not open: ${url}`);
        await sleep(50);
      }
      await driver.run(async () => {
        for (let i = 0; i < 200; i++) {
          if (location.protocol === "moz-extension:" && document.readyState === "complete" && document.getElementById("result")) return;
          await new Promise((r) => setTimeout(r, 50));
        }
        throw new Error(`the popup did not load: ${location.href}`);
      });
      await driver.once(async (name) => {
        const button = () => document.querySelector(`#${name}:not([disabled])`);
        // the popup attaches its handlers a moment after it is shown, and nothing says when: press until it answers (a
        // button that is pressed is disabled, so a second press does nothing)
        for (let i = 0; i < 100; i++) {
          if (button()) button().click();
          for (let j = 0; j < 10; j++) {
            const t = document.getElementById("result").textContent;
            if (t !== "" && t !== "Saving…") return;
            await new Promise((r) => setTimeout(r, 50));
          }
        }
      }, entry);
      const text = await driver.run(() => document.getElementById("result").textContent);
      if (text === "") throw new Error(`the popup said nothing: ${await driver.run(() => document.body.innerText)}`);
      await driver.cmd("DELETE", "/window");
      return text;
    },
    close: async () => {
      try {
        await driver.call("DELETE", `/session/${driver.session}`);
      } catch (e) {
        // the browser is gone already
      }
      gecko.kill();
      rmSync(root, { recursive: true, force: true });
    },
  };
}
