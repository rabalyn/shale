# XWiki test environment

A throwaway **XWiki Standard 18.4.8 with its default flavor** (the version and the flavor of the office's XWiki, DEV-100, OPEN-024, #1172)
with PostgreSQL 17, run with podman-compose, to test Shale's XWiki export (#869, `docs/xwiki-evaluation.md`) against a real server and
to try it by hand. It has the same macros as the office wiki: `office-macros.txt` lists their ids (read from the office's
`XWiki.XWikiSyntaxMacrosList` on 2026-12-11; `figure` is not installed there, `children` is), and the env test fails on any difference.
No extension beyond the flavor is installed. It listens on `127.0.0.1:18190` only, nothing leaves this computer, and all its pages are made up.

The image `xwiki:18.4.8-postgres-tomcat` is the version the office's XWiki runs (the owner's answer of 2026-12-02;
the tag exists at Docker Hub, checked the same day). Move the pin in `compose.yaml` and in `xwiki-env.sh` (`IMAGE`)
when the office upgrades (#864).

Needs `podman-compose` (or `docker compose`), `curl` and `sed`.

**The first `up` is slow** (an estimate, to be measured on the first build turn): it pulls the images (about 1.5 GB), XWiki builds its
database (2 to 5 minutes) and then installs the flavor, which downloads a few hundred extensions from `nexus.xwiki.org` and
`extensions.xwiki.org` (10 to 30 minutes, a few hundred MB, the limit is `SHALE_XWIKI_ENV_FLAVOR_WAIT`, 3600 seconds). `up` then stops the
containers once and copies the two volumes into a **snapshot** (`~/.cache/shale-xwiki-env/<image>--flavor-<version>/`: `data.tar`,
`db.tar` and `extensions.txt`, 1 to 2 GB), and starts them again. After a `reset` the next `up` restores the snapshot, with no download
(a few minutes); a plain `down` and `up` keeps the volumes and takes about 1 minute. `forget` deletes the snapshot,
`SHALE_XWIKI_ENV_CACHE` moves it, `SHALE_XWIKI_ENV_NO_SNAPSHOT=1` neither reads nor writes one.

**How the flavor is installed** (no click in the Distribution Wizard): `up` writes `.work/xwiki.properties` (the image's own file plus
`distribution.job.interactive=false` and `distribution.defaultUI=org.xwiki.platform:xwiki-platform-distribution-flavor-mainwiki/18.4.8`) and
mounts it like `xwiki.cfg`; XWiki then installs that flavor by itself when it first starts. The flavor is pinned to the version of the image.
`.work/installed-extensions.txt` lists what is installed (`id@version`); `up` compares it with the list stored in the snapshot and fails on drift.

**It is heavy**: XWiki's JVM (heap 1.5 GB), its embedded Solr and PostgreSQL together take about 2 GB of
memory (a little more while the flavor installs). Never run it beside a full `cargo test` or a clippy build on a small machine, and never two copies of it.

## Start and stop

```sh
tests/xwiki-env/xwiki-env.sh up       # write .work/xwiki.cfg, start, wait for /rest/, seed the pages
tests/xwiki-env/xwiki-env.sh status
tests/xwiki-env/xwiki-env.sh down     # stop (the data stays in the volumes)
tests/xwiki-env/xwiki-env.sh reset    # stop and delete the data and .work/; the next `up` restores the snapshot (the flavor, offline)
tests/xwiki-env/xwiki-env.sh forget   # delete the snapshot too
cargo test -- --ignored xwiki_env --test-threads=1
```

`SHALE_XWIKI_ENV_COMPOSE="docker compose"` selects Docker. `SHALE_XWIKI_ENV_WAIT` (seconds, default 600) is how
long `up` waits for XWiki's own start-up; `SHALE_ENV_UP_TIMEOUT` (default 180) limits the start of the containers
(DEV-095).

**Two checkouts take turns.** `up`, `down` and `reset`, `.forgejo/scripts/env-tests.sh run` and the ignored
`cargo test` suite take the machine-wide lock of the podman stacks
(`${XDG_RUNTIME_DIR:-/tmp}/shale-env-stacks-<user>.lock`, DEV-034); a second checkout waits for the first.

## The account

User `superadmin`, password `shale-xwiki-env-admin-1`: a test account of a throw-away server that listens on
`127.0.0.1` only. XWiki's built-in administrator is switched on by one line of `xwiki.cfg`
(`xwiki.superadminpassword`), which `up` writes into `.work/xwiki.cfg` (the image's own file plus that line, ignored
by git). The image copies a `xwiki.cfg` that it finds in its data folder over the stock one at every start, so the
file is bind-mounted there. HTTP Basic over plain `http` works because the server is on this computer (the
HTTP client of Shale allows `http://` for localhost only, SEC-001).

A second made-up account, `colleague` (password `shale-xwiki-env-colleague-1`), may edit like `shale`: the browser check below opens and edits a pushed
page as a person who did not push it. `up` makes it also on a server that was seeded before it existed. Both are throw-away test accounts of a server on
`127.0.0.1`.

## The browser check of the pushed pages (XWIKI-170)

`browser.sh` runs a real Chromium (Playwright, driven by `browser/editor-check.mjs`) against the stack: it logs in as `colleague` and as `shale`, views each page
Shale pushed, opens XWiki's editor and presses "Done" with nothing typed, and says the version of the page before, after the view and after the editor, whether
the text is the same, and the macro errors of the view. The test `xwiki_env_tests::editor` pushes the notes of `crates/shale-addon-xwiki/tests/golden/` (every
feature, the media note, the page options, the five layouts) and fails if any of that makes a version or changes the text (#1410, #1411).

It reuses the pinned image and the one npm package of `tests/ext-env/`, so run `tests/ext-env/ext-env.sh setup` once (the only step with the network;
`.forgejo/scripts/env-tests.sh run` does it for the `xwiki_env` suite). `tests/xwiki-env/browser.sh status` says whether it is set up (exit 3 and the words
when not); the test fails with the same hint. The container shares the computer's network (`--network host`) to reach `127.0.0.1:18190`, sees only the package
and the script, read-only. `SHALE_EXT_ENV_ENGINE=docker` selects Docker. Each page takes about half a minute, so the test runs for a few minutes.

## What is in it

The space `ShaleEnvSeed`: a home page (`ShaleEnvSeed.WebHome`) with one attachment (`seed-note.txt`), and the
nested pages `ShaleEnvSeed.Handbook` and `ShaleEnvSeed.Handbook.Printers` (XWiki 2.1 syntax, a link between
them). The tests of the export make their own spaces and leave the seed alone.

## Which requests did the add-on send? The recording proxy

A test that says "the add-on never did X" (EXT-142, #1196: never a `DELETE` of a page) cannot prove it by what the server holds afterwards alone.
`Rig::record()` (`src/xwiki_env_tests.rs`) points the sink at a **recording TCP proxy** that runs inside the test process
(`src/xwiki_env_tests/recorder.rs`): it listens on a free `127.0.0.1` port the system hands out, forwards every byte to the XWiki on
`127.0.0.1:18190` and keeps the request lines it forwards (`Recorder::requests()` gives method and target). It was chosen over reading Tomcat's
access log from the container because the image does not switch that log on (it would need another mounted `server.xml`), the log needs
`podman exec` and the project name, and its format depends on the image; the proxy needs nothing from the container, takes no fixed port and
works the same under podman and Docker, on Linux, macOS and Windows. It adds nothing to `compose.yaml`. Its own tests run without the stack
(`cargo test xwiki_env_tests::recorder`). Use it in a test as `let recorded = rig.record();` before the first push and keep `recorded` alive
until the last one.

## Signing in like a browser

The cookie-login tests of the export (`xwiki_env_tests/cookie.rs`, XWIKI-047 to XWIKI-052) get a session cookie the way a
browser does: they post XWiki's own login form (`/bin/loginsubmit/XWiki/XWikiLogin` with `j_username`, `j_password`,
`j_rememberme`) as the account `shale` and use the `Set-Cookie` answers as the pasted cookie. To try it by hand, sign in at
`http://127.0.0.1:18190/` in a browser, copy `JSESSIONID` from its developer tools, and put it into Settings → Publishing →
"Browser session cookie".
