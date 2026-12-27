# UI test environment (DEV-084 to DEV-087, #884)

Runs the host-built `shale` binary in a container that can reach **nothing but our test stacks** and
starts with an **empty profile** every time. For the runner of the UI tests (`scripts/ui-tests.sh`, DEV-088 to DEV-093, #885, [`tests/ui/`](../ui/README.md)) and for anything that
must not see the owner's accounts. Linux with podman only.

```
tests/ui-env/ui-env.sh net up                 # the internal network shale-ui-net
tests/caldav-env/caldav-env.sh up             # a stack, as usual
tests/ui-env/ui-env.sh run --stacks caldav --vault ./my-vault --out ./shots -- --screenshot /out/a.png --vault /vault
tests/ui-env/ui-env.sh check                  # proves the fence (see below)
tests/ui-env/ui-env.sh down                   # network and helper containers gone; stacks keep running
```

## The fence

`shale-ui-net` is made with `podman network create --internal`: the containers on it have a route to the
other containers of the network and to nothing else (no default route, no masquerading, no address of
the host on the subnet). Its subnet is `198.51.100.0/24` (TEST-NET-2, RFC 5737: addresses nobody on the internet has), because Shale loads
the pictures of posts from public addresses only (SEC-050) and podman's default subnet is private; a network of an older version is made
again when nothing is on it, else `net up` says to run `net down`. The program's container is on this network only, with the root file system
read-only, no capabilities, no proxy variables, and no published port. It runs as the host user (`--userns=keep-id`, the profile folder is made over to it): a root user without capabilities cannot write its own id maps, which the confinement of every program Shale starts (git, pandoc) needs (DEV-108). A wrong URL in a scenario fails
with "no route" / "name not known" instead of reaching a real host.

**What the fence cannot show:** how Shale treats a server in the local network. Every stack has an address that counts as public there (the test
`dev_084_the_range_of_the_ui_test_network_counts_as_public` in `src/netguard.rs` keeps it so), so the refusal of private addresses (SEC-050), the rules for a
redirect into the local network and the hint of macOS about access to the local network never appear. Those stay with the unit tests (`src/netguard.rs`,
`src/http_redirect.rs`, `src/http_curl.rs`).

`check` proves it from a container on the network: a stand-in stack container (`probe`) is reached by
name; `1.1.1.1:443` and `8.8.8.8:53` are not; `example.com` does not resolve; there is no default route;
the host has no address in the subnet; no session variable (D-Bus, Wayland, X, ssh-agent) and no session
socket of the host is visible; the profile is empty; HOME is not the host user's. It exits 1 and prints
`FAIL: ...` for what does not hold. (The app-level host allowlist is a separate, later piece.)

## Host names of the stacks

`ui-env.sh attach <stack>` (or `run --stacks "mail caldav"`) connects the running stack's container with
`podman network connect --alias`; no compose file is changed. The ports are the ones **inside** the
stack, not the ones published on `127.0.0.1`.

| Stack | Host name | Ports |
|-------|-----------|-------|
| `mail` | `dovecot` | `31993` IMAPS, `31143` IMAP + STARTTLS, `31465` SMTP over TLS, `31587` STARTTLS |
| `mail` | `mailpit` | `8025` web and API |
| `mail` | `oauth` | `18080` (the pretend provider's issuer is the address it is asked at, and Dovecot asks it at `http://localhost:18080`: use `localhost:18080` inside the fence, see below; there is no browser, a token is seeded, `tests/ui/README.md`) |
| `caldav` | `radicale` | `5232` HTTPS |
| `forgejo` | `forgejo` | `3000` HTTP, `3443` HTTPS (a TLS front with the stack's own CA, DEV-170), `2222` SSH (its `ROOT_URL` is `http://127.0.0.1:13000/`, so clone links it prints point there; the plain port is also forwarded as `127.0.0.1:13000`, see below, so the address of an item is the account's own, FRG-212) |
| `paperless` | `paperless` | `8000` HTTP (published on the host as `127.0.0.1:18100`; forwarded as `localhost:18100`, see below) |
| `zammad` | `zammad` (the container `zammad-nginx`) | `8080` HTTP (host `127.0.0.1:18095`; forwarded as `localhost:18095`) |
| `xwiki` | `xwiki` | `8080` HTTP (host `127.0.0.1:18190`; forwarded as `localhost:18190`) |
| `matrix` | `matrix.shale.test` (the container `synapse`) | `18448` HTTPS (the same port on the host), `18480` the pretend sign-in provider, plain HTTP for the browser only |
| `feeds` | `social.shale.test` (Mastodon), `bsky.shale.test` (Bluesky), `plc.directory` and `video.bsky.app` (all the container `front`) | `443` HTTPS (host `127.0.0.1:19443`) |

`paperless`, `zammad` and `xwiki` speak plain HTTP and have no certificate, so nothing is mounted at `/certs/<stack>/` for them; their
host name works for a tool that takes `http://` for any host. Shale's clients take plain `http://` for `localhost` only, so the fence forwards (as for the mail
stack) the port the stack has on the host to the stack's own port: a recipe and a scenario use `http://localhost:18100` (Paperless),
`http://localhost:18095` (Zammad) and `http://localhost:18190` (XWiki) in the fence as outside it. (The names, ports and projects of these three are those of
their compose files and scripts, which `tests/ui_env_script.rs` compares; **they were not tried in podman yet**, DEV-222.) `ui-env.sh stacks` prints the known names.

`matrix` (DEV-177, **not tried in podman yet**) also mounts two files of the stack, read-only: its pretend browser as `/usr/local/bin/xdg-open`, because
Shale signs in to Matrix through the browser and the fence has none, and its CA over the system's bundle (`/etc/ssl/certs/ca-certificates.crt`), because the
helper of the Matrix add-on gets no `SSL_CERT_FILE`. In such a run the system's bundle trusts this one CA and nothing else (`stack_files` in `ui-env.sh`).

`feeds` (DEV-179, **not tried in podman yet**): two of its names, `plc.directory` and `video.bsky.app`, are real hosts that are fixed in Shale's code. On this
network they lead to the stack's stand-in and cannot lead anywhere else. Its CA is at `/certs/feeds/ca.crt`: set `SSL_CERT_FILE` to it. The accounts and
secrets come from the stack's `out/` folder (`tests/feeds-env/README.md`).

The TLS certificates of `mail`, `caldav`, `forgejo`, `matrix` and `feeds` have these names in their subject alternative names, next to
`localhost` and `127.0.0.1` (a certificate made before is made again by `setup-certs.sh`). The CA file of
each stack with one is mounted read-only at `/certs/<stack>/ca.crt`.

**`localhost:18080` in the fence (DEV-114, #956).** `run --stacks mail` also starts `socat` inside the container, which
carries the container's own `127.0.0.1:18080` to `oauth:18080` (nothing else, nothing outside the internal network). Why: the
provider writes the address it was asked at into every token as the issuer and Dovecot, in the stack, asks it at
`http://localhost:18080`, so a token fetched at `http://oauth:18080` is refused; and Shale takes plain `http://` for the Custom
provider on `localhost` only (`mail/oauth.rs::check_endpoint`), not for a name like `oauth`. A mail account of a scenario therefore
has the token address `http://localhost:18080/default/token`. The list of forwards per stack is `stack_forward` in `ui-env.sh`;
the image holds `socat` for it.

## The run and its profile

`run` mounts the binary read-only at `/usr/local/bin/shale`, adds `--vault DIR` at `/vault` and
`--out DIR` at `/out` (read-write), and runs `xvfb-run shale <arguments>` with Mesa's software rendering.
HOME, `XDG_{CONFIG,DATA,CACHE,STATE}_HOME`, `XDG_RUNTIME_DIR` and `TMPDIR` are in `/profile`, a `0700`
tmpfs made for the container and gone with it, so every run starts empty and leaves nothing on the host.
Nothing of the host's session is passed on: no D-Bus session or Secret Service, no Wayland or X display,
no ssh-agent. The home folder, a dot folder of it and system folders cannot be mounted (`--mount` and
`--vault` refuse them). `--env NAME=VALUE` adds a variable (for example `SHALE_FAKE_NOW`), `--shale FILE`
or `SHALE=FILE` picks the binary. `--config FILE` seeds the profile with a settings file (DEV-101): the file is mounted
read-only at `/seed/config.toml`, the container copies it to `$XDG_CONFIG_HOME/shale/config.toml` (mode `0600`) before the
program starts, and `SHALE_KEEP_CONFIG=1` tells the program (a `--keys` script run only) to read and write that file; without
`--config` a script run keeps no settings file. `--secrets FILE` seeds the pretend keyring of the profile (DEV-222): the file is mounted
read-only at `/seed/secrets`, and the container runs `/usr/local/bin/seed-secrets` on it (`tests/ui-env/seed-secrets`, in the image) before the program starts.
A line is `application|server|user|value` (the three attributes `src/secrets/secret_tool.rs` asks the keyring for; the value is the rest of the line; empty lines
and lines starting with `#` are skipped); the script calls the pretend `secret-tool store` with the value on its standard input, so it is on no command line, and a
bad line ends the run with exit code 2, naming its number and not its text. Only test credentials of the stacks belong in such a file.
`SHALE_UI_ENV_DRY_RUN=1` prints the engine command instead of running it.

For the memory harness (DEV-208, #1448) `run` also takes `--name shale-ui-run-mem-<token>` and `--label KEY=VALUE` (the container is found, proved and removed by them), `--stack-project STACK=PROJECT`
(attach the copy `shale-<stack>-mem-<name>` of a stack instead of its normal project; the normal project is refused) and `--stack-dir matrix=DIR` or `feeds=DIR` (the CA of that copy is in `DIR/certs/`), and
the verb `image-tag` prints the image's tag without building it. Without them everything is as before.

## The image

`Containerfile`: **Arch Linux** pinned by the digest of the image index (amd64: `docker.io/library/archlinux:base`),
plus Xvfb, Mesa (llvmpipe, lavapipe), the X, xkbcommon and ALSA libraries and two fonts (DejaVu, and WenQuanYi Micro Hei as the one small CJK font, so Chinese and Japanese text is drawn and not boxes, #944). Why Arch: the binary is
built on the developer's machine (CachyOS/Arch, glibc 2.44) and needs `GLIBC_2.44` (`cosh`, `sinh` of libm);
Fedora 44 and Debian/Ubuntu have an older glibc and the binary does not load there. The official Arch image
is amd64 only; for arm64 the base is the unofficial `docker.io/menci/archlinuxarm:base`, also pinned by
digest (**not tried on an arm64 machine yet**). `ui-env.sh` picks the base by `uname -m`. `check` runs `ldd` on
the binary inside the image and fails on a missing symbol version. The image is built on first use
(`ui-env.sh image`) and tagged by the hash of the `Containerfile` and the base. The build runs
`pacman -Syu` against the Arch mirrors, so the packages are upgraded at build time: the image is not
reproducible to the byte, and two builds weeks apart may carry another Mesa. Keep screenshots made here apart
from the guide's pictures (`docs/screenshots/regen.sh` does not use the container, DEV-007). The run itself
has no network.

### ffmpeg and fonts in the image (DEV-222, #1347)

Shale encodes the video of a recording by starting the system's `ffmpeg`, so the image has the Arch package `ffmpeg` (a recording in the fence needs nothing of the host
but the container engine; the image tag is made from the Containerfile, so this change builds the image once). The pictures of a fenced take match those of a take
on the host as far as the program draws the same fonts:

| Comes from | What |
|---|---|
| the binary (the same in both) | the fonts of egui (Ubuntu-Light, the monospace Hack, the emoji fonts) for the interface and the editor, Noto Emoji (`src/theme.rs`), Ubuntu Bold for bold text, the hand font Virgil, STIX Two Math for formulas, Liberation Serif (PDF and Typst export), Libertinus Serif (Typst) (`assets/fonts/`) |
| the system (the image's own) | only a font that something picks **by name**: the fonts of Settings and of a note's font choice, the font lists, and the export's `font` (found by `fontdb` in the system's font folders). The image has DejaVu (Sans, Serif, Mono) and WenQuanYi Micro Hei (the one small CJK font) |

So a recipe that records the default look, a hand-drawn board, math, emoji or the Typst export draws the same glyphs in the fence and on the host. A recipe that picks a
system font by name, or shows Chinese or Japanese text, gets the fonts of the image, not the ones of the computer that recorded before: name a font the image has (DejaVu,
WenQuanYi Micro Hei) for such a recipe, or put the font into the vault (`fonts/` of the vault is read before the system's, PDF-035). The code does not search the system for a
fallback of missing glyphs, so no further package is needed for the default look. The sizes of the Mesa software renderer (llvmpipe) are the ones a host without a
graphics driver draws; a host with a driver may anti-alias a pixel differently, so compare takes only within the fence or only on the host.

### Recording in the fence (DEV-222, DEV-174)

`scripts/guide-video.sh` runs a recipe of `docs/screenshots/videos.conf` through `ui-env.sh run` when it says `fence = yes` (or names `stacks`): the same arguments of
`shale` (`--record`, `--events`, `--result` ... with the take's folder mounted at `/out` and nothing else of the host's folders: not the home folder, not the review folder), the same take
folder. `stacks`, `config`, `secrets` and `addons` are described in the header of `docs/screenshots/videos.conf`. The helpers of `addons` are mounted read-only next to
`/usr/local/bin/shale` (Shale lists the `shale-source-<id>` files in the folder of its own program as installed add-ons, EXT-083). The image has no TeX Live: a LaTeX export in the
fence needs the pretend TeX of `docs/screenshots/fixtures/fake-tex` (as `tuda-thesis` does, through `env`). The script starts no stack; bring them up first. Its temporary folder
(`$TMPDIR`) must not be in a dot folder of the home folder, because the copies of the vault and the fixtures are mounted from there.

### Git sync in the image (DEV-108, #962)

The image also holds `git`, `git-lfs`, `curl` (the wizard's calls of a server's API) and `openssh`, and a pretend `secret-tool`
(`tests/ui-env/secret-tool`: entries are files below `$XDG_DATA_HOME/fake-secrets` of the run's profile, gone with the run), so
the program finds a keyring and the wizard can keep a token (SYNC-053). The image tag is made from the Containerfile, `secret-tool`
and the base. `run --env SHALE_UI_NO_GIT=1` (not passed on as a variable) mounts the empty, not executable file `tests/ui-env/no-exec`
over `/usr/bin/git` and `/usr/bin/git-lfs`: a run on a computer without git (the scenarios of the "no git" screens use it as
`env = SHALE_UI_NO_GIT=1`). The fence is the same: git reaches only the test stacks, or a bare repository mounted at `/remote`
(`remote =` of a scenario, DEV-110).

### pandoc in the image (DEV-118, #965)

The image also holds the real `pandoc` (Arch package `pandoc-cli`), moved to `/opt/pandoc/pandoc`, which is not on the image's `PATH` and not a place Shale searches by itself: a run finds no pandoc unless it says
`--env PATH=/opt/pandoc:/usr/local/bin:/usr/bin:/bin` (a scenario: `env = PATH=/opt/pandoc:/usr/local/bin:/usr/bin:/bin`). So the scenarios of the Word export have the real program (the export runs a Lua filter and
changes the file pandoc wrote, a stand-in could not), and the ones of a missing pandoc keep working. The size of the package is noted at the first build of the image (it is a statically linked Haskell program: tens of MB, perhaps
more than 100). The image tag is made from the Containerfile, so this change builds the image once.

## Tests

`cargo test --test ui_env_script` (no podman needed: dry run, mount refusals, certificates, `regen.sh`'s
fresh profile, the seeding of secrets, the stack table) and `cargo test --test guide_video_scripts` (a recipe in the fence, with a stand-in for this script). The podman tests are the suite `ui_env`: `cargo test --test ui_env_script -- --ignored ui_env`
The ignored tests share one network and must run with `--test-threads=1`, as the env suite does
(`.forgejo/scripts/env-tests.sh` runs it when these files change; `scripts/land.sh` calls that).

## Scenarios that need a display

Two scripts start an Xvfb inside the fence (`ui-env.sh run --no-display`) and drive a real window of Shale; each has a test in `tests/ui_env_script.rs` that parses it (no podman) and an
ignored `ui_env_` test that runs it (the suite `ui_env`):

- `session-end-x11.sh`: the X server goes away under a running Shale, and the typed text must be saved (DATA-029).
- `start-again-x11.sh`: "Start again" after a crash while the old Shale still holds the instance lock. The script holds `<data folder>/shale/instance.lock` from outside with `flock -F`
  (the kind of lock Shale takes), starts Shale as the crash window does (`--restarted --after-crash unknown`, as a script run with `SHALE_SCRIPT_INSTANCE=1` and a picture, which ends by
  itself), waits for the line `shale: waiting for the old Shale to end`, lets the lock go, and Shale must reach its steps, make its picture and end with 0 (CRASH-007). It fails without
  the new start of the program after the wait, because winit allows one event loop per process.
