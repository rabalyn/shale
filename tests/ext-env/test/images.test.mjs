// The images of a clip: CLIP-040 (base64 in the message), CLIP-041 (without the all-sites permission), CLIP-042 (with
// it), CLIP-043 (the caps), CLIP-049 (the poster of a video).
import assert from "node:assert/strict";
import { after, before, describe, test } from "node:test";
import { launch, startServers } from "../lib.mjs";

let servers;
let narrow; // only the page's own origin: what the browser gives without the all-sites permission
let wide; // every site: with it

before(async () => {
  servers = await startServers();
  narrow = await launch({ pageOrigin: servers.self });
  wide = await launch({ pageOrigin: servers.self, images: "all" });
  // the person is signed in at the second site: its cookie
  for (const ext of [narrow, wide]) {
    const page = await ext.context.newPage();
    await page.goto(`${servers.other}/cookie`);
    await page.close();
  }
});
after(async () => {
  await narrow?.close();
  await wide?.close();
  await servers?.close();
});

/** Open the images page, wait until every picture that can load has, and clip it; the clip as the host got it. */
async function clipImages(ext) {
  const page = await ext.context.newPage();
  await page.goto(`${servers.self}/images.html`);
  await page.waitForFunction(() => document.getElementById("blob") && [...document.images].filter((i) => i.id !== "never").every((i) => i.complete));
  const before = ext.received().length;
  assert.match(await ext.clip(page, "save-page"), /saved/i);
  await page.close();
  return ext.received().slice(before)[0].message;
}

const srcs = (clip) => clip.images.map((i) => i.src).sort();

describe("without the all-sites permission", () => {
  test("CLIP-041: only same-origin, CORS-readable, data: and blob: pictures are read; the rest stay links", async () => {
    servers.log.length = 0;
    const clip = await clipImages(narrow);
    const names = clip.images.map((i) => i.src.replace(/^.*\/(img\/)?/, "").replace(/^[^i].*$/, (m) => (m.startsWith("data:") ? "data" : m.startsWith("blob:") ? "blob" : m)));
    assert.ok(clip.images.some((i) => i.src === `${servers.self}/img/same-origin.png`), "same origin");
    assert.ok(clip.images.some((i) => i.src === `${servers.other}/img/cors-readable.png`), "CORS readable");
    assert.ok(clip.images.some((i) => i.src.startsWith("data:image/png")), "data:");
    assert.ok(clip.images.some((i) => i.src.startsWith("blob:")), "blob:");
    for (const link of ["plain-cross", "private-cookie", "hidden-image", "missing-one", "bg-only", "huge-one"]) {
      assert.ok(!clip.images.some((i) => i.src.includes(link)), `${link} stays a link (${names})`);
    }
    // the link of a picture that is not taken is in the HTML as it was
    assert.ok(clip.html.includes(`src="${servers.other}/img/plain-cross.png"`));
    // CLIP-040: the bytes are base64 and a PNG
    const same = clip.images.find((i) => i.src.endsWith("same-origin.png"));
    assert.equal(same.mime, "image/png");
    assert.equal(Buffer.from(same.data, "base64").subarray(1, 4).toString(), "PNG");
    // nothing the person's cookie could have opened was asked for by the extension
    assert.ok(!servers.log.some((e) => e.dest === "empty" && e.path.includes("private-cookie") && e.cookie.includes("session=1")), "no request with the cookie");
  });
});

describe("with the all-sites permission", () => {
  test("CLIP-042: pictures that loaded and were emitted are fetched, with the cookies; nothing else is ever asked for", async () => {
    servers.log.length = 0;
    const clip = await clipImages(wide);
    assert.ok(clip.images.some((i) => i.src === `${servers.other}/img/plain-cross.png`), "a cross-origin picture without CORS");
    assert.ok(clip.images.some((i) => i.src === `${servers.other}/img/private-cookie.png`), "a picture behind the cookie " + JSON.stringify(servers.log.filter((e) => e.path.includes("private"))));
    assert.ok(servers.log.some((e) => e.path.includes("private-cookie") && e.cookie.includes("session=1")), "the cookie went with the request");
    // a hidden <img>, a CSS background and a picture that never loaded are not emitted, so only the page loaded them
    for (const name of ["hidden-image", "bg-only", "missing-one"]) {
      assert.ok(!clip.images.some((i) => i.src.includes(name)), `${name} is not in the clip ${JSON.stringify(servers.log.filter((e) => e.path.includes(name)))}`);
      assert.ok(servers.log.filter((e) => e.path.includes(name)).every((e) => e.dest === "image"), `${name} was only loaded by the page`);
    }
    // CLIP-043: a picture over 10 MB stays a link
    assert.ok(!clip.images.some((i) => i.src.includes("huge-one")));
    assert.ok(clip.html.includes("huge-one.png"));
    // every address of the images is one the HTML has
    for (const image of clip.images) assert.ok(clip.html.includes(image.src.replaceAll("&", "&amp;")), image.src);
    assert.equal(new Set(srcs(clip)).size, clip.images.length, "no picture twice");
  });

  test("CLIP-049: the poster of a video goes through the same path as any picture", async () => {
    const page = await wide.context.newPage();
    await page.goto(`${servers.self}/video.html`);
    const before = wide.received().length;
    assert.match(await wide.clip(page, "save-page"), /saved/i);
    const clip = wide.received().slice(before)[0].message;
    assert.ok(clip.images.some((i) => i.src === `${servers.self}/img/poster.png`));
    await page.close();
  });
});
