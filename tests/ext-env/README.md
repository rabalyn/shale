# Web clipper extension test environment

Tests of the browser extension in `extension/` (CLIP-016 to CLIP-031, ADR-0036): the real Chromium of a pinned
Playwright image loads the extension (and, for the tests of `test/browsers.test.mjs`, a pinned release Firefox with geckodriver, CLIP-076), two web servers on the loopback serve seeded test pages (`pages/`, two origins so that
cross-origin cases exist), and a stand-in for `shale --native-host` (`host-stub.mjs`) records what the extension sends. The real host
is tested by Rust (`src/clip/host_tests.rs`, `tests/native_host.rs`); the stand-in has the same wire format, so the extension is tried end to
end without Shale.

## Run

```sh
tests/ext-env/ext-env.sh setup   # once: the only step that needs the network
tests/ext-env/ext-env.sh test    # lint, then the Playwright tests; no network
tests/ext-env/ext-env.sh lint    # only the lint
tests/ext-env/ext-env.sh test images.test.mjs   # one file; any other argument is a test name filter
tests/ext-env/ext-env.sh status | reset
```

`scripts/land.sh` runs the suite (`extension_env` of `.forgejo/scripts/env-tests.sh`) whenever a file in `extension/` or `tests/ext-env/`
changes. Needs `podman` (or Docker with `SHALE_EXT_ENV_ENGINE=docker`); no compose, nothing runs between two commands: every
command is one container that is removed when it ends, with no fixed name or port, so no lock (`tests/env-lock.sh`) is needed.

## What is fetched, once (`setup`)

| What | Pinned by |
|---|---|
| the image `mcr.microsoft.com/playwright:v1.65.1-noble` (Ubuntu 24.04, Node 26, Chromium, Firefox and WebKit builds of Playwright 1.65.1, 2.6 GB) | its digest, `sha256:766137e2d9caad4744187e53cdc89320ba6f2eb57cff097374020944b44dd0a9` (the manifest list: amd64 and arm64), in `ext-env.sh` |
| the npm package `playwright-core@1.65.1` (no dependencies of its own), `npm ci --ignore-scripts` into `tests/ext-env/node_modules` | the exact version in `package.json` and the integrity hash in `package-lock.json` |

## The Firefox run (CLIP-076)

`setup` also runs `fetch-firefox.mjs` in the image: it downloads the release Firefox ESR and geckodriver named in `firefox-pins.json` (per architecture, with their SHA-256, checked before anything is unpacked; the `.tar.xz` is unpacked with the image's python3, which has no `xz` binary) into `tests/ext-env/firefox/` (not committed). `firefox.mjs` starts geckodriver on 127.0.0.1, creates a headless session, installs the extension as a temporary add-on (`/moz/addon/install`, the call behind Selenium's `installAddon(temporary=true)`; the manifest copy carries the page origin as `host_permissions`, as for Chromium) and talks plain WebDriver JSON with `fetch`. Why this and not `web-ext run` (hundreds of npm packages, a developer tool) or Selenium (a package for JSON over HTTP), and not Playwright's Firefox (a patched build that cannot load extensions): the suite keeps one npm dependency. WebDriver may not navigate to `moz-extension:` addresses, so the tests use the settings tab that the install opens (CLIP-050) and open the popup through `tabs.create`; the extension's API (`browser.scripting`, `browser.tabs`) is called from that page. `SHALE_EXT_BROWSERS=chromium ext-env.sh test` skips Firefox; the default is both. The tests that run in both browsers are in `test/browsers.test.mjs` on the page `pages/elements.html` (custom elements defined by a page script, open and closed shadow roots, a cross-origin iframe, a picture). The Firefox run is part of `extension_env`, not of the tag CI's default list.

That is the whole list of the Chromium run: no bundler, no test runner package (the tests use `node --test`), no other npm package. `node_modules` is not committed.
A new Playwright version is a new image digest and a new package version together: the browsers of the image are the ones that version drives.
After `setup`, `test` and `lint` run with `--network none`.

## How the extension is loaded

The toolbar button and the browser's context menu cannot be clicked from Playwright, and a click is what gives an extension a tab
(`activeTab`). So `lib.mjs` starts Chromium (new headless, `--load-extension`) with a **copy** of the manifest that adds `host_permissions`:
the page's own origin for "no all-sites permission" (CLIP-041), `<all_urls>` for "all sites" (CLIP-042). Nothing else of the extension is
changed (with `images: "all"` the mode of the extension is "all images" too). The tab that the install opens (CLIP-050) is `ext.firstTab` and stays open; the `hello` that the settings page and the popup send
(CLIP-060) is not counted by `ext.received()` (clips and `set_target` only), `ext.hellos()` lists them, and `ext.installHost()` installs the stand-in host later in a test.
The stand-in host answers every message with `reply.json` when that file is there (`ext.setReply`). A save is then pressed in the popup page opened in a tab of its own (`popup.html?tab=<id>`), or through the handler of the menu
(`handleMenuClick`), or the walker is run through the same injection a save uses (`ext.capture`). The native-messaging manifest of the
stand-in sits in the profile folder of the browser, for the extension's fixed ID (so the test also proves the `key` in the manifest gives that ID).

What this does not check, and is tested by hand: the browser's own permission prompt for "all sites" (a test grants it through the manifest copy, or stubs `permissions.request` to deny, CLIP-052) and the revoking of it in the browser (CLIP-054 starts a browser that never had it), Firefox's own context menu and `menus.onShown` (CLIP-021), the browser's own context menu
(CLIP-019, CLIP-022), the toolbar button, and the real store listings.

## The test pages (`pages/`)

`article.html` (every allowlisted element, hostile attributes, every way to hide text, `script`, `svg`, `canvas`), `forms.html`
(password, PIN, OTP, textarea, contenteditable, select, datalist, button), `dynamic.html` (text built by script, open and closed shadow
roots), `frames.html` (an iframe of the second origin), `images.html` (a picture of every kind: same-origin, CORS, no CORS, behind a
cookie, 11 MB, `data:`, `blob:`, hidden, never loaded, and a CSS background), `video.html`, `plain.html`, and for #858
`guide.html` (a game guide: header menu, breadcrumbs, a banner, the article with an info box, small icons, a closed `<details>` and a FAQ accordion, an author box, link cards and a
footer), `folds.html` (every kind of fold and of hidden element that is no fold), `boxes.html` (every kind of info box and the look-alikes that are none) and `no-article.html`
(a page Readability finds no article in). `launch({content})` and `launchFirefox({content})` set what a page save takes (CLIP-078): the tests choose the whole page unless they are
about the article (`content: "default"` keeps the extension's own default, the article); `capture(page, scope, content)` runs the walker as a save does, with Readability for an article.
The lint also checks `extension/vendor/Readability.js` against the SHA-256 in `extension/vendor/readability.json` (CLIP-079).
The servers record every request (`dest`, cookie), so a test can say that a picture was **not** asked for.
