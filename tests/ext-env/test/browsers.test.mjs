// The tests that run in every browser of the suite (CLIP-077): Chromium (Playwright, lib.mjs) and Firefox (geckodriver,
// firefox.mjs). The page is the same fixture (elements.html: custom elements defined by a script of the page, open and
// closed shadow roots, a cross-origin iframe, a picture); what a browser must do is the same. #856: in Firefox the
// capture failed on the first picture it read ("Permission denied to access property constructor") and the failure was
// shown as "The page gave nothing to save.".
// SHALE_EXT_BROWSERS (default "chromium"; ext-env.sh sets it) lists the browsers; Firefox needs `ext-env.sh setup`.
import assert from "node:assert/strict";
import { after, before, describe, test } from "node:test";
import { launch, startServers } from "../lib.mjs";
import { launchFirefox } from "../firefox.mjs";

// every page gets an address of its own: a tab is found by its address, and a closed one may still be listed for a moment
let opened = 0;
const unique = (name) => `${name}?n=${++opened}`;

const wanted =(process.env.SHALE_EXT_BROWSERS || "chromium").split(/[\s,]+/).filter(Boolean);

/** The two browsers behind one shape: `open(name)` a page, `capture(page)`, `clip(page, entry)` (what the popup says),
 *  `received()`, and `breakWalk(page, what)`, which makes the walker's own calls fail inside the extension's world. */
async function chromiumBrowser(servers) {
  const ext = await launch({ pageOrigin: servers.self });
  return {
    open: async (name) => {
      const page = await ext.context.newPage();
      await page.goto(`${servers.self}/${unique(name)}`);
      return page;
    },
    capture: (page) => ext.capture(page),
    clip: (page, entry) => ext.clip(page, entry),
    received: () => ext.received(),
    breakWalk: async (page, what) =>
      ext.worker.evaluate(
        async ({ tab, w }) => {
          await chrome.scripting.executeScript({
            target: { tabId: tab },
            func: (which) => {
              if (which === "timing") performance.getEntriesByType = () => { throw new Error("boom of the timing"); };
              else Element.prototype.checkVisibility = function () { if (this.id === "boom") throw new Error("boom of the node"); return true; };
            },
            args: [w],
          });
        },
        { tab: await ext.tabId(page), w: what },
      ),
    /** What `clipTab` says when `scripting.executeScript` answers as Firefox does for a function that threw. */
    firefoxShapedAnswer: async (page, error) =>
      ext.worker.evaluate(
        async ({ tab, err }) => {
          const real = chrome.scripting.executeScript;
          chrome.scripting.executeScript = async () => [{ frameId: 0, error: err }];
          try {
            return await clipTab(tab, "page", "save");
          } finally {
            chrome.scripting.executeScript = real;
          }
        },
        { tab: await ext.tabId(page), err: error },
      ),
    close: () => ext.close(),
  };
}

async function firefoxBrowser(servers) {
  const ff = await launchFirefox({ pageOrigin: servers.self });
  return {
    open: (name) => ff.open(`${servers.self}/${unique(name)}`),
    capture: (page) => ff.capture(page),
    clip: (page, entry) => ff.clip(page, entry),
    received: () => ff.received(),
    breakWalk: (page, what) => ff.patch(page, what),
    close: () => ff.close(),
  };
}

const has = (html, text) => assert.ok(html.includes(text), `${JSON.stringify(text)} should be in ${html}`);
const lacks = (html, text) => assert.ok(!html.includes(text), `${JSON.stringify(text)} should not be in ${html}`);

for (const name of wanted) {
  describe(`in ${name}`, () => {
    let servers;
    let browser;
    before(async () => {
      servers = await startServers();
      browser = await (name === "firefox" ? firefoxBrowser : chromiumBrowser)(servers);
    });
    after(async () => {
      await browser?.close();
      await servers?.close();
    });

    test(`CLIP-077: ${name}: a page of custom elements with open and closed shadow roots and a cross-origin frame is captured, the rest is said to be left out`, async () => {
      const page = await browser.open("elements.html");
      const got = await browser.capture(page);
      assert.equal(got.selected, true);
      for (const text of ["PLAIN-TEXT-BEFORE", "PLAIN-TEXT-AFTER", "RELATIVE-TIME-SHADOW", "OPEN-CARD-SHADOW", "SLOTTED-IN-OPEN-CARD", "TOOL-TIP-LIGHT-TEXT"]) has(got.html, text);
      // closed shadow roots and the other origin's frame are not read (CLIP-031)
      for (const text of ["INCLUDE-FRAGMENT-CLOSED-TEXT", "CLOSED-CARD-SHADOW", "NESTED-IN-CLOSED-ROOT"]) lacks(got.html, text);
      assert.equal(got.skipped, true);
      await page.close();
    });

    test(`CLIP-041: ${name}: a picture of the page's own origin is read and sent as base64`, async () => {
      const page = await browser.open("elements.html");
      const got = await browser.capture(page);
      assert.equal(got.images.length, 1, JSON.stringify(got.images).slice(0, 200));
      assert.equal(got.images[0].mime, "image/png");
      assert.ok(Buffer.from(got.images[0].data, "base64").subarray(1, 4).toString() === "PNG", "the bytes are a PNG");
      assert.ok(got.bytes > 0);
      await page.close();
    });

    test(`CLIP-031: ${name}: a node that cannot be read is left out and said, the rest of the page is still saved`, async () => {
      const page = await browser.open("elements.html");
      await browser.breakWalk(page, "node");
      const got = await browser.capture(page);
      assert.equal(got.skipped, true);
      lacks(got.html, "BOOM-TEXT-OF-A-NODE-THAT-THROWS");
      has(got.html, "PLAIN-TEXT-AFTER");
      await page.close();
    });

    test(`CLIP-023: ${name}: a page that cannot be read says so, not that it gave nothing`, async () => {
      const page = await browser.open("elements.html");
      await browser.breakWalk(page, "timing");
      const text = await browser.clip(page, "save-page");
      assert.match(text, /boom of the timing/);
      assert.match(text, /could not be read|does not let the extension read/);
      assert.doesNotMatch(text, /gave nothing/);
      await page.close();
    });

    if (name === "chromium") {
      test("CLIP-023: an answer of the Firefox shape, {frameId, error}, is told with its reason, and an empty one with a plain word", async () => {
        const page = await browser.open("plain.html");
        const withReason = await browser.firefoxShapedAnswer(page, { message: 'Permission denied to access property "constructor"' });
        assert.deepEqual(withReason, { ok: false, message: 'The page could not be read: Permission denied to access property "constructor".' });
        const empty = await browser.firefoxShapedAnswer(page, {});
        assert.deepEqual(empty, { ok: false, message: "The page could not be read: no reason given." });
        await page.close();
      });
    }

    test(`CLIP-018: ${name}: a save of the page reaches the host with its picture`, async () => {
      const page = await browser.open("elements.html");
      const before = browser.received().length;
      assert.equal(await browser.clip(page, "save-page"), "Page saved.");
      const clips = browser.received().slice(before);
      assert.equal(clips.length, 1);
      assert.equal(clips[0].message.images.length, 1);
      assert.equal(clips[0].message.skipped, true);
      await page.close();
    });
  });
}
