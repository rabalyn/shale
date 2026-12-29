// The settings page, the first run and the sync of the clip target (extension/settings.*, background.js):
// CLIP-050 to CLIP-055, CLIP-059 to CLIP-062 (the page's side), CLIP-064, CLIP-065, CLIP-070 (the page's text).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { after, before, describe, test } from "node:test";
import { EXTENSION_DIR, launch, startServers } from "../lib.mjs";

let servers;
const opened = [];

before(async () => {
  servers = await startServers();
});
after(async () => {
  for (const ext of opened) await ext.close();
  await servers?.close();
});

async function start(options = {}) {
  const ext = await launch({ pageOrigin: servers.self, ...options });
  opened.push(ext);
  return ext;
}

/** The settings page in a tab of its own. */
async function settings(ext) {
  const page = await ext.context.newPage();
  await page.goto(`chrome-extension://${ext.id}/settings.html`);
  return page;
}

const status = (page) => page.locator("#status");
const A = "a".repeat(32);
const B = "b".repeat(32);
/** A reply of the host as CLIP-074 describes it. */
const reply = (over = {}) => ({
  ok: true,
  target: { vault: "Notes", vault_id: A, folder: "clips", missing: false },
  rev: 3,
  show_import_dialog: false,
  vaults: [{ id: A, name: "Notes" }, { id: B, name: "Work" }],
  ...over,
});
const cacheOf = (ext) => ext.worker.evaluate(() => kvGet("cache"));

describe("the first run", () => {
  test("CLIP-050: installing the extension opens its settings page in a tab", async () => {
    const ext = await start();
    assert.ok(ext.firstTab, "a tab with the settings page was opened");
    await ext.firstTab.waitForSelector("h1");
    assert.equal(await ext.firstTab.title(), "Shale Web Clipper settings");
  });

  test("CLIP-050: only the install opens it, an update of the extension or of the browser does not", async () => {
    const ext = await start();
    const count = () => ext.context.pages().filter((p) => p.url().includes("settings.html")).length;
    assert.equal(count(), 1, "the tab of the install");
    await ext.firstTab.close();
    assert.equal(count(), 0);
    for (const reason of ["update", "browser_update"]) {
      await ext.worker.evaluate((r) => firstRun({ reason: r }), reason);
      await new Promise((resolve) => setTimeout(resolve, 300));
      assert.equal(count(), 0, reason);
    }
    await ext.worker.evaluate(() => firstRun({ reason: "install" }));
    for (let i = 0; i < 50 && count() === 0; i++) await new Promise((resolve) => setTimeout(resolve, 100));
    assert.equal(count(), 1);
  });
});

describe("the page", () => {
  test("CLIP-051, CLIP-070: it says what the extension does, shows both image modes with an example and lists what affects the result and the limits", async () => {
    const ext = await start();
    const page = await settings(ext);
    const text = await page.locator("main").innerText();
    for (const part of ["What is read", "What is sent", "Where it goes", "Readable images only", "All images", "Login state", "Lazy-loaded", "iframes", "canvas", "closed shadow roots", "Flatpak", "Snap", "keypad", "Chromium-based browsers hide"]) {
      assert.ok(text.includes(part), part);
    }
    assert.match(await page.textContent("#example-readable"), /!\[[^\]]*\]\(https:\/\//);
    assert.match(await page.textContent("#example-all"), /!\[[^\]]*\]\(z_media\//);
  });

  test("CLIP-053, CLIP-061: without Shale it says not connected yet and how to install the integration, with Shale it says Shale connected", async () => {
    const ext = await start({ host: false });
    const page = await settings(ext);
    await page.waitForFunction(() => document.getElementById("status").className === "bad");
    const said = await status(page).textContent();
    assert.match(said, /^Not connected yet\./);
    assert.match(said, /Settings → Web clipper/);
    assert.match(await page.textContent("#target"), /Not connected yet\. No vault is chosen/);
    assert.equal(await page.isDisabled("#apply"), true);
    assert.equal(await cacheOf(ext), undefined, "nothing is cached before the first contact");

    // first contact: the extension takes Shale's values, it has none of its own
    ext.installHost();
    ext.setReply(reply());
    await page.click("#recheck");
    await page.waitForFunction(() => document.getElementById("status").textContent === "Shale connected");
    assert.match(await page.textContent("#target"), /Clips go to Notes, folder clips\./);
    assert.equal(await page.inputValue("#folder"), "clips");
    assert.deepEqual(await page.locator("#vault option").allTextContents(), ["Notes", "Work"]);
    assert.equal(await page.isDisabled("#apply"), false);
  });

  test("CLIP-059, CLIP-060: the cache follows every reply of the host and the code has no default of its own", async () => {
    const ext = await start();
    ext.setReply(reply());
    const page = await settings(ext);
    await page.waitForFunction(() => document.getElementById("status").textContent === "Shale connected");
    assert.equal((await cacheOf(ext)).rev, 3);
    // a change made in Shale shows with the next hello (CLIP-064)
    ext.setReply(reply({ rev: 4, target: { vault: "Work", vault_id: B, folder: "inbox", missing: false } }));
    await page.click("#recheck");
    await page.waitForFunction(() => document.getElementById("target").textContent.includes("Work, folder inbox"));
    assert.equal((await cacheOf(ext)).rev, 4);
    // a reply to a clip replaces the cache as well
    const tab = await ext.context.newPage();
    await tab.goto(`${servers.self}/plain.html`);
    ext.setReply(reply({ rev: 9, target: { vault: "Work", vault_id: B, folder: "later", missing: true }, show_import_dialog: true }));
    assert.match(await ext.clip(tab, "save-page"), /saved/i);
    const cache = await cacheOf(ext);
    assert.equal(cache.rev, 9);
    assert.deepEqual(cache.target, { vault: "Work", vault_id: B, folder: "later", missing: true });
    assert.equal(cache.show_import_dialog, true);
    assert.deepEqual(cache.vaults.map((v) => v.name), ["Notes", "Work"], "a clip reply carries no list: the last one stays");
    // the folder name Shale defaults to is Shale's: nothing in the extension's code names it
    for (const file of ["background.js", "settings.js", "settings.html", "popup.js", "popup.html"]) {
      assert.ok(!readFileSync(join(EXTENSION_DIR, file), "utf8").includes("webclipper"), `${file} has no default folder`);
    }
    await tab.close();
  });

  test("CLIP-060: the popup shows the target and whether Save to vault opens the Import dialog, and asks Shale with a hello", async () => {
    const ext = await start();
    ext.setReply(reply());
    const tab = await ext.context.newPage();
    await tab.goto(`${servers.self}/plain.html`);
    const popup = await ext.context.newPage();
    await popup.goto(`chrome-extension://${ext.id}/popup.html?tab=${await ext.tabId(tab)}`);
    await popup.waitForFunction(() => document.getElementById("target").textContent.startsWith("Saves to Notes, folder clips"));
    assert.equal(await popup.textContent("#dialog-note"), "Save to vault writes the note at once.");
    assert.ok(ext.hellos().length >= 1);
    for (const h of ext.hellos()) assert.deepEqual(h.message, { version: 1, type: "hello" });
  });

  test("CLIP-062, CLIP-064: the page asks for a new target with the revision it saw and shows it as requested until the next hello shows the real value", async () => {
    const ext = await start();
    ext.setReply(reply());
    const page = await settings(ext);
    await page.waitForFunction(() => document.getElementById("status").textContent === "Shale connected");
    await page.selectOption("#vault", B);
    await page.fill("#folder", "reading list");
    await page.click("#apply");
    await page.waitForFunction(() => !document.getElementById("requested").hidden);
    assert.equal(await page.textContent("#requested"), "Requested: Work, folder reading list. Shale applies it when it runs.");
    // the target shown is still Shale's
    assert.match(await page.textContent("#target"), /Clips go to Notes, folder clips\./);
    const sent = ext.received();
    assert.equal(sent.length, 1);
    assert.deepEqual(sent[0].message, { version: 1, type: "set_target", vault: B, folder: "reading list", rev: 3 });
    // Shale was not running, so the next hello shows the old value and the request is gone
    await page.click("#recheck");
    await page.waitForFunction(() => document.getElementById("requested").hidden);
    assert.match(await page.textContent("#target"), /Clips go to Notes, folder clips\./);
    // and a request that Shale applied shows as the value
    ext.setReply(reply({ rev: 4, target: { vault: "Work", vault_id: B, folder: "reading list", missing: false } }));
    await page.click("#recheck");
    await page.waitForFunction(() => document.getElementById("target").textContent.includes("Work, folder reading list"));
  });

  test("CLIP-062: a request the host refuses is told, and nothing is shown as requested", async () => {
    const ext = await start();
    ext.setReply(reply());
    const page = await settings(ext);
    await page.waitForFunction(() => document.getElementById("status").textContent === "Shale connected");
    ext.setReply(reply({ ok: false, error: "spool full" }));
    await page.click("#apply");
    await page.waitForFunction(() => document.getElementById("target-message").textContent !== "");
    assert.match(await page.textContent("#target-message"), /spool full/);
    assert.equal(await page.isHidden("#requested"), true);
  });

  test("CLIP-065: no message to Shale carries the image mode or its permission", async () => {
    const ext = await start({ images: "all" });
    ext.setReply(reply());
    const page = await settings(ext);
    await page.waitForFunction(() => document.getElementById("status").textContent === "Shale connected");
    await page.click("#mode-readable");
    await page.waitForFunction(() => document.getElementById("mode-readable").checked);
    await page.click("#mode-all");
    await page.waitForFunction(() => document.getElementById("mode-all").checked);
    await page.click("#apply");
    await page.waitForFunction(() => !document.getElementById("requested").hidden);
    const everything = [...ext.hellos(), ...ext.received()].map((r) => r.message);
    assert.ok(everything.length >= 2);
    for (const m of everything) {
      assert.ok(["hello", "set_target"].includes(m.type), m.type);
      assert.deepEqual(Object.keys(m).sort(), m.type === "hello" ? ["type", "version"] : ["folder", "rev", "type", "vault", "version"]);
    }
  });
});

describe("the image mode", () => {
  test("CLIP-052: choosing all images asks for the permission from the click, and the mode is kept when it is given", async () => {
    // the copy of the manifest of the test already holds the all-sites permission, so the browser grants the request
    const ext = await start({ images: "all" });
    const page = await settings(ext);
    await page.click("#mode-readable");
    await page.waitForFunction(() => document.getElementById("mode-readable").checked);
    assert.equal((await ext.worker.evaluate(() => state())).mode, "readable");
    await page.evaluate(() => {
      window.asked = [];
      const real = chrome.permissions.request.bind(chrome.permissions);
      chrome.permissions.request = (p) => (window.asked.push(p), real(p));
    });
    await page.click("#mode-all");
    await page.waitForFunction(() => window.asked.length === 1);
    assert.deepEqual(await page.evaluate(() => window.asked), [{ origins: ["<all_urls>"] }]);
    await page.waitForFunction(() => document.getElementById("mode-all").checked);
    const s = await ext.worker.evaluate(() => state());
    assert.equal(s.mode, "all");
    assert.equal(s.effective, "all");
  });

  test("CLIP-052: declining or denying the permission leaves the mode on readable images only", async () => {
    const ext = await start();
    const page = await settings(ext);
    await page.evaluate(() => {
      chrome.permissions.request = async () => false;
    });
    await page.click("#mode-all");
    await page.waitForFunction(() => document.getElementById("mode-message").textContent.includes("not given"));
    assert.equal(await page.isChecked("#mode-readable"), true);
    assert.equal(await page.isChecked("#mode-all"), false);
    assert.equal((await ext.worker.evaluate(() => state())).mode, "readable");
    // and a request that is thrown at is a denial as well
    await page.evaluate(() => {
      chrome.permissions.request = async () => {
        throw new Error("no gesture");
      };
    });
    await page.click("#mode-all");
    await page.waitForFunction(() => document.getElementById("mode-message").textContent.includes("not given"));
    assert.equal((await ext.worker.evaluate(() => state())).mode, "readable");
  });

  test("CLIP-054: when the permission is gone the page says so and a save takes the readable images only", async () => {
    // the mode is "all" but the browser holds no all-sites permission (the person took it back)
    const ext = await start();
    await ext.worker.evaluate(() => kvSet("mode", "all"));
    const page = await settings(ext);
    await page.waitForFunction(() => document.getElementById("mode-message").textContent.includes("permission for all websites is gone"));
    const tab = await ext.context.newPage();
    await tab.goto(`${servers.other}/cookie`);
    await tab.goto(`${servers.self}/images.html`);
    await tab.waitForFunction(() => document.getElementById("blob") && [...document.images].filter((i) => i.id !== "never").every((i) => i.complete));
    servers.log.length = 0;
    assert.match(await ext.clip(tab, "save-page"), /saved/i);
    const clip = ext.received().at(-1).message;
    assert.ok(clip.images.some((i) => i.src === `${servers.self}/img/same-origin.png`));
    assert.ok(!clip.images.some((i) => i.src.includes("plain-cross") || i.src.includes("private-cookie")), "the pictures of another site stay links");
    assert.ok(!servers.log.some((e) => e.dest === "empty" && e.path.includes("private-cookie") && e.cookie.includes("session=1")), "and are not asked for with the cookie");
    assert.equal((await ext.worker.evaluate(() => state())).effective, "readable");
  });

  test("CLIP-054: with the mode on readable a save does not fetch, even when the permission is there", async () => {
    const ext = await start({ images: "all" });
    await ext.worker.evaluate(() => kvSet("mode", "readable"));
    const tab = await ext.context.newPage();
    await tab.goto(`${servers.self}/images.html`);
    await tab.waitForFunction(() => document.getElementById("blob") && [...document.images].filter((i) => i.id !== "never").every((i) => i.complete));
    assert.match(await ext.clip(tab, "save-page"), /saved/i);
    assert.ok(!ext.received().at(-1).message.images.some((i) => i.src.includes("plain-cross")));
  });
});

describe("the toolbar popup", () => {
  test("CLIP-055: the popup opens the settings page, where the mode can be changed later", async () => {
    const ext = await start();
    await ext.firstTab.close(); // else the browser shows the one that is open
    const tab = await ext.context.newPage();
    await tab.goto(`${servers.self}/plain.html`);
    const popup = await ext.context.newPage();
    await popup.goto(`chrome-extension://${ext.id}/popup.html?tab=${await ext.tabId(tab)}`);
    const opening = ext.context.waitForEvent("page");
    await popup.click("#settings-link");
    const page = await opening;
    await page.waitForURL(/settings\.html/);
    assert.equal(await page.locator("#mode-readable").isChecked(), true);
  });
});
