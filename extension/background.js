// The extension's background script (a service worker in Chromium, an event page in Firefox; the same file).
// It owns the four entries (CLIP-018, CLIP-019), runs a save (inject the capture script for that one click,
// fetch images when the person allowed it, send the clip to the native host) and shows the result in the
// browser (CLIP-023). Shale owns the clip target (CLIP-059): the extension keeps only a cached copy that every
// reply of the host replaces (CLIP-060), and the settings that exist only in the browser (CLIP-065). The cache
// and the image mode live in this extension's own IndexedDB, which needs no permission (CLIP-016 allows no
// `storage` permission); the pages of the extension (popup, settings) reach them only through messages.
"use strict";

const api = globalThis.browser ?? globalThis.chrome;

/** The native messaging host's name (CLIP-013). */
const HOST = "app.shale.clipper";
/** The clip format version (CLIP-003). */
const VERSION = 1;
/** The most one message may hold: the limit of native messaging (CLIP-003). */
const MAX_MESSAGE = 64 * 1024 * 1024;
/** CLIP-043: the caps, before base64. */
const MAX_IMAGE = 10 * 1024 * 1024;
const MAX_CLIP_IMAGES = 40 * 1024 * 1024;

/** The four entries of the popup and of the context menu (CLIP-018, CLIP-019). `action` is the value of the
 *  clip's `action` field (CLIP-072). */
const ENTRIES = [
  { id: "save-page", title: "Save page to vault", action: "save", scope: "page" },
  { id: "save-selection", title: "Save selection to vault", action: "save", scope: "selection" },
  { id: "dialog-page", title: "Save page to Shale with Import dialog", action: "dialog", scope: "page" },
  { id: "dialog-selection", title: "Save selection to Shale with Import dialog", action: "dialog", scope: "selection" },
];

/** Firefox has `menus.onShown`, Chromium has not (CLIP-021, CLIP-022). */
const FIREFOX = typeof api.contextMenus.onShown !== "undefined";

// ---------------------------------------------------------------------------------------- the menu

async function makeMenus() {
  await api.contextMenus.removeAll();
  for (const e of ENTRIES) {
    const item = { id: e.id, title: e.title, contexts: ["all"] };
    if (e.scope === "selection") {
      // Chromium hides the entry without a selection (CLIP-022); Firefox greys it (CLIP-021)
      if (FIREFOX) item.enabled = false;
      else item.contexts = ["selection"];
    }
    api.contextMenus.create(item);
  }
}

api.runtime.onInstalled.addListener(makeMenus);

// CLIP-050: a new installation opens the settings page in a tab (an update or a browser update does not)
function firstRun(details) {
  if (details.reason === "install") api.runtime.openOptionsPage();
}

api.runtime.onInstalled.addListener(firstRun);

if (FIREFOX) {
  // CLIP-021: the entries of a selection are greyed while nothing is selected. `contexts` says whether a
  // selection is under the click; the text the browser made of it is never read (CLIP-030).
  api.contextMenus.onShown.addListener((info) => {
    const has = info.contexts.includes("selection");
    for (const e of ENTRIES) if (e.scope === "selection") api.contextMenus.update(e.id, { enabled: has });
    api.contextMenus.refresh();
  });
}

/** A click on a context menu entry (CLIP-019). The click gives the extension the active tab (activeTab). */
async function handleMenuClick(info, tab) {
  const entry = ENTRIES.find((e) => e.id === info.menuItemId);
  if (!entry || !tab || tab.id === undefined) return;
  show(tab.id, await clipTab(tab.id, entry.scope, entry.action));
}

api.contextMenus.onClicked.addListener(handleMenuClick);

// ---------------------------------------------------------------------------------------- the popup

api.runtime.onMessage.addListener((message, sender, reply) => {
  // only our own pages may talk to this script (a content script's sender has the page's address)
  const from = (page) => sender.id === api.runtime.id && String(sender.url).startsWith(api.runtime.getURL(page));
  const popup = from("popup.html");
  const settings = from("settings.html");
  if ((!popup && !settings) || !message) return false;
  let work;
  if (message.type === "state") work = state();
  else if (message.type === "hello") work = hello();
  else if (settings && message.type === "set_mode") work = setMode(message.mode);
  else if (message.type === "set_content") work = setContent(message.content);
  else if (settings && message.type === "set_target") work = setTarget(message.vault, message.folder);
  else if (popup && message.type === "clip") {
    const entry = ENTRIES.find((e) => e.id === message.entry);
    if (!entry || !Number.isInteger(message.tabId)) return false;
    work = clipTab(message.tabId, entry.scope, entry.action).then((result) => {
      show(message.tabId, result);
      return result;
    });
  } else return false;
  work.then(reply);
  return true;
});

// ---------------------------------------------------------------------------------------- the result

/** CLIP-023: the result is shown on the toolbar button of the tab (the popup shows it in words as well), so a
 *  save from the context menu does not fail silently either. */
function show(tabId, result) {
  const text = result.ok ? "✓" : "!";
  // the tab may be gone by now: nothing to show then
  const quiet = () => {};
  api.action.setBadgeText({ tabId, text }).catch(quiet);
  api.action.setBadgeBackgroundColor({ tabId, color: result.ok ? "#2e7d32" : "#c62828" }).catch(quiet);
  api.action.setTitle({ tabId, title: result.message }).catch(quiet);
}

const ok = (message) => ({ ok: true, message });
const failed = (message) => ({ ok: false, message });

/** The words for a native messaging error (CLIP-023). */
function hostError(error) {
  const text = String((error && error.message) || error);
  if (/forbidden/i.test(text)) {
    return "Shale's browser integration does not list this extension. In Shale, open Settings → Web clipper and update it.";
  }
  if (/not found|no such native application/i.test(text)) {
    return "Shale's browser integration is not installed. In Shale, open Settings → Web clipper and tick this browser.";
  }
  return "Shale's browser integration did not answer: " + text;
}

// ---------------------------------------------------------------------------------------- what is kept

const DB_NAME = "shale-clipper";
const DB_STORE = "kv";

function openDb() {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(DB_NAME, 1);
    request.onupgradeneeded = () => request.result.createObjectStore(DB_STORE);
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

/** One value of the extension's own store, `undefined` when there is none. */
async function kvGet(key) {
  const db = await openDb();
  try {
    return await new Promise((resolve, reject) => {
      const request = db.transaction(DB_STORE).objectStore(DB_STORE).get(key);
      request.onsuccess = () => resolve(request.result);
      request.onerror = () => reject(request.error);
    });
  } finally {
    db.close();
  }
}

async function kvSet(key, value) {
  const db = await openDb();
  try {
    await new Promise((resolve, reject) => {
      const tx = db.transaction(DB_STORE, "readwrite");
      tx.objectStore(DB_STORE).put(value, key);
      tx.oncomplete = () => resolve();
      tx.onerror = () => reject(tx.error);
    });
  } finally {
    db.close();
  }
}

/** The cached copy of what Shale said last (CLIP-059): `{target, rev, show_import_dialog, vaults, requested}`,
 *  or nothing while the extension has never talked to Shale (CLIP-061). There is no default value in this code. */
const CACHE = "cache";
/** The image mode, the one setting that exists only in the browser (CLIP-065): "readable" or "all". */
const MODE = "mode";
/** What a page save takes, the second setting that exists only in the browser (CLIP-078): "article" (the default) or "page". */
const CONTENT = "content";

/** CLIP-059, CLIP-060: every reply of the host that carries the revision replaces the cache. Only a `hello` brings
 *  the list of known vaults and takes back a request that was waiting (CLIP-064). */
async function learn(reply, isHello) {
  if (!reply || !Number.isInteger(reply.rev)) return;
  const old = (await kvGet(CACHE)) || {};
  const text = (v) => (typeof v === "string" ? v : "");
  const target =
    reply.target && typeof reply.target === "object"
      ? { vault: text(reply.target.vault), vault_id: text(reply.target.vault_id), folder: text(reply.target.folder), missing: reply.target.missing === true }
      : null;
  const vaults =
    isHello && Array.isArray(reply.vaults) ? reply.vaults.map((v) => ({ id: text(v && v.id), name: text(v && v.name) })) : old.vaults || [];
  await kvSet(CACHE, {
    target,
    rev: reply.rev,
    show_import_dialog: reply.show_import_dialog !== false,
    vaults,
    requested: isHello ? null : old.requested || null,
  });
}

/** What the pages show (CLIP-053 to CLIP-055): the cache, the stored mode, whether the all-sites permission is
 *  there right now, and the mode a save would use (CLIP-054). */
async function state() {
  const cache = (await kvGet(CACHE)) || null;
  const mode = (await kvGet(MODE)) === "all" ? "all" : "readable";
  const permitted = await api.permissions.contains({ origins: ["<all_urls>"] });
  const content = (await kvGet(CONTENT)) === "page" ? "page" : "article";
  return { cache, mode, permitted, effective: mode === "all" && permitted ? "all" : "readable", content };
}

/** CLIP-078: what a page save takes: the article or the whole page. Kept in the browser, never sent to Shale. */
async function setContent(content) {
  await kvSet(CONTENT, content === "page" ? "page" : "article");
  return { ok: true, state: await state() };
}

/** Ask the host who is there (CLIP-060): a `hello` is answered and never stored by it. */
async function hello() {
  const got = await askHost({ version: VERSION, type: "hello" });
  const current = await state();
  if (got.error) return { ok: false, message: got.error, state: current };
  return { ok: true, state: current };
}

/** CLIP-062: ask Shale to change the clip target. The host stores a request and changes nothing; the cache keeps
 *  the target it has, and the request is shown as waiting until the next `hello` (CLIP-064). */
async function setTarget(vault, folder) {
  const fail = async (message) => ({ ok: false, message, state: await state() });
  if (typeof vault !== "string" || typeof folder !== "string") return fail("Choose a vault and write a folder.");
  const known = await kvGet(CACHE);
  if (!known) return fail("The extension has not talked to Shale yet.");
  const got = await askHost({ version: VERSION, type: "set_target", vault, folder, rev: known.rev });
  if (got.error) return fail(got.error);
  if (got.reply.ok !== true) return fail("Shale did not take the request: " + (got.reply.error || "no reason given") + ".");
  const cache = (await kvGet(CACHE)) || known;
  const chosen = (cache.vaults || []).find((v) => v.id === vault);
  await kvSet(CACHE, { ...cache, requested: { vault: chosen ? chosen.name : vault, folder } });
  return { ok: true, state: await state() };
}

/** CLIP-052: the page asks for the permission from the click before it sends "all"; without the permission the
 *  mode stays "readable". */
async function setMode(mode) {
  const wanted = mode === "all" && (await api.permissions.contains({ origins: ["<all_urls>"] })) ? "all" : "readable";
  await kvSet(MODE, wanted);
  return { ok: wanted === mode, state: await state() };
}

/** A message to the native host; its reply teaches the cache (CLIP-059). `{reply}`, or `{error}` in words. */
async function askHost(message) {
  let reply;
  try {
    reply = await api.runtime.sendNativeMessage(HOST, message);
  } catch (e) {
    return { error: hostError(e) };
  }
  try {
    await learn(reply, message.type === "hello");
  } catch (e) {
    // the cache is only a convenience: a store that does not work must not stop a save
  }
  return { reply: reply || {} };
}

// ---------------------------------------------------------------------------------------- a save

/** The words of an error that Firefox reports for an injected function: an Error, a string or a plain object. */
function errorText(error) {
  const text = typeof error === "string" ? error : error && typeof error.message === "string" ? error.message : "";
  return text.replace(/\.$/, "") || "no reason given";
}

/** Save the page or the selection of a tab (CLIP-018): the whole path from the click to the reply. */
async function clipTab(tabId, scope, action) {
  let page;
  try {
    // the page is read only now, after the click, by a script injected for this one save (CLIP-017); the article of a
    // page is found by the vendored Readability (CLIP-079), which is injected with it only when it is wanted
    const content = scope === "page" && (await state()).content === "article" ? "article" : "page";
    await api.scripting.executeScript({ target: { tabId }, files: content === "article" ? ["vendor/Readability.js", "capture.js"] : ["capture.js"] });
    // The injected function answers `{page}` or `{failure}` itself: Chromium gives an injected function that throws no
    // reason (the result is just empty), and Firefox gives `{frameId, error}` and no `result` (#856, CLIP-023).
    const [injected] = await api.scripting.executeScript({
      target: { tabId },
      func: async (s, c) => {
        try {
          return { page: await globalThis.shaleCapture(s, c) };
        } catch (e) {
          return { failure: String((e && e.message) || e) };
        }
      },
      args: [scope, content],
    });
    if (injected && injected.error !== undefined) return failed("The page could not be read: " + errorText(injected.error) + ".");
    const got = injected && injected.result;
    if (got && typeof got.failure === "string") return failed("The page could not be read: " + errorText(got.failure) + ".");
    page = got && got.page;
  } catch (e) {
    return failed("The browser does not let the extension read this page (" + String((e && e.message) || e) + ").");
  }
  if (!page) return failed("The page gave nothing to save.");
  if (!page.selected) return failed("Nothing is selected on the page.");

  // CLIP-054: the mode and the permission are looked at on every save; without the permission (the person can
  // take it back) only the readable images are taken
  const images = page.images.slice();
  let total = page.bytes || 0;
  if (page.pending.length > 0 && (await state()).effective === "all") {
    for (const got of await fetchImages(page.pending)) {
      if (total + got.size > MAX_CLIP_IMAGES) continue;
      total += got.size;
      images.push({ src: got.src, mime: got.mime, data: got.data });
    }
  }

  const clip = { version: VERSION, action, scope, url: page.url, title: page.title, html: page.html, skipped: page.skipped, images };
  let json = JSON.stringify(clip);
  if (new TextEncoder().encode(json).length >= MAX_MESSAGE) {
    // too big for native messaging: the pictures stay links
    clip.images = [];
    json = JSON.stringify(clip);
    if (new TextEncoder().encode(json).length >= MAX_MESSAGE) return failed("The page is too large to send to Shale.");
  }

  const got = await askHost(clip);
  if (got.error) return failed(got.error);
  const reply = got.reply;
  if (reply.ok !== true) {
    const why = reply.error ? reply.error : "no reason given";
    return failed("Shale did not take the clip: " + why + ".");
  }
  if (scope === "selection") return ok("Selection saved.");
  // CLIP-078: what was taken is said, and a page without an article is told
  if (page.mode === "article") return ok("Article saved.");
  if (page.mode === "fallback") return ok("Page saved. No article was found on it, so the whole page was taken.");
  return ok("Page saved.");
}

// ---------------------------------------------------------------------------------------- images

/** CLIP-042: fetch the addresses the walk named, with the all-sites permission. A new request that carries the
 *  user's cookies; only the addresses of `urls` are ever asked for. */
async function fetchImages(urls) {
  const out = [];
  for (let i = 0; i < urls.length; i += 6) {
    const got = await Promise.all(urls.slice(i, i + 6).map(fetchImage));
    for (const one of got) if (one) out.push(one);
  }
  return out;
}

async function fetchImage(src) {
  try {
    const response = await fetch(src, { credentials: "include", signal: AbortSignal.timeout(10000) });
    if (!response.ok) return null;
    const mime = (response.headers.get("content-type") || "").split(";")[0].trim().toLowerCase();
    if (!mime.startsWith("image/") || mime.startsWith("image/svg")) return null;
    const bytes = new Uint8Array(await response.arrayBuffer());
    if (bytes.length > MAX_IMAGE) return null;
    let binary = "";
    for (let i = 0; i < bytes.length; i += 0x8000) binary += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
    return { src, mime, data: btoa(binary), size: bytes.length };
  } catch (e) {
    return null;
  }
}
