#!/bin/sh
# The CI job "env-tests" (DEV-005, CALENV-004): runs the real-server suites of the CalDAV and mail
# test environments and the LuaLaTeX suite of the TeX environment (TEX-020). The fourth suite, `forgejo_env`
# (SYNC-066), runs the sync wizard's server path against a real Forgejo (`tests/forgejo-env/`): `suites` names it
# for `src/git/host/`, `src/gitsync/wizard/`, `src/git/credentials.rs`, `src/git/lfs.rs`, `src/git/lfs/`, `src/http_curl/file.rs`, `src/site_export/publish` (the publish of a vault, SITE-062), `tests/forgejo-env/` and `tests/askpass`; `run` starts
# the Forgejo stack for it (SHALE_FORGEJO_ENV_SH) and takes it down again, in two copies (DEV-196): the plain one (project shale-forgejo-env, port 13000)
# and then one whose own address is HTTPS (project shale-forgejo-https, port 15000, TLS 15443), for the tests `forgejo_env_https_…`. The sixth suite, `matrix_env` (CHAT-240), signs in to
# the real Matrix test stack on the homelab (Synapse, MAS, Keycloak; ADR-0045): it needs NO podman stack, only the LAN and the
# variables of `matrix-env.env`, which `run` sources from `/etc/shale-test/` (the CI job container; SHALE_TEST_ETC_DIR names another
# folder, which the script tests point at an empty one so that no machine's real files are read, #1086) or `~/.config/shale-test/`
# (a developer), together with the seed variables, and it is built and run like the others (the Matrix add-on is a member of the workspace, CHAT-001, EXT-180); `run` also builds the seeding
# tool `tools/matrix-seed` (its own manifest and lock file, `cargo build --locked`, into SHALE_MATRIX_SEED_TARGET, default
# <target dir of the checkout>/matrix-seed, #921) and sets SHALE_MATRIX_TEST_SEED_BIN to it, which the verification test with another
# device (`matrix_env_trust_*`) starts and which otherwise says SKIPPED (a SHALE_MATRIX_TEST_SEED_BIN already set is kept). It also
# exports SHALE_MATRIX_TEST_ENV_FILE (the `matrix-env.env` it sourced) and SHALE_MATRIX_TEST_CONFIG_DIR (the folder of the
# `matrix-seed.env` it sourced), which the tool reads as its defaults, so it finds the same files as the tests (#975). Usage:
#   env-tests.sh suites <base> <head>
#       prints the suites the change from <base> to <head> needs, space separated (empty: none):
#       `smb_fuse_env` for `src/netshare_env_tests.rs`, `src/fsutil.rs`, `crates/shale-fsio/` (the atomic save code moved there, #1366), `src/vault.rs` and `tests/smb-env/` (NET-018),
#       `addon_caldav::env_tests` (the CalDAV add-on and the calendar store over it, against Radicale in a podman stack, in process and as the real helper in the sandbox, EXT-198, EXT-199: the helper built first by `cargo build -p shale-addon-caldav`) for `src/calendar/`, `src/addon_caldav/`, `crates/shale-addon-caldav/` and `tests/caldav-env/`, `mail_env` for `src/mail*` and
#       `tests/mail-env/`, `tex_env` for `src/pdf/tex`, `src/latex_engine.rs`, `crates/shale-addon-latex/`, `assets/tex/` and `tests/tex-env/`, `extension_env` for `extension/`, `scripts/extension-crx.mjs` and
#       `tests/ext-env/` (the Playwright and geckodriver tests of the browser extension, CLIP-016 to CLIP-031 and CLIP-076, Chromium and Firefox, in the pinned image with no network:
#       `run` calls `tests/ext-env/ext-env.sh setup`, which fetches the image and the one npm package on the first run only, then
#       `ext-suite`), not part of the "all" of the CI (on the Forgejo runner 71 of its 72 tests passed and one flaked, #872, so it stays out until that is fixed; a manual CI run names it in its input `env_suites`; land.sh runs it
#       whenever those files change), `ui_env` for `tests/ui-env/`, `tests/ui_env_script.rs`, `tests/ui/`, `scripts/ui-tests.sh`, `tests/ui_tests_script.rs` (the runner of the UI tests runs its scenarios in the fence, DEV-090), `docs/screenshots/regen.sh` and the
#       `setup-certs.sh` of the mail and CalDAV stacks (the fence and the fresh profile of the UI tests, DEV-084 to DEV-087: it builds the
#       image of `tests/ui-env/` and needs no stack), `matrix_env` for `crates/shale-addon-matrix/`, `src/extension/chat/`,
#       `tools/matrix-seed/` and `Cargo.lock` (the SDK and its crypto are in the lock file), `zammad::env_tests` (a name that `cargo test` takes as part of a path: it selects `addon_zammad::env_tests::`) for `src/addon_zammad/`, `src/addons/`,
#       `crates/shale-addon-zammad/` and `tests/zammad-env/` (the Zammad add-on against a real Zammad 7.2 in a podman stack, in process and as the real helper in the sandbox, ZAM-088, EXT-109, the helper built first by `cargo build -p shale-addon-zammad`, about 4 GB of memory), part of the "all" of the CI since the Forgejo runner brought its stack up and passed it (#855); land.sh runs it whenever those files change), `xwiki_env` for `src/xwiki_export/`, `src/xwiki_env_tests.rs` and `tests/xwiki-env/` (the XWiki export against a stock XWiki 17.10 LTS in a podman stack, DEV-100, about 2 GB of memory, and a browser check of the pushed pages in the pinned Playwright image of `tests/ext-env/`, XWIKI-170, so `run` calls `ext-env.sh setup` for it too; the tag CI does not run it, like `extension_env`: not tried on the runner); all ten when
#       `forge_env` for `crates/shale-addon-forge/`, `src/extension/forge` and `tests/forge-env/` (the contract cases of the forge add-on, FRG-221, FRG-222, against real Forgejo, Forgejo LTS and Gitea in a podman stack,
#       the helper in process: `cargo test -- --ignored forge_env`; about 1 GB of memory; not in the tag CI, the runner has not been tried with it, #1522); `forge_gitlab_env` (the same cases against GitLab CE, about 5 GB of memory and minutes to start) is **never named
#       by a change** and not in the "all" of `run` either: only a manual run of the CI job (`env_suites`) or a person who sets SHALE_ENV_TESTS_SUITES names it (FRG-220),
#       `tests/paperless-env/` (the Paperless client against a real Paperless-ngx 3.x in a podman stack, DMS-006 to DMS-009, about 1 GB of memory and a 2.5 GB image; the opt-in Tika and Gotenberg profile is never started here; not in the tag CI either, the runner has not been tried with it), `netbox_env` for `crates/shale-addon-netbox/`, `src/link_env_tests/` and `tests/netbox-env/` (the real add-on helper against a real NetBox 4.7, DEV-223) and `immich_env` for `crates/shale-addon-immich/`, `src/link_env_tests/` and `tests/immich-env/` (the same against a real Immich 4.0, DEV-224; neither is in the tag CI), `kitchenowl_env` for `crates/shale-addon-kitchenowl/` and `tests/kitchenowl-env/` (the KitchenOwl add-on, its code in process and the real helper behind the real host, against a real KitchenOwl 0.9.1, DEV-243; not in the tag CI either); all of them when
#       `.forgejo/workflows/ci.yml` or this script changes; scripts/land.sh runs those suites locally
#       (FORGE-011, #447)
#   env-tests.sh packages <base> <head>
#       prints the cargo package selection of the change (BUILD-055, #1045): `-p shale-addon-<id> …` when every changed
#       file is inside add-on crates (`crates/shale-addon-<id>/`) or their mapped env dirs (`.forgejo/scripts/addon-envs.map`,
#       one line `<id> <env dir with trailing slash> <podman suite> [<nextest filterset of its tests in the shale crate>]`, BUILD-054), else `--workspace` (the core, the
#       protocol crate, Cargo.lock, scripts, CI, or no change at all). scripts/land.sh passes it to nextest; a release check
#       (`land.sh --release`), `land.sh --all-tests`, the tag CI and the weekly run test everything and never ask;
#       `-p shale` is added when an add-on has host-side tests
#   env-tests.sh filter <base> <head>
#       prints the nextest filterset (`-E`) for the same change: the selected add-on crates plus the host-side tests of each
#       (empty when `packages` prints `--workspace`)
#   env-tests.sh wanted <base> <head>
#       prints "yes" or "no": whether `suites` names any suite for the same change
#   env-tests.sh install-wanted <base> <head>
#       prints "yes" or "no": whether the change touches the managed TeX Live install (`assets/tex/`,
#       `src/pdf/tex/install*`); only then scripts/land.sh sets SHALE_ENV_TESTS_TEX_INSTALL=yes, which
#       makes `run` also do the real install of TeX Live (about 100 MB from the default
#       repository, minutes, `tex_install`); the weekly run and release tags of the CI job set it too, not check tags (ADR-0021)
#   env-tests.sh import-wanted <base> <head>
#       prints "yes" or "no": whether the change touches the template import from the network
#       (`assets/tex/sets/`, `crates/shale-addon-latex/sets/`, `src/pdf/tex/import*`, `archive*`, `sets*`, `tests/tex-env/`); only then
#       scripts/land.sh sets SHALE_ENV_TESTS_TEX_IMPORT=yes, which makes `run` also download the
#       pinned tuda-ci from GitHub and the newest from CTAN (`tex_import`, a few MB, seconds); only the
#       weekly run and release tags of the CI job set it too, not check tags (ADR-0021)
#   env-tests.sh detect
#       prints "podman", "docker" or "none": which container engine the job container can use
#   env-tests.sh run [podman|docker]
#       uses the given engine (the one the detect step found; detected again when left out),
#       runs the suites of SHALE_ENV_TESTS_SUITES (space separated, from `suites`; unset: all of them (the tag CI sets its own list, ci.yml; `forge_gitlab_env` is in no default list);
#       empty or an unknown name: `run` fails at once) and starts only the stacks they need
#       SHALE_ENV_TESTS_ALL=yes (`land.sh --all-tests`, FORGE-042): `suites` names every suite whatever changed, and
#       `install-wanted` and `import-wanted` answer yes
#       (CalDAV for `addon_caldav::env_tests`, mail for `mail_env`, Zammad for `zammad::env_tests`, the forges for `forge_env` (forgejo, lts, gitea) and `forge_gitlab_env` (GitLab, in the same `tests/forge-env/forge-env.sh up`), XWiki for `xwiki_env`, Paperless for `dms::env_tests`, NetBox for `netbox_env` and Immich for `immich_env` (both build their helper first), KitchenOwl for `kitchenowl_env`, the Samba server mounted by rclone over FUSE for `smb_fuse_env`; none for `matrix_env`, which builds the helper `shale-source-matrix` first (`cargo build -p shale-addon-matrix`, for the host's part that runs it through the broker and the sandbox, EXT-183) and runs
#       `cargo test --locked --no-fail-fast -- --ignored matrix_env`, after `run` sourced `matrix-env.env` and `matrix-seed.env` from `/etc/shale-test/`
#       or `~/.config/shale-test/`, CHAT-240: a run of that suite alone needs no container engine and does not take the lock of the stacks, but the machine-wide Matrix lock, #897, #921) and builds the TeX image only when a TeX suite
#       (`tex_env`, `tex_install`, `tex_import`) runs: `cargo test -- --ignored addon_caldav::env_tests`,
#       `… mail_env` and `… tex_env` (SHALE_TEX_ENV_REPOSITORY and SHALE_TEX_INSTALL_REPOSITORY, when set (the CI job sets them for v* tags from vars.SHALE_TEX_MIRROR, DEV-025), reach the TeX build and the tex_install test through the environment; the TeX image is built with --refresh when SHALE_ENV_TESTS_TEX_REFRESH=yes, as the weekly run of the CI job does, not tags, ADR-0021, ADR-0026, so a change of the current TeX Live shows up; `… tex_install` with SHALE_ENV_TESTS_TEX_INSTALL=yes and `… tex_import` with SHALE_ENV_TESTS_TEX_IMPORT=yes), and always takes the stacks down again; exits 1 if a stack or a test fails or no test ran
#       the stacks and the TeX image build start at the same time (background jobs, a log each), then the suites run at
#       the same time (a log each, printed whole when the suite ends, not interleaved), so a run takes about as long as
#       its slowest suite (DEV-035, #448); `tex_install` and `tex_import` share one install and run one after the other in
#       one job; `run` exits 1 and names the failed suites (`FAILED suites: …`) when any fails
#       between the stacks and the suites `run` runs `cargo build --locked --bins --examples` (BUILD-084), then one `cargo test --locked --no-run` alone (the warm-up, its log shown
#       only when it fails: `run` exits 1 and no suite starts): in a fresh container it installs the toolchain of
#       rust-toolchain.toml and builds the test binary once, so the suites that follow, at the same time, never install it
#       together (#462); `tex-suite` alone runs one cargo and needs none
#       the builds (that warm-up, the seeding tool of `matrix_env`, the Zammad helper) run after the stacks are up by default, so a developer's
#       landing overlaps the slow start of a stack with nothing and loses nothing; SHALE_ENV_TESTS_BUILD_FIRST=yes (the env-tests job of
#       ci.yml sets it, #1087) runs them BEFORE any stack starts, so rustc never builds next to running stacks (on the arm64 runner it was
#       killed, SIGKILL, probably out of memory); `yes` or `no`, else `run` fails at once
#       `smb_fuse_env` (NET-018, #477) needs a FUSE mount, rootless (`tests/smb-env/smb-env.sh fuse-mount`: rclone, `/dev/fuse` and
#       `fusermount3`): where the machine has no usable `/dev/fuse` (SHALE_FUSE_DEVICE names it) or no `fusermount3`, `run` says
#       "SKIPPED: smb_fuse_env …" and leaves the suite out (the Forgejo job container has neither: it gets no `--device /dev/fuse`,
#       and the runner's own configuration decides what a job container may take), so the tag CI skips it and scripts/land.sh runs it
#       The suites run with one test thread (CalDAV, mail, `tex_install` and `tex_import` share one stack or
#       one install); `tex_env` shares nothing and runs with ${SHALE_ENV_TESTS_TEX_THREADS:-4} test threads (a
#       positive integer, else `run` fails at once with a message; DEV-011, #370)
#       `run` holds the machine-wide lock of the stacks for its whole run (tests/env-lock.sh, DEV-034, #420): a second
#       checkout that wants the stacks says "waiting for the podman test stacks…" and waits (no timeout)
#       `run` sets SHALE_TEX_FAILED_LOGS (default target/tex-failed-logs, emptied first): the TeX suites keep the full
#       log of every failed compile there, and `run` lists them at the end (#327)
#   env-tests.sh check-binaries <cargo-json-file> [<root>]
#       the guard of `run` (DEV-172, #1362) on its own: refuses (exit 1, and says which checkout) a test binary named in the
#       `cargo test --no-run --message-format=json` output that was built from a checkout other than <root> (default: this one)
#   env-tests.sh check-covered [<root>]
#       the guard against env tests nobody runs (DEV-173, #1345), without cargo: every `#[ignore]`d test of the tracked .rs files of
#       `src/`, `crates/` and `tests/` of <root> (default: this checkout) must be run by one of the suites above (cargo's filter
#       is a substring of `module::path::fn`: the module path is taken from the file path) or be listed in
#       `.forgejo/scripts/env-tests-elsewhere.txt` (`<file>::<test or prefix*> | <who runs it and how>`); a listed test that no suite
#       and no line matches, a stale line, and a crate with an ignored test that is not in `default-members` of the root Cargo.toml
#       (a plain `cargo test` would skip it) fail too, each with the file and the test named. Modules declared inside a file
#       (`mod x { … }`) and `#[path]` are not followed: list such a test by file if its suite name is only in that part
#   env-tests.sh seed-target
#       prints the target dir the seeding tool `tools/matrix-seed` is built into: SHALE_MATRIX_SEED_TARGET, else
#       ${CARGO_TARGET_DIR:-<checkout>/target}/matrix-seed, a dir of this checkout, never one shared by all sessions (#921)
#   env-tests.sh matrix-seed <args...>
#       the seeding tool (built like `run` builds it) with the Matrix settings `run` would give it, under the Matrix lock
#       (#1103). For the CI tenant (alice-ci, bob-ci, carol-ci) SHALE_TEST_ETC_DIR names the runner folder that the job
#       container sees as /etc/shale-test (matrix-env.env, ci/seed, ci/state): `matrix-seed seed` then saves the sessions there
#   env-tests.sh matrix-exec <command...>
#       runs the command under the machine-wide Matrix lock (file SHALE_MATRIX_ENV_LOCK_FILE, default
#       ${XDG_CACHE_HOME:-~/.cache}/shale-test/matrix-env.lock, holder in <lock>.who: pid, time, folder), the way `run` runs the
#       matrix_env suite: use it for every other Matrix run, the seeding tool's sub-commands and a lane's single test, e.g.
#       `matrix-exec "$(env-tests.sh seed-target)/debug/matrix-seed" seed-send ...` or
#       `matrix-exec cargo test --locked -- --ignored matrix_env_x --test-threads=1` (#921). Build FIRST (under a build slot),
#       then run: the lock is for seeding and Matrix tests, never for a build, and the command must not wait for the test lock,
#       a build slot or the land lock (lock order below). The lock goes with the process: it is free again when the command ends,
#       fails or is interrupted, and the command does not inherit the descriptor (a daemon it starts cannot keep the lock)
#   env-tests.sh tex-suite [threads]
#       the `tex_env` suite as `run` runs it: when it fails with a font that could not be loaded (a mirror or
#       image problem, not a code error, #327), it says so, prints `tex-env.sh status`, builds the image again with
#       --refresh (a fresh mirror) and runs the suite once more; that second run decides. Any other failure is not
#       retried. SHALE_TEX_ENV_SH is the script to use (default tests/tex-env/tex-env.sh; the script tests set it)
set -eu
cd "$(dirname "$0")/../.."
# one checkout at a time uses the podman stacks (DEV-034, #420): `run` and `tex-suite` hold the machine-wide lock
. tests/env-lock.sh

# the seeding tool of the Matrix suite (tools/matrix-seed) is built into a target dir of THIS checkout (#921): one shared
# dir let another session's build replace the binary in the middle of a run. The checkout's own target dir (CARGO_TARGET_DIR,
# else ./target) plus matrix-seed; SHALE_MATRIX_SEED_TARGET overrides it. The script is at the repo root here (`cd` above).
seed_target_dir() { printf '%s\n' "${SHALE_MATRIX_SEED_TARGET:-${CARGO_TARGET_DIR:-$PWD/target}/matrix-seed}"; }

# ONE machine-wide lock for every Matrix run (#897, #921): the homelab Matrix stack has one set of seeded accounts and one
# room-creation limit. `matrix_lock_take` waits (no timeout) for the exclusive flock on the lock file, then writes who holds it
# (pid, time, folder) into `<lock>.who` next to it, so a stuck holder can be seen; the lock lives as long as the shell that took
# it (fd 8), so a failure, a kill or an interrupt frees it, and `matrix_lock_drop` only removes the note (of this process).
# LOCK ORDER (no deadlock, FORGE-031, FORGE-035): land lock, a build slot, the test lock, the Matrix lock LAST. Whoever holds
# the Matrix lock waits for none of the others: `run` takes it only around the matrix_env suite, after every build
# (`build_all`, which holds none of these locks, before the stacks with SHALE_ENV_TESTS_BUILD_FIRST=yes, after them by
# default), so a long build never holds it; the suites of a landing run outside the test lock and beside nextest, which never
# waits for the Matrix lock. SHALE_MATRIX_ENV_LOCK_FILE overrides the file (the tests do). A child of a holder
# (SHALE_MATRIX_LOCK_HELD names the lock file, and the lock is held right now) does not wait for it.
matrix_lock_file=${SHALE_MATRIX_ENV_LOCK_FILE:-${XDG_CACHE_HOME:-${HOME:-/nonexistent}/.cache}/shale-test/matrix-env.lock}
# the note goes to fd 9 when `run` made one (its job logs are printed only when the job ends), else to stderr
matrix_note() { if { true >&9; } 2>/dev/null; then echo "$*" >&9; else echo "$*" >&2; fi; }
matrix_lock_take() {
  if ! command -v flock >/dev/null 2>&1; then
    matrix_note "(flock is not installed: the Matrix test stack is used without the machine-wide lock)"
    return 0
  fi
  if [ "${SHALE_MATRIX_LOCK_HELD:-}" = "$matrix_lock_file" ] && ! flock -n "$matrix_lock_file" true 2>/dev/null; then
    return 0
  fi
  mkdir -p "$(dirname "$matrix_lock_file")"
  # append mode: opening must not wipe anything of the holder we may be waiting for
  exec 8>>"$matrix_lock_file"
  if ! flock -n 8; then
    matrix_note "waiting for the Matrix test stack, used by another run (holder: $(cat "$matrix_lock_file.who" 2>/dev/null || echo unknown)) ..."
    flock 8
  fi
  echo "pid $$ since $(date '+%Y-%m-%d %H:%M:%S') in $PWD" > "$matrix_lock_file.who"
  SHALE_MATRIX_LOCK_HELD=$matrix_lock_file
  export SHALE_MATRIX_LOCK_HELD
}
# removes the note of this process (never the one of another holder)
matrix_lock_drop() {
  # a second TERM can interrupt this (its trap runs `exit` in the middle, and a pending trap still runs after the function that
  # ignores it): so the traps of INT and TERM call this function themselves before they exit, and a nested call finishes the job (#1170)
  case $(head -n 1 "$matrix_lock_file.who" 2>/dev/null) in "pid $$ "*) rm -f "$matrix_lock_file.who" ;; esac
}

# the servers and the test accounts of the Matrix stack (CHAT-240) come from two files that the deployment of the stack and
# `matrix-seed` write: in the CI job container under /etc/shale-test (the seed file in seed/), on a developer's machine under
# ~/.config/shale-test. Sourced into the environment of the tests; their values are never printed here. Without them the tests
# say SKIPPED. The file that was sourced is left in $sourced_file: the seeding tool the tests start must read the same files,
# not its default under ~/.config (#975).
# THE CI TENANT (#1103): accounts of its own (alice-ci, bob-ci, carol-ci), so no device is shared with a machine that seeded the
# stack for itself. Everything of it is in one kept read-write folder that the runner's own configuration mounts as `<etc>/ci` (not ci.yml: a
# volume with a missing host folder keeps the job from starting), so the job starts with the runner as it was and as it will be, in either order: its accounts
# file `<etc>/ci/matrix-env.env`, its saved sessions `<etc>/ci/state` (SHALE_MATRIX_TEST_STATE_DIR, the tool's --state-dir), its
# manifest and recovery key `<etc>/ci/seed`. The tenant is used only when it is seeded (the three are there); with the runner as it
# was the folder is empty and the settings are the old ones (`<etc>/matrix-env.env` and `<etc>/seed`, or HOME). The paths inside a
# matrix-seed.env are those of the machine that seeded, so the tenant's are not sourced: the manifest and the recovery key are taken
# from the folder. The Matrix lock is then the file `<etc>/ci/state/matrix-env.lock` on that same volume, so a run in the container
# and a seeding on the host exclude each other (tenants of different accounts need no common lock: the room-creation limit and the
# accounts of #897 are per user). `matrix_settings tenant` (the `matrix-seed` command) takes the tenant whether it is seeded or not.
etc_dir=${SHALE_TEST_ETC_DIR:-/etc/shale-test}
source_first() {
  sourced_file=
  for _f in "$@"; do
    if [ -r "$_f" ]; then
      sourced_file=$_f
      set -a
      # shellcheck disable=SC1090 # the file is written by the stack's deployment
      . "$_f"
      set +a
      echo "Matrix test settings: $_f"
      return 0
    fi
  done
  echo "Matrix test settings: none of $* found, so the matrix_env tests will say SKIPPED"
}
# set when the settings are the CI tenant's
matrix_tenant=no
matrix_settings() {
  if [ "${1:-}" = tenant ] || { [ -f "$etc_dir/ci/matrix-env.env" ] && [ -f "$etc_dir/ci/state/bob/session.json" ] && [ -f "$etc_dir/ci/seed/matrix-seed.json" ]; }; then
    matrix_tenant=yes
    echo "Matrix: the CI tenant ($etc_dir/ci)"
    source_first "$etc_dir/ci/matrix-env.env"
    if [ -n "$sourced_file" ]; then SHALE_MATRIX_TEST_ENV_FILE=$sourced_file; export SHALE_MATRIX_TEST_ENV_FILE; fi
    SHALE_MATRIX_TEST_CONFIG_DIR=$etc_dir/ci/seed
    : "${SHALE_MATRIX_TEST_STATE_DIR:=$etc_dir/ci/state}"
    export SHALE_MATRIX_TEST_CONFIG_DIR SHALE_MATRIX_TEST_STATE_DIR
    if [ -f "$etc_dir/ci/seed/matrix-seed.json" ]; then SHALE_MATRIX_TEST_SEED_MANIFEST=$etc_dir/ci/seed/matrix-seed.json; export SHALE_MATRIX_TEST_SEED_MANIFEST; fi
    if [ -f "$etc_dir/ci/seed/matrix-recovery-alice.key" ]; then SHALE_MATRIX_TEST_ALICE_RECOVERY_KEY_FILE=$etc_dir/ci/seed/matrix-recovery-alice.key; export SHALE_MATRIX_TEST_ALICE_RECOVERY_KEY_FILE; fi
    if [ -z "${SHALE_MATRIX_ENV_LOCK_FILE:-}" ]; then matrix_lock_file=$SHALE_MATRIX_TEST_STATE_DIR/matrix-env.lock; fi
  else
    source_first "$etc_dir/matrix-env.env" "${HOME:-/nonexistent}/.config/shale-test/matrix-env.env"
    if [ -n "$sourced_file" ]; then SHALE_MATRIX_TEST_ENV_FILE=$sourced_file; export SHALE_MATRIX_TEST_ENV_FILE; fi
    source_first "$etc_dir/seed/matrix-seed.env" "${HOME:-/nonexistent}/.config/shale-test/matrix-seed.env"
    if [ -n "$sourced_file" ]; then SHALE_MATRIX_TEST_CONFIG_DIR=$(dirname "$sourced_file"); export SHALE_MATRIX_TEST_CONFIG_DIR; fi
  fi
}

# the one list of every suite `run` knows: what `suites` names when the CI files change, and what `run` runs when
# SHALE_ENV_TESTS_SUITES is unset (DEV-011, #880). A new suite goes here and into the `case` of `run`;
# scripts/test-env-tests.sh checks that every suite of that `case` is in this list, but `forge_gitlab_env` (by name only, FRG-220).
all_suites="addon_caldav::env_tests mail_env tex_env forgejo_env smb_fuse_env extension_env matrix_env zammad::env_tests dms::env_tests netbox_env immich_env kitchenowl_env xwiki_env forge_env ui_env"

# the add-on crates' env dirs, suites and host-side tests (BUILD-054, BUILD-055): lines `<id> <env dir> <suite> [<filterset>]`, `#` comments
addon_map() { grep -v -e '^[[:space:]]*#' -e '^[[:space:]]*$' "${SHALE_ADDON_ENV_MAP:-.forgejo/scripts/addon-envs.map}" 2>/dev/null || true; }

# the host-side tests of an add-on (BUILD-055): the rest of its map line after the suite, a nextest filterset (empty: none)
addon_host_filter() {
  addon_map | while read -r mid dir suite host; do
    if [ "$mid" = "$1" ]; then printf '%s\n' "$host"; fi
  done
}

# the add-ons a change touches: their ids, space separated; `*` when anything else changed or nothing did (BUILD-055)
selected_ids() {
  local files f id mid dir suite host ids=""
  files=$(git diff --name-only "$1" "$2")
  while read -r f; do
    [ -n "$f" ] || continue
    id=$(printf '%s\n' "$f" | sed -n 's|^crates/shale-addon-\([^/][^/]*\)/.*|\1|p')
    if [ -z "$id" ]; then
      while read -r mid dir suite host; do
        [ -n "$dir" ] || continue
        case $f in "$dir"*) id=$mid; break ;; esac
      done <<EOF
$(addon_map)
EOF
    fi
    if [ -z "$id" ]; then echo "*"; return 0; fi
    case " $ids " in *" $id "*) ;; *) ids="$ids $id" ;; esac
  done <<EOF
$files
EOF
  if [ -z "$ids" ]; then echo "*"; else echo "${ids# }"; fi
}

# the cargo output of a suite shows that tests ran and passed (a filter that matches nothing "passes")
# ... and nothing failed (#1362): `passed <log> [<cargo's exit status>]` is true only when cargo exited 0 (the status is 0 when left out: the
# callers capture it, because `| tee` and `|| true` hide it), no `test result:` line says FAILED (one test binary failing next to
# another that passed used to count as a pass) and at least one binary passed some test
passed() {
  [ "${2:-0}" = 0 ] || return 1
  if grep -Eq -e '^test result: FAILED' -e '^test .* \.\.\. FAILED$' "$1"; then return 1; fi
  grep -Eq '^test result: ok\. [1-9][0-9]* passed' "$1"
}
# `cargo_logged <log> <args...>`: runs cargo with its output on the screen and in the log, and leaves cargo's own exit status in
# <log>.rc (a pipe into `tee` has the status of `tee`). Never fails itself: the caller asks `passed <log> "$(cat <log>.rc)"`.
cargo_logged() {
  _cl_log=$1
  shift
  rm -f "$_cl_log.rc"
  { cargo "$@"; echo "$?" > "$_cl_log.rc"; } 2>&1 | tee "$_cl_log" || true
}
# cargo's status of the last `cargo_logged <log>`: 1 when the file is missing (cargo did not get to write it)
cargo_rc() { cat "$1.rc" 2>/dev/null || echo 1; }

# The guard against a test binary built from another checkout (#1362). Cargo's target dir can be shared by several worktrees; a
# binary built in one and reused in another has the first one's `CARGO_MANIFEST_DIR` baked in, so its tests read and WRITE the files
# of that other checkout (on 2026-12-14 a suite migrated another worktree's docs/). `check_binaries <cargo-json-file> [<root>]` reads the
# `--message-format=json` output of `cargo test --no-run`, takes every `"executable"` in it and looks in each binary for paths of
# this repository's own folders (`/crates/shale-…`, `/docs/userguide`, `/docs/screenshots`, `/docs/addons`) that belong to a
# root other than <root> (default: this checkout, also written as its resolved path). It refuses with the other checkout's name.
# (Not the `src_path` that cargo reports: that one always names the current checkout, even for a reused binary.) Only POSIX tools:
# `grep -a -o` with LC_ALL=C is the same on Linux and macOS.
check_binaries() {
  _cb_root=${2:-$PWD}
  _cb_real=$(cd "$_cb_root" 2>/dev/null && pwd -P || printf '%s' "$_cb_root")
  _cb_bad=0
  # no `executable` line: nothing to check (the fakes of the script tests print none)
  _cb_list=$(sed -n 's/.*"executable":"\([^"]*\)".*/\1/p' "$1" | sort -u)
  while IFS= read -r _cb_exe; do
    [ -f "$_cb_exe" ] || continue
    _cb_other=$(LC_ALL=C grep -a -o -E '/[A-Za-z0-9_./ -]*/(crates/shale-[a-z_-]+|docs/(userguide|screenshots|addons))' "$_cb_exe" 2>/dev/null \
      | sed -E 's#/(crates/shale-[a-z_-]+|docs/(userguide|screenshots|addons))$##; s#^/+#/#' | sort -u \
      | while IFS= read -r _cb_p; do
          # only a folder that is a checkout (it has a Cargo.toml) is a hazard: other strings of the binary end in the same words (a URL, a
          # relative `../` path, a file name) and name no folder whose files a test could read or write
          if [ "$_cb_p" != "$_cb_root" ] && [ "$_cb_p" != "$_cb_real" ] && [ -f "$_cb_p/Cargo.toml" ]; then printf '%s\n' "$_cb_p"; break; fi
        done)
    if [ -n "$_cb_other" ]; then
      echo "REFUSED: the test binary $_cb_exe was built from another checkout: $_cb_other" >&2
      echo "  This checkout is $_cb_root. Such a binary would run its tests on the files of that other checkout (and write to them)." >&2
      echo "  Build in a target dir of this checkout (unset CARGO_TARGET_DIR, or point it at a folder of its own), or remove that binary and its fingerprint (cargo clean -p shale), then run again." >&2
      _cb_bad=1
    fi
  done <<EOF
$_cb_list
EOF
  return "$_cb_bad"
}
# what TeX and luaotfload print when a font cannot be loaded: the image or its mirror, not the code (#327)
font_signature='not loadable|metric data not found'

case "${1:-}" in
  seed-target)
    # the target dir the seeding tool is built into (also what land.sh clippies into)
    seed_target_dir
    ;;

  matrix-exec)
    # matrix-exec <command...>: runs the command under the machine-wide Matrix lock (the seeding tool's sub-commands, a lane's
    # single Matrix test, a hand run). fd 8 (the lock) is closed for the command; the note is removed also on TERM and INT.
    shift
    [ "$#" -gt 0 ] || { echo "usage: env-tests.sh matrix-exec <command...>" >&2; exit 2; }
    # fd 9 is the note channel of `run` only: one inherited here is the caller's (a landing holds its lock on it), not for our words
    exec 9>&-
    trap matrix_lock_drop EXIT
    trap 'matrix_lock_drop; exit 130' INT
    trap 'matrix_lock_drop; exit 143' TERM
    matrix_lock_take
    # not `exec`: the EXIT trap removes the note. A signal reaches the command through the process group of the caller
    "$@" 8>&-
    ;;

  matrix-seed)
    # matrix-seed <args...>: the seeding tool with the settings `run` would give it, under the Matrix lock (#1103). Built into the
    # checkout's target dir like `run` does. For the CI tenant: SHALE_TEST_ETC_DIR names the folder that the runner mounts as
    # /etc/shale-test (matrix-env.env, seed/, state/), so `matrix-seed seed` writes the sessions where the job will find them.
    shift
    exec 9>&-
    matrix_settings tenant
    seed_target=$(seed_target_dir)
    echo "Building the seeding tool: cargo build --locked --manifest-path tools/matrix-seed/Cargo.toml"
    cargo build --locked --manifest-path tools/matrix-seed/Cargo.toml --target-dir "$seed_target" >&2
    trap matrix_lock_drop EXIT
    trap 'matrix_lock_drop; exit 130' INT
    trap 'matrix_lock_drop; exit 143' TERM
    matrix_lock_take
    "$seed_target/debug/matrix-seed" "$@" 8>&-
    ;;

  check-binaries)
    # check-binaries <cargo-json-file> [<root>]: the guard of `run` on its own (#1362), for the script tests
    [ "$#" -ge 2 ] || { echo "usage: env-tests.sh check-binaries <cargo json file> [<root>]" >&2; exit 2; }
    check_binaries "$2" "${3:-$PWD}"
    ;;

  wanted)
    if [ -n "$(sh "$0" suites "$2" "$3")" ]; then echo yes; else echo no; fi
    ;;

  suites)
    # SHALE_ENV_TESTS_ALL=yes (`land.sh --all-tests`, FORGE-042): every suite, whatever changed
    if [ "${SHALE_ENV_TESTS_ALL:-}" = yes ]; then
      echo "$all_suites"
      exit 0
    fi
    files=$(git diff --name-only "$2" "$3")
    if printf '%s\n' "$files" | grep -Eq '^\.forgejo/(workflows/ci\.yml|scripts/env-tests\.sh)$'; then
      echo "$all_suites"
      exit 0
    fi
    out=""
    if printf '%s\n' "$files" | grep -Eq '^(src/calendar/|src/addon_caldav/|tests/caldav-env/)'; then out="$out addon_caldav::env_tests"; fi
    if printf '%s\n' "$files" | grep -Eq '^(src/mail|tests/mail-env/)'; then out="$out mail_env"; fi
    if printf '%s\n' "$files" | grep -Eq '^(src/pdf/tex|src/latex_engine|crates/shale-addon-latex/|assets/tex/|tests/tex-env/)'; then out="$out tex_env"; fi
    if printf '%s\n' "$files" | grep -Eq '^(src/git/host/|src/gitsync/wizard/|src/git/credentials\.rs|src/git/lfs\.rs|src/git/lfs/|src/http_curl/file\.rs|src/site_export/publish|tests/forgejo-env/|tests/askpass)'; then out="$out forgejo_env"; fi
    if printf '%s\n' "$files" | grep -Eq '^(src/netshare_env_tests\.rs|src/fsutil\.rs|crates/shale-fsio/|src/vault\.rs|tests/smb-env/)'; then out="$out smb_fuse_env"; fi
    if printf '%s\n' "$files" | grep -Eq '^(extension/|tests/ext-env/|scripts/extension-crx\.mjs)'; then out="$out extension_env"; fi
    if printf '%s\n' "$files" | grep -Eq '^(crates/shale-addon-matrix/|src/extension/chat/|tools/matrix-seed/|Cargo\.lock$)'; then out="$out matrix_env"; fi
    if printf '%s\n' "$files" | grep -Eq '^(src/addon_zammad/|src/addons/|crates/shale-addon-zammad/|tests/zammad-env/)'; then out="$out zammad::env_tests"; fi
    if printf '%s\n' "$files" | grep -Eq '^(src/dms/|tests/paperless-env/)'; then out="$out dms::env_tests"; fi
    if printf '%s\n' "$files" | grep -Eq '^(crates/shale-addon-netbox/|src/link_env_tests/|tests/netbox-env/)'; then out="$out netbox_env"; fi
    if printf '%s\n' "$files" | grep -Eq '^(crates/shale-addon-immich/|src/link_env_tests/|tests/immich-env/)'; then out="$out immich_env"; fi
    if printf '%s\n' "$files" | grep -Eq '^(crates/shale-addon-kitchenowl/|src/link_env_tests/|src/extension/lists/|tests/kitchenowl-env/)'; then out="$out kitchenowl_env"; fi
    if printf '%s\n' "$files" | grep -Eq '^(crates/shale-addon-xwiki/|src/addon_xwiki/|src/addons/migrate_xwiki|src/xwiki_env_tests|tests/xwiki-env/)'; then out="$out xwiki_env"; fi
    if printf '%s\n' "$files" | grep -Eq '^(crates/shale-addon-forge/|src/extension/forge|tests/forge-env/)'; then out="$out forge_env"; fi
    if printf '%s\n' "$files" | grep -Eq '^(tests/ui-env/|tests/ui/|tests/ui_env_script\.rs|tests/ui_tests_script\.rs|scripts/ui-tests\.sh|docs/screenshots/regen\.sh|tests/(mail|caldav)-env/setup-certs\.sh)'; then out="$out ui_env"; fi
    # the suites of the add-on crates (BUILD-054): a change in `crates/shale-addon-<id>/` or its mapped env dir names its suite
    while read -r id dir suite host; do
      [ -n "$suite" ] || continue
      case " $out " in *" $suite "*) continue ;; esac
      if printf '%s\n' "$files" | grep -Fq -e "crates/shale-addon-$id/" -e "$dir"; then out="$out $suite"; fi
    done <<EOF
$(addon_map)
EOF
    echo "${out# }"
    ;;

  packages)
    # BUILD-055: only add-on crates (and their mapped env dirs) changed: those packages, and the `shale` package too when an
    # add-on has host-side tests (its map line has a filterset, see `filter`); anything else: everything
    ids=$(selected_ids "$2" "$3")
    if [ "$ids" = "*" ]; then echo "--workspace"; exit 0; fi
    out=""
    host=no
    for id in $ids; do
      out="$out -p shale-addon-$id"
      if [ -n "$(addon_host_filter "$id")" ]; then host=yes; fi
    done
    if [ $host = yes ]; then out="$out -p shale"; fi
    echo "${out# }"
    ;;

  filter)
    # BUILD-055: the nextest filterset (`-E`) that goes with `packages`: every selected add-on crate's tests, plus the host-side
    # tests of each (the filterset of its map line, e.g. `package(shale) & test(/^addon_zammad::/)`: `shale` dev-depends on the
    # add-on and runs it in process and as the helper, EXT-109). Empty when everything is tested, nothing to filter.
    ids=$(selected_ids "$2" "$3")
    if [ "$ids" = "*" ]; then exit 0; fi
    out=""
    for id in $ids; do
      out="${out:+$out | }package(shale-addon-$id)"
      hf=$(addon_host_filter "$id")
      if [ -n "$hf" ]; then out="$out | ($hf)"; fi
    done
    echo "$out"
    ;;

  install-wanted)
    [ "${SHALE_ENV_TESTS_ALL:-}" != yes ] || { echo yes; exit 0; }
    files=$(git diff --name-only "$2" "$3")
    if printf '%s\n' "$files" | grep -Eq '^(assets/tex/|src/pdf/tex/install|\.forgejo/scripts/env-tests\.sh)'; then
      echo yes
    else
      echo no
    fi
    ;;

  import-wanted)
    [ "${SHALE_ENV_TESTS_ALL:-}" != yes ] || { echo yes; exit 0; }
    files=$(git diff --name-only "$2" "$3")
    if printf '%s\n' "$files" | grep -Eq '^(assets/tex/sets/|crates/shale-addon-latex/sets/|src/pdf/tex/(import|archive|sets)|tests/tex-env/|\.forgejo/scripts/env-tests\.sh)'; then
      echo yes
    else
      echo no
    fi
    ;;

  detect)
    # `podman info` alone is not enough: an unprivileged job container answers it but cannot unpack
    # images with files owned by other ids (tests/caldav-env/README.md "In CI"). Alpine's
    # /etc/shadow belongs to group 42, the owner the stack images failed on, so start it.
    probe=docker.io/library/alpine:3.20
    if command -v podman >/dev/null 2>&1 && podman info >/dev/null 2>&1 && podman run --rm "$probe" true >/dev/null 2>&1; then
      echo podman
    elif command -v docker >/dev/null 2>&1 && docker info >/dev/null 2>&1 && docker run --rm "$probe" true >/dev/null 2>&1; then
      echo docker
    else
      echo none
      # say why, for the log (stderr, so the answer on stdout stays one word)
      if command -v podman >/dev/null 2>&1; then podman run --rm "$probe" true 2>&1 | tail -n 3 >&2 || true; fi
    fi
    ;;

  tex-suite)
    shale_env_lock
    threads=${2:-4}
    texenv=${SHALE_TEX_ENV_SH:-tests/tex-env/tex-env.sh}
    log=$(mktemp)
    trap 'rm -f "$log" "$log.rc"' EXIT
    cargo_logged "$log" test --locked --no-fail-fast -- --ignored tex_env --test-threads="$threads"
    if passed "$log" "$(cargo_rc "$log")"; then exit 0; fi
    if grep -Eiq "$font_signature" "$log"; then
      echo "The tex_env suite failed with a font that could not be loaded: this looks like a TeX environment problem, not a code error" >&2
      echo "(the TeX Live of the image, or the mirror it came from). The image as it is:" >&2
      sh "$texenv" status || true
      echo "Building the TeX image again from a fresh mirror, then running tex_env once more." >&2
      if sh "$texenv" build --refresh; then
        cargo_logged "$log" test --locked --no-fail-fast -- --ignored tex_env --test-threads="$threads"
        if passed "$log" "$(cargo_rc "$log")"; then exit 0; fi
        echo "tex_env failed again on the fresh image." >&2
      else
        echo "the TeX image could not be built again" >&2
      fi
    fi
    echo "no tex_env test passed" >&2
    exit 1
    ;;

  ext-suite)
    # the `extension_env` suite as `run` runs it: the TAP summary of `ext-env.sh test` must name at least one passed test
    # and no failed one (a run that found no test file "passes" with 0, so that is not enough)
    ext_sh=${SHALE_EXT_ENV_SH:-tests/ext-env/ext-env.sh}
    log=$(mktemp)
    trap 'rm -f "$log"' EXIT
    sh "$ext_sh" test 2>&1 | tee "$log" || true
    if grep -Eq '^# pass [1-9][0-9]*$' "$log" && grep -Eq '^# fail 0$' "$log"; then exit 0; fi
    echo "no extension_env test passed, or one failed" >&2
    exit 1
    ;;

  run)
    # checked first: a typo must not cost the start of the stacks
    tex_threads=${SHALE_ENV_TESTS_TEX_THREADS:-4}
    case $tex_threads in
      ''|*[!0-9]*|0|0[0-9]*) echo "SHALE_ENV_TESTS_TEX_THREADS must be a positive integer, not '$tex_threads'" >&2; exit 1 ;;
    esac

    build_first=${SHALE_ENV_TESTS_BUILD_FIRST:-no}
    case $build_first in yes|no) ;; *) echo "SHALE_ENV_TESTS_BUILD_FIRST must be yes or no, not '$build_first'" >&2; exit 1 ;; esac

    # the suites to run: the list of `suites` (land.sh), unset = all (the tag CI)
    suites=${SHALE_ENV_TESTS_SUITES-$all_suites}
    need_caldav=no; need_caldav_helper=no; need_mail=no; need_tex=no; need_forgejo=no; need_smb=no; need_matrix=no; need_ext=no; need_zammad=no; need_xwiki=no; need_paperless=no; need_netbox=no; need_immich=no; need_kitchenowl=no; need_ui=no; need_forge=no; need_gitlab=no
    for suite in $suites; do
      case $suite in
        smb_fuse_env) need_smb=yes ;;
        extension_env) need_ext=yes ;;
        addon_caldav::env_tests) need_caldav=yes; need_caldav_helper=yes ;;
        mail_env) need_mail=yes ;;
        forgejo_env) need_forgejo=yes ;;
        tex_env) need_tex=yes ;;
        matrix_env) need_matrix=yes ;;
        zammad::env_tests) need_zammad=yes ;;
        xwiki_env) need_xwiki=yes ;;
        dms::env_tests) need_paperless=yes ;;
        netbox_env) need_netbox=yes ;;
        immich_env) need_immich=yes ;;
        kitchenowl_env) need_kitchenowl=yes ;;
        ui_env) need_ui=yes ;;
        forge_env) need_forge=yes ;;
        forge_gitlab_env) need_gitlab=yes ;;
        *) echo "SHALE_ENV_TESTS_SUITES names an unknown suite: '$suite'" >&2; exit 1 ;;
      esac
    done
    if [ -z "$suites" ]; then echo "SHALE_ENV_TESTS_SUITES is empty: no suite to run" >&2; exit 1; fi
    # the FUSE mount of the Samba share needs /dev/fuse and fusermount3 (rootless, NET-018): a machine without them skips the suite, loudly
    if [ "$need_smb" = yes ] && { [ ! -c "${SHALE_FUSE_DEVICE:-/dev/fuse}" ] || ! command -v fusermount3 >/dev/null 2>&1; }; then
      echo "SKIPPED: smb_fuse_env: this machine has no usable /dev/fuse and fusermount3 (the job container of the CI gets neither), so the SMB storage checks through rclone did NOT run here (NET-018, tests/smb-env/README.md)."
      need_smb=no
      kept=""
      for suite in $suites; do if [ "$suite" != smb_fuse_env ]; then kept="$kept $suite"; fi; done
      suites=${kept# }
      if [ -z "$suites" ]; then echo "No other suite to run."; exit 0; fi
    fi
    # the real install of TeX Live downloads about 100 MB and takes minutes: only when asked for
    if [ "${SHALE_ENV_TESTS_TEX_INSTALL:-no}" = yes ]; then suites="$suites tex_install"; need_tex=yes; fi
    # the real downloads of the template sets (GitHub, CTAN) need the network: only when asked for
    if [ "${SHALE_ENV_TESTS_TEX_IMPORT:-no}" = yes ]; then suites="$suites tex_import"; need_tex=yes; fi
    caldav_sh=${SHALE_CALDAV_ENV_SH:-tests/caldav-env/caldav-env.sh}
    mail_sh=${SHALE_MAIL_ENV_SH:-tests/mail-env/mail-env.sh}
    forgejo_sh=${SHALE_FORGEJO_ENV_SH:-tests/forgejo-env/forgejo-env.sh}
    smb_sh=${SHALE_SMB_ENV_SH:-tests/smb-env/smb-env.sh}
    zammad_sh=${SHALE_ZAMMAD_ENV_SH:-tests/zammad-env/zammad-env.sh}
    xwiki_sh=${SHALE_XWIKI_ENV_SH:-tests/xwiki-env/xwiki-env.sh}
    paperless_sh=${SHALE_PAPERLESS_ENV_SH:-tests/paperless-env/paperless-env.sh}
    netbox_sh=${SHALE_NETBOX_ENV_SH:-tests/netbox-env/netbox-env.sh}
    immich_sh=${SHALE_IMMICH_ENV_SH:-tests/immich-env/immich-env.sh}
    kitchenowl_sh=${SHALE_KITCHENOWL_ENV_SH:-tests/kitchenowl-env/kitchenowl-env.sh}
    texenv=${SHALE_TEX_ENV_SH:-tests/tex-env/tex-env.sh}
    ext_sh=${SHALE_EXT_ENV_SH:-tests/ext-env/ext-env.sh}
    ui_sh=${SHALE_UI_ENV_SH:-tests/ui-env/ui-env.sh}
    forge_sh=${SHALE_FORGE_ENV_SH:-tests/forge-env/forge-env.sh}

    # the Matrix suite runs against the stack on the homelab: it needs no container engine and does not take the lock of the
    # podman stacks (the Matrix stack has a lock of its own, `matrix_suite`, #897)
    containers=no
    for suite in $suites; do
      case $suite in matrix_env) ;; *) containers=yes ;; esac
    done
    if [ "$containers" = yes ]; then
      # a second `podman info` right after the first can fail where the first worked: trust the
      # engine the detect step found, and let the stacks themselves show a real problem
      engine=${2:-$(sh "$0" detect)}
      case $engine in
        podman) ;;
        docker)
          SHALE_CALDAV_ENV_COMPOSE=${SHALE_CALDAV_ENV_COMPOSE:-docker-compose}
          SHALE_MAIL_ENV_COMPOSE=${SHALE_MAIL_ENV_COMPOSE:-docker-compose}
          SHALE_FORGEJO_ENV_COMPOSE=${SHALE_FORGEJO_ENV_COMPOSE:-docker-compose}
          SHALE_ZAMMAD_ENV_COMPOSE=${SHALE_ZAMMAD_ENV_COMPOSE:-docker-compose}
          SHALE_XWIKI_ENV_COMPOSE=${SHALE_XWIKI_ENV_COMPOSE:-docker-compose}
          SHALE_ZAMMAD_ENV_ENGINE=docker
          SHALE_FORGE_ENV_COMPOSE=${SHALE_FORGE_ENV_COMPOSE:-docker-compose}
          SHALE_FORGE_ENV_ENGINE=docker
          export SHALE_FORGE_ENV_COMPOSE SHALE_FORGE_ENV_ENGINE
          SHALE_PAPERLESS_ENV_COMPOSE=${SHALE_PAPERLESS_ENV_COMPOSE:-docker-compose}
          SHALE_NETBOX_ENV_COMPOSE=${SHALE_NETBOX_ENV_COMPOSE:-docker-compose}
          SHALE_IMMICH_ENV_COMPOSE=${SHALE_IMMICH_ENV_COMPOSE:-docker-compose}
          SHALE_KITCHENOWL_ENV_COMPOSE=${SHALE_KITCHENOWL_ENV_COMPOSE:-docker-compose}
          export SHALE_NETBOX_ENV_COMPOSE SHALE_IMMICH_ENV_COMPOSE SHALE_KITCHENOWL_ENV_COMPOSE
          SHALE_MAIL_ENV_ENGINE=docker
          SHALE_TEX_ENV_ENGINE=docker
          SHALE_SMB_ENV_ENGINE=docker
          SHALE_EXT_ENV_ENGINE=docker
          export SHALE_XWIKI_ENV_COMPOSE SHALE_PAPERLESS_ENV_COMPOSE SHALE_ZAMMAD_ENV_COMPOSE SHALE_ZAMMAD_ENV_ENGINE SHALE_CALDAV_ENV_COMPOSE SHALE_MAIL_ENV_COMPOSE SHALE_FORGEJO_ENV_COMPOSE SHALE_MAIL_ENV_ENGINE SHALE_TEX_ENV_ENGINE SHALE_SMB_ENV_ENGINE SHALE_EXT_ENV_ENGINE
          ;;
        *) echo "no container engine is usable here" >&2; exit 1 ;;
      esac
      echo "Using $engine."
      # held for the whole run, children (the helpers, cargo and its tests) see it by SHALE_ENV_LOCK_TOKEN
      shale_env_lock
    else
      echo "No container engine is needed for: $suites"
    fi

    # the TeX suites keep the log of every failed compile here (#327): a failure that does not come again can still be read
    failed_logs=${SHALE_TEX_FAILED_LOGS:-target/tex-failed-logs}
    case $failed_logs in /*) ;; *) failed_logs=$PWD/$failed_logs ;; esac
    rm -rf "$failed_logs"
    mkdir -p "$failed_logs"
    SHALE_TEX_FAILED_LOGS=$failed_logs
    export SHALE_TEX_FAILED_LOGS

    # the parts of the run (the stack starts, the image build, the suites) run as background jobs of this shell (#448):
    # start_job <name> <command…> writes the output to $wd/<name>.log, the seconds to <name>.sec and the exit code
    # to <name>.rc (last, so a log is complete when its .rc is there). A job is a child of the holder of the lock
    # (DEV-034): it sees SHALE_ENV_LOCK_TOKEN and does not wait for it.
    wd=$(mktemp -d)
    job_pids=""
    start_job() {
      _job=$1; shift
      (
        _t0=$(date +%s)
        _rc=0
        "$@" > "$wd/$_job.log" 2>&1 || _rc=$?
        echo $(($(date +%s) - _t0)) > "$wd/$_job.sec"
        echo "$_rc" > "$wd/$_job.rc.tmp"
        mv "$wd/$_job.rc.tmp" "$wd/$_job.rc"
      ) &
      job_pids="$job_pids $!"
    }
    # the polling interval; the self-test (scripts/test-env-tests.sh) shortens it with SHALE_ENV_TESTS_NAP (#672)
    nap() { sleep "${SHALE_ENV_TESTS_NAP:-0.2}" 2>/dev/null || sleep 1; }
    # collect <name>…: waits for the jobs and prints the log of each one when it ended (one after another, never interleaved);
    # then the stacks that no suite needs any more go down (only while the suites run: $suites_run)
    collect() {
      _pending=$*
      while [ -n "$_pending" ]; do
        _still=""
        for _job in $_pending; do
          if [ -f "$wd/$_job.rc" ]; then
            echo "===== $_job: exit $(cat "$wd/$_job.rc"), $(cat "$wd/$_job.sec") s ====="
            cat "$wd/$_job.log"
          else
            _still="$_still $_job"
          fi
        done
        # nothing else of this run waits for a take-down, so the ended suites of one round are looked at together
        if [ "$suites_run" = yes ] && [ "$_still" != " $_pending" ] && [ -n "$_still" ]; then down_unused "$_still"; fi
        _pending=${_still# }
        if [ -n "$_pending" ]; then nap; fi
      done
      job_pids=""
    }
    # the jobs of <names> that did not end with 0
    failed_of() {
      for _job in "$@"; do
        if [ "$(cat "$wd/$_job.rc")" != 0 ]; then printf ' %s' "$_job"; fi
      done
    }
    kill_tree() {
      for _child in $(pgrep -P "$1" 2>/dev/null); do kill_tree "$_child"; done
      kill "$1" 2>/dev/null || true
    }

    # the two copies of the Forgejo stack (DEV-196): <up|reset|status> of one, always with all three settings, so that nothing in the
    # caller's environment can point a `reset` at another project
    forgejo_plain() { env SHALE_FORGEJO_ENV_PROJECT=shale-forgejo-env SHALE_FORGEJO_ENV_PORT=13000 SHALE_FORGEJO_ENV_HTTPS=no sh "$forgejo_sh" "$1"; }
    forgejo_https() { env SHALE_FORGEJO_ENV_PROJECT=shale-forgejo-https SHALE_FORGEJO_ENV_PORT=15000 SHALE_FORGEJO_ENV_HTTPS=yes sh "$forgejo_sh" "$1"; }
    # one after the other: `up` takes the machine lock, and both copies use the certificates of tests/forgejo-env/certs/
    forgejo_up() { forgejo_plain up && forgejo_https up; }

    # reset_stack <name>: takes one stack down, if this run may have started it (its `need_…`)
    reset_stack() {
      case $1 in
        caldav) [ "$need_caldav" != yes ] || sh "$caldav_sh" reset ;;
        mail) [ "$need_mail" != yes ] || sh "$mail_sh" reset ;;
        forgejo) if [ "$need_forgejo" = yes ]; then _frc=0; forgejo_plain reset || _frc=1; forgejo_https reset || _frc=1; return "$_frc"; fi ;;
        smb) [ "$need_smb" != yes ] || sh "$smb_sh" reset ;;
        zammad) [ "$need_zammad" != yes ] || sh "$zammad_sh" reset ;;
        xwiki) [ "$need_xwiki" != yes ] || sh "$xwiki_sh" reset ;;
        paperless) [ "$need_paperless" != yes ] || sh "$paperless_sh" reset ;;
        netbox) [ "$need_netbox" != yes ] || sh "$netbox_sh" reset ;;
        immich) [ "$need_immich" != yes ] || sh "$immich_sh" reset ;;
        kitchenowl) [ "$need_kitchenowl" != yes ] || sh "$kitchenowl_sh" reset ;;
        # one stack serves both forge suites (FRG-220)
        forge) if [ "$need_forge" = yes ] || [ "$need_gitlab" = yes ]; then sh "$forge_sh" reset; fi ;;
      esac
    }
    all_stacks="caldav mail forgejo smb zammad xwiki paperless netbox immich kitchenowl forge"
    down() {
      for _stack in $all_stacks; do
        case " $gone " in *" $_stack "*) ;; *) reset_stack "$_stack" >/dev/null 2>&1 || true ;; esac
      done
      # the internal network of the UI tests and its helper containers (the stacks above are only disconnected from it)
      if [ "$need_ui" = yes ]; then bash "$ui_sh" down >/dev/null 2>&1 || true; fi
    }
    # the suites that use a stack (DEV-034). The UI tests may attach any stack, so every stack waits for them.
    users_of() {
      case $1 in
        caldav) echo "addon_caldav::env_tests ui_env" ;;
        mail) echo "mail_env ui_env" ;;
        forgejo) echo "forgejo_env ui_env" ;;
        smb) echo "smb_fuse_env ui_env" ;;
        zammad) echo "zammad::env_tests ui_env" ;;
        xwiki) echo "xwiki_env ui_env" ;;
        paperless) echo "dms::env_tests ui_env" ;;
        netbox) echo "netbox_env ui_env" ;;
        immich) echo "immich_env ui_env" ;;
        kitchenowl) echo "kitchenowl_env ui_env" ;;
        forge) echo "forge_env forge_gitlab_env ui_env" ;;
      esac
    }
    # down_unused <running suites>: takes every stack down that none of them uses, so its memory is free while the others still
    # run (#1936). A stack counts as gone only when its `reset` said so; any other is taken down again at the end.
    gone=""
    suites_run=no
    down_unused() {
      for _stack in $all_stacks; do
        case " $gone " in *" $_stack "*) continue ;; esac
        _used=no
        for _user in $(users_of "$_stack"); do
          case " $1 " in *" $_user "*) _used=yes ;; esac
        done
        if [ "$_used" = no ] && reset_stack "$_stack" >/dev/null 2>&1; then gone="$gone $_stack"; fi
      done
    }
    cleanup() {
      # once, and to its end: a second signal (land.sh stops the whole tree of its checks) neither starts it again nor ends the
      # commands that take the stacks down (#1936)
      trap - EXIT
      trap '' INT TERM
      # an interrupt: a background job ignores SIGINT, so stop the jobs and what they started
      for _pid in $job_pids; do kill_tree "$_pid"; done
      # and wait until they are gone (their EXIT traps free the Matrix lock and take away its note): a `run` that returned while
      # a job was still ending left the lock held for a moment (#1170). A job that ignores TERM is killed after 10 s.
      for _pid in $job_pids; do
        _n=0
        while kill -0 "$_pid" 2>/dev/null; do
          _n=$((_n + 1))
          if [ "$_n" -gt 100 ]; then kill -KILL "$_pid" 2>/dev/null || true; break; fi
          sleep 0.1
        done
      done
      down
      rm -rf "$wd"
    }
    trap cleanup EXIT
    trap 'cleanup; exit 1' INT TERM
    # a failed run on a reused host may have left containers behind
    down

    # everything cargo builds for the suites, and the Matrix settings the seeding tool shares with the tests. By default it runs
    # after the stacks are up, so the start of the stacks (image pulls, Zammad's minutes) overlaps nothing but is not slowed
    # by it. SHALE_ENV_TESTS_BUILD_FIRST=yes (the tag CI, ci.yml) runs it BEFORE any stack starts: on the arm64 runner rustc was
    # killed (SIGKILL, out of memory) while it built `shale` next to the running stacks, Zammad among them (#1087)
    build_all() {
    # the Matrix settings (CHAT-240, #1103): `matrix_settings`, defined at the top
    if [ "$need_matrix" = yes ]; then matrix_settings; fi

    # the warm-up (DEV-035, #462): ONE cargo before the suites go at the same time. In a fresh container the toolchain of
    # rust-toolchain.toml is not installed yet, and several cargo calls at once make rustup install it at the same time
    # (they fail renaming the downloaded files); this one installs it and builds the test binary once, so the suites only run it
    # (the extension suite needs no cargo)
    if [ "$suites" != extension_env ]; then
      # BUILD-084: the programs first, on their own. The tests need them, and `cargo test` would compile the program and the test
      # build of `shale` side by side, more memory than the CI job has. `--examples` turns the features of the dev-dependencies on,
      # so the warm-up below reuses what is built here (the dependencies still compile in parallel)
      echo "Warming up cargo: cargo build --locked --bins --examples"
      if ! cargo build --locked --bins --examples > "$wd/programs.log" 2>&1; then
        cat "$wd/programs.log"
        echo "the cargo build of the programs (cargo build --locked --bins --examples) failed: no suite was started" >&2
        exit 1
      fi
      echo "Warming up cargo: cargo test --locked --no-run"
      # the test binaries are listed in the JSON on stdout (the diagnostics are rendered on stderr, so the log stays readable)
      if ! cargo test --locked --no-run --message-format=json-render-diagnostics > "$wd/warmup.json" 2> "$wd/warmup.log"; then
        cat "$wd/warmup.log"
        echo "the cargo warm-up (cargo test --locked --no-run) failed: no suite was started" >&2
        exit 1
      fi
      # no suite runs a test binary of another checkout (#1362)
      if ! check_binaries "$wd/warmup.json"; then
        echo "no suite was started" >&2
        exit 1
      fi
    fi
    # the Matrix suite needs the seeding tool, built once here (the Matrix add-on is a member of the workspace, EXT-180, so the warm-up above is its build)
    if [ "$need_matrix" = yes ]; then
      # the seeding tool (tools/matrix-seed, its own manifest and lock file) is what the verification test with another device
      # starts: built once here, unless SHALE_MATRIX_TEST_SEED_BIN already names one (the test says SKIPPED without it, CHAT-240)
      # the tests that start it as alice, bob or carol need their saved sessions. On a developer's machine they are the ones that
      # seeded the stack (`~/.cache/shale-test/matrix-seed`); in the CI job container they are the CI tenant's own, in
      # `<etc>/ci/state` (#1103), seeded once by hand (`env-tests.sh matrix-seed seed`). Never a copy of another machine's
      # sessions: one device's keys on two machines break its encryption. Without either, the tests that need a second user say
      # SKIPPED: the variable names no file, which also keeps them from a tool that an earlier run left in the cached target dir
      if [ -z "${SHALE_MATRIX_TEST_SEED_BIN:-}" ] && [ "$matrix_tenant" = no ] && [ "${SHALE_MATRIX_TEST_CONFIG_DIR:-}" = "$etc_dir/seed" ] \
        && [ ! -d "${HOME:-/nonexistent}/.cache/shale-test/matrix-seed/bob" ]; then
        echo "Matrix: no saved sessions of the seeded users here, so the tests that need a second user will say SKIPPED (#1103)"
        echo "Matrix: the CI tenant is not seeded: SHALE_TEST_ETC_DIR=<the runner folder mounted as $etc_dir> sh .forgejo/scripts/env-tests.sh matrix-seed seed"
        SHALE_MATRIX_TEST_SEED_BIN=/nonexistent/matrix-seed
        export SHALE_MATRIX_TEST_SEED_BIN
      fi
      if [ -z "${SHALE_MATRIX_TEST_SEED_BIN:-}" ]; then
        seed_target=$(seed_target_dir)
        echo "Building the seeding tool: cargo build --locked --manifest-path tools/matrix-seed/Cargo.toml"
        if ! cargo build --locked --manifest-path tools/matrix-seed/Cargo.toml --target-dir "$seed_target" > "$wd/seed-build.log" 2>&1; then
          cat "$wd/seed-build.log"
          echo "the build of tools/matrix-seed failed: no suite was started" >&2
          exit 1
        fi
        SHALE_MATRIX_TEST_SEED_BIN="$seed_target/debug/matrix-seed"
        export SHALE_MATRIX_TEST_SEED_BIN
      fi
      # the host's part of the suite (`src/extension/chat/env_tests.rs`, EXT-183) starts the real helper `shale-source-matrix` as a child process behind the broker
      # in the sandbox, as the app does: `cargo test` does not build the binary of the crate's `[[bin]]` for it, so it is built here once, with the manifest that
      # `crates/shale-addon-matrix/build.rs` puts beside it, in the folder the host looks in for a shipped helper in a development build
      echo "Building the Matrix helper: cargo build --locked -p shale-addon-matrix"
      if ! cargo build --locked -p shale-addon-matrix > "$wd/matrix-helper-build.log" 2>&1; then
        cat "$wd/matrix-helper-build.log"
        echo "the build of the helper shale-source-matrix failed: no suite was started" >&2
        exit 1
      fi
    fi

    # the Zammad suite runs the real helper `shale-source-zammad` as a child process in the sandbox (EXT-109): `cargo test` does not build
    # the binary of a dev-dependency, so it is built here once, with the manifest that `crates/shale-addon-zammad/build.rs` puts beside it,
    # in the folder the host looks in for a shipped helper in a development build
    if [ "$need_zammad" = yes ]; then
      echo "Building the Zammad helper: cargo build --locked -p shale-addon-zammad"
      if ! cargo build --locked -p shale-addon-zammad > "$wd/zammad-helper-build.log" 2>&1; then
        cat "$wd/zammad-helper-build.log"
        echo "the build of the helper shale-source-zammad failed: no suite was started" >&2
        exit 1
      fi
    fi

    # the NetBox, Immich and KitchenOwl suites run their helpers as the real programs too
    if [ "$need_netbox" = yes ]; then
      echo "Building the NetBox helper: cargo build --locked -p shale-addon-netbox"
      if ! cargo build --locked -p shale-addon-netbox > "$wd/netbox-helper-build.log" 2>&1; then
        cat "$wd/netbox-helper-build.log"
        echo "the build of the helper shale-source-netbox failed: no suite was started" >&2
        exit 1
      fi
    fi
    if [ "$need_immich" = yes ]; then
      echo "Building the Immich helper: cargo build --locked -p shale-addon-immich"
      if ! cargo build --locked -p shale-addon-immich > "$wd/immich-helper-build.log" 2>&1; then
        cat "$wd/immich-helper-build.log"
        echo "the build of the helper shale-source-immich failed: no suite was started" >&2
        exit 1
      fi
    fi
    if [ "$need_kitchenowl" = yes ]; then
      echo "Building the KitchenOwl helper: cargo build --locked -p shale-addon-kitchenowl"
      if ! cargo build --locked -p shale-addon-kitchenowl > "$wd/kitchenowl-helper-build.log" 2>&1; then
        cat "$wd/kitchenowl-helper-build.log"
        echo "the build of the helper shale-source-kitchenowl failed: no suite was started" >&2
        exit 1
      fi
    fi

    # the CalDAV suite does the same with `shale-source-caldav` (EXT-198)
    if [ "$need_caldav_helper" = yes ]; then
      echo "Building the CalDAV helper: cargo build --locked -p shale-addon-caldav"
      if ! cargo build --locked -p shale-addon-caldav > "$wd/caldav-helper-build.log" 2>&1; then
        cat "$wd/caldav-helper-build.log"
        echo "the build of the helper shale-source-caldav failed: no suite was started" >&2
        exit 1
      fi
    fi
    }

    if [ "$build_first" = yes ]; then build_all; fi

    # the stacks and the TeX image do not depend on each other: all of them at the same time. The TeX image is no running
    # stack, only built (the current TeX Live, ADR-0020, and the pinned tuda-ci sources); land.sh and a check tag use the
    # cached image (CI keeps podman's storage, ADR-0022), the weekly run and release tags rebuild it without the cache
    refresh=""
    if [ "${SHALE_ENV_TESTS_TEX_REFRESH:-no}" = yes ]; then refresh="--refresh"; fi
    stacks=""
    if [ "$need_caldav" = yes ]; then start_job up-caldav sh "$caldav_sh" up; stacks="$stacks up-caldav"; fi
    if [ "$need_mail" = yes ]; then start_job up-mail sh "$mail_sh" up; stacks="$stacks up-mail"; fi
    if [ "$need_forgejo" = yes ]; then start_job up-forgejo forgejo_up; stacks="$stacks up-forgejo"; fi
    if [ "$need_zammad" = yes ]; then start_job up-zammad sh "$zammad_sh" up; stacks="$stacks up-zammad"; fi
    if [ "$need_xwiki" = yes ]; then start_job up-xwiki sh "$xwiki_sh" up; stacks="$stacks up-xwiki"; fi
    if [ "$need_paperless" = yes ]; then start_job up-paperless sh "$paperless_sh" up; stacks="$stacks up-paperless"; fi
    if [ "$need_netbox" = yes ]; then start_job up-netbox sh "$netbox_sh" up; stacks="$stacks up-netbox"; fi
    if [ "$need_immich" = yes ]; then start_job up-immich sh "$immich_sh" up; stacks="$stacks up-immich"; fi
    if [ "$need_kitchenowl" = yes ]; then start_job up-kitchenowl sh "$kitchenowl_sh" up; stacks="$stacks up-kitchenowl"; fi
    # the three small forges for `forge_env`, GitLab CE too for `forge_gitlab_env`: one `up` for both (they share the project and the tokens file)
    forge_names=""
    if [ "$need_forge" = yes ]; then forge_names="forgejo lts gitea"; fi
    if [ "$need_gitlab" = yes ]; then forge_names="$forge_names gitlab"; fi
    if [ -n "$forge_names" ]; then
      # shellcheck disable=SC2086 # the names are words
      start_job up-forge sh "$forge_sh" up ${forge_names# }
      stacks="$stacks up-forge"
    fi
    # the Samba server, then its rootless FUSE mount (rclone): one job, the mount needs the server
    smb_up() { sh "$smb_sh" up && sh "$smb_sh" fuse-mount; }
    if [ "$need_smb" = yes ]; then start_job up-smb smb_up; stacks="$stacks up-smb"; fi
    prepare=$stacks
    if [ "$need_tex" = yes ]; then start_job tex-build sh "$texenv" build $refresh; prepare="$prepare tex-build"; fi
    # the extension tests (CLIP-016 to CLIP-031, tests/ext-env/): the pinned image and the one npm package, fetched on the
    # first run only (`setup` does nothing when both are there); the tests themselves run with no network
    # (the `xwiki_env` suite also needs them: its browser check of the pushed pages runs in the same image, tests/xwiki-env/browser.sh, XWIKI-170)
    if [ "$need_ext" = yes ] || [ "$need_xwiki" = yes ]; then start_job ext-setup sh "$ext_sh" setup; prepare="$prepare ext-setup"; fi
    # the image of the UI tests (tests/ui-env/, DEV-086): built once here, the tests use it
    if [ "$need_ui" = yes ]; then start_job ui-image bash "$ui_sh" image; prepare="$prepare ui-image"; fi
    # shellcheck disable=SC2086 # the names are words
    collect $prepare
    # shellcheck disable=SC2086
    stacks_failed=$(failed_of $stacks)
    if [ -n "$stacks_failed" ]; then
      echo "a stack did not come up:$stacks_failed" >&2
      if [ "$need_caldav" = yes ]; then sh "$caldav_sh" status || true; fi
      if [ "$need_mail" = yes ]; then sh "$mail_sh" status || true; fi
      if [ "$need_forgejo" = yes ]; then forgejo_plain status || true; forgejo_https status || true; fi
      if [ "$need_smb" = yes ]; then sh "$smb_sh" status || true; fi
      if [ "$need_zammad" = yes ]; then sh "$zammad_sh" status || true; fi
      if [ "$need_xwiki" = yes ]; then sh "$xwiki_sh" status || true; fi
      if [ "$need_paperless" = yes ]; then sh "$paperless_sh" status || true; fi
      if [ "$need_netbox" = yes ]; then sh "$netbox_sh" status || true; fi
      if [ "$need_immich" = yes ]; then sh "$immich_sh" status || true; fi
      if [ "$need_kitchenowl" = yes ]; then sh "$kitchenowl_sh" status || true; fi
      if [ "$need_forge" = yes ] || [ "$need_gitlab" = yes ]; then sh "$forge_sh" status || true; fi
      exit 1
    fi
    if [ "$need_tex" = yes ] && [ -n "$(failed_of tex-build)" ]; then
      echo "the TeX image could not be built" >&2
      exit 1
    fi
    if [ "$need_ui" = yes ] && [ -n "$(failed_of ui-image)" ]; then
      echo "the image of the UI tests could not be built (tests/ui-env/ui-env.sh image)" >&2
      exit 1
    fi
    if { [ "$need_ext" = yes ] || [ "$need_xwiki" = yes ]; } && [ -n "$(failed_of ext-setup)" ]; then
      echo "the extension test environment could not be set up (tests/ext-env/ext-env.sh setup)" >&2
      exit 1
    fi

    # the builds ran before the stacks (SHALE_ENV_TESTS_BUILD_FIRST=yes), or run now (the default)
    if [ "$build_first" != yes ]; then build_all; fi

    # one suite as `cargo test` runs it, with the check that it really ran: a filter that matches nothing "passes"
    run_suite() {
      _slog=$(mktemp "$wd/suite.XXXXXX")
      _src=0
      # one stack or one install per suite: one thread; cargo's own status counts (#1362)
      cargo_logged "$_slog" test --locked --no-fail-fast -- --ignored "$1" --test-threads=1
      if ! passed "$_slog" "$(cargo_rc "$_slog")"; then
        echo "no $1 test passed" >&2
        _src=1
      fi
      rm -f "$_slog" "$_slog.rc"
      return "$_src"
    }
    # the Matrix suite (CHAT-240, #897, #921) runs under the machine-wide Matrix lock (`matrix_lock_take` above, its order among
    # the locks too); no other suite uses a shared homelab server: the rest run in stacks of their own on this machine (they
    # have the podman lock, DEV-034) or need no server. The waiting message goes to the stderr of `run` itself (fd 9), not into
    # the log of the job, which is printed only when the job ends.
    exec 9>&2
    matrix_suite() {
      # in a job of its own (a subshell): the lock is held until the job ends, which a TERM of `run`'s cleanup also does
      trap matrix_lock_drop EXIT
      trap 'matrix_lock_drop; exit 143' TERM
      matrix_lock_take
      _mrc=0
      # fd 8 (the lock) is closed for cargo: a test helper that outlives the job cannot keep it
      run_suite matrix_env 8>&- || _mrc=$?
      return "$_mrc"
    }
    # suites one after another (tex_install and tex_import share one install of TeX Live)
    run_suites() {
      _all=0
      for _s in "$@"; do run_suite "$_s" || _all=1; done
      return "$_all"
    }

    # the suites at the same time, each with its own log: a landing takes as long as its slowest suite (#448). Each one has
    # its own stack, so none shares anything with another; the load is small (they mostly wait for a server), only the
    # TeX compiles of `tex_env` need CPU, with their own thread count
    names=""
    serial=""
    for suite in $suites; do
      case $suite in
        tex_env)
          # shares nothing, so it runs with several threads; a font problem of the image is tried once more on a fresh mirror
          start_job tex_env sh "$0" tex-suite "$tex_threads"
          names="$names tex_env"
          ;;
        extension_env)
          # the Playwright tests of the browser extension, in the pinned image with no network (tests/ext-env/)
          start_job extension_env sh "$0" ext-suite
          names="$names extension_env"
          ;;
        tex_install|tex_import) serial="$serial $suite" ;;
        matrix_env)
          # in a job of its own (a subshell): the lock is held until the job ends
          start_job matrix_env matrix_suite
          names="$names matrix_env"
          ;;
        *)
          start_job "$suite" run_suites "$suite"
          names="$names $suite"
          ;;
      esac
    done
    if [ -n "$serial" ]; then
      # one job, named by its suites joined with +
      serial_name=$(printf '%s' "${serial# }" | tr ' ' '+')
      # shellcheck disable=SC2086 # the names are words
      start_job "$serial_name" run_suites $serial
      names="$names $serial_name"
    fi
    status=0
    suites_run=yes
    # shellcheck disable=SC2086 # the names are words
    collect $names
    # shellcheck disable=SC2086 # the names are words
    suites_failed=$(failed_of $names)
    if [ -n "$suites_failed" ]; then
      echo "FAILED suites:$suites_failed" >&2
      status=1
    fi
    kept=$(ls "$failed_logs" | wc -l)
    if [ "$kept" -gt 0 ]; then
      echo "The TeX logs of $kept failed compiles are kept in $failed_logs:"
      ls -l "$failed_logs"
    fi
    exit "$status"
    ;;

  check-covered)
    # every ignored test is run by a suite of `run` or says who runs it (DEV-173, #1345): one awk reads the tracked files
    root=${2:-.}
    elsewhere="$root/.forgejo/scripts/env-tests-elsewhere.txt"
    [ -f "$elsewhere" ] || elsewhere=/dev/null
    rc=0
    list=$(mktemp)
    trap 'rm -f "$list" "$list.err"' EXIT
    if ! git -C "$root" ls-files -- 'src/*.rs' 'crates/*.rs' 'tests/*.rs' > "$list" 2> "$list.err"; then
      echo "check-covered failed (DEV-173): git could not list the tracked files of $root: $(cat "$list.err")" >&2
      echo "Run it in a git checkout that this user may read (CI: check the owner of the folder, git config safe.directory, and that .git was not left out of the archive)." >&2
      exit 1
    fi
    if [ ! -s "$list" ]; then
      echo "check-covered failed (DEV-173): git lists no tracked .rs file below src/, crates/ or tests/ of $root, so nothing was checked: run it in the root of the checkout." >&2
      exit 1
    fi
    out=$( (cd "$root" && awk -v suites="$all_suites tex_install tex_import" -v exc="$elsewhere" '
      function trim(x) { sub(/^[ \t]+/, "", x); sub(/[ \t]+$/, "", x); return x }
      function bad(m) { print m; nbad++ }
      BEGIN {
        ns = split(suites, S, " "); nt = 0
        # the default members of the root Cargo.toml (the list may stand on several lines)
        while ((getline line < "Cargo.toml") > 0) {
          if (line ~ /^default-members/) inb = 1
          if (inb) {
            t = line
            while (match(t, /"[^"]*"/)) { dm[substr(t, RSTART + 1, RLENGTH - 2)] = 1; t = substr(t, RSTART + RLENGTH) }
            if (line ~ /\]/) inb = 0
          }
        }
        # the exceptions: <file>::<test or prefix*> | <reason>
        while ((getline line < exc) > 0) {
          eline++
          if (line ~ /^[ \t]*(#|$)/) continue
          i = index(line, " | ")
          left = trim(i ? substr(line, 1, i - 1) : line)
          j = index(left, "::")
          if (!i || !j || trim(substr(line, i + 3)) == "") { bad(".forgejo/scripts/env-tests-elsewhere.txt line " eline ": \"" line "\" is not `<file>::<test or prefix*> | <who runs it and how>`: fix the line"); continue }
          ne++; ef[ne] = substr(left, 1, j - 1); en[ne] = substr(left, j + 2); el[ne] = eline; hit[ne] = 0
          ep[ne] = (en[ne] ~ /\*$/); if (ep[ne]) sub(/\*$/, "", en[ne])
        }
      }
      {
        f = $0; pend = 0; ln = 0
        if ((getline junk < f) < 0) { bad(f ": tracked by git but cannot be read: restore the file (git checkout -- " f ") or fix its permissions, then run again"); next }
        close(f)
        while ((getline l < f) > 0) {
          ln++
          sub(/^[ \t]+/, "", l)
          if (l ~ /^#\[ignore[ \t]*([]=(]|$)/) { pend = ln; continue }
          if (!pend) continue
          if (l ~ /^(pub(\([a-z]+\))?[ \t]+)?(async[ \t]+)?(unsafe[ \t]+)?fn[ \t]+[A-Za-z0-9_$]+/) {
            fn = l; sub(/^(pub(\([a-z]+\))?[ \t]+)?(async[ \t]+)?(unsafe[ \t]+)?fn[ \t]+/, "", fn); sub(/[^A-Za-z0-9_$].*$/, "", fn)
            found(f, pend, fn); pend = 0
          } else if (l ~ /^(}|mod |struct |impl |use |enum |static |const )/ || ln - pend > 12) {
            bad(f ":" pend ": the #[ignore] has no fn after it that this check can read: put the fn right below its attributes"); pend = 0
          }
        }
        close(f)
      }
      function found(f, at, fn,   p, full, i, k, hits, runner) {
        nt++
        # the unit that cargo test runs: the root package, or a crate that must be a default member
        unit = "."
        if (f ~ /^crates\/[^\/]+\//) { unit = substr(f, 1, 7 + index(substr(f, 8), "/") - 1) }
        if (!(unit in dm) && !(unit in told)) {
          told[unit] = 1
          bad(f ":" at ": " unit " is not in default-members of Cargo.toml, so a plain `cargo test` does not build it and the ignored test " fn " never runs: add \"" unit "\" to default-members")
        }
        # module path from the file path (what cargo matches its filter against, with the fn name)
        p = f
        if (p ~ /^src\//) sub(/^src\//, "", p)
        else if (p ~ /^crates\/[^\/]+\/src\//) sub(/^crates\/[^\/]+\/src\//, "", p)
        else { sub(/^(crates\/[^\/]+\/)?tests\//, "", p); if (p !~ /\//) p = ""; else sub(/^[^\/]+\//, "", p) }
        sub(/\.rs$/, "", p); sub(/(^|\/)(mod|lib|main)$/, "", p); gsub(/\//, "::", p)
        full = (p == "" ? fn : p "::" fn)
        runner = ""
        for (i = 1; i <= ns; i++) if (index(full, S[i])) { runner = S[i]; break }
        hits = 0
        for (k = 1; k <= ne; k++) if (ef[k] == f && (ep[k] ? index(fn, en[k]) == 1 : fn == en[k])) { hit[k]++; hits++ }
        if (runner == "" && !hits)
          bad(f ":" at ": the ignored test " fn " (" full ") is run by no suite of env-tests.sh and is not listed: rename it so that a suite name is part of it, or add the line \"" f "::" fn " | <who runs it and how>\" to .forgejo/scripts/env-tests-elsewhere.txt")
        else if (runner != "" && hits)
          bad(".forgejo/scripts/env-tests-elsewhere.txt: " f "::" fn " is listed, but the suite " runner " runs it: remove the line")
      }
      END {
        for (k = 1; k <= ne; k++) if (!hit[k]) bad(".forgejo/scripts/env-tests-elsewhere.txt line " el[k] ": " ef[k] "::" en[k] (ep[k] ? "*" : "") " matches no ignored test any more: remove the line, or fix the file or the name")
        if (nt == 0) bad("no #[ignore]d test was found in any tracked file, but this repository has some: the check read nothing useful, run it in the root of a complete checkout")
        print "checked " nt " ignored tests"
        exit (nbad > 0)
      }' < "$list")) || rc=$?
    printf '%s\n' "$out" | tail -n 1 >&2
    if [ "$rc" != 0 ]; then
      echo "check-covered failed (DEV-173):" >&2
      printf '%s\n' "$out" | sed '$d' >&2
      exit 1
    fi
    ;;

  *)
    echo "usage: $0 suites <base> <head> | wanted <base> <head> | install-wanted <base> <head> | import-wanted <base> <head> | detect | tex-suite [threads] | ext-suite | check-binaries <json> [<root>] | check-covered [<root>] | run [podman|docker]" >&2
    exit 2
    ;;
esac
