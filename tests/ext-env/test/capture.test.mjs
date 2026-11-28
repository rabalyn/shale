// The walker of the injected script (extension/capture.js): CLIP-017, CLIP-018, CLIP-024 to CLIP-029, CLIP-031,
// CLIP-033 and the video of CLIP-049, with the real injection a save uses, in Chromium.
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

const has = (html, text) => assert.ok(html.includes(text), `${JSON.stringify(text)} should be in ${html}`);
const lacks = (html, text) => assert.ok(!html.includes(text), `${JSON.stringify(text)} should not be in ${html}`);

describe("the allowlist walk", () => {
  test("CLIP-024: only the allowlisted elements are written, the others are skipped and their text stays", async () => {
    const page = await open("article.html");
    const { html, title } = await ext.capture(page);
    assert.equal(title, "The Article Title");
    for (const tag of ["h1", "h2", "p", "a", "ul", "ol", "li", "table", "thead", "tbody", "tr", "th", "td", "pre", "code", "blockquote", "em", "strong", "del", "br", "hr"]) {
      assert.ok(html.includes(`<${tag}`), `<${tag}> is in ${html}`);
    }
    // old names are written as the allowlisted element
    has(html, "<strong>b alias</strong>");
    has(html, "<em>i alias</em>");
    // div and span are not on the list, their text is
    for (const tag of ["div", "span", "body", "html", "form", "svg", "script", "style", "label"]) lacks(html, `<${tag}`);
    has(html, "First block text");
    has(html, "Nested block text");
    has(html, "Contents wrapper text");
    // blocks of the page do not run together
    lacks(html, "First block textNested block text");
    has(html, "<pre>line 1\n  line 2 indented</pre>");
    await page.close();
  });

  test("CLIP-025: only href, src, alt and title are written, and only where they are used", async () => {
    const page = await open("article.html");
    const { html } = await ext.capture(page);
    for (const hostile of ["id=", "class=", "style=", "onclick", "data-", "DATA-ATTR", "DATA-SECRET", "DATA-TRACK", "EVENT-HANDLER"]) lacks(html, hostile);
    has(html, 'title="Link title"');
    has(html, '<a href="https://example.org/a?token=SECRET123&amp;page=2#frag" title="Link title">to the page</a>');
    await page.close();
  });

  test("CLIP-033: the addresses in the body are as the page has them, nothing is cleaned", async () => {
    const page = await open("article.html");
    const { html, url } = await ext.capture(page);
    has(html, "token=SECRET123");
    has(html, "#frag");
    // a link with a script address is written as it is; Shale makes it text (CLIP-037)
    has(html, `href="javascript:alert('JS-LINK')"`);
    // the page address is sent whole as well: Shale cleans it (CLIP-032)
    assert.equal(url, `${servers.self}/article.html`);
    const plain = await open("plain.html");
    // a relative address is resolved against the page, query and fragment stay
    has((await ext.capture(plain)).html, `href="${servers.self}/relative/path?a=1#b"`);
    await page.close();
    await plain.close();
  });

  test("CLIP-026: hidden elements do not enter the clip, content that is only scrolled away does", async () => {
    const page = await open("article.html");
    const { html } = await ext.capture(page);
    for (const hidden of ["DISPLAY-NONE-TEXT", "VISIBILITY-HIDDEN-TEXT", "OPACITY-ZERO-TEXT", "CONTENT-VISIBILITY-HIDDEN-TEXT", "HIDDEN-ATTRIBUTE-TEXT"]) lacks(html, hidden);
    // a visible child of a visibility:hidden parent is visible
    has(html, "visible child of hidden parent");
    has(html, "SCROLLED-AWAY-AUTO-TEXT");
    await page.close();
  });

  test("CLIP-028: scripts, styles, templates, svg, canvas and the head are dropped; only the title is read", async () => {
    const page = await open("article.html");
    const { html, title } = await ext.capture(page);
    for (const dropped of ["HEAD-META-TEXT", "HEAD-SCRIPT-TEXT", "BODY-SCRIPT-TEXT", "NOSCRIPT-TEXT", "TEMPLATE-TEXT", "SVG-TEXT", "CANVAS-FALLBACK-TEXT", ".gone", "The Article Title"]) lacks(html, dropped);
    assert.equal(title, "The Article Title");
    await page.close();
  });

  test("CLIP-018: a page that builds its text by script is saved with that text", async () => {
    const page = await open("dynamic.html");
    const { html } = await ext.capture(page);
    has(html, "TEXT-BUILT-BY-SCRIPT");
    // open shadow roots are walked, with their slotted content
    has(html, "OPEN-SHADOW-TEXT");
    has(html, "SLOTTED-TEXT");
    await page.close();
  });
});

describe("what is typed never leaves", () => {
  async function typed() {
    const page = await open("forms.html");
    await page.fill("#user", "TYPED-USER-SECRET");
    await page.fill("#pw", "TYPED-PASSWORD-SECRET");
    await page.fill("#pin", "TYPED-PIN-4711");
    await page.fill("#otp", "TYPED-OTP-998877");
    await page.fill("#ta", "TYPED-TEXTAREA-SECRET");
    await page.fill("#ce", "TYPED-CONTENTEDITABLE-SECRET");
    await page.selectOption("#sel", { label: "OPTION-TWO-TEXT" });
    return page;
  }
  const SECRETS = ["TYPED-", "INPUT-VALUE-TEXT", "TEXTAREA-INITIAL-TEXT", "CONTENTEDITABLE-INITIAL-TEXT", "OPTION-ONE-TEXT", "OPTION-TWO-TEXT", "DATALIST-VALUE", "OUTPUT-TEXT", "BUTTON-LABEL-TEXT"];

  test("CLIP-027: password, PIN, OTP, textarea, contenteditable, select and the other controls are never in the clip", async () => {
    const page = await typed();
    const got = await ext.capture(page);
    for (const secret of SECRETS) lacks(JSON.stringify(got), secret);
    has(got.html, "Text before the form.");
    has(got.html, "Text after the form.");
    await page.close();
  });

  test("CLIP-029: a selection across a form leaves the form out; one inside a field or contenteditable is dropped", async () => {
    const page = await typed();
    await page.evaluate(() => {
      const r = document.createRange();
      r.setStartBefore(document.getElementById("before"));
      r.setEndAfter(document.getElementById("after"));
      getSelection().removeAllRanges();
      getSelection().addRange(r);
    });
    const across = await ext.capture(page, "selection");
    assert.equal(across.selected, true);
    has(across.html, "Text before the form.");
    has(across.html, "Text after the form.");
    for (const secret of SECRETS) lacks(JSON.stringify(across), secret);

    // inside a textarea
    await page.focus("#ta");
    await page.evaluate(() => document.getElementById("ta").select());
    assert.equal((await ext.capture(page, "selection")).selected, false);
    // inside an input
    await page.focus("#pw");
    await page.evaluate(() => document.getElementById("pw").select());
    assert.equal((await ext.capture(page, "selection")).selected, false);
    // inside contenteditable (a range whose boundary is in it)
    await page.evaluate(() => {
      const ce = document.getElementById("ce");
      const r = document.createRange();
      r.selectNodeContents(ce);
      getSelection().removeAllRanges();
      getSelection().addRange(r);
    });
    assert.equal((await ext.capture(page, "selection")).selected, false);
    await page.close();
  });

  test("CLIP-029: a selection of two words is those words, and nothing selected is nothing", async () => {
    const page = await open("article.html");
    assert.equal((await ext.capture(page, "selection")).selected, false);
    await page.evaluate(() => {
      const t = document.getElementById("p1").firstChild; // "A "
      const strong = document.querySelector("#p1 strong");
      const r = document.createRange();
      r.setStart(t, 0);
      r.setEnd(strong.firstChild, 2); // "A bo"
      getSelection().removeAllRanges();
      getSelection().addRange(r);
    });
    const got = await ext.capture(page, "selection");
    assert.equal(got.selected, true);
    has(got.html, "A ");
    has(got.html, "<strong>bo</strong>");
    lacks(got.html, "Heading One");
    lacks(got.html, "italic");
    await page.close();
  });
});

describe("what is not captured", () => {
  test("CLIP-031: a cross-origin iframe is not captured and the clip says content was skipped", async () => {
    const page = await open("frames.html");
    await page.frameLocator("iframe").locator("p").waitFor();
    const got = await ext.capture(page);
    lacks(got.html, "IFRAME-OTHER-ORIGIN-TEXT");
    has(got.html, "Text of the page itself.");
    assert.equal(got.skipped, true);
    await page.close();
  });

  test("CLIP-031: a canvas and a closed shadow root are skipped, and say so", async () => {
    const article = await open("article.html");
    assert.equal((await ext.capture(article)).skipped, true, "the canvas");
    const dynamic = await open("dynamic.html");
    const got = await ext.capture(dynamic);
    lacks(got.html, "CLOSED-SHADOW-TEXT");
    assert.equal(got.skipped, true, "the closed shadow root");
    const plain = await open("plain.html");
    assert.equal((await ext.capture(plain)).skipped, false);
    await article.close();
    await dynamic.close();
    await plain.close();
  });
});

describe("the video", () => {
  test("CLIP-049: a video is written as the clip format has it: title, address, poster, no duration when unknown", async () => {
    const page = await open("video.html");
    const { html } = await ext.capture(page);
    has(html, `<video src="${servers.self}/video.html" title="The Talk"><img src="${servers.self}/img/poster.png"></video>`);
    // without a title the title of the page, and no poster
    has(html, `<video src="${servers.self}/video.html" title="A Page With A Video"></video>`);
    await page.close();
  });
});

describe("the click", () => {
  test("CLIP-017: nothing is injected into a page before the click, and a script is after it", async () => {
    const page = await open("plain.html");
    const cdp = await ext.context.newCDPSession(page);
    const worlds = [];
    cdp.on("Runtime.executionContextCreated", (e) => worlds.push(e.context.origin));
    await cdp.send("Runtime.enable");
    await page.reload();
    await page.waitForTimeout(500);
    assert.deepEqual(worlds.filter((o) => o.startsWith("chrome-extension://")), [], "before the click");
    await ext.capture(page);
    await page.waitForTimeout(200);
    assert.ok(worlds.some((o) => o.startsWith("chrome-extension://")), "after the click: " + worlds);
    await page.close();
  });
});
