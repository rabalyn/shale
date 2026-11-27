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

async function main() {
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
