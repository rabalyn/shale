// The extension's background script (a service worker in Chromium, an event page in Firefox; the same file).
// It owns the four entries (CLIP-018, CLIP-019), runs a save (inject the capture script for that one click,
// fetch images when the person allowed it, send the clip to the native host) and shows the result in the
// browser (CLIP-023). Shale owns everything else: the extension stores no setting of its own here.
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
  // only our own popup may start a save (a content script's sender has the page's address)
  if (sender.id !== api.runtime.id || !String(sender.url).startsWith(api.runtime.getURL("popup.html"))) return false;
  if (!message || message.type !== "clip") return false;
  const entry = ENTRIES.find((e) => e.id === message.entry);
  if (!entry || !Number.isInteger(message.tabId)) return false;
  clipTab(message.tabId, entry.scope, entry.action).then((result) => {
    show(message.tabId, result);
    reply(result);
  });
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
    return "Shale's browser integration does not list this extension. In Shale, open Settings → Import and update it.";
  }
  if (/not found|no such native application/i.test(text)) {
    return "Shale's browser integration is not installed. In Shale, open Settings → Import and tick this browser.";
  }
  return "Shale's browser integration did not answer: " + text;
}

// ---------------------------------------------------------------------------------------- a save

/** Save the page or the selection of a tab (CLIP-018): the whole path from the click to the reply. */
async function clipTab(tabId, scope, action) {
  let page;
  try {
    // the page is read only now, after the click, by a script injected for this one save (CLIP-017)
    await api.scripting.executeScript({ target: { tabId }, files: ["capture.js"] });
    const [injected] = await api.scripting.executeScript({ target: { tabId }, func: (s) => globalThis.shaleCapture(s), args: [scope] });
    page = injected && injected.result;
  } catch (e) {
    return failed("The browser does not let the extension read this page (" + String((e && e.message) || e) + ").");
  }
  if (!page) return failed("The page gave nothing to save.");
  if (!page.selected) return failed("Nothing is selected on the page.");

  // CLIP-054: the permission is looked at on every save; without it only the readable images are taken
  const images = page.images.slice();
  let total = page.bytes || 0;
  if (page.pending.length > 0 && (await api.permissions.contains({ origins: ["<all_urls>"] }))) {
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

  let reply;
  try {
    reply = await api.runtime.sendNativeMessage(HOST, clip);
  } catch (e) {
    return failed(hostError(e));
  }
  if (!reply || reply.ok !== true) {
    const why = reply && reply.error ? reply.error : "no reason given";
    return failed("Shale did not take the clip: " + why + ".");
  }
  return ok(scope === "selection" ? "Selection saved." : "Page saved.");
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
