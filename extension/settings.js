// The settings page (CLIP-050 to CLIP-055, CLIP-059 to CLIP-065): shows whether Shale answers, the clip target as
// Shale last said it, and the image mode. It holds no value of its own: everything comes from the background
// script, which keeps the cache of Shale's replies and the image mode.
"use strict";

const api = globalThis.browser ?? globalThis.chrome;
const $ = (id) => document.getElementById(id);

/** A message to the background script. */
const send = (message) => api.runtime.sendMessage(message);

function say(id, text) {
  $(id).textContent = text;
}

/** CLIP-053, CLIP-061: "Shale connected", or the words for what is wrong; "not connected yet" while the
 *  extension has never heard from Shale. */
function showStatus(connected, message, cache) {
  const status = $("status");
  status.className = connected ? "ok" : "bad";
  if (connected) status.textContent = "Shale connected";
  else status.textContent = (cache ? "" : "Not connected yet. ") + message;
}

/** CLIP-059, CLIP-064: the target is what the cache says; a request that waits is shown beside it. */
function showTarget(cache) {
  const select = $("vault");
  const folder = $("folder");
  const apply = $("apply");
  const requested = $("requested");
  select.replaceChildren();
  if (!cache) {
    say("target", "Not connected yet. No vault is chosen.");
    requested.hidden = true;
    select.disabled = folder.disabled = apply.disabled = true;
    return;
  }
  const target = cache.target;
  if (!target) {
    say("target", "Shale has no vault yet. Open a vault in Shale.");
  } else {
    say("target", `Clips go to ${target.vault}${target.missing ? " (missing: Shale does not know this vault any more)" : ""}, folder ${target.folder}.`);
  }
  const vaults = cache.vaults.slice();
  if (target && !vaults.some((v) => v.id === target.vault_id)) vaults.unshift({ id: target.vault_id, name: target.vault + (target.missing ? " (missing)" : "") });
  for (const v of vaults) {
    const option = document.createElement("option");
    option.value = v.id;
    option.textContent = v.name;
    select.append(option);
  }
  if (target) select.value = target.vault_id;
  if (document.activeElement !== folder) folder.value = target ? target.folder : "";
  select.disabled = folder.disabled = apply.disabled = vaults.length === 0;
  if (cache.requested) {
    requested.hidden = false;
    requested.textContent = `Requested: ${cache.requested.vault}, folder ${cache.requested.folder}. Shale applies it when it runs.`;
  } else {
    requested.hidden = true;
  }
}

/** CLIP-052, CLIP-054: the stored mode, and a word when it cannot be used now. */
function showMode(s) {
  $("mode-readable").checked = s.mode === "readable";
  $("mode-all").checked = s.mode === "all";
  say("mode-message", s.mode === "all" && !s.permitted ? "The permission for all websites is gone, so saves use readable images only. Choose \"All images\" again to give it back." : "");
}

/** CLIP-078: the stored choice of what a page save takes. */
function showContent(s) {
  $("content-article").checked = s.content !== "page";
  $("content-page").checked = s.content === "page";
}

function render(s) {
  showTarget(s.cache);
  showMode(s);
  showContent(s);
}

for (const radio of document.querySelectorAll('input[name="content"]')) {
  radio.addEventListener("change", async () => render((await send({ type: "set_content", content: radio.value })).state));
}

/** CLIP-060: ask Shale, show what it says. */
async function check() {
  say("status", "Checking for Shale…");
  const r = await send({ type: "hello" });
  render(r.state);
  showStatus(r.ok, r.message, r.state.cache);
}

$("recheck").addEventListener("click", check);

$("apply").addEventListener("click", async () => {
  say("target-message", "");
  const r = await send({ type: "set_target", vault: $("vault").value, folder: $("folder").value });
  render(r.state);
  say("target-message", r.ok ? "" : r.message);
});

/** CLIP-052: "All images" asks for the permission from this click, the one a browser accepts it from; denied, the
 *  mode stays on "readable images only". */
for (const radio of document.querySelectorAll('input[name="mode"]')) {
  radio.addEventListener("click", async () => {
    const mode = radio.value;
    let granted = true;
    if (mode === "all") {
      try {
        granted = await api.permissions.request({ origins: ["<all_urls>"] });
      } catch (e) {
        granted = false;
      }
    }
    const r = await send({ type: "set_mode", mode: granted ? mode : "readable" });
    render(r.state);
    say("mode-message", granted ? $("mode-message").textContent : "The permission was not given, so the mode stays on readable images only.");
  });
}

async function main() {
  // what is known comes first, then the answer of Shale
  render(await send({ type: "state" }));
  await check();
}

main();
