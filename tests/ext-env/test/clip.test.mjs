// The entries and the save (extension/background.js, popup.js): CLIP-018 to CLIP-020, CLIP-023, CLIP-072 (the
// extension's side), with a stand-in for the native host that records what it is sent.
import assert from "node:assert/strict";
import { after, before, describe, test } from "node:test";
import { launch, startServers } from "../lib.mjs";

let servers;
let ext;

before(async () => {
  servers = await startServers();
  ext = await launch({ pageOrigin: servers.self });
});
after(async () => {
  await ext?.close();
  await servers?.close();
});

async function open(name) {
  const page = await ext.context.newPage();
  await page.goto(`${servers.self}/${name}`);
  return page;
}

async function select(page, selector) {
  await page.evaluate((s) => {
    const r = document.createRange();
    r.selectNodeContents(document.querySelector(s));
    getSelection().removeAllRanges();
    getSelection().addRange(r);
  }, selector);
}

describe("the popup", () => {
  test("CLIP-018, CLIP-072: each entry sends a clip with its own action and scope", async () => {
    const page = await open("article.html");
    await select(page, "#h");
    const before = ext.received().length;
    const wanted = [
      ["save-page", "save", "page"],
      ["save-selection", "save", "selection"],
      ["dialog-page", "dialog", "page"],
      ["dialog-selection", "dialog", "selection"],
    ];
    for (const [entry] of wanted) assert.match(await ext.clip(page, entry), /saved/i, entry);
    const got = ext.received().slice(before);
    assert.equal(got.length, 4);
    wanted.forEach(([, action, scope], i) => {
      const m = got[i].message;
      assert.equal(m.version, 1);
      assert.equal(m.action, action);
      assert.equal(m.scope, scope);
      assert.equal(m.url, `${servers.self}/article.html`);
      assert.equal(m.title, "The Article Title");
      assert.equal(typeof m.skipped, "boolean");
      assert.ok(Array.isArray(m.images));
      // nothing but the fields of the clip format (CLIP-003 refuses an unknown one)
      assert.deepEqual(Object.keys(m).sort(), ["action", "html", "images", "scope", "skipped", "title", "url", "version"]);
    });
    assert.match(got[1].message.html, /Heading One/);
    assert.doesNotMatch(got[1].message.html, /Heading Two/);
    assert.match(got[0].message.html, /Heading Two/);
    // the browser called the host for this extension and no other
    assert.deepEqual(got[0].caller.slice(0, 1), [`chrome-extension://${ext.id}/`]);
    await page.close();
  });

  test("CLIP-020: the selection entries are greyed out without a selection and enabled with one", async () => {
    const page = await open("article.html");
    const popup = await ext.context.newPage();
    const url = `chrome-extension://${ext.id}/popup.html?tab=${await ext.tabId(page)}`;
    await popup.goto(url);
    await popup.locator("#save-page:not([disabled])").waitFor();
    for (const id of ["save-selection", "dialog-selection"]) assert.equal(await popup.isDisabled(`#${id}`), true, id);
    for (const id of ["save-page", "dialog-page"]) assert.equal(await popup.isDisabled(`#${id}`), false, id);
    await select(page, "#h");
    await popup.goto(url);
    await popup.locator("#save-selection:not([disabled])").waitFor();
    assert.equal(await popup.isDisabled("#dialog-selection"), false);
    await popup.close();
    await page.close();
  });

  test("CLIP-023: a refusal of the host is told with its reason, and the button shows the result", async () => {
    const page = await open("plain.html");
    ext.setReply({ ok: false, error: "spool full", target: null, rev: 0, show_import_dialog: true });
    const said = await ext.clip(page, "save-page");
    assert.match(said, /spool full/);
    const badge = await ext.worker.evaluate(async (tab) => ({ text: await chrome.action.getBadgeText({ tabId: tab }), title: await chrome.action.getTitle({ tabId: tab }) }), await ext.tabId(page));
    assert.equal(badge.text, "!");
    assert.match(badge.title, /spool full/);
    ext.setReply({ ok: true, target: null, rev: 0, show_import_dialog: true });
    assert.match(await ext.clip(page, "save-page"), /saved/i);
    await page.close();
  });
});

describe("the context menu", () => {
  test("CLIP-019: a click on an entry saves with that entry's action and scope and shows the result", async () => {
    const page = await open("article.html");
    await select(page, "#h");
    const tab = await ext.tabId(page);
    const before = ext.received().length;
    for (const id of ["save-page", "save-selection", "dialog-page", "dialog-selection"]) {
      await ext.worker.evaluate(({ id, tab }) => handleMenuClick({ menuItemId: id }, { id: tab }), { id, tab });
    }
    const got = ext.received().slice(before).map((r) => [r.message.action, r.message.scope]);
    assert.deepEqual(got, [["save", "page"], ["save", "selection"], ["dialog", "page"], ["dialog", "selection"]]);
    assert.equal(await ext.worker.evaluate((t) => chrome.action.getBadgeText({ tabId: t }), tab), "✓");
    await page.close();
  });
});

describe("without the native host", () => {
  test("CLIP-023: a missing host is told in words that say what to do", async () => {
    const lone = await launch({ pageOrigin: servers.self, host: false });
    const page = await lone.context.newPage();
    await page.goto(`${servers.self}/plain.html`);
    const said = await lone.clip(page, "save-page");
    assert.match(said, /not installed/);
    assert.match(said, /Settings/);
    await lone.close();
  });
});
