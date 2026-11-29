// The toolbar popup (CLIP-018, CLIP-020): the four entries, the selection ones greyed while the page has no
// selection, and the result of a save in words (CLIP-023).
"use strict";

const api = globalThis.browser ?? globalThis.chrome;
const buttons = [...document.querySelectorAll("button[id]")];
const result = document.getElementById("result");

/** The tab to save: the active tab of this window. `?tab=<id>` names another one; the test environment opens
 *  this page in a tab of its own and cannot click the toolbar button. */
async function targetTab() {
  const named = Number(new URLSearchParams(location.search).get("tab"));
  if (Number.isInteger(named) && named > 0) return named;
  const [tab] = await api.tabs.query({ active: true, currentWindow: true });
  return tab && tab.id;
}

function say(text, good) {
  result.textContent = text;
  result.className = good ? "ok" : "bad";
}

/** CLIP-020: is something selected on the page? Opening the popup is the click that grants the active tab, so
 *  this asks the page one yes-or-no question and reads nothing of it. */
async function hasSelection(tabId) {
  try {
    const [r] = await api.scripting.executeScript({
      target: { tabId },
      func: () => {
        const s = getSelection();
        return !!s && s.rangeCount > 0 && !s.isCollapsed;
      },
    });
    return !!(r && r.result);
  } catch (e) {
    return false;
  }
}

/** CLIP-059, CLIP-060: where a save goes and whether "Save to vault" opens the Import dialog, as Shale last said. */
function showTarget(cache) {
  const target = document.getElementById("target");
  const note = document.getElementById("dialog-note");
  if (!cache || !cache.target) {
    target.textContent = cache ? "Shale has no vault yet." : "Not connected to Shale yet.";
    note.textContent = "";
    return;
  }
  const t = cache.target;
  target.textContent = `Saves to ${t.vault}${t.missing ? " (missing)" : ""}, folder ${t.folder}.`;
  note.textContent = cache.show_import_dialog ? "Save to vault opens the Import dialog in Shale." : "Save to vault writes the note at once.";
}

/** CLIP-055: the settings page, from here. */
document.getElementById("settings-link").addEventListener("click", (event) => {
  event.preventDefault();
  api.runtime.openOptionsPage();
  window.close();
});

/** The cache first, then a `hello` that may replace it (CLIP-060); a Shale that does not answer changes nothing
 *  here, the settings page says why. */
async function showShale() {
  showTarget((await api.runtime.sendMessage({ type: "state" })).cache);
  const r = await api.runtime.sendMessage({ type: "hello" });
  showTarget(r.state.cache);
}

/** CLIP-078: what a page save takes, the article (the default) or the whole page; kept in the browser. */
async function showContent() {
  const content = (await api.runtime.sendMessage({ type: "state" })).content;
  document.getElementById("content-article").checked = content !== "page";
  document.getElementById("content-page").checked = content === "page";
  for (const radio of document.querySelectorAll('input[name="content"]')) {
    radio.addEventListener("change", () => api.runtime.sendMessage({ type: "set_content", content: radio.value }));
  }
}

async function main() {
  showShale().catch(() => {});
  showContent().catch(() => {});
  const tabId = await targetTab();
  if (!tabId) return say("There is no page to save.", false);
  const selected = await hasSelection(tabId);
  for (const b of buttons) b.disabled = b.id.endsWith("-selection") && !selected;

  for (const b of buttons) {
    b.addEventListener("click", async () => {
      for (const other of buttons) other.disabled = true;
      say("Saving…", true);
      let r;
      try {
        r = await api.runtime.sendMessage({ type: "clip", entry: b.id, tabId });
      } catch (e) {
        r = { ok: false, message: String((e && e.message) || e) };
      }
      say(r.message, r.ok);
      for (const other of buttons) other.disabled = other.id.endsWith("-selection") && !selected;
    });
  }
}

main();
