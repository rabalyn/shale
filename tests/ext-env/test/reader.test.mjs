// What a page save takes (CLIP-078 to CLIP-080): the article is the default, the whole page a choice of the popup and of the
// settings page, a selection is unchanged, a page without an article is saved whole and says so, and the copy Readability
// works on leaves the live page alone. The extension here keeps its own default (`content: "default"`): the other test
// files choose the whole page for their saves. The same shapes in Firefox are in test/browsers.test.mjs.
import assert from "node:assert/strict";
import { after, before, describe, test } from "node:test";
import { launch, startServers } from "../lib.mjs";

let servers;
let ext;

before(async () => {
  servers = await startServers();
  ext = await launch({ pageOrigin: servers.self, content: "default" });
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

const has = (html, text) => assert.ok(html.includes(text), `${JSON.stringify(text)} should be in ${html}`);
const lacks = (html, text) => assert.ok(!html.includes(text), `${JSON.stringify(text)} should not be in ${html}`);
const lastClip = () => ext.received().at(-1).message;

describe("what a page save takes", () => {
  test("CLIP-078: the article is the default, and a save of a page says it saved the article", async () => {
    assert.equal((await ext.worker.evaluate(() => state())).content, "article");
    const page = await open("guide.html");
    assert.equal(await ext.clip(page, "save-page"), "Article saved.");
    const html = lastClip().html;
    has(html, "The shaman is a hybrid class");
    lacks(html, "PROMO-BANNER-SUBSCRIBE");
    lacks(html, "FOOTER-OUR-BRANDS");
    // the clip format is the one of CLIP-003 and nothing of this choice goes to Shale (CLIP-065)
    assert.deepEqual(Object.keys(lastClip()).sort(), ["action", "html", "images", "scope", "skipped", "title", "url", "version"]);
    await page.close();
  });

  test("CLIP-078: the popup and the settings page choose between the article and the whole page, and the choice is kept", async () => {
    const page = await open("guide.html");
    const popup = await ext.context.newPage();
    await popup.goto(`chrome-extension://${ext.id}/popup.html`);
    await popup.waitForFunction(() => document.getElementById("content-article").checked);
    assert.equal(await popup.isChecked("#content-page"), false);
    await popup.click("#content-page");
    await popup.waitForFunction(() => document.getElementById("content-page").checked);
    // the choice reaches the background script: a save of the same page is now the whole page
    await popup.close();
    for (let i = 0; i < 50 && (await ext.worker.evaluate(() => state())).content !== "page"; i++) await new Promise((r) => setTimeout(r, 50));
    assert.equal((await ext.worker.evaluate(() => state())).content, "page");
    assert.equal(await ext.clip(page, "save-page"), "Page saved.");
    has(lastClip().html, "PROMO-BANNER-SUBSCRIBE");
    has(lastClip().html, "FOOTER-OUR-BRANDS");

    // the settings page shows it, and changes it back
    const settings = await ext.context.newPage();
    await settings.goto(`chrome-extension://${ext.id}/settings.html`);
    await settings.waitForFunction(() => document.getElementById("content-page").checked);
    assert.equal(await settings.isChecked("#content-article"), false);
    await settings.click("#content-article");
    await settings.waitForFunction(() => document.getElementById("content-article").checked);
    assert.equal((await ext.worker.evaluate(() => state())).content, "article");
    // a page of the extension that does not exist, a tab, or anything else cannot set it: only the popup and the settings page can
    await settings.close();
    assert.equal(await ext.clip(page, "save-page"), "Article saved.");
    lacks(lastClip().html, "PROMO-BANNER-SUBSCRIBE");
    await page.close();
  });

  test("CLIP-078: a page without an article is saved whole and the result says so", async () => {
    const page = await open("no-article.html");
    assert.equal(await ext.clip(page, "save-page"), "Page saved. No article was found on it, so the whole page was taken.");
    has(lastClip().html, "a picture and no text");
    await page.close();
  });

  test("CLIP-078: a selection is saved as selected, in either choice", async () => {
    const page = await open("guide.html");
    await page.evaluate(() => {
      const r = document.createRange();
      r.selectNodeContents(document.querySelector(".promo"));
      getSelection().removeAllRanges();
      getSelection().addRange(r);
    });
    const got = await ext.capture(page, "selection", "article");
    assert.equal(got.mode, "selection");
    has(got.html, "PROMO-BANNER-SUBSCRIBE");
    lacks(got.html, "The shaman is a hybrid class");
    assert.equal(await ext.clip(page, "save-selection"), "Selection saved.");
    has(lastClip().html, "PROMO-BANNER-SUBSCRIBE");
    await page.close();
  });
});

describe("the article of a page", () => {
  test("CLIP-079: Readability works on a copy: the live page keeps its elements and attributes, and the copy loads nothing", async () => {
    const page = await open("guide.html");
    const snapshot = () => page.evaluate(() => ({ html: document.documentElement.outerHTML, marks: [...document.querySelectorAll("*")].filter((e) => [...e.attributes].some((a) => a.name.startsWith("data-shale"))).length }));
    const before = await snapshot();
    const imagesBefore = servers.log.filter((r) => r.dest === "image").length;
    const got = await ext.capture(page, "page", "article");
    assert.equal(got.mode, "article");
    const after = await snapshot();
    assert.equal(after.marks, 0, "no mark of the copy is on the page");
    assert.equal(after.html, before.html, "the page is as it was");
    // a copy of a document without a browsing context makes no request of its own for the pictures it holds
    assert.equal(servers.log.filter((r) => r.dest === "image").length, imagesBefore);
    await page.close();
  });

  test("CLIP-079: what Readability returns is read as marks only: an attribute of the page that looks like a mark brings nothing in", async () => {
    const page = await open("guide.html");
    // the page's own copy of the library, or a script that tries to speak for it, is in the page's world, not the extension's
    await page.evaluate(() => {
      window.Readability = function () {
        throw new Error("the page's own Readability");
      };
    });
    // a paragraph of the article that carries the mark names of the promo banner and of the footer
    await page.evaluate(() => {
      const all = [...document.querySelectorAll("*")];
      const p = document.querySelector("#guide-body p.byline");
      p.setAttribute(`data-shale-${all.indexOf(document.querySelector(".promo"))}`, "1");
      p.setAttribute(`data-shale-${all.indexOf(document.querySelector(".site-footer"))}`, "1");
    });
    const got = await ext.capture(page, "page", "article");
    assert.equal(got.mode, "article");
    has(got.html, "The shaman is a hybrid class");
    for (const text of ["PROMO-BANNER-SUBSCRIBE", "FOOTER-OUR-BRANDS", "FOOTER-LOADING"]) lacks(got.html, text);
    await page.close();
  });
});
