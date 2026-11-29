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
    capture: (page, scope, content) => ext.capture(page, scope, content),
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
    capture: (page, scope, content) => ff.capture(page, scope, content),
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

    test(`CLIP-079, CLIP-080: ${name}: the article of a page is its main content, found by the vendored Readability on a copy of the page`, async () => {
      const page = await browser.open("guide.html");
      const article = await browser.capture(page, "page", "article");
      assert.equal(article.mode, "article", "Readability ran in this browser and found the article");
      for (const text of ["The shaman is a hybrid class", "This guide explains the talents", "Hit Chance first, then Expertise", "The closing words of the guide", "<h2>Stat priority</h2>"]) has(article.html, text);
      // what is around the article is not in it (CLIP-080)
      for (const text of ["MENU-ITEM-GUIDES", "BREADCRUMB-HOME", "PROMO-BANNER-SUBSCRIBE", "CARD-WARRIOR-GUIDE", "CARD-MAGE-GUIDE", "MORE-GUIDES-HEADING", "FOOTER-OUR-BRANDS", "FOOTER-LOADING"]) lacks(article.html, text);
      // the same page as a whole page has all of it
      const whole = await browser.capture(page, "page", "page");
      assert.equal(whole.mode, "page");
      for (const text of ["MENU-ITEM-GUIDES", "BREADCRUMB-HOME", "PROMO-BANNER-SUBSCRIBE", "CARD-WARRIOR-GUIDE", "MORE-GUIDES-HEADING", "FOOTER-OUR-BRANDS", "The shaman is a hybrid class"]) has(whole.html, text);
      // what is kept is still only the allowlist (CLIP-024, CLIP-025): nothing of the copy's marks or the page's attributes
      for (const hostile of ["data-shale", "class=", "id=", "style=", "<div", "<span", "<main", "<article"]) lacks(article.html, hostile);
      // the pictures of the article are the ones the walk emitted; the ones of the cards are not asked for
      assert.ok(article.images.every((i) => !i.src.includes("card-")), JSON.stringify(article.images.map((i) => i.src)));
      await page.close();
    });

    test(`CLIP-082: ${name}: a picture is written with the size the browser draws it at, in whole pixels`, async () => {
      const page = await browser.open("guide.html");
      for (const content of ["page", "article"]) {
        const got = await browser.capture(page, "page", content);
        has(got.html, `<img src="${servers.self}/img/spell-fireball.png" alt="Fireball" width="18" height="18">`);
        has(got.html, `<img src="${servers.self}/img/spell-frost.png" alt="Frost" width="18" height="18">`);
        has(got.html, `<img src="${servers.self}/img/diagram-big.png" alt="Talent tree" width="320" height="160">`);
      }
      await page.close();
    });

    test(`CLIP-084: ${name}: a details is a fold with its title and its content, closed or open; hidden content only of a fold`, async () => {
      const page = await browser.open("folds.html");
      const got = await browser.capture(page, "page", "page");
      const { html } = got;
      has(html, "<details><summary>Closed details title</summary><p>CLOSED-DETAILS-PARAGRAPH</p><ul><li>CLOSED-DETAILS-ITEM</li></ul></details>");
      has(html, "<details><summary>Open details title</summary><p>OPEN-DETAILS-PARAGRAPH</p><details><summary>Nested title</summary><p>NESTED-CLOSED-PARAGRAPH</p></details></details>");
      has(html, "<details><p>NO-SUMMARY-CONTENT</p></details>");
      // what the page itself hides inside a fold stays hidden
      for (const text of ["DISPLAY-NONE-INSIDE-CLOSED-DETAILS", "VISIBILITY-HIDDEN-INSIDE-CLOSED-DETAILS"]) lacks(html, text);
      // an aria-expanded and aria-controls pair is a fold: the trigger is the title, the controlled element the content
      has(html, "<details><summary>Question one?</summary><p>ANSWER-ONE-HIDDEN-BY-CLASS</p></details>");
      has(html, "<details><summary>Question two (open)</summary><p>ANSWER-TWO-OPEN</p></details>");
      has(html, "<details><summary>Question three?</summary><p>ANSWER-THREE-HIDDEN-ATTRIBUTE</p><ul><li>ANSWER-THREE-ITEM</li></ul></details>");
      has(html, "<details><summary>Question four?</summary><p>ANSWER-FOUR-BEFORE-TRIGGER</p></details>");
      // each body once: at its trigger, not again where it is in the page
      for (const text of ["ANSWER-ONE-HIDDEN-BY-CLASS", "ANSWER-TWO-OPEN", "ANSWER-THREE-HIDDEN-ATTRIBUTE", "ANSWER-FOUR-BEFORE-TRIGGER", "CLOSED-DETAILS-PARAGRAPH"]) assert.equal(html.split(text).length, 2, `${text} once in ${html}`);
      // any other hidden element, a menu, a popup and a navigation are not folds
      for (const text of ["HIDDEN-ELEMENT-WITHOUT-TRIGGER", "DISPLAY-NONE-WITHOUT-TRIGGER", "HIDDEN-POPUP-MENU-BODY", "MENU-BUTTON-TEXT", "HIDDEN-NAV-ITEM", "NAV-BUTTON-TEXT"]) lacks(html, text);
      await page.close();
    });

    test(`CLIP-084: ${name}: the folds of an article are in the article`, async () => {
      const page = await browser.open("guide.html");
      const got = await browser.capture(page, "page", "article");
      assert.equal(got.mode, "article");
      has(got.html, "<details><summary>Weapon DPS Scaling Details</summary><p>FOLDED-DETAILS-TEXT");
      has(got.html, "<li>FOLDED-LIST-ITEM</li>");
      has(got.html, "<details><summary>Does the second spec need other gear?</summary><p>FAQ-ANSWER-HIDDEN-IN-PAGE");
      lacks(got.html, "PLAIN-HIDDEN-ELEMENT-NOT-A-FOLD");
      await page.close();
    });

    test(`CLIP-085: ${name}: an aside, a role note and a box with an icon and a bold title are callouts of their kind`, async () => {
      const page = await browser.open("boxes.html");
      const { html } = await browser.capture(page, "page", "page");
      has(html, '<aside title="note"><summary>Aside heading title</summary><p>ASIDE-BODY-TEXT</p></aside>');
      has(html, '<aside title="note"><p>ASIDE-WITHOUT-TITLE-BODY</p></aside>');
      has(html, '<aside title="note"><summary>Role note title</summary><p>ROLE-NOTE-BODY</p></aside>');
      // the words of the class, the id, the role or the title choose the warning; the icon picture is not written
      has(html, '<aside title="warning"><summary>Release Disclaimer</summary><p>WARNING-BOX-BODY text of the box.</p></aside>');
      lacks(html, "icon-warning.png");
      has(html, '<aside title="note"><summary>Good to know</summary><p>INFO-BOX-BODY text in a drawn box.</p></aside>');
      // not boxes: a bold start, an icon without a box, a sidebar of links
      lacks(html, "<summary>PLAIN-BOLD-FIRST");
      lacks(html, "<summary>ICON-NO-BOX-TITLE");
      has(html, "ICON-NO-BOX-BODY");
      assert.equal(html.split("<aside").length - 1, 5, html);
      has(html, "SIDEBAR-LINK-ONE");
      await page.close();
    });

    test(`CLIP-085: ${name}: an info box inside the article is kept as a callout`, async () => {
      const page = await browser.open("guide.html");
      const got = await browser.capture(page, "page", "article");
      has(got.html, '<aside title="warning"><summary>Release Disclaimer</summary><p>This guide describes the game as of the release');
      await page.close();
    });

    test(`CLIP-086: ${name}: a row of short items on one line is one paragraph`, async () => {
      const page = await browser.open("rows.html");
      const { html } = await browser.capture(page, "page", "page");
      // arrow icons between the items: the default separator, links stay links
      has(html, '<p>Hit Chance › Expertise › <a href="' );
      has(html, ">Intellect</a> › Strength › Spell Power</p>");
      // the page's own text separator is kept
      has(html, '<p><a href="');
      has(html, ">Home</a> / <a href=");
      has(html, ">WoW Forever</a> / Shaman Guide</p>");
      has(html, "<p>ANGLE-ONE › ANGLE-TWO</p>");
      // a nav with a list of crumbs
      has(html, ">Start</a> › <a href=");
      has(html, ">Classes</a> › Shaman</p>");
      lacks(html, "<ol");
      // a wrapped row of short items
      has(html, "<p>WRAP-ONE › WRAP-TWO › WRAP-THREE › WRAP-FOUR › WRAP-FIVE › WRAP-SIX</p>");
      await page.close();
    });

    test(`CLIP-086: ${name}: long items, prose, columns, lists, tables and blocks are not joined`, async () => {
      const page = await browser.open("rows.html");
      const { html } = await browser.capture(page, "page", "page");
      has(html, "<p>LONG-ITEM-ONE");
      has(html, "<p>LONG-ITEM-TWO");
      for (const text of ["SHORT-PROSE-ONE.", "SHORT-PROSE-TWO.", "SHORT-PROSE-THREE."]) has(html, `<p>${text}</p>`);
      has(html, "<p>COLUMN-ONE</p>");
      has(html, "<p>COLUMN-TWO</p>");
      has(html, "<ul><li>LIST-ONE</li><li>LIST-TWO</li></ul>");
      has(html, "<td>CELL-ONE</td><td>CELL-TWO</td>");
      has(html, "<h2>HEAD-TITLE</h2>");
      has(html, "<p>HEAD-DATE</p>");
      has(html, "<p>DIRECT-P-ONE</p>");
      has(html, "<p>DIRECT-P-TWO</p>");
      has(html, "<p>BUTTON-ROW-TEXT</p>");
      lacks(html, "BUTTON-ROW-BUTTON");
      has(html, "<p>BLOCK-ITEM-ONE</p>");
      has(html, "<p>BLOCK-ITEM-TWO</p>");
      for (const text of ["LONG-ITEM", "SHORT-PROSE", "COLUMN-", "LIST-", "CELL-", "BLOCK-ITEM", "HEAD-TITLE", "DIRECT-P", "BUTTON-ROW-TEXT"]) assert.ok(!new RegExp(`${text}[^<]*[›/] `).test(html), `${text} joined in ${html}`);
      await page.close();
    });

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
