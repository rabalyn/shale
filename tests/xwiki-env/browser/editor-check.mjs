// What a person sees on the pages Shale pushed (XWIKI-170, #1410): opens each page in a real browser (Playwright, the pinned image of tests/ext-env), views it,
// opens the editor and presses "Done" with nothing typed, and says for every page and every person the version of the page on the server before, after the view
// and after the editor, whether the text is the same, and the rendering errors of the view. Reads the spec as JSON from stdin, writes one JSON line per
// page and person to stdout. Run by tests/xwiki-env/browser.sh; it needs nothing else and talks to the stack on 127.0.0.1 only.
import { chromium } from "playwright-core";
import { readFileSync } from "node:fs";

const spec = JSON.parse(readFileSync(0, "utf8"));
const base = spec.base;
const reader = spec.users[0];
const restHeaders = { Authorization: "Basic " + Buffer.from(`${reader.name}:${reader.password}`).toString("base64"), Accept: "application/json" };
const restPath = (page) => `${base}/rest/wikis/xwiki/spaces/${page.split("/").map(encodeURIComponent).join("/spaces/")}/pages/WebHome`;
const viewPath = (page) => `${base}/bin/view/${page.split("/").map(encodeURIComponent).join("/")}/`;
async function read(page) {
  const r = await fetch(restPath(page), { headers: restHeaders });
  const j = await r.json();
  return { version: j.version, modifier: j.modifier, content: j.content, title: j.title };
}

const browser = await chromium.launch();
try {
  for (const user of spec.users) {
    const context = await browser.newContext({ viewport: { width: 1400, height: 1000 } });
    let page = await context.newPage();
    await page.goto(`${base}/bin/login/XWiki/XWikiLogin`);
    await page.fill("#j_username", user.name);
    await page.fill("#j_password", user.password);
    await Promise.all([page.waitForNavigation(), page.click("form#loginForm input[type=submit]")]);
    for (const name of spec.pages) {
      const line = { user: user.name, page: name };
      try {
        const before = await read(name);
        page = await context.newPage();
        await page.goto(viewPath(name));
        await page.waitForLoadState("networkidle");
        await page.waitForTimeout(4000);
        line.errors = await page.locator(".xwikirenderingerror").allInnerTexts();
        const viewed = await read(name);
        await page.click("#tmEdit a");
        await page.waitForSelector(".cke_editable", { timeout: 60000 });
        await page.waitForTimeout(6000);
        await page.locator("button:visible").filter({ hasText: /^\s*Done\s*$/ }).first().click();
        await page.waitForTimeout(8000);
        await page.close();
        const edited = await read(name);
        Object.assign(line, { before: before.version, viewed: viewed.version, edited: edited.version, editedBy: edited.modifier, sameText: before.content === edited.content, sameTitle: before.title === edited.title });
        if (before.content !== edited.content) line.after = edited.content;
      } catch (e) {
        line.error = String(e).slice(0, 400);
      }
      console.log(JSON.stringify(line));
    }
    await context.close();
  }
} finally {
  await browser.close();
}
