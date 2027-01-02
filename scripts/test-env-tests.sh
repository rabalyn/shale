#!/bin/bash
# Tests the retry of `.forgejo/scripts/env-tests.sh tex-suite` (spec DEV-011, DEV-035, DEV-172, #327): a fake `cargo`
# prints what each run of the tex_env suite says, a fake `tex-env.sh` records what is asked of it.
# It also tests that `suites` picks forgejo_env for the sync wizard, the git credentials, the publish of a vault and tests/forgejo-env (SYNC-066, SITE-062).
# It also tests that the matrix suite finds the Matrix tenant of the CI runner by its path and seeds it with `matrix-seed` (CHAT-560, #1103).
# It also tests `check-covered` (DEV-173, #1345): no ignored test is left out of every run, on fixture trees and on this checkout.
# It also tests the extension suite (extension_env, CLIP-016 to CLIP-031): `suites` names it for extension/ and tests/ext-env/, `run` sets up and runs it without cargo.
#   bash scripts/test-env-tests.sh
set -u
SCRIPT="$(cd "$(dirname "$0")/.." && pwd)/.forgejo/scripts/env-tests.sh"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
FAILED=0
N=0
# the tests use a lock file of their own, never the machine's (DEV-034)
export SHALE_ENV_LOCK_FILE="$TMP/env-stacks.lock"
# the Matrix suite and every other Matrix run have ONE machine-wide lock in the user cache dir (#897, #921); the tests use a file of their own, never the machine's
export SHALE_MATRIX_ENV_LOCK_FILE="$TMP/matrix-env.lock"
unset SHALE_ENV_LOCK_TOKEN
# a `land.sh --all-tests` run must not leak its selection in here
unset SHALE_ENV_TESTS_ALL
# smb_fuse_env needs /dev/fuse and fusermount3 (NET-018): here a character device that exists everywhere and a fake fusermount3
export SHALE_FUSE_DEVICE=/dev/null
# the script polls for its parallel jobs every 0.2 s by default; the fakes end at once, so poll fast (#672)
export SHALE_ENV_TESTS_NAP=0.02
# `run` takes the Matrix test values from the system folder (/etc/shale-test, which the Forgejo job container has) before ~/.config:
# every case gets an empty one, so none reads the machine's real files (#1086)
export SHALE_TEST_ETC_DIR="$TMP/etc-empty"
mkdir -p "$SHALE_TEST_ETC_DIR"

mkdir -p "$TMP/bin"
cat > "$TMP/bin/cargo" <<'CARGO'
#!/bin/sh
# the output of run n is out.n of the scenario folder
n=$(cat "$SCENARIO/cargo.count" 2>/dev/null || echo 0)
n=$((n + 1))
echo "$n" > "$SCENARIO/cargo.count"
echo "$*" >> "$SCENARIO/cargo.args"
cat "$SCENARIO/out.$n"
# cargo's own exit status of run n (#1362): rc.n of the scenario folder, 0 when there is none
exit "$(cat "$SCENARIO/rc.$n" 2>/dev/null || echo 0)"
CARGO
cat > "$TMP/bin/tex-env.sh" <<'TEXENV'
#!/bin/sh
echo "$*" >> "$SCENARIO/texenv.calls"
echo "${SHALE_TEX_ENV_REPOSITORY:-}" >> "$SCENARIO/texenv.repos"
case "$1" in
  build) [ ! -f "$SCENARIO/build.fails" ] ;;
  status) echo "image shale-tex-env: there (TeX Live 2026 from the fake mirror)" ;;
esac
TEXENV
chmod +x "$TMP/bin/cargo" "$TMP/bin/tex-env.sh"

OK='test result: ok. 12 passed; 0 failed; 0 ignored'
OTHER='test tex_env_x ... FAILED
! Undefined control sequence.
test result: FAILED. 11 passed; 1 failed; 0 ignored'
FONT='test tex_env_y ... FAILED
koma-script/scrsize11pt.clo:100: Font \TU/lmr/m/n/10.95=[lmroman10-regular]:+tlig; not loadable: Metric (TFM) file or installed font not found.
test result: FAILED. 11 passed; 1 failed; 0 ignored'
METRIC='test tex_env_z ... FAILED
Package fontspec Error: Metric data not found for lmroman10-regular
test result: FAILED. 11 passed; 1 failed; 0 ignored'

# scenario <name> <exit code> <needle> <cargo runs> <tex-env calls> <first output> [<second output> | build-fails]
scenario() {
  local name=$1 code=$2 needle=$3 runs=$4 calls=$5 first=$6 second=${7:-}
  N=$((N + 1))
  export SCENARIO="$TMP/s$N"
  mkdir -p "$SCENARIO"
  printf '%s\n' "$first" > "$SCENARIO/out.1"
  if [ "$second" = build-fails ]; then touch "$SCENARIO/build.fails"; else printf '%s\n' "$second" > "$SCENARIO/out.2"; fi
  OUT=$(PATH="$TMP/bin:$PATH" SHALE_TEX_ENV_SH="$TMP/bin/tex-env.sh" sh "$SCRIPT" tex-suite 2 2>&1)
  GOT=$?
  local gotruns gotcalls
  gotruns=$(cat "$SCENARIO/cargo.count" 2>/dev/null || echo 0)
  gotcalls=$(paste -sd, "$SCENARIO/texenv.calls" 2>/dev/null)
  if [ "$GOT" = "$code" ] && [ "$gotruns" = "$runs" ] && [ "$gotcalls" = "$calls" ] && printf '%s' "$OUT" | grep -Fq -- "$needle"; then
    echo "ok $N - $name"
  else
    echo "not ok $N - $name (exit $GOT, $gotruns cargo runs, tex-env calls '$gotcalls'): $OUT"
    FAILED=1
  fi
}

scenario "a passing suite runs once and touches no image" 0 "12 passed" 1 "" "$OK"
scenario "a failure that is no font problem is not retried" 1 "no tex_env test passed" 1 "" "$OTHER"
scenario "a font that cannot be loaded says it is the environment, rebuilds on a fresh mirror and the second run passes" 0 "looks like a TeX environment problem, not a code error" 2 "status,build --refresh" "$FONT" "$OK"
scenario "the second run decides: a font failure that stays is a failure" 1 "failed again on the fresh image" 2 "status,build --refresh" "$FONT" "$FONT"
scenario "the metric data wording is a font problem too" 0 "from a fresh mirror" 2 "status,build --refresh" "$METRIC" "$OK"
scenario "an image that cannot be rebuilt is a failure without a second run" 1 "could not be built again" 1 "status,build --refresh" "$FONT" build-fails
scenario "the second run is not retried again, even when it fails differently" 1 "no tex_env test passed" 2 "status,build --refresh" "$FONT" "$OTHER"

# spec: DEV-011, #1362: a log with one binary ok and one FAILED fails, cargo's exit status counts, a font failure next to an ok binary is still retried
TWO_OK="$OK
$OK"
MIXED="$OK
$OTHER"
MIXED_FONT="$OK
$FONT"
scenario "dev_011: a log with every binary ok passes" 0 "12 passed" 1 "" "$TWO_OK"
scenario "dev_011: one ok binary and one FAILED binary fail the suite" 1 "no tex_env test passed" 1 "" "$MIXED"
scenario "dev_011: a font failure next to an ok binary is still retried, and the second run decides" 0 "looks like a TeX environment problem" 2 "status,build --refresh" "$MIXED_FONT" "$OK"
# spec: DEV-172 (#1290): a suite's cargo gets --no-fail-fast (before the `--`), or a failing binary of the root package would hide the
# binaries of the crates that come after it; with one FAILED binary and a later ok one the suite still fails
scenario "dev_172: one FAILED binary and a later ok one fail the suite" 1 "no tex_env test passed" 1 "" "$OTHER
$OK"
if [ "$(cat "$SCENARIO/cargo.args")" = "test --locked --no-fail-fast -- --ignored tex_env --test-threads=2" ]; then
  echo "ok - dev_172: tex-suite calls cargo with --no-fail-fast before the --"
else
  echo "not ok - dev_172: tex-suite cargo arguments: $(cat "$SCENARIO/cargo.args")"
  FAILED=1
fi
# cargo exits non-zero although every line says ok (a build or harness error after the tests): not a pass
N=$((N + 1))
export SCENARIO="$TMP/s$N"
mkdir -p "$SCENARIO"
printf '%s\n' "$OK" > "$SCENARIO/out.1"
echo 101 > "$SCENARIO/rc.1"
OUT=$(PATH="$TMP/bin:$PATH" SHALE_TEX_ENV_SH="$TMP/bin/tex-env.sh" sh "$SCRIPT" tex-suite 2 2>&1)
GOT=$?
if [ "$GOT" = 1 ] && printf '%s' "$OUT" | grep -Fq "no tex_env test passed"; then
  echo "ok $N - dev_011: a non-zero exit status of cargo fails the suite even when the log says ok"
else
  echo "not ok $N - dev_011: a non-zero exit status of cargo was accepted (exit $GOT): $OUT"
  FAILED=1
fi

# spec: DEV-025: the mirror variable of the environment reaches the build of the fresh image
SHALE_TEX_ENV_REPOSITORY=https://mirror.example.test/tlnet scenario "dev_025: SHALE_TEX_ENV_REPOSITORY reaches tex-env.sh build" 0 "from a fresh mirror" 2 "status,build --refresh" "$FONT" "$OK"
if [ "$(tail -n 1 "$SCENARIO/texenv.repos")" = "https://mirror.example.test/tlnet" ]; then
  echo "ok - dev_025: the build saw the mirror"
else
  echo "not ok - dev_025: the build did not see SHALE_TEX_ENV_REPOSITORY"
  FAILED=1
fi

# --- the guard against a test binary of another checkout (`check-binaries`, DEV-011, #1362) ---
# a fake checkout (its path has a space, like some real ones), a fake binary that has the manifest dir of ITS checkout baked in, and
# the JSON that `cargo test --no-run --message-format=json` prints for it
GUARD="$TMP/guard"
mkdir -p "$GUARD/this checkout" "$GUARD/other checkout"
# a checkout has a Cargo.toml: the guard ignores other strings that end in the same words (a URL, a relative path)
: > "$GUARD/other checkout/Cargo.toml"
GROOT="$GUARD/this checkout"
guard_bin() { # <file> <root it was built from>
  printf 'ELF\000junk\000%s/crates/shale-addon-latex\000more\000%s/docs/userguide\000tail\n' "$2" "$2" > "$1"
  printf '{"reason":"compiler-artifact","executable":"%s","target":{"src_path":"%s/src/lib.rs"}}\n{"reason":"build-finished","success":true}\n' "$1" "$GROOT" > "$1.json"
}
guard_bin "$GUARD/own-bin" "$GROOT"
guard_bin "$GUARD/foreign-bin" "$GUARD/other checkout"
OUT=$(sh "$SCRIPT" check-binaries "$GUARD/own-bin.json" "$GROOT" 2>&1); GOT=$?
if [ "$GOT" = 0 ] && [ -z "$OUT" ]; then echo "ok - dev_011: a test binary of this checkout is accepted"; else echo "not ok - dev_011: own binary refused (exit $GOT): $OUT"; FAILED=1; fi
OUT=$(sh "$SCRIPT" check-binaries "$GUARD/foreign-bin.json" "$GROOT" 2>&1); GOT=$?
if [ "$GOT" = 1 ] && printf '%s' "$OUT" | grep -Fq "REFUSED: the test binary $GUARD/foreign-bin was built from another checkout: $GUARD/other checkout" \
  && printf '%s' "$OUT" | grep -Fq "This checkout is $GROOT" && printf '%s' "$OUT" | grep -Fq "target dir of this checkout"; then
  echo "ok - dev_011: a test binary of another checkout is refused, with that checkout and what to do"
else
  echo "not ok - dev_011: foreign binary (exit $GOT): $OUT"; FAILED=1
fi
printf 'ELF\000%s/crates/shale-addon-latex\000https://example.org/blob/main/crates/shale-x\000../../crates/shale-y\000\n' "$GROOT" > "$GUARD/strings-bin"
printf '{"reason":"compiler-artifact","executable":"%s"}\n' "$GUARD/strings-bin" > "$GUARD/strings-bin.json"
if sh "$SCRIPT" check-binaries "$GUARD/strings-bin.json" "$GROOT" >/dev/null 2>&1; then echo "ok - dev_011: a URL or a relative path that ends in crates/shale-x is no other checkout"; else echo "not ok - dev_011: a URL or relative path was taken for another checkout"; FAILED=1; fi
printf 'ELF\000x//%s/crates/shale-addon-latex\000\n' "${GROOT#/}" > "$GUARD/slashes-bin"
printf '{"reason":"compiler-artifact","executable":"%s"}\n' "$GUARD/slashes-bin" > "$GUARD/slashes-bin.json"
if sh "$SCRIPT" check-binaries "$GUARD/slashes-bin.json" "$GROOT" >/dev/null 2>&1; then echo "ok - dev_011: the path of this checkout after a slash of the string before it is still this checkout"; else echo "not ok - dev_011: extra slashes before the path made it another checkout"; FAILED=1; fi
printf 'no json here\n' > "$GUARD/none.json"
if sh "$SCRIPT" check-binaries "$GUARD/none.json" "$GROOT" >/dev/null 2>&1; then echo "ok - dev_011: no executable in the cargo output, nothing to refuse"; else echo "not ok - dev_011: an output without executables was refused"; FAILED=1; fi

# --- which suites a change needs (`suites`, `wanted`; spec DEV-011, FORGE-011, #447) ---
REPO="$TMP/repo"
git init -q "$REPO"
git -C "$REPO" config user.email t@example.test
git -C "$REPO" config user.name t
git -C "$REPO" commit -q --allow-empty -m base
BASE=$(git -C "$REPO" rev-parse HEAD)
# the script works in the repository two folders above it: use a copy inside the test repository
mkdir -p "$REPO/.forgejo/scripts"
cp "$SCRIPT" "$REPO/.forgejo/scripts/env-tests.sh"
# it sources the stack lock of #420 from tests/: copy that too
mkdir -p "$REPO/tests"
cp "$(dirname "$SCRIPT")/../../tests/env-lock.sh" "$REPO/tests/env-lock.sh"
git -C "$REPO" add -A
git -C "$REPO" commit -q -m script
BASE=$(git -C "$REPO" rev-parse HEAD)
REPO_SCRIPT="$REPO/.forgejo/scripts/env-tests.sh"
# suites_case <name> <expected suites> <file>…: a commit that touches the files
suites_case() {
  local name=$1 want=$2 f
  shift 2
  git -C "$REPO" reset -q --hard "$BASE"
  for f in "$@"; do mkdir -p "$REPO/$(dirname "$f")"; echo "# x" >> "$REPO/$f"; done
  git -C "$REPO" add -A
  git -C "$REPO" commit -q -m change
  local got wanted exp_wanted=yes
  got=$(cd "$REPO" && sh "$REPO_SCRIPT" suites "$BASE" HEAD)
  wanted=$(cd "$REPO" && sh "$REPO_SCRIPT" wanted "$BASE" HEAD)
  [ -z "$want" ] && exp_wanted=no
  if [ "$got" = "$want" ] && [ "$wanted" = "$exp_wanted" ]; then
    echo "ok - dev_011: suites $name"
  else
    echo "not ok - dev_011: suites $name (got '$got', wanted '$wanted', expected '$want')"
    FAILED=1
  fi
}
ALL="addon_caldav::env_tests mail_env tex_env forgejo_env smb_fuse_env extension_env matrix_env zammad::env_tests dms::env_tests netbox_env immich_env kitchenowl_env xwiki_env forge_env ui_env"
suites_case "CalDAV code" "addon_caldav::env_tests" src/calendar/ui.rs
# forge_042: the full check (`land.sh --all-tests`) runs every suite and the heavy TeX ones, whatever changed
full=$(cd "$REPO" && SHALE_ENV_TESTS_ALL=yes sh "$REPO_SCRIPT" suites HEAD HEAD)
heavy=$(cd "$REPO" && SHALE_ENV_TESTS_ALL=yes sh "$REPO_SCRIPT" install-wanted HEAD HEAD)$(cd "$REPO" && SHALE_ENV_TESTS_ALL=yes sh "$REPO_SCRIPT" import-wanted HEAD HEAD)
if [ "$full" = "$ALL" ] && [ "$heavy" = yesyes ]; then
  echo "ok - forge_042: SHALE_ENV_TESTS_ALL=yes selects every suite, the TeX install and the set downloads"
else
  echo "not ok - forge_042: SHALE_ENV_TESTS_ALL=yes (suites '$full', install+import '$heavy')"
  FAILED=1
fi
suites_case "CalDAV environment" "addon_caldav::env_tests" tests/caldav-env/caldav-env.sh
suites_case "the CalDAV add-on, its host-side suite and its helper crate" "addon_caldav::env_tests" src/addon_caldav/env_tests/store.rs
suites_case "mail code (src/mail.rs)" "mail_env" src/mail.rs
suites_case "mail code (src/mail/)" "mail_env" src/mail/imap.rs
suites_case "mail environment" "mail_env" tests/mail-env/mail-env.sh
suites_case "TeX code" "tex_env" src/pdf/tex/build.rs
suites_case "TeX assets" "tex_env" assets/tex/sets/x.txt
suites_case "the LaTeX add-on and its host side" "tex_env" crates/shale-addon-latex/src/compile.rs src/latex_engine.rs
suites_case "TeX environment" "tex_env" tests/tex-env/tex-env.sh
suites_case "the sync wizard" "forgejo_env" src/gitsync/wizard/ui.rs
suites_case "the git hosts of the core" "forgejo_env" src/git/host/api.rs
suites_case "the git credentials" "forgejo_env" src/git/credentials.rs
suites_case "the Forgejo environment" "forgejo_env" tests/forgejo-env/forgejo-env.sh
suites_case "the askpass fake keyring" "forgejo_env" tests/askpass/secret-tool
suites_case "the publish of a vault" "forgejo_env" src/site_export/publish/env_tests.rs
suites_case "the LFS code of git sync" "forgejo_env" src/git/lfs.rs
suites_case "Shale's LFS transfer" "forgejo_env" src/git/lfs/transfer.rs
suites_case "the file transfers of curl" "forgejo_env" src/http_curl/file.rs
suites_case "other git sync code needs none" "" src/git/detect.rs
suites_case "CalDAV and TeX together, in a fixed order" "addon_caldav::env_tests tex_env" src/pdf/tex/a.rs src/calendar/b.rs
suites_case "CalDAV, mail, TeX, Forgejo, Samba, the extension, Matrix, Zammad, Paperless, NetBox, Immich, KitchenOwl, XWiki and the UI tests together" "$ALL" src/calendar/b.rs src/mail/c.rs tests/tex-env/d src/gitsync/wizard/e.rs tests/smb-env/f extension/h.js tests/ui-env/i crates/shale-addon-matrix/src/g.rs src/addon_zammad/h.rs src/addon_xwiki/i.rs src/dms/j.rs crates/shale-addon-forge/src/k.rs crates/shale-addon-netbox/src/l.rs tests/immich-env/m crates/shale-addon-kitchenowl/src/n.rs
suites_case "the Zammad add-on, its host-side suite and its helper crate" "zammad::env_tests" src/addon_zammad/env_tests.rs
suites_case "the layout merge of the host" "zammad::env_tests" src/addons/layout_note/write.rs
suites_case "the Zammad helper crate" "zammad::env_tests" crates/shale-addon-zammad/src/sync.rs
suites_case "the Zammad environment" "zammad::env_tests" tests/zammad-env/zammad-env.sh
suites_case "the Paperless client code" "dms::env_tests" src/dms/client.rs
suites_case "the Paperless env suite" "dms::env_tests" src/dms/env_tests.rs
suites_case "the Paperless environment" "dms::env_tests" tests/paperless-env/paperless-env.sh
suites_case "the NetBox add-on crate (DEV-223)" "netbox_env" crates/shale-addon-netbox/src/lib.rs
suites_case "the NetBox environment" "netbox_env" tests/netbox-env/netbox-env.sh
suites_case "the Immich add-on crate (DEV-224)" "immich_env" crates/shale-addon-immich/src/lib.rs
suites_case "the Immich environment" "immich_env" tests/immich-env/immich-env.sh
suites_case "the KitchenOwl add-on crate (DEV-243)" "kitchenowl_env" crates/shale-addon-kitchenowl/src/lib.rs
suites_case "the KitchenOwl environment" "kitchenowl_env" tests/kitchenowl-env/kitchenowl-env.sh
suites_case "the host side of the add-ons' env suites names all three" "netbox_env immich_env kitchenowl_env" src/link_env_tests/mod.rs
suites_case "the engine of shared lists names the KitchenOwl suite (DEV-243)" "kitchenowl_env" src/extension/lists/changes.rs
suites_case "the XWiki add-on code" "xwiki_env" src/addon_xwiki/cli_tests.rs
suites_case "the XWiki helper crate" "xwiki_env" crates/shale-addon-xwiki/src/writer.rs
suites_case "the move of the XWiki export" "zammad::env_tests xwiki_env" src/addons/migrate_xwiki.rs
suites_case "the XWiki env suite" "xwiki_env" src/xwiki_env_tests/export.rs
suites_case "the XWiki env recorder" "xwiki_env" src/xwiki_env_tests/recorder.rs
suites_case "the XWiki environment" "xwiki_env" tests/xwiki-env/xwiki-env.sh
suites_case "the forge add-on crate" "forge_env" crates/shale-addon-forge/src/engine.rs
suites_case "the contract cases of the forge add-on" "forge_env" crates/shale-addon-forge/tests/env.rs
suites_case "the host's seam of the forge add-on" "forge_env" src/extension/forge.rs
suites_case "the forge environment" "forge_env" tests/forge-env/forge-env.sh
suites_case "the seeder of the forge environment" "forge_env" tests/forge-env/seed_forge.py
suites_case "the live test needs no suite (it is in none, FRG-223) but its crate does" "forge_env" crates/shale-addon-forge/tests/github_live.rs
suites_case "a change never names the GitLab suite, only a person does (FRG-220)" "forge_env" tests/forge-env/compose.yaml crates/shale-addon-forge/src/sync.rs
suites_case "Zammad and XWiki together, in a fixed order" "zammad::env_tests xwiki_env" tests/xwiki-env/compose.yaml src/addon_zammad/a.rs
suites_case "mail, the Matrix client and Zammad together, in a fixed order" "mail_env matrix_env zammad::env_tests" src/addon_zammad/a.rs crates/shale-addon-matrix/src/b.rs src/mail/c.rs
suites_case "the SMB storage checks" "smb_fuse_env" src/netshare_env_tests.rs
suites_case "the atomic save code" "smb_fuse_env" src/fsutil.rs
suites_case "the atomic save code, in the file crate the program and the add-ons share" "smb_fuse_env" crates/shale-fsio/src/lib.rs
suites_case "the vault code" "smb_fuse_env" src/vault.rs
suites_case "the UI test environment (ui_env, DEV-084)" "ui_env" tests/ui-env/ui-env.sh
suites_case "the screenshot script (ui_env, DEV-087)" "ui_env" docs/screenshots/regen.sh
suites_case "the UI test runner (ui_env, DEV-089)" "ui_env" scripts/ui-tests.sh
suites_case "the scenarios of the UI tests (ui_env, DEV-088)" "ui_env" tests/ui/smoke.conf
suites_case "the tests of the UI test runner (ui_env)" "ui_env" tests/ui_tests_script.rs
suites_case "the Samba environment" "smb_fuse_env" tests/smb-env/smb-env.sh
suites_case "the extension" "extension_env" extension/background.js
suites_case "the extension's test environment" "extension_env" tests/ext-env/lib.mjs
suites_case "the script that makes the signed CRX" "extension_env" scripts/extension-crx.mjs
suites_case "the pack script needs no suite (its Rust test runs anyway)" "" scripts/extension-pack.sh
suites_case "the NFS environment needs none (kernel mount, by hand)" "" tests/nfs-env/nfs-env.sh
suites_case "the Matrix client code" "matrix_env" crates/shale-addon-matrix/src/hub.rs
suites_case "the host side of the chat add-on"  "matrix_env" src/extension/chat/source.rs
suites_case "the Matrix env suite" "matrix_env" crates/shale-addon-matrix/src/env_tests.rs
suites_case "the Matrix seeding tool" "matrix_env" tools/matrix-seed/src/main.rs
suites_case "the lock file (the SDK is in it)" "matrix_env" Cargo.lock
suites_case "mail and the Matrix client together, in a fixed order" "mail_env matrix_env" crates/shale-addon-matrix/src/a.rs src/mail/b.rs
suites_case "the CI workflow runs all of them" "$ALL" .forgejo/workflows/ci.yml
suites_case "env-tests.sh itself runs all of them" "$ALL" .forgejo/scripts/env-tests.sh
suites_case "another file needs none" "" src/editor/x.rs docs/a.md
suites_case "another CI file needs none" "" .forgejo/scripts/check-coverage.sh

# --- the add-on crates: the suites and the package selection (BUILD-054, BUILD-055, #1045) ---
# a map of two fixture add-on crates: `a` keeps its env suite in tests/a-env/, `b` in tests/b-env/
cat > "$TMP/addon-envs.map" <<'MAP'
# comment line, then a blank one

a tests/a-env/ addon_caldav::env_tests package(shale) & test(/^addon_a::/)
b tests/b-env/ mail_env
MAP
export SHALE_ADDON_ENV_MAP="$TMP/addon-envs.map"
# packages_case <name> <expected output> <file>…: a commit that touches the files
packages_case() {
  local name=$1 want=$2 f got
  shift 2
  git -C "$REPO" reset -q --hard "$BASE"
  for f in "$@"; do mkdir -p "$REPO/$(dirname "$f")"; echo "# x" >> "$REPO/$f"; done
  git -C "$REPO" add -A
  git -C "$REPO" commit -q --allow-empty -m change
  got=$(cd "$REPO" && sh "$REPO_SCRIPT" packages "$BASE" HEAD)
  if [ "$got" = "$want" ]; then
    echo "ok - build_055: packages $name"
  else
    echo "not ok - build_055: packages $name (got '$got', expected '$want')"
    FAILED=1
  fi
}
packages_case "one add-on crate with host-side tests: its package and shale" "-p shale-addon-a -p shale" crates/shale-addon-a/src/lib.rs crates/shale-addon-a/Cargo.toml
packages_case "an add-on's mapped env dir: its package" "-p shale-addon-b" tests/b-env/b-env.sh
packages_case "an add-on without host-side tests (b): its package alone, no shale" "-p shale-addon-b" crates/shale-addon-b/src/lib.rs
# filter_case <name> <expected filterset> <file>…: the filterset that goes with the packages (BUILD-055)
filter_case() {
  local name=$1 want=$2 f got
  shift 2
  git -C "$REPO" reset -q --hard "$BASE"
  for f in "$@"; do mkdir -p "$REPO/$(dirname "$f")"; echo "# x" >> "$REPO/$f"; done
  git -C "$REPO" add -A
  git -C "$REPO" commit -q --allow-empty -m change
  got=$(cd "$REPO" && sh "$REPO_SCRIPT" filter "$BASE" HEAD)
  if [ "$got" = "$want" ]; then
    echo "ok - build_055: filter $name"
  else
    echo "not ok - build_055: filter $name (got '$got', expected '$want')"
    FAILED=1
  fi
}
filter_case "an add-on with host-side tests: its crate and its tests in shale" 'package(shale-addon-a) | (package(shale) & test(/^addon_a::/))' crates/shale-addon-a/src/lib.rs
filter_case "its mapped env dir selects the same" 'package(shale-addon-a) | (package(shale) & test(/^addon_a::/))' tests/a-env/x.sh
filter_case "an add-on without host-side tests: its crate only" 'package(shale-addon-b)' crates/shale-addon-b/src/lib.rs
filter_case "two add-ons: the filtersets joined by or" 'package(shale-addon-a) | (package(shale) & test(/^addon_a::/)) | package(shale-addon-b)' crates/shale-addon-a/src/x.rs tests/b-env/x.sh
filter_case "a core change: no filter (everything)" "" crates/shale-addon-a/src/x.rs src/editor/x.rs
filter_case "no change: no filter" ""
packages_case "two add-ons: both packages, in the order of the changed files, and shale for the host-side tests" "-p shale-addon-a -p shale-addon-b -p shale" crates/shale-addon-a/src/x.rs tests/b-env/x.sh
packages_case "an add-on and its own env dir: one package" "-p shale-addon-a -p shale" crates/shale-addon-a/src/x.rs tests/a-env/x.sh
packages_case "the core crate: everything" "--workspace" src/editor/x.rs
packages_case "an add-on and the core: everything" "--workspace" crates/shale-addon-a/src/x.rs src/editor/x.rs
packages_case "the protocol crate: everything" "--workspace" crates/shale-source-protocol/src/lib.rs
packages_case "an add-on and the protocol crate: everything" "--workspace" crates/shale-addon-a/src/x.rs crates/shale-source-protocol/src/lib.rs
packages_case "Cargo.lock: everything" "--workspace" Cargo.lock crates/shale-addon-a/src/x.rs
packages_case "the workspace Cargo.toml: everything" "--workspace" Cargo.toml
packages_case "a script: everything" "--workspace" scripts/land.sh crates/shale-addon-a/src/x.rs
packages_case "the CI workflow: everything" "--workspace" .forgejo/workflows/ci.yml
packages_case "a doc file: everything (any other change tests everything)" "--workspace" docs/a.md
packages_case "an unmapped env dir: everything" "--workspace" tests/c-env/c.sh
packages_case "no change at all: everything" "--workspace"
suites_case "an add-on crate names the suite of its map line" "addon_caldav::env_tests" crates/shale-addon-a/src/lib.rs
suites_case "an add-on's env dir names its suite" "mail_env" tests/b-env/b-env.sh
suites_case "a core suite and an add-on suite together, no duplicate" "addon_caldav::env_tests mail_env" crates/shale-addon-b/src/x.rs src/calendar/y.rs crates/shale-addon-a/src/z.rs
unset SHALE_ADDON_ENV_MAP
packages_case "without a map file an add-on path still selects its package" "-p shale-addon-zz" crates/shale-addon-zz/src/lib.rs
suites_case "without a map file an add-on path names no suite" "" crates/shale-addon-zz/src/lib.rs

# --- `run` starts only the stacks its suites need (#447) ---
mkdir -p "$TMP/runbin"
cat > "$TMP/runbin/cargo" <<'CARGO'
#!/bin/sh
echo "cargo $*" >> "$SCENARIO/calls"
echo "${SHALE_MATRIX_TEST_SEED_BIN:-}" >> "$SCENARIO/seedbins"
# is the Matrix lock held while this cargo runs (#921)? a build must see it free, the suite held
if command -v flock >/dev/null 2>&1 && [ -n "${SHALE_MATRIX_ENV_LOCK_FILE:-}" ]; then
  if flock -n "$SHALE_MATRIX_ENV_LOCK_FILE" true 2>/dev/null; then _st=free; else _st=held; fi
  case "$*" in *--no-run*) _what=warmup ;; *--bins*) _what=programs ;; build*) _what=seedbuild ;; *) _what=suite ;; esac
  echo "$_what $_st" >> "$SCENARIO/lockstate"
fi
if [ -n "${FAKE_FAIL_SEED:-}" ] && [ "$1" = build ]; then echo "seed broke" >&2; exit 101; fi
if [ -n "${FAKE_MX_FAIL:-}" ] && [ "$1" = test ] && [ "$3" != --no-run ] && [ "$4" != --no-run ]; then echo 'test result: FAILED. 0 passed; 1 failed; 0 ignored'; exit 101; fi
if [ -n "${FAKE_MX_HANG:-}" ] && [ "$1" = test ] && [ "$3" != --no-run ] && [ "$4" != --no-run ]; then echo hanging > "$SCENARIO/hanging"; while :; do sleep 0.05; done; fi
# what the seeding tool would find, as the Matrix suite sees it (#975)
case "$*" in *matrix_env*) echo "env_file=${SHALE_MATRIX_TEST_ENV_FILE:-} config_dir=${SHALE_MATRIX_TEST_CONFIG_DIR:-}" >> "$SCENARIO/matrix-vars" ;; esac
case "$*" in *matrix_env*) echo "state=${SHALE_MATRIX_TEST_STATE_DIR:-} manifest=${SHALE_MATRIX_TEST_SEED_MANIFEST:-} recovery=${SHALE_MATRIX_TEST_ALICE_RECOVERY_KEY_FILE:-}" >> "$SCENARIO/matrix-tenant" ;; esac
echo 'test result: ok. 3 passed; 0 failed; 0 ignored'
CARGO
for name in caldav mail tex forgejo smb ui zammad paperless xwiki forge netbox immich kitchenowl; do
  cat > "$TMP/runbin/$name-env.sh" <<'ENVSH'
#!/bin/sh
n=$(basename "$0" -env.sh)
# the two copies of the Forgejo stack (DEV-196): the HTTPS one is logged as `forgejo-https`, and the settings of each call are kept
if [ "$n" = forgejo ]; then
  echo "$1 ${SHALE_FORGEJO_ENV_PROJECT:-} ${SHALE_FORGEJO_ENV_PORT:-} ${SHALE_FORGEJO_ENV_HTTPS:-}" >> "$SCENARIO/copies"
  [ "${SHALE_FORGEJO_ENV_HTTPS:-}" != yes ] || n=forgejo-https
fi
echo "$n $*" >> "$SCENARIO/calls"
ENVSH
done
printf '#!/bin/sh\n' > "$TMP/runbin/fusermount3"
chmod +x "$TMP/runbin/"*

# the seeding tool of the Matrix suite is built into this folder (CHAT-240); the fakes below only log the call
export SHALE_MATRIX_SEED_TARGET=/seed-target
unset SHALE_MATRIX_TEST_SEED_BIN
SEED_BUILD="cargo build --locked --manifest-path tools/matrix-seed/Cargo.toml --target-dir /seed-target"
# the Matrix helper the host part of the suite starts through the broker and the sandbox (EXT-183): built after the seeding tool
MATRIX_HELPER="cargo build --locked -p shale-addon-matrix"

# run_case <name> <expected calls, comma separated> [VAR=value…]: `run` with those variables
# stands in for the real environment in every case: the XWiki suite asks for its setup too, and the CI's build job has no podman
cat > "$TMP/runbin/ext-env.sh" <<'ENVSH'
#!/bin/sh
echo "ext $*" >> "$SCENARIO/calls"
if [ "$1" = test ]; then
  echo "TAP version 13"
  echo "# tests 3"
  echo "# pass ${FAKE_EXT_PASS:-3}"
  echo "# fail ${FAKE_EXT_FAIL:-0}"
  [ "${FAKE_EXT_FAIL:-0}" = 0 ]
fi
ENVSH
chmod +x "$TMP/runbin/ext-env.sh"
export SHALE_EXT_ENV_SH="$TMP/runbin/ext-env.sh"
run_case() {
  local name=$1 want=$2 got code
  shift 2
  N=$((N + 1))
  export SCENARIO="$TMP/r$N"
  mkdir -p "$SCENARIO"
  : > "$SCENARIO/calls"
  OUT=$(env -u SHALE_ENV_TESTS_SUITES "$@" PATH="$TMP/runbin:$PATH" SCENARIO="$SCENARIO" \
    SHALE_CALDAV_ENV_SH="$TMP/runbin/caldav-env.sh" SHALE_MAIL_ENV_SH="$TMP/runbin/mail-env.sh" \
    SHALE_TEX_ENV_SH="$TMP/runbin/tex-env.sh" SHALE_FORGEJO_ENV_SH="$TMP/runbin/forgejo-env.sh" SHALE_SMB_ENV_SH="$TMP/runbin/smb-env.sh" SHALE_UI_ENV_SH="$TMP/runbin/ui-env.sh" SHALE_ZAMMAD_ENV_SH="$TMP/runbin/zammad-env.sh" SHALE_FORGE_ENV_SH="$TMP/runbin/forge-env.sh" SHALE_PAPERLESS_ENV_SH="$TMP/runbin/paperless-env.sh" SHALE_NETBOX_ENV_SH="$TMP/runbin/netbox-env.sh" SHALE_IMMICH_ENV_SH="$TMP/runbin/immich-env.sh" SHALE_KITCHENOWL_ENV_SH="$TMP/runbin/kitchenowl-env.sh" SHALE_XWIKI_ENV_SH="$TMP/runbin/xwiki-env.sh" SHALE_TEX_FAILED_LOGS="$SCENARIO/failed" \
    sh "$SCRIPT" run podman 2>&1)
  code=$?
  # the helpers and the suites run at the same time (#448): the calls are compared as a set, the order is tested below
  got=$(sort "$SCENARIO/calls" | paste -sd,)
  want=$(printf '%s\n' "$want" | tr ',' '\n' | sort | paste -sd,)
  if [ "$code" = 0 ] && [ "$got" = "$want" ]; then
    echo "ok - dev_011: run $name"
  else
    echo "not ok - dev_011: run $name (exit $code): got '$got', expected '$want': $OUT"
    FAILED=1
  fi
}
CAL_UP="caldav up"
MAIL_UP="mail up"
CAL_RUN="cargo test --locked --no-fail-fast -- --ignored addon_caldav::env_tests --test-threads=1"
MAIL_RUN="cargo test --locked --no-fail-fast -- --ignored mail_env --test-threads=1"
TEX_RUN="cargo test --locked --no-fail-fast -- --ignored tex_env --test-threads=4"
FJ_UP="forgejo up,forgejo-https up"
FJ_RUN="cargo test --locked --no-fail-fast -- --ignored forgejo_env --test-threads=1"
FJ_DOWN="forgejo reset,forgejo-https reset"
SMB_UP="smb up,smb fuse-mount"
SMB_RUN="cargo test --locked --no-fail-fast -- --ignored smb_fuse_env --test-threads=1"
SMB_DOWN="smb reset"
CAL_DOWN="caldav reset"
MAIL_DOWN="mail reset"
# the programs on their own before the warm-up (BUILD-084): two calls, always together
WARM="cargo build --locked --bins --examples,cargo test --locked --no-run --message-format=json-render-diagnostics"
MATRIX_RUN="cargo test --locked --no-fail-fast -- --ignored matrix_env --test-threads=1"
ZAM_BUILD="cargo build --locked -p shale-addon-zammad"
CAL_BUILD="cargo build --locked -p shale-addon-caldav"
ZAM_UP="zammad up"
ZAM_RUN="cargo test --locked --no-fail-fast -- --ignored zammad::env_tests --test-threads=1"
ZAM_DOWN="zammad reset"
PAP_UP="paperless up"
PAP_RUN="cargo test --locked --no-fail-fast -- --ignored dms::env_tests --test-threads=1"
PAP_DOWN="paperless reset"
run_case "a Paperless list starts only the Paperless stack, a plain up without the Office profile (DMS-009, DMS-008)" \
  "$WARM,$PAP_DOWN,$PAP_UP,$PAP_RUN,$PAP_DOWN" "SHALE_ENV_TESTS_SUITES=dms::env_tests"
NB_BUILD="cargo build --locked -p shale-addon-netbox"
NB_UP="netbox up"
NB_RUN="cargo test --locked --no-fail-fast -- --ignored netbox_env --test-threads=1"
NB_DOWN="netbox reset"
run_case "a NetBox list builds its helper and starts only the NetBox stack (DEV-223)" \
  "$WARM,$NB_BUILD,$NB_DOWN,$NB_UP,$NB_RUN,$NB_DOWN" "SHALE_ENV_TESTS_SUITES=netbox_env"
IM_BUILD="cargo build --locked -p shale-addon-immich"
IM_UP="immich up"
IM_RUN="cargo test --locked --no-fail-fast -- --ignored immich_env --test-threads=1"
IM_DOWN="immich reset"
run_case "an Immich list builds its helper and starts only the Immich stack (DEV-224)" \
  "$WARM,$IM_BUILD,$IM_DOWN,$IM_UP,$IM_RUN,$IM_DOWN" "SHALE_ENV_TESTS_SUITES=immich_env"
KO_BUILD="cargo build --locked -p shale-addon-kitchenowl"
KO_UP="kitchenowl up"
KO_RUN="cargo test --locked --no-fail-fast -- --ignored kitchenowl_env --test-threads=1"
KO_DOWN="kitchenowl reset"
run_case "a KitchenOwl list builds its helper and starts only the KitchenOwl stack (DEV-243)" \
  "$WARM,$KO_BUILD,$KO_DOWN,$KO_UP,$KO_RUN,$KO_DOWN" "SHALE_ENV_TESTS_SUITES=kitchenowl_env"
XW_UP="xwiki up"
XW_RUN="cargo test --locked --no-fail-fast -- --ignored xwiki_env --test-threads=1"
XW_DOWN="xwiki reset"
run_case "an XWiki list starts only the XWiki stack, no image (DEV-100)" \
  "$WARM,ext setup,$XW_DOWN,$XW_UP,$XW_RUN,$XW_DOWN" "SHALE_ENV_TESTS_SUITES=xwiki_env"
run_case "a Zammad list starts only the Zammad stack, no image (ZAM-088)" \
  "$WARM,$ZAM_BUILD,$ZAM_DOWN,$ZAM_UP,$ZAM_RUN,$ZAM_DOWN" "SHALE_ENV_TESTS_SUITES=zammad::env_tests"
FG_UP="forge up forgejo lts gitea"
FG_RUN="cargo test --locked --no-fail-fast -- --ignored forge_env --test-threads=1"
FG_DOWN="forge reset"
GL_UP="forge up gitlab"
GL_RUN="cargo test --locked --no-fail-fast -- --ignored forge_gitlab_env --test-threads=1"
run_case "a forge list starts the three small forges, builds no helper (the cases run it in process), no image (FRG-220)" \
  "$WARM,$FG_DOWN,$FG_UP,$FG_RUN,$FG_DOWN" "SHALE_ENV_TESTS_SUITES=forge_env"
run_case "the GitLab suite starts GitLab alone, and only when it is named (FRG-220)" \
  "$WARM,$FG_DOWN,$GL_UP,$GL_RUN,$FG_DOWN" "SHALE_ENV_TESTS_SUITES=forge_gitlab_env"
run_case "both forge suites share one start of the stack that names all four forges, one reset at each end (FRG-220)" \
  "$WARM,$FG_DOWN,forge up forgejo lts gitea gitlab,$FG_RUN,$GL_RUN,$FG_DOWN" "SHALE_ENV_TESTS_SUITES=forge_env forge_gitlab_env"
run_case "a Matrix list starts no stack and no image, builds the seeding tool, and builds and runs it like the others (CHAT-240)" \
  "$WARM,$SEED_BUILD,$MATRIX_HELPER,$MATRIX_RUN" "SHALE_ENV_TESTS_SUITES=matrix_env"
# the seeding tool reads the files the run sourced, not its default under ~/.config (CHAT-240, #975); HOME is a test folder
# with the developer's two files (SHALE_TEST_ETC_DIR is empty, so the system folder is not there)
MHOME="$TMP/mhome"
mkdir -p "$MHOME/.config/shale-test"
echo "SHALE_MATRIX_TEST_HOMESERVER=https://hs.example" > "$MHOME/.config/shale-test/matrix-env.env"
echo "SHALE_MATRIX_TEST_SEED_MANIFEST=$MHOME/.config/shale-test/matrix-seed.json" > "$MHOME/.config/shale-test/matrix-seed.env"
run_case "a Matrix run exports the test-values file and the seed folder it sourced (#975)" \
  "$WARM,$SEED_BUILD,$MATRIX_HELPER,$MATRIX_RUN" "SHALE_ENV_TESTS_SUITES=matrix_env" "HOME=$MHOME"
if [ "$(cat "$SCENARIO/matrix-vars")" = "env_file=$MHOME/.config/shale-test/matrix-env.env config_dir=$MHOME/.config/shale-test" ]; then
  echo "ok - dev_011: run exports SHALE_MATRIX_TEST_ENV_FILE and SHALE_MATRIX_TEST_CONFIG_DIR from the files it sourced (#975)"
else
  echo "not ok - dev_011: run exports SHALE_MATRIX_TEST_ENV_FILE and SHALE_MATRIX_TEST_CONFIG_DIR from the files it sourced (#975): $(cat "$SCENARIO/matrix-vars")"
  FAILED=1
fi
# the system folder (the job container's /etc/shale-test) wins over HOME: the files in it are the ones sourced and exported (#1086)
ETC="$TMP/etc-full"
mkdir -p "$ETC/seed"
echo "SHALE_MATRIX_TEST_HOMESERVER=https://etc.example" > "$ETC/matrix-env.env"
echo "SHALE_MATRIX_TEST_SEED_MANIFEST=$ETC/seed/matrix-seed.json" > "$ETC/seed/matrix-seed.env"
# THE RUNNER AS IT WAS (#1103): ci.yml mounts two folders of the CI tenant, `<etc>/ci/state` and `<etc>/ci/seed`, which are empty
# until the tenant is seeded (and with the old runner configuration always). The job starts, the settings are the old ones, and
# with no saved session of the seeded users the tests that need a second user say SKIPPED, with the hint how to seed. HOME's
# sessions (the developer's) are not there.
mkdir -p "$ETC/ci/state" "$ETC/ci/seed"
run_case "old runner: empty tenant folders and no saved session: no seeding tool, the job is not broken, the run says SKIPPED and how to seed (#1103)" \
  "$WARM,$MATRIX_HELPER,$MATRIX_RUN" "SHALE_ENV_TESTS_SUITES=matrix_env" "HOME=$MHOME" "SHALE_TEST_ETC_DIR=$ETC"
case "$OUT" in
  *"will say SKIPPED"*"env-tests.sh matrix-seed seed"*) echo "ok - dev_011: run with empty tenant folders says SKIPPED and how to seed the CI tenant (#1103)" ;;
  *) echo "not ok - dev_011: run with empty tenant folders says SKIPPED and how to seed the CI tenant (#1103): $OUT"; FAILED=1 ;;
esac
mkdir -p "$MHOME/.cache/shale-test/matrix-seed/bob"
run_case "a Matrix run takes the files of the system folder before the ones in HOME (#1086), also with empty tenant folders (#1103)" \
  "$WARM,$SEED_BUILD,$MATRIX_HELPER,$MATRIX_RUN" "SHALE_ENV_TESTS_SUITES=matrix_env" "HOME=$MHOME" "SHALE_TEST_ETC_DIR=$ETC"
if [ "$(cat "$SCENARIO/matrix-vars")" = "env_file=$ETC/matrix-env.env config_dir=$ETC/seed" ] && [ "$(cat "$SCENARIO/matrix-tenant")" = "state= manifest=$ETC/seed/matrix-seed.json recovery=" ]; then
  echo "ok - dev_011: run prefers the system folder's Matrix files over the ones in HOME (#1086)"
else
  echo "not ok - dev_011: run prefers the system folder's Matrix files over the ones in HOME (#1086): $(cat "$SCENARIO/matrix-vars") $(cat "$SCENARIO/matrix-tenant")"
  FAILED=1
fi
# the tenant seeded: the tool is built and the tests find its state folder, the manifest and the recovery key of the tenant's seed
# folder (not the paths inside a matrix-seed.env, which are those of the machine that seeded), and the lock is on that volume
mkdir -p "$ETC/ci/state/bob"
echo '{}' > "$ETC/ci/state/bob/session.json"
echo '{}' > "$ETC/ci/seed/matrix-seed.json"
echo 'key' > "$ETC/ci/seed/matrix-recovery-alice.key"
echo "SHALE_MATRIX_TEST_HOMESERVER=https://ci.example" > "$ETC/ci/matrix-env.env"
run_case "a Matrix run uses the CI tenant once it is seeded (#1103)" \
  "$WARM,$SEED_BUILD,$MATRIX_HELPER,$MATRIX_RUN" "SHALE_ENV_TESTS_SUITES=matrix_env" "HOME=$MHOME" "SHALE_TEST_ETC_DIR=$ETC" "SHALE_MATRIX_ENV_LOCK_FILE="
if [ "$(cat "$SCENARIO/matrix-tenant")" = "state=$ETC/ci/state manifest=$ETC/ci/seed/matrix-seed.json recovery=$ETC/ci/seed/matrix-recovery-alice.key" ] \
  && [ "$(cat "$SCENARIO/matrix-vars")" = "env_file=$ETC/ci/matrix-env.env config_dir=$ETC/ci/seed" ] && [ -f "$ETC/ci/state/matrix-env.lock" ]; then
  echo "ok - dev_011: run gives the CI tenant's state folder, manifest and recovery key to the tests and takes the lock on the state volume (#1103)"
else
  echo "not ok - dev_011: run gives the CI tenant's state folder, manifest and recovery key to the tests and takes the lock on the state volume (#1103): $(cat "$SCENARIO/matrix-tenant")"
  FAILED=1
fi
# a developer's run (HOME's files) has no tenant: no state variable, the tool keeps its default under ~/.cache
run_case "a Matrix run with HOME's files sets no state folder (#1103)" \
  "$WARM,$SEED_BUILD,$MATRIX_HELPER,$MATRIX_RUN" "SHALE_ENV_TESTS_SUITES=matrix_env" "HOME=$MHOME" "SHALE_TEST_ETC_DIR=$TMP/no-etc"
if [ "$(cat "$SCENARIO/matrix-tenant")" = "state= manifest=$MHOME/.config/shale-test/matrix-seed.json recovery=" ]; then
  echo "ok - dev_011: run sets no CI state folder for a developer's files (#1103)"
else
  echo "not ok - dev_011: run sets no CI state folder for a developer's files (#1103): $(cat "$SCENARIO/matrix-tenant")"
  FAILED=1
fi
# `matrix-seed` runs the built tool with the tenant's settings, so the seeding writes where the job container finds it
mkdir -p "$TMP/seedt/debug"
cat > "$TMP/seedt/debug/matrix-seed" <<'TOOL'
#!/bin/sh
echo "args=$* state=${SHALE_MATRIX_TEST_STATE_DIR:-} config=${SHALE_MATRIX_TEST_CONFIG_DIR:-} fd8=$({ true >&8; } 2>/dev/null && echo open || echo closed)" > "$SCENARIO/seed-tool"
TOOL
chmod +x "$TMP/seedt/debug/matrix-seed"
N=$((N + 1)); export SCENARIO="$TMP/r$N"; mkdir -p "$SCENARIO"; : > "$SCENARIO/calls"
if SHALE_TEST_ETC_DIR="$ETC" SHALE_MATRIX_SEED_TARGET="$TMP/seedt" SHALE_MATRIX_ENV_LOCK_FILE= PATH="$TMP/runbin:$PATH" HOME="$MHOME" sh "$SCRIPT" matrix-seed seed --force > "$SCENARIO/out" 2>&1 \
  && [ "$(cat "$SCENARIO/seed-tool")" = "args=seed --force state=$ETC/ci/state config=$ETC/ci/seed fd8=closed" ] \
  && grep -Fq "cargo build --locked --manifest-path tools/matrix-seed/Cargo.toml --target-dir $TMP/seedt" "$SCENARIO/calls"; then
  echo "ok - dev_011: matrix-seed builds the seeding tool and runs it with the CI tenant's state and seed folders, the lock closed for it (#1103)"
else
  echo "not ok - dev_011: matrix-seed builds the seeding tool and runs it with the CI tenant's state and seed folders (#1103): $(cat "$SCENARIO/seed-tool" 2>&1) $(cat "$SCENARIO/out")"
  FAILED=1
fi
run_case "a Matrix run without the files exports neither variable (the tests say SKIPPED, #975)" \
  "$WARM,$SEED_BUILD,$MATRIX_HELPER,$MATRIX_RUN" "SHALE_ENV_TESTS_SUITES=matrix_env" "HOME=$TMP/nohome"
if [ "$(cat "$SCENARIO/matrix-vars")" = "env_file= config_dir=" ]; then
  echo "ok - dev_011: run exports neither Matrix variable without the files (#975)"
else
  echo "not ok - dev_011: run exports neither Matrix variable without the files (#975): $(cat "$SCENARIO/matrix-vars")"
  FAILED=1
fi
run_case "Matrix and mail: the mail stack only, no second build for Matrix" \
  "$WARM,$SEED_BUILD,$MATRIX_HELPER,$MAIL_DOWN,$MAIL_UP,$MAIL_RUN,$MATRIX_RUN,$MAIL_DOWN" "SHALE_ENV_TESTS_SUITES=mail_env matrix_env"
run_case "a Samba list starts only the Samba server and its FUSE mount (NET-018), no image" \
  "$WARM,$SMB_DOWN,$SMB_UP,$SMB_RUN,$SMB_DOWN" "SHALE_ENV_TESTS_SUITES=smb_fuse_env"
run_case "without /dev/fuse the Samba suite is skipped and the others still run" \
  "$WARM,$MAIL_DOWN,$MAIL_UP,$MAIL_RUN,$MAIL_DOWN" "SHALE_ENV_TESTS_SUITES=mail_env smb_fuse_env" SHALE_FUSE_DEVICE=/nonexistent/fuse
run_case "a Forgejo list starts only the Forgejo stack, no image" \
  "$WARM,$FJ_DOWN,$FJ_UP,$FJ_RUN,$FJ_DOWN" "SHALE_ENV_TESTS_SUITES=forgejo_env"
# spec: DEV-196: settings of the caller's environment point neither copy (nor its `reset`) at another project; the plain copy starts first
run_case "the two Forgejo copies are started and taken down with their own settings, whatever the environment says (DEV-196)" \
  "$WARM,$FJ_DOWN,$FJ_UP,$FJ_RUN,$FJ_DOWN" "SHALE_ENV_TESTS_SUITES=forgejo_env" SHALE_FORGEJO_ENV_PROJECT=shale-forgejo-large SHALE_FORGEJO_ENV_PORT=14000 SHALE_FORGEJO_ENV_HTTPS=yes
PLAIN="shale-forgejo-env 13000 no"
TLS="shale-forgejo-https 15000 yes"
if [ "$(paste -sd, "$SCENARIO/copies")" = "reset $PLAIN,reset $TLS,up $PLAIN,up $TLS,reset $PLAIN,reset $TLS" ]; then
  echo "ok - dev_196: run names the project, the port and HTTPS of each Forgejo copy itself"
else
  echo "not ok - dev_196: run names the project, the port and HTTPS of each Forgejo copy itself: $(paste -sd, "$SCENARIO/copies")"
  FAILED=1
fi
run_case "a CalDAV list builds the helper and starts only the CalDAV stack, no image (EXT-198, EXT-199)" \
  "$WARM,$CAL_BUILD,$CAL_DOWN,$CAL_UP,$CAL_RUN,$CAL_DOWN" "SHALE_ENV_TESTS_SUITES=addon_caldav::env_tests"
run_case "a mail list starts only the mail stack, no image" \
  "$WARM,$MAIL_DOWN,$MAIL_UP,$MAIL_RUN,$MAIL_DOWN" "SHALE_ENV_TESTS_SUITES=mail_env"
run_case "a TeX list starts no stack and builds the image" \
  "$WARM,tex build,$TEX_RUN" "SHALE_ENV_TESTS_SUITES=tex_env"
run_case "CalDAV and TeX start the CalDAV stack and build the image" \
  "$WARM,$CAL_BUILD,$CAL_DOWN,$CAL_UP,tex build,$CAL_RUN,$TEX_RUN,$CAL_DOWN" "SHALE_ENV_TESTS_SUITES=addon_caldav::env_tests tex_env"
run_case "tex_install and tex_import ask for the image, and run on top of the list" \
  "$WARM,$MAIL_DOWN,$MAIL_UP,tex build,$MAIL_RUN,cargo test --locked --no-fail-fast -- --ignored tex_install --test-threads=1,cargo test --locked --no-fail-fast -- --ignored tex_import --test-threads=1,$MAIL_DOWN" \
  "SHALE_ENV_TESTS_SUITES=mail_env" SHALE_ENV_TESTS_TEX_INSTALL=yes SHALE_ENV_TESTS_TEX_IMPORT=yes
run_case "the refresh flag reaches the image build" \
  "$WARM,tex build --refresh,$TEX_RUN" "SHALE_ENV_TESTS_SUITES=tex_env" SHALE_ENV_TESTS_TEX_REFRESH=yes
# the extension suite (CLIP-016 to CLIP-031): `ext-env.sh setup`, then `ext-env.sh test`; no cargo, no stack, so no warm-up either
run_case "an extension list runs the environment's setup and its tests, and neither a stack nor cargo" \
  "ext setup,ext test" "SHALE_ENV_TESTS_SUITES=extension_env"
run_case "the extension suite runs beside another one and the warm-up is for the other" \
  "$WARM,$MAIL_DOWN,$MAIL_UP,$MAIL_RUN,$MAIL_DOWN,ext setup,ext test" "SHALE_ENV_TESTS_SUITES=mail_env extension_env"
run_case "unset runs every suite of the one list: the four stacks, Zammad, Paperless, XWiki, the forges, the image, the extension and Matrix, but not GitLab (#880, FRG-220)" \
  "$WARM,$SEED_BUILD,$MATRIX_HELPER,$ZAM_BUILD,$CAL_BUILD,caldav reset,mail reset,$FJ_DOWN,$SMB_DOWN,$CAL_UP,$MAIL_UP,$FJ_UP,$SMB_UP,tex build,$CAL_RUN,$MAIL_RUN,$FJ_RUN,$SMB_RUN,$TEX_RUN,$MATRIX_RUN,$CAL_DOWN,$MAIL_DOWN,$FJ_DOWN,$SMB_DOWN,ext setup,ext test,ui down,ui down,ui image,cargo test --locked --no-fail-fast -- --ignored ui_env --test-threads=1,$ZAM_RUN,$ZAM_DOWN,$ZAM_DOWN,$ZAM_UP,$PAP_RUN,$PAP_DOWN,$PAP_DOWN,$PAP_UP,$XW_RUN,$XW_DOWN,$XW_DOWN,$XW_UP,$FG_UP,$FG_RUN,$FG_DOWN,$FG_DOWN,$NB_BUILD,$NB_UP,$NB_RUN,$NB_DOWN,$NB_DOWN,$IM_BUILD,$KO_BUILD,$IM_UP,$IM_RUN,$IM_DOWN,$IM_DOWN,$KO_UP,$KO_RUN,$KO_DOWN,$KO_DOWN"
# spec: DEV-011 (#880): `suites` for a change of the CI files and the default of `run` come from ONE list, and every suite the
# `case` of `run` knows is in it (a suite added to `run` and forgotten in the list would not run when the CI files change)
known=$(awk '/^  run\)/ {r=1} r && /for suite in \$suites; do/ {f=1} f && /^ +[a-z_:]+\) need_[a-z]+=yes/ {n=$1; sub(/\)$/, "", n); print n} f && /^    done/ {exit}' "$SCRIPT")
# `forge_gitlab_env` is a suite `run` knows and is in no list a change or the default names: only a person names it (FRG-220)
if printf '%s\n' "$known" | grep -qx forge_gitlab_env; then echo "ok - dev_011: run knows the GitLab suite"; else echo "not ok - dev_011: run does not know forge_gitlab_env"; FAILED=1; fi
known=$(printf '%s\n' $known | grep -vx forge_gitlab_env)
git -C "$REPO" reset -q --hard "$BASE"
mkdir -p "$REPO/.forgejo/workflows"
echo "# x" >> "$REPO/.forgejo/workflows/ci.yml"
git -C "$REPO" add -A
git -C "$REPO" commit -q -m ci
listed=$(cd "$REPO" && sh "$REPO_SCRIPT" suites "$BASE" HEAD)
missing=""
for k in $known; do case " $listed " in *" $k "*) ;; *) missing="$missing $k" ;; esac; done
if [ -n "$known" ] && [ -z "$missing" ] && [ "$(printf '%s\n' $known | wc -l)" = "$(printf '%s\n' $listed | wc -l)" ]; then
  echo "ok - dev_011: every suite of run is in the all-suites list, and the list holds no other"
else
  echo "not ok - dev_011: every suite of run is in the all-suites list (known '$known', listed '$listed', missing '$missing')"
  FAILED=1
fi
# spec: DEV-011 (#855): the tag CI names its suites explicitly (narrower than the default of `run`); every one must be a suite `run` knows
ci_list=$(sed -n 's/^ *SHALE_ENV_TESTS_SUITES: *\(addon_caldav::env_tests .*\)$/\1/p' "$(dirname "$SCRIPT")/../workflows/ci.yml")
ci_bad=""
for k in $ci_list; do case " $(printf "%s " $known) " in *" $k "*) ;; *) ci_bad="$ci_bad $k" ;; esac; done
if [ -n "$ci_list" ] && [ -z "$ci_bad" ]; then
  echo "ok - dev_011: every suite of the tag CI's list in ci.yml is a known suite of run"
else
  echo "not ok - dev_011: the tag CI's list in ci.yml ('$ci_list') names unknown suites:$ci_bad"
  FAILED=1
fi
# spec: FRG-220, FRG-228: no run of the CI that starts by itself names a forge suite, the runner has not been tried with them (#1522); a manual run names them in `env_suites`
CI_YML="$(dirname "$SCRIPT")/../workflows/ci.yml"
if [ -n "$ci_list" ] && ! grep 'SHALE_ENV_TESTS_SUITES' "$CI_YML" | grep -Eq 'forge_env|forge_gitlab_env'; then
  echo "ok - frg_220: the tag CI and the weekly run name no forge suite"
else
  echo "not ok - frg_220: ci.yml must name forge_env and forge_gitlab_env in no list before the runner was tried with them (#1522)"
  FAILED=1
fi
# a failing extension test fails the suite, a run with no passed test too
mkdir -p "$TMP/x1"
OUT=$(SCENARIO="$TMP/x1" FAKE_EXT_FAIL=1 sh "$SCRIPT" ext-suite 2>&1); CODE=$?
if [ "$CODE" = 1 ] && printf '%s' "$OUT" | grep -q "no extension_env test passed, or one failed"; then echo "ok - dev_011: ext-suite: a failed test fails the suite"; else echo "not ok - dev_011: ext-suite failed test (exit $CODE): $OUT"; FAILED=1; fi
OUT=$(SCENARIO="$TMP/x1" FAKE_EXT_PASS=0 sh "$SCRIPT" ext-suite 2>&1); CODE=$?
if [ "$CODE" = 1 ]; then echo "ok - dev_011: ext-suite: a run that passed no test fails the suite"; else echo "not ok - dev_011: ext-suite no test (exit $CODE): $OUT"; FAILED=1; fi

# run_fails <name> <needle> [VAR=value…]: `run` fails at once, starting nothing
run_fails() {
  local name=$1 needle=$2 code
  shift 2
  N=$((N + 1))
  export SCENARIO="$TMP/r$N"
  mkdir -p "$SCENARIO"
  : > "$SCENARIO/calls"
  OUT=$(env -u SHALE_ENV_TESTS_SUITES "$@" PATH="$TMP/runbin:$PATH" SCENARIO="$SCENARIO" \
    SHALE_CALDAV_ENV_SH="$TMP/runbin/caldav-env.sh" SHALE_MAIL_ENV_SH="$TMP/runbin/mail-env.sh" \
    SHALE_TEX_ENV_SH="$TMP/runbin/tex-env.sh" SHALE_FORGEJO_ENV_SH="$TMP/runbin/forgejo-env.sh" SHALE_SMB_ENV_SH="$TMP/runbin/smb-env.sh" SHALE_UI_ENV_SH="$TMP/runbin/ui-env.sh" SHALE_ZAMMAD_ENV_SH="$TMP/runbin/zammad-env.sh" SHALE_FORGE_ENV_SH="$TMP/runbin/forge-env.sh" SHALE_PAPERLESS_ENV_SH="$TMP/runbin/paperless-env.sh" SHALE_NETBOX_ENV_SH="$TMP/runbin/netbox-env.sh" SHALE_IMMICH_ENV_SH="$TMP/runbin/immich-env.sh" SHALE_KITCHENOWL_ENV_SH="$TMP/runbin/kitchenowl-env.sh" SHALE_XWIKI_ENV_SH="$TMP/runbin/xwiki-env.sh" SHALE_TEX_FAILED_LOGS="$SCENARIO/failed" \
    sh "$SCRIPT" run podman 2>&1)
  code=$?
  if [ "$code" = 1 ] && [ ! -s "$SCENARIO/calls" ] && printf '%s' "$OUT" | grep -Fq -- "$needle"; then
    echo "ok - dev_011: run $name"
  else
    echo "not ok - dev_011: run $name (exit $code, calls '$(paste -sd, "$SCENARIO/calls")'): $OUT"
    FAILED=1
  fi
}
run_fails "an unknown suite fails at once" "unknown suite: 'bogus'" "SHALE_ENV_TESTS_SUITES=mail_env bogus"
run_fails "an empty list fails at once" "is empty" "SHALE_ENV_TESTS_SUITES="

# the stack status on a failed start covers the stacks that were started
cat > "$TMP/runbin/mail-env.sh" <<'ENVSH'
#!/bin/sh
echo "mail $*" >> "$SCENARIO/calls"
[ "$1" != up ]
ENVSH
N=$((N + 1))
export SCENARIO="$TMP/r$N"
mkdir -p "$SCENARIO"
: > "$SCENARIO/calls"
OUT=$(env -u SHALE_ENV_TESTS_SUITES SHALE_ENV_TESTS_SUITES=mail_env PATH="$TMP/runbin:$PATH" SCENARIO="$SCENARIO" \
  SHALE_CALDAV_ENV_SH="$TMP/runbin/caldav-env.sh" SHALE_MAIL_ENV_SH="$TMP/runbin/mail-env.sh" \
  SHALE_TEX_ENV_SH="$TMP/runbin/tex-env.sh" SHALE_FORGEJO_ENV_SH="$TMP/runbin/forgejo-env.sh" SHALE_SMB_ENV_SH="$TMP/runbin/smb-env.sh" SHALE_UI_ENV_SH="$TMP/runbin/ui-env.sh" SHALE_ZAMMAD_ENV_SH="$TMP/runbin/zammad-env.sh" SHALE_FORGE_ENV_SH="$TMP/runbin/forge-env.sh" SHALE_PAPERLESS_ENV_SH="$TMP/runbin/paperless-env.sh" SHALE_NETBOX_ENV_SH="$TMP/runbin/netbox-env.sh" SHALE_IMMICH_ENV_SH="$TMP/runbin/immich-env.sh" SHALE_KITCHENOWL_ENV_SH="$TMP/runbin/kitchenowl-env.sh" SHALE_XWIKI_ENV_SH="$TMP/runbin/xwiki-env.sh" SHALE_TEX_FAILED_LOGS="$SCENARIO/failed" \
  sh "$SCRIPT" run podman 2>&1)
code=$?
if [ "$code" = 1 ] && [ "$(paste -sd, "$SCENARIO/calls")" = "mail reset,mail up,mail status,mail reset" ]; then
  echo "ok - dev_011: run a failed stack start shows the status of the started stacks only"
else
  echo "not ok - dev_011: run failed start (exit $code): $(paste -sd, "$SCENARIO/calls") $OUT"
  FAILED=1
fi


# --- the parts of `run` go at the same time (DEV-011, #448) ---
mkdir -p "$TMP/pbin"
cat > "$TMP/pbin/cargo" <<'CARGO'
#!/bin/sh
# cargo test --locked --no-fail-fast -- --ignored <suite> --test-threads=<n>: three lines of output, FAKE_SLEEP apart; FAKE_FAIL names a suite that fails
# cargo build (the seeding tool of the Matrix suite): logged, FAKE_FAIL_SEED makes it fail
if [ "$1" = build ] && [ "$3" = --bins ]; then
  # the programs before the warm-up (BUILD-084): counted, and the order is checked
  echo "programs begin $*" >> "$SCENARIO/events"
  sleep "${FAKE_SLEEP:-0}"
  echo "programs end" >> "$SCENARIO/events"
  if [ -n "${FAKE_FAIL_PROGRAMS:-}" ]; then echo "programs broke" >&2; exit 101; fi
  exit 0
fi
if [ "$1" = build ]; then
  # the Matrix helper (EXT-183) is its own event, so that the builds of the seeding tool and the add-on helpers are counted as before
  case "$*" in *shale-addon-matrix*) echo "matrix helper build" >> "$SCENARIO/events"; exit 0 ;; esac
  echo "seed build" >> "$SCENARIO/events"
  if [ -n "${FAKE_FAIL_SEED:-}" ]; then echo "seed broke" >&2; exit 101; fi
  exit 0
fi
if [ "$3" = --features ]; then set -- "$1" "$2" "$5" "$6" "$7" "$8"; fi
if [ "$3" = --no-run ]; then
  echo "warmup begin" >> "$SCENARIO/events"
  sleep "${FAKE_SLEEP:-0}"
  echo "warmup end" >> "$SCENARIO/events"
  echo "warmup log line"
  if [ -n "${FAKE_FOREIGN_BIN:-}" ]; then printf '{"reason":"compiler-artifact","executable":"%s"}\n' "$FAKE_FOREIGN_BIN"; fi
  if [ -n "${FAKE_FAIL_WARMUP:-}" ]; then echo "warmup broke" >&2; exit 101; fi
  exit 0
fi
echo "$*" >> "$SCENARIO/cargo.args"
suite=$6
echo "start $suite $7" >> "$SCENARIO/events"
for i in 1 2 3; do echo "out $suite $i"; sleep "${FAKE_SLEEP:-0}"; done
case "${FAKE_AFTER:-}" in "$suite "*)
  i=0; while ! grep -Fxq -- "${FAKE_AFTER#* }" "$SCENARIO/events" || { [ "${FAKE_AFTER#* }" = "finish caldav reset" ] && [ "$(grep -c "^finish caldav reset$" "$SCENARIO/events")" -lt 2 ]; }; do
    i=$((i + 1)); if [ "$i" -gt 100 ]; then echo "gave up: $FAKE_AFTER" >> "$SCENARIO/events"; break; fi; sleep 0.1
  done ;;
esac
# time for a wrong take-down to show
[ "${FAKE_LINGER:-}" != "$suite" ] || sleep 1
echo "end $suite" >> "$SCENARIO/events"
if [ "$suite" = "${FAKE_FAIL:-}" ]; then echo 'test result: FAILED. 0 passed; 1 failed; 0 ignored'; exit 101; fi
if [ "$suite" = "${FAKE_NONE:-}" ]; then echo 'test result: ok. 0 passed; 0 failed; 0 ignored'; exit 0; fi
echo 'test result: ok. 3 passed; 0 failed; 0 ignored'
CARGO
for name in caldav mail tex forgejo smb ui zammad paperless xwiki forge netbox immich kitchenowl; do
  cat > "$TMP/pbin/$name-env.sh" <<'ENVSH'
#!/bin/sh
n=$(basename "$0" -env.sh)
[ "$n" != forgejo ] || [ "${SHALE_FORGEJO_ENV_HTTPS:-}" != yes ] || n=forgejo-https
echo "begin $n $1" >> "$SCENARIO/events"
case "$1" in reset) sleep "${FAKE_RESET_SLEEP:-0}" || exit 1 ;; status) ;; *) sleep "${FAKE_SLEEP:-0}" || exit 1 ;; esac
echo "finish $n $1" >> "$SCENARIO/events"
case " ${FAKE_FAIL_HELPER:-} " in *" $n $1 "*) echo "$n $1 broke" >&2; exit 1 ;; esac
ENVSH
done
printf '#!/bin/sh\n' > "$TMP/pbin/fusermount3"
chmod +x "$TMP/pbin/"*

# par_run <name> [VAR=value…]: `run` with the fakes above; sets OUT, CODE, MS (milliseconds) and EVENTS (the file)
par_run() {
  shift # the name is for the reader of the test
  N=$((N + 1))
  export SCENARIO="$TMP/p$N"
  mkdir -p "$SCENARIO"
  : > "$SCENARIO/events"
  EVENTS="$SCENARIO/events"
  local t0 t1
  t0=$(date +%s%N)
  OUT=$(env -u SHALE_ENV_TESTS_SUITES SHALE_ENV_TESTS_SUITES="addon_caldav::env_tests mail_env tex_env forgejo_env smb_fuse_env matrix_env zammad::env_tests" "$@" PATH="$TMP/pbin:$PATH" SCENARIO="$SCENARIO" \
    SHALE_CALDAV_ENV_SH="$TMP/pbin/caldav-env.sh" SHALE_MAIL_ENV_SH="$TMP/pbin/mail-env.sh" \
    SHALE_TEX_ENV_SH="$TMP/pbin/tex-env.sh" SHALE_FORGEJO_ENV_SH="$TMP/pbin/forgejo-env.sh" SHALE_SMB_ENV_SH="$TMP/pbin/smb-env.sh" SHALE_UI_ENV_SH="$TMP/pbin/ui-env.sh" SHALE_ZAMMAD_ENV_SH="$TMP/pbin/zammad-env.sh" SHALE_FORGE_ENV_SH="$TMP/pbin/forge-env.sh" SHALE_PAPERLESS_ENV_SH="$TMP/pbin/paperless-env.sh" SHALE_NETBOX_ENV_SH="$TMP/pbin/netbox-env.sh" SHALE_IMMICH_ENV_SH="$TMP/pbin/immich-env.sh" SHALE_KITCHENOWL_ENV_SH="$TMP/pbin/kitchenowl-env.sh" SHALE_XWIKI_ENV_SH="$TMP/pbin/xwiki-env.sh" SHALE_TEX_FAILED_LOGS="$SCENARIO/failed" \
    sh "$SCRIPT" run podman 2>&1)
  CODE=$?
  t1=$(date +%s%N)
  MS=$(((t1 - t0) / 1000000))
}
# check <name> <command>: ok when the command succeeds
check() {
  if eval "$2"; then echo "ok - dev_011: $1"; else echo "not ok - dev_011: $1 (exit $CODE, $MS ms): $OUT"; FAILED=1; fi
}
# the position of the first line of the events that equals $1 (0: none)
pos() { grep -nxF -- "$1" "$EVENTS" | head -n 1 | cut -d: -f1 | sed 's/^$/0/'; }
nopos() { local p; p=$(pos "$1"); echo "${p:-0}"; }

# spec: DEV-011 (#448): the stacks and the image start together, the suites run together: seven suites of 3 x S each, helpers of S
# (S = FAKE_SLEEP; a big S keeps a loaded machine's start-up and polling overhead, #659, small against the gap)
S=1
par_run "all" FAKE_SLEEP=$S
check "run: all seven suites ran, with their own thread counts, and the run ends well" '[ "$CODE" = 0 ] && grep -qx "start matrix_env --test-threads=1" "$EVENTS" && grep -qx "start smb_fuse_env --test-threads=1" "$EVENTS" && grep -qx "start addon_caldav::env_tests --test-threads=1" "$EVENTS" && grep -qx "start mail_env --test-threads=1" "$EVENTS" && grep -qx "start forgejo_env --test-threads=1" "$EVENTS" && grep -qx "start tex_env --test-threads=4" "$EVENTS" && grep -qx "start zammad::env_tests --test-threads=1" "$EVENTS"'
# sequential: 3 helpers (3 S) + the two warm-ups (2 S) + 6 suites of 3 S (18 S) = 23 S = 23 s;
# at the same time: helpers 2 S (the two Forgejo copies go one after the other) + warm-ups 2 S + suites 3 S = 7 S plus the polling.
# The bound 12 S (about half of the sum) sits in the middle: measured 7.4 s, so 4 s of extra overhead are fine, and the sum (23 s) fails by far.
LIMIT_MS=$((S * 12000))
check "run: the stacks, the image and the suites go at the same time (about as long as the slowest, not the sum)" '[ "$MS" -lt "$LIMIT_MS" ]'
check "run: every helper started before the first suite and ended before it (the suites wait for the stacks)" '
  [ "$(nopos "begin caldav up")" -gt 0 ] && [ "$(nopos "begin mail up")" -gt 0 ] && [ "$(nopos "begin tex build")" -gt 0 ] &&
  [ "$(nopos "begin tex build")" -lt "$(nopos "finish caldav up")" ] && [ "$(nopos "begin mail up")" -lt "$(nopos "finish caldav up")" ] &&
  [ "$(nopos "finish caldav up")" -lt "$(nopos "start addon_caldav::env_tests --test-threads=1")" ] &&
  [ "$(nopos "finish mail up")" -lt "$(nopos "start mail_env --test-threads=1")" ] &&
  [ "$(nopos "finish tex build")" -lt "$(nopos "start tex_env --test-threads=4")" ]'
check "run: the suites overlap (all started before the first ended)" '
  [ "$(nopos "start tex_env --test-threads=4")" -lt "$(nopos "end addon_caldav::env_tests")" ] && [ "$(nopos "start mail_env --test-threads=1")" -lt "$(nopos "end addon_caldav::env_tests")" ]'
# each log is printed on its own, in one piece
check "run: the output of a suite is not interleaved with another one" '
  [ "$(printf "%s\n" "$OUT" | grep "^out " | awk "{print \$2}" | uniq | wc -l)" = 7 ] && [ "$(printf "%s\n" "$OUT" | grep -c "^out ")" = 21 ]'
check "run: every log has a heading with its exit code" '
  printf "%s\n" "$OUT" | grep -q "^===== addon_caldav::env_tests: exit 0" && printf "%s\n" "$OUT" | grep -q "^===== mail_env: exit 0" && printf "%s\n" "$OUT" | grep -q "^===== tex_env: exit 0" && printf "%s\n" "$OUT" | grep -q "^===== forgejo_env: exit 0"'

# one suite fails: the others still end and are reported, and the failing one is named
par_run "one failing" FAKE_SLEEP=0.1 FAKE_FAIL=mail_env
check "run: a failing suite fails the run and is named" '[ "$CODE" = 1 ] && printf "%s\n" "$OUT" | grep -q "^FAILED suites: mail_env$"'
check "run: the other suites still ran to the end and are reported with their results" '
  grep -qx "end addon_caldav::env_tests" "$EVENTS" && grep -qx "end tex_env" "$EVENTS" &&
  printf "%s\n" "$OUT" | grep -q "^===== addon_caldav::env_tests: exit 0" && printf "%s\n" "$OUT" | grep -q "^===== tex_env: exit 0" &&
  printf "%s\n" "$OUT" | grep -q "^===== mail_env: exit 1" && printf "%s\n" "$OUT" | grep -q "test result: FAILED"'
# spec: DEV-172 (#1290): every suite's cargo has --no-fail-fast before the `--`, so the failing mail_env above did not stop a later binary
check "run: every suite's cargo runs with --no-fail-fast before the --, and the failing suite still fails the run" '
  [ "$CODE" = 1 ] && [ "$(grep -c "^test --locked --no-fail-fast -- --ignored " "$SCENARIO/cargo.args")" = 7 ] && ! grep -v "^test --locked --no-fail-fast -- --ignored " "$SCENARIO/cargo.args" | grep -q .'
par_run "two failing" FAKE_SLEEP=0 FAKE_FAIL=addon_caldav::env_tests SHALE_ENV_TESTS_SUITES="addon_caldav::env_tests mail_env"
check "run: a suite that fails and one that passes: only the failing one is named" '[ "$CODE" = 1 ] && printf "%s\n" "$OUT" | grep -q "^FAILED suites: addon_caldav::env_tests$"'
# a suite that ran no test (a filter that matches nothing) is a failure of that suite
par_run "no test" FAKE_NONE=mail_env SHALE_ENV_TESTS_SUITES="addon_caldav::env_tests mail_env"
check "run: a suite that ran no test fails on its own, as before" '[ "$CODE" = 1 ] && printf "%s\n" "$OUT" | grep -q "^no mail_env test passed$" && printf "%s\n" "$OUT" | grep -q "^FAILED suites: mail_env$"'

# a stack that does not come up: the other parts of the start are waited for, the status of the stacks is shown, no suite starts
par_run "stack failing" FAKE_FAIL_HELPER="caldav up"
check "run: a stack that does not come up is named, the status of both stacks is shown and no suite starts" '
  [ "$CODE" = 1 ] && printf "%s\n" "$OUT" | grep -q "a stack did not come up: up-caldav" && printf "%s\n" "$OUT" | grep -q "caldav up broke" &&
  grep -qx "finish tex build" "$EVENTS" && grep -qx "begin caldav status" "$EVENTS" && grep -qx "begin mail status" "$EVENTS" && ! grep -q "^start " "$EVENTS"'
check "run: and the stacks are taken down again" '[ "$(grep -c "^begin caldav reset" "$EVENTS")" = 2 ] && [ "$(grep -c "^begin mail reset" "$EVENTS")" = 2 ]'
par_run "image failing" FAKE_FAIL_HELPER="tex build"
check "run: an image that cannot be built fails the run before any suite" '
  [ "$CODE" = 1 ] && printf "%s\n" "$OUT" | grep -q "the TeX image could not be built" && ! grep -q "^start " "$EVENTS"'

# spec: DEV-196: both Forgejo copies are taken down in every case: a failed start of either, a stopped run
# once before the stacks and at least once at the end (a signal's trap and the exit trap may both run the cleanup)
both_reset() { [ "$(grep -c "^begin forgejo reset$" "$EVENTS")" -ge 2 ] && [ "$(grep -c "^begin forgejo-https reset$" "$EVENTS")" -ge 2 ]; }
par_run "forgejo plain failing" FAKE_FAIL_HELPER="forgejo up" SHALE_ENV_TESTS_SUITES="forgejo_env"
check "run: when the plain Forgejo copy does not come up the HTTPS one is not started, both are shown and taken down (DEV-196)" '
  [ "$CODE" = 1 ] && printf "%s\n" "$OUT" | grep -q "a stack did not come up: up-forgejo" && ! grep -q "^begin forgejo-https up$" "$EVENTS" &&
  grep -qx "begin forgejo status" "$EVENTS" && grep -qx "begin forgejo-https status" "$EVENTS" && both_reset && ! grep -q "^start " "$EVENTS"'
par_run "forgejo https failing" FAKE_FAIL_HELPER="forgejo-https up" SHALE_ENV_TESTS_SUITES="forgejo_env"
check "run: when the HTTPS Forgejo copy does not come up no suite starts and both copies are taken down (DEV-196)" '
  [ "$CODE" = 1 ] && printf "%s\n" "$OUT" | grep -q "forgejo-https up broke" && both_reset && ! grep -q "^start " "$EVENTS"'
# a run stopped while the first copy starts (the stand-in would take a minute)
N=$((N + 1)); export SCENARIO="$TMP/p$N"; mkdir -p "$SCENARIO"; EVENTS="$SCENARIO/events"; : > "$EVENTS"
env -u SHALE_ENV_TESTS_SUITES SHALE_ENV_TESTS_SUITES=forgejo_env FAKE_SLEEP=60 PATH="$TMP/pbin:$PATH" SCENARIO="$SCENARIO" \
  SHALE_FORGEJO_ENV_SH="$TMP/pbin/forgejo-env.sh" SHALE_TEX_FAILED_LOGS="$SCENARIO/failed" sh "$SCRIPT" run podman > "$SCENARIO/out" 2>&1 &
STOPPED=$!
i=0; while [ "$i" -lt 600 ] && ! grep -qx "begin forgejo up" "$EVENTS"; do i=$((i + 1)); sleep 0.1; done
kill -TERM "$STOPPED" 2>/dev/null
wait "$STOPPED"; CODE=$?; MS=0; OUT=$(cat "$SCENARIO/out")
check "run: a run stopped while the Forgejo copies start takes both down and starts nothing more (DEV-196)" '
  [ "$CODE" != 0 ] && grep -qx "begin forgejo up" "$EVENTS" && ! grep -q "^begin forgejo-https up$" "$EVENTS" && both_reset && ! grep -q "^start " "$EVENTS"'

# spec: DEV-034 (#1936): a stack goes down when the last suite that uses it ended, not with the last suite of the run. FAKE_AFTER
# (`<suite> <event>`) holds the end of a suite back until that event is there, so the order does not depend on the time
par_run "early take-down" FAKE_AFTER="mail_env finish caldav reset" SHALE_ENV_TESTS_SUITES="addon_caldav::env_tests mail_env"
# the break: drop the call of down_unused in collect
check "run: a stack goes down once its suite ended, while another suite still runs (#1936)" '
  [ "$CODE" = 0 ] && ! grep -q "^gave up" "$EVENTS" && [ "$(grep -c "^begin caldav reset$" "$EVENTS")" = 2 ] && [ "$(grep -c "^begin mail reset$" "$EVENTS")" = 2 ] &&
  [ "$(tail -n 1 "$EVENTS")" = "finish mail reset" ]'
par_run "shared stack" FAKE_AFTER="forge_gitlab_env finish caldav reset" SHALE_ENV_TESTS_SUITES="forge_env forge_gitlab_env addon_caldav::env_tests"
# the break: drop forge_gitlab_env from users_of forge
check "run: the stack of two suites stays until both ended (#1936)" '
  [ "$CODE" = 0 ] && ! grep -q "^gave up" "$EVENTS" && [ "$(grep -c "^begin forge reset$" "$EVENTS")" = 2 ] &&
  [ "$(grep -nx "begin forge reset" "$EVENTS" | tail -n 1 | cut -d: -f1)" -gt "$(nopos "end forge_gitlab_env")" ]'
par_run "ui tests" FAKE_AFTER="ui_env end mail_env" SHALE_ENV_TESTS_SUITES="mail_env ui_env" FAKE_LINGER="ui_env"
# the break: drop ui_env from users_of mail
check "run: every stack stays while the UI tests run, which may attach any (#1936)" '
  [ "$CODE" = 0 ] && grep -qx "finish ui image" "$EVENTS" && [ "$(grep -nx "begin mail reset" "$EVENTS" | tail -n 1 | cut -d: -f1)" -gt "$(nopos "end ui_env")" ]'
par_run "take-down failing" FAKE_FAIL_HELPER="caldav reset" FAKE_AFTER="mail_env finish caldav reset" SHALE_ENV_TESTS_SUITES="addon_caldav::env_tests mail_env"
# the break: count a stack as gone whatever its reset said
check "run: a stack whose take-down failed is taken down again at the end (#1936)" '[ "$CODE" = 0 ] && [ "$(grep -c "^begin caldav reset$" "$EVENTS")" = 3 ]'

# spec: DEV-034 (#1936): two signals: the stacks go down once and to the end
N=$((N + 1)); export SCENARIO="$TMP/p$N"; mkdir -p "$SCENARIO"; EVENTS="$SCENARIO/events"; : > "$EVENTS"
env SHALE_ENV_TESTS_SUITES=mail_env FAKE_SLEEP=20 FAKE_RESET_SLEEP=1 PATH="$TMP/pbin:$PATH" SCENARIO="$SCENARIO" \
  SHALE_MAIL_ENV_SH="$TMP/pbin/mail-env.sh" SHALE_TEX_FAILED_LOGS="$SCENARIO/failed" sh "$SCRIPT" run podman > "$SCENARIO/out" 2>&1 &
STOPPED=$!
i=0; while [ "$i" -lt 600 ] && ! grep -qx "begin mail up" "$EVENTS"; do i=$((i + 1)); sleep 0.1; done
kill -TERM "$STOPPED" 2>/dev/null
i=0; while [ "$i" -lt 600 ] && [ "$(grep -c "^begin mail reset$" "$EVENTS")" -lt 2 ]; do i=$((i + 1)); sleep 0.1; done
kill -TERM "$STOPPED" $(pgrep -P "$STOPPED") 2>/dev/null
wait "$STOPPED"; CODE=$?; MS=0; OUT=$(cat "$SCENARIO/out")
# the break: drop the two `trap` lines at the top of cleanup
check "run: a second signal neither ends the take-down nor starts it again (#1936)" '
  [ "$CODE" = 1 ] && [ "$(grep -c "^begin mail reset$" "$EVENTS")" = 2 ] && [ "$(grep -c "^finish mail reset$" "$EVENTS")" = 2 ]'

# the warm-up (#462): one cargo before any suite, so a fresh toolchain is installed once
par_run "warm-up" FAKE_SLEEP=0.05
check "run: the warm-up cargo test --locked --no-run runs before any suite and after the stacks and the image" '
  [ "$CODE" = 0 ] && [ "$(grep -c "^warmup begin$" "$EVENTS")" = 1 ] && [ "$(nopos "warmup end")" -gt 0 ] &&
  [ "$(nopos "finish tex build")" -lt "$(nopos "warmup begin")" ] && [ "$(nopos "finish caldav up")" -lt "$(nopos "warmup begin")" ] &&
  [ "$(nopos "warmup end")" -lt "$(nopos "start addon_caldav::env_tests --test-threads=1")" ] &&
  [ "$(nopos "warmup end")" -lt "$(nopos "start mail_env --test-threads=1")" ] &&
  [ "$(nopos "warmup end")" -lt "$(nopos "start tex_env --test-threads=4")" ]'
check "run: a successful warm-up does not print its log" '! printf "%s\n" "$OUT" | grep -q "warmup log line"'
# spec: BUILD-084: the programs are built on their own, and finished, before `cargo test` builds anything: else two compilers of `shale`
check "run: the programs are built once, with the examples, and that build ends before the warm-up begins (BUILD-084)" '
  [ "$(grep -c "^programs begin build --locked --bins --examples$" "$EVENTS")" = 1 ] && [ "$(grep -c "^programs begin" "$EVENTS")" = 1 ] &&
  [ "$(nopos "programs end")" -gt 0 ] && [ "$(nopos "programs end")" -lt "$(nopos "warmup begin")" ]'
par_run "programs failing" FAKE_FAIL_PROGRAMS=yes
check "run: a failing build of the programs fails the run, shows its log and starts no warm-up and no suite" '
  [ "$CODE" = 1 ] && printf "%s\n" "$OUT" | grep -q "the cargo build of the programs .* failed" && printf "%s\n" "$OUT" | grep -q "programs broke" &&
  ! grep -q "^warmup begin" "$EVENTS" && ! grep -q "^start " "$EVENTS"'
par_run "warm-up failing" FAKE_FAIL_WARMUP=yes
check "run: a failing warm-up fails the run, names the warm-up, shows its log and starts no suite" '
  [ "$CODE" = 1 ] && printf "%s\n" "$OUT" | grep -q "the cargo warm-up (cargo test --locked --no-run) failed" &&
  printf "%s\n" "$OUT" | grep -q "warmup broke" && ! grep -q "^start " "$EVENTS"'
check "run: and the stacks are taken down after a failing warm-up" '[ "$(grep -c "^begin caldav reset" "$EVENTS")" = 2 ] && [ "$(grep -c "^begin mail reset" "$EVENTS")" = 2 ]'

# the guard (#1362): a test binary built from another checkout stops the run before any suite, and says so
mkdir -p "$TMP/somewhere/else/worktree" && : > "$TMP/somewhere/else/worktree/Cargo.toml"
printf 'ELF\000%s/crates/shale-addon-latex\000\n' "$TMP/somewhere/else/worktree" > "$TMP/foreign-test-bin"
par_run "foreign binary" FAKE_FOREIGN_BIN="$TMP/foreign-test-bin"
check "run: a test binary of another checkout is refused with the other checkout named, and no suite starts" '
  [ "$CODE" = 1 ] && printf "%s\n" "$OUT" | grep -Fq "REFUSED: the test binary $TMP/foreign-test-bin was built from another checkout: $TMP/somewhere/else/worktree" &&
  printf "%s\n" "$OUT" | grep -Fq "no suite was started" && ! grep -q "^start " "$EVENTS"'

# the seeding tool of the Matrix suite (CHAT-240) is built once before the suites, so the verification test does not say SKIPPED
par_run "seed build" SHALE_ENV_TESTS_SUITES="matrix_env"
check "run: the seeding tool is built once, before the Matrix suite starts" '
  [ "$CODE" = 0 ] && [ "$(grep -c "^seed build$" "$EVENTS")" = 1 ] && [ "$(nopos "seed build")" -lt "$(nopos "start matrix_env --test-threads=1")" ]'
par_run "seed build kept" SHALE_ENV_TESTS_SUITES="matrix_env" SHALE_MATRIX_TEST_SEED_BIN=/somewhere/matrix-seed
check "run: a seeding tool that SHALE_MATRIX_TEST_SEED_BIN names is not built again" '[ "$CODE" = 0 ] && ! grep -q "^seed build$" "$EVENTS"'
par_run "seed build skipped" SHALE_ENV_TESTS_SUITES="mail_env"
check "run: a run without the Matrix suite builds no seeding tool" '[ "$CODE" = 0 ] && ! grep -q "^seed build$" "$EVENTS"'
par_run "seed build failing" SHALE_ENV_TESTS_SUITES="matrix_env" FAKE_FAIL_SEED=yes
check "run: a failing build of the seeding tool fails the run, shows its log and starts no suite" '
  [ "$CODE" = 1 ] && printf "%s\n" "$OUT" | grep -q "the build of tools/matrix-seed failed" && printf "%s\n" "$OUT" | grep -q "seed broke" && ! grep -q "^start " "$EVENTS"'

# spec: DEV-011 (#1087): the builds run before any stack starts when SHALE_ENV_TESTS_BUILD_FIRST=yes (the tag CI: rustc was killed
# next to the running stacks on the arm64 runner), after the stacks are up by default (a landing keeps the overlap of the stack starts)
par_run "build first" SHALE_ENV_TESTS_BUILD_FIRST=yes
check "run: with BUILD_FIRST=yes the warm-up, the seeding tool build and the Zammad and CalDAV helper builds end before the first stack helper begins" '
  [ "$CODE" = 0 ] && [ "$(nopos "warmup end")" -gt 0 ] && [ "$(grep -cx "seed build" "$EVENTS")" = 3 ] &&
  first_up=$(grep -nE "^begin (caldav|mail|tex|forgejo|smb|zammad|paperless|xwiki) (up|build|fuse-mount)$" "$EVENTS" | head -n 1 | cut -d: -f1) &&
  [ -n "$first_up" ] && [ "$(nopos "warmup end")" -lt "$first_up" ] &&
  [ "$(grep -nx "seed build" "$EVENTS" | tail -n 1 | cut -d: -f1)" -lt "$first_up" ]'
check "run: with BUILD_FIRST=yes the suites still start after the stacks are up" '
  [ "$(nopos "finish caldav up")" -lt "$(nopos "start addon_caldav::env_tests --test-threads=1")" ]'
par_run "build first failing" SHALE_ENV_TESTS_BUILD_FIRST=yes FAKE_FAIL_WARMUP=yes
check "run: with BUILD_FIRST=yes a failing warm-up starts no stack and no suite" '
  [ "$CODE" = 1 ] && printf "%s\n" "$OUT" | grep -q "the cargo warm-up .* failed" && ! grep -q "^begin .* up" "$EVENTS" && ! grep -q "^start " "$EVENTS"'
par_run "build after" SHALE_ENV_TESTS_BUILD_FIRST=no
check "run: by default the warm-up begins after the stacks are up (their start overlaps nothing it would slow)" '
  [ "$CODE" = 0 ] && [ "$(nopos "finish caldav up")" -lt "$(nopos "warmup begin")" ] && [ "$(nopos "begin caldav up")" -lt "$(nopos "warmup begin")" ]'
par_run "build default"
check "run: without the setting the order is the default one" '[ "$CODE" = 0 ] && [ "$(nopos "finish mail up")" -lt "$(nopos "warmup begin")" ]'
run_fails "a BUILD_FIRST that is not yes or no fails at once" "SHALE_ENV_TESTS_BUILD_FIRST must be yes or no, not 'maybe'" "SHALE_ENV_TESTS_SUITES=mail_env" SHALE_ENV_TESTS_BUILD_FIRST=maybe

# tex_install and tex_import share one install of TeX Live: one after the other, but beside the other suites
par_run "install and import" FAKE_SLEEP=0.1 SHALE_ENV_TESTS_SUITES="mail_env" SHALE_ENV_TESTS_TEX_INSTALL=yes SHALE_ENV_TESTS_TEX_IMPORT=yes
check "run: tex_install ends before tex_import starts" '
  [ "$CODE" = 0 ] && [ "$(nopos "end tex_install")" -gt 0 ] && [ "$(nopos "end tex_install")" -lt "$(nopos "start tex_import --test-threads=1")" ]'
check "run: and they run beside the other suites" '[ "$(nopos "start tex_install --test-threads=1")" -lt "$(nopos "end mail_env")" ] && printf "%s\n" "$OUT" | grep -q "^===== tex_install+tex_import: exit 0"'
par_run "install failing" FAKE_FAIL=tex_install SHALE_ENV_TESTS_TEX_INSTALL=yes SHALE_ENV_TESTS_TEX_IMPORT=yes SHALE_ENV_TESTS_SUITES="mail_env"
check "run: a failed tex_install still lets tex_import run, and names the pair" '
  [ "$CODE" = 1 ] && grep -qx "end tex_import" "$EVENTS" && printf "%s\n" "$OUT" | grep -q "^FAILED suites: tex_install+tex_import$"'



# spec: DEV-034: one checkout at a time uses the podman stacks (#420). `run` is started with fake helpers
# (the real ones are in a copy of the tree), a fake cargo and a fake container engine.
LT="$TMP/lt"
mkdir -p "$LT/.forgejo/scripts" "$LT/tests/mail-env" "$LT/tests/caldav-env" "$LT/tests/tex-env" "$LT/tests/forgejo-env" "$LT/tests/smb-env" "$LT/tests/zammad-env" "$LT/tests/xwiki-env" "$LT/tests/paperless-env" "$LT/lbin"
cp "$SCRIPT" "$LT/.forgejo/scripts/env-tests.sh"
cp "$(dirname "$SCRIPT")/../../tests/env-lock.sh" "$LT/tests/env-lock.sh"
for h in mail-env caldav-env tex-env forgejo-env smb-env zammad-env xwiki-env paperless-env; do
  # each helper records that it ran and whether it saw the held marker
  cat > "$LT/tests/$h/$h.sh" <<'HELPER'
#!/bin/sh
echo "$(basename "$0") $* token=${SHALE_ENV_LOCK_TOKEN:-none}" >> "$LOG"
HELPER
done
cat > "$LT/lbin/cargo" <<'CARGO'
#!/bin/sh
echo "cargo $*" >> "$LOG"
echo "test result: ok. 1 passed; 0 failed; 0 ignored"
CARGO
printf '#!/bin/sh\n' > "$LT/lbin/fusermount3"
chmod +x "$LT/lbin/cargo" "$LT/lbin/fusermount3"
# a helper that takes the lock the way the real ones do, to see a child under the holder
cat > "$LT/child.sh" <<'CHILD'
#!/bin/sh
. "$(dirname "$0")/tests/env-lock.sh"
shale_env_lock
echo "child got through" >> "$LOG"
CHILD

lt_run() { # runs `env-tests.sh run podman` in the copy, in the background; $1 is the log
  (cd "$LT" && PATH="$LT/lbin:$PATH" LOG="$1" SHALE_ENV_TESTS_TEX_THREADS=1 SHALE_ENV_TESTS_SUITES="addon_caldav::env_tests mail_env tex_env forgejo_env smb_fuse_env matrix_env" sh .forgejo/scripts/env-tests.sh run podman > "$1.out" 2>&1; echo $? > "$1.rc") &
}
lt_wait_for() { # <file> <text>: up to 60 s (a landing runs this beside everything else)
  i=0; while [ "$i" -lt 600 ]; do grep -Fq -- "$2" "$1" 2>/dev/null && return 0; i=$((i + 1)); sleep 0.1; done; return 1
}
lt_lock_report() { # <lock file>: says why a lock check failed: the lock state, the note, and every process that has the file open
  if flock -n "$1" true 2>/dev/null; then echo "  diag: the lock is free"; else echo "  diag: the lock is HELD"; fi
  if [ -f "$1.who" ]; then echo "  diag: the note is still there: $(cat "$1.who")"; else echo "  diag: the note is gone"; fi
  for _fd in /proc/[0-9]*/fd/*; do
    [ "$(readlink "$_fd" 2>/dev/null)" = "$1" ] || continue
    _p=${_fd#/proc/}; _p=${_p%%/*}
    echo "  diag: holder pid $_p ($(tr '\\0' ' ' < "/proc/$_p/cmdline" 2>/dev/null)) parent $(ps -o ppid= -p "$_p" 2>/dev/null) fd ${_fd##*/}"
  done
}
lt_check() { # <name> <command>
  N=$((N + 1))
  if eval "$2"; then echo "ok $N - $1"; else echo "not ok $N - $1"; FAILED=1; fi
}

if command -v flock >/dev/null 2>&1; then
  # a first holder (another checkout) has the lock
  : > "$TMP/hold.ready"
  (exec 8>>"$SHALE_ENV_LOCK_FILE"; flock 8; echo held > "$TMP/hold.ready"; sleep 30) &
  HOLDER=$!
  lt_wait_for "$TMP/hold.ready" held
  lt_run "$TMP/second.log"
  lt_wait_for "$TMP/second.log.out" "waiting for the podman test stacks, used by another checkout"
  lt_check "dev_034: a second env-tests.sh run says it waits for the stacks" '[ -f "$TMP/second.log.out" ] && grep -Fq "waiting for the podman test stacks, used by another checkout" "$TMP/second.log.out"'
  sleep 0.5
  lt_check "dev_034: and has started nothing while the lock is held elsewhere" '[ ! -s "$TMP/second.log" ] && [ ! -f "$TMP/second.log.rc" ]'
  # the other checkout lets go: the run goes on
  pkill -P "$HOLDER" sleep 2>/dev/null; kill "$HOLDER" 2>/dev/null; wait "$HOLDER" 2>/dev/null
  lt_wait_for "$TMP/second.log.rc" 0
  lt_check "dev_034: when the lock is free the run starts and ends well" '[ "$(cat "$TMP/second.log.rc" 2>/dev/null)" = 0 ] && grep -q "^cargo " "$TMP/second.log"'
  lt_check "dev_034: the helpers the run starts saw the held marker (they would deadlock on it otherwise)" '[ "$(grep -c "token=none" "$TMP/second.log")" = 0 ] && grep -q "mail-env.sh up token=." "$TMP/second.log"'
  wait

  # a child that takes the lock while its parent holds it does not wait for it
  rm -f "$TMP/nest.log"
  (. "$LT/tests/env-lock.sh"; shale_env_lock; LOG="$TMP/nest.log"; export LOG; timeout 10 sh "$LT/child.sh"; echo "rc=$?" >> "$TMP/nest.log")
  lt_check "dev_034: a child started by the holder does not wait for its parent" 'grep -q "child got through" "$TMP/nest.log" && grep -q "rc=0" "$TMP/nest.log"'

  # a stale marker (the holder is gone) and a foreign one (another holder wrote another token) skip nothing
  rm -f "$TMP/stale.log"
  printf 'stale-token\n' > "$SHALE_ENV_LOCK_FILE"
  (LOG="$TMP/stale.log" SHALE_ENV_LOCK_TOKEN=stale-token timeout 10 sh "$LT/child.sh" 2> "$TMP/stale.err")
  lt_check "dev_034: a stale marker (nobody holds the lock) is no reason to skip it: the lock is taken, with a new token" 'grep -q "child got through" "$TMP/stale.log" && [ "$(cat "$SHALE_ENV_LOCK_FILE")" != stale-token ]'
  rm -f "$TMP/foreign.log"
  (exec 8>>"$SHALE_ENV_LOCK_FILE"; flock 8; printf 'holder-token\n' > "$SHALE_ENV_LOCK_FILE"; sleep 30) &
  HOLDER=$!
  lt_wait_for "$SHALE_ENV_LOCK_FILE" holder-token
  (LOG="$TMP/foreign.log" SHALE_ENV_LOCK_TOKEN=inherited-token timeout 10 sh "$LT/child.sh" 2> "$TMP/foreign.err") &
  lt_wait_for "$TMP/foreign.err" "waiting for the podman test stacks"
  pkill -f "$LT/child.sh" 2>/dev/null
  wait $!
  lt_check "dev_034: an inherited marker that is not the holder's token still waits for the lock" '[ ! -s "$TMP/foreign.log" ] && grep -Fq "waiting for the podman test stacks" "$TMP/foreign.err"'
  pkill -P "$HOLDER" sleep 2>/dev/null; kill "$HOLDER" 2>/dev/null; wait "$HOLDER" 2>/dev/null
else
  echo "ok - dev_034: skipped, flock is not installed here"
fi


# --- the Matrix suite takes a machine-wide lock of its own (spec DEV-011, CHAT-240, #897) ---
# matrix_run <scenario> [VAR=value…]: `run` of the Matrix suite alone, with the fake cargo, in the background; output in $SCENARIO/out, exit code in $SCENARIO/rc
matrix_run() {
  _sc=$1; shift
  mkdir -p "$_sc"; : > "$_sc/calls"
  ( env -u SHALE_ENV_TESTS_SUITES "$@" SHALE_ENV_TESTS_SUITES=matrix_env PATH="${MATRIX_PATH:-$TMP/runbin:$PATH}" SCENARIO="$_sc" \
      SHALE_TEX_FAILED_LOGS="$_sc/failed" sh "$SCRIPT" run podman > "$_sc/out" 2>&1; echo $? > "$_sc/rc" ) &
}
mx_ran() { grep -q "^cargo test --locked --no-fail-fast -- --ignored matrix_env" "$1/calls"; }

if command -v flock >/dev/null 2>&1; then
  # the first run (another checkout, or a landing) holds the lock and wrote who it is into <lock>.who
  MX="$TMP/mx1"; mkdir -p "$MX"
  (exec 8>>"$SHALE_MATRIX_ENV_LOCK_FILE"; flock 8; echo "pid 4242 in /other/checkout" > "$SHALE_MATRIX_ENV_LOCK_FILE.who"
   while [ ! -f "$MX/release" ]; do sleep 0.05; done) &
  HOLDER=$!
  lt_wait_for "$SHALE_MATRIX_ENV_LOCK_FILE.who" "pid 4242"
  matrix_run "$MX/second"
  lt_wait_for "$MX/second/out" "waiting for the Matrix test stack"
  lt_check "dev_011: a second Matrix run says it waits and who holds the lock" 'grep -Fq "holder: pid 4242 in /other/checkout" "$MX/second/out"'
  sleep 1
  lt_check "dev_011: the second Matrix run does not start the suite while the lock is held" '[ ! -f "$MX/second/rc" ] && ! mx_ran "$MX/second"'
  touch "$MX/release"
  wait "$HOLDER"
  lt_wait_for "$MX/second/rc" 0
  lt_check "dev_011: when the lock is free the Matrix run starts the suite and ends well, and takes its note away" '[ "$(cat "$MX/second/rc")" = 0 ] && mx_ran "$MX/second" && [ ! -f "$SHALE_MATRIX_ENV_LOCK_FILE.who" ]'
  wait

  # the override variable names the file: a run with another file does not wait for the held one
  MX="$TMP/mx2"; mkdir -p "$MX"
  (exec 8>>"$SHALE_MATRIX_ENV_LOCK_FILE"; flock 8; while [ ! -f "$MX/release" ]; do sleep 0.05; done) &
  HOLDER=$!
  sleep 0.3
  matrix_run "$MX/other" SHALE_MATRIX_ENV_LOCK_FILE="$TMP/mx2-other.lock"
  lt_wait_for "$MX/other/rc" 0
  lt_check "dev_011: SHALE_MATRIX_ENV_LOCK_FILE names the lock file (another file is not held)" '[ "$(cat "$MX/other/rc")" = 0 ] && mx_ran "$MX/other" && [ -f "$TMP/mx2-other.lock" ] && ! grep -Fq "waiting" "$MX/other/out"'
  touch "$MX/release"; wait "$HOLDER"; wait

  # the default is a file under the user's cache dir (XDG_CACHE_HOME first), created with its folder, never inside a git dir
  MX="$TMP/mx3"
  matrix_run "$MX" XDG_CACHE_HOME="$TMP/xdg-cache" SHALE_MATRIX_ENV_LOCK_FILE=
  lt_wait_for "$MX/rc" 0
  lt_check "dev_011: the default Matrix lock file is shale-test/matrix-env.lock under the cache dir" '[ "$(cat "$MX/rc")" = 0 ] && [ -f "$TMP/xdg-cache/shale-test/matrix-env.lock" ]'
  wait
else
  echo "ok - dev_011: skipped, flock is not installed here"
fi

# without flock the run says so and goes on without the lock (macOS): a PATH with the tools of the script, but no flock
mkdir -p "$TMP/noflock"
for tool in sh cat date mktemp mkdir rm tee grep sort paste ls wc dirname basename tr sleep pgrep kill od mv head awk sed env uname; do
  src=$(command -v "$tool" 2>/dev/null) && [ -x "$src" ] && ln -sf "$src" "$TMP/noflock/$tool"
done
cp "$TMP/runbin/cargo" "$TMP/noflock/cargo"
MX="$TMP/mx4"
MATRIX_PATH="$TMP/noflock" matrix_run "$MX"
lt_wait_for "$MX/rc" 0
lt_check "dev_011: without flock the Matrix run says so and runs the suite without the lock" '[ "$(cat "$MX/rc" 2>&1)" = 0 ] && grep -Fq "flock is not installed" "$MX/out" && mx_ran "$MX"'
wait

# --- one Matrix lock for every Matrix run, and the seeding tool of the checkout's own tree (spec DEV-011, CHAT-240, #921) ---
REPO_ROOT=$(cd "$(dirname "$SCRIPT")/../.." && pwd)
# the tool is built into the target dir of the checkout: <CARGO_TARGET_DIR or ./target>/matrix-seed, never a path shared by all sessions
lt_check "dev_011: the seeding tool's target dir is the checkout's own target/matrix-seed" '[ "$(env -u SHALE_MATRIX_SEED_TARGET -u CARGO_TARGET_DIR sh "$SCRIPT" seed-target)" = "$REPO_ROOT/target/matrix-seed" ]'
lt_check "dev_011: CARGO_TARGET_DIR moves the seeding tool's target dir with it" '[ "$(env -u SHALE_MATRIX_SEED_TARGET CARGO_TARGET_DIR=/own/target sh "$SCRIPT" seed-target)" = "/own/target/matrix-seed" ]'
lt_check "dev_011: SHALE_MATRIX_SEED_TARGET overrides the seeding tool's target dir" '[ "$(SHALE_MATRIX_SEED_TARGET=/elsewhere CARGO_TARGET_DIR=/own/target sh "$SCRIPT" seed-target)" = "/elsewhere" ]'

# `run` builds there and hands exactly that binary to the Matrix suite (the fake cargo logs SHALE_MATRIX_TEST_SEED_BIN of every call)
MX="$TMP/own1"
matrix_run "$MX" SHALE_MATRIX_SEED_TARGET= CARGO_TARGET_DIR=
wait
lt_check "dev_011: run builds the seeding tool in the checkout's own tree and starts the suite with that binary" \
  '[ "$(cat "$MX/rc")" = 0 ] && grep -Fq -- "--target-dir $REPO_ROOT/target/matrix-seed" "$MX/calls" && [ "$(tail -n 1 "$MX/seedbins")" = "$REPO_ROOT/target/matrix-seed/debug/matrix-seed" ]'
MX="$TMP/own2"
matrix_run "$MX" SHALE_MATRIX_SEED_TARGET= CARGO_TARGET_DIR=/lane/target
wait
lt_check "dev_011: the seeding tool follows the CARGO_TARGET_DIR of the run" \
  '[ "$(cat "$MX/rc")" = 0 ] && grep -Fq -- "--target-dir /lane/target/matrix-seed" "$MX/calls" && [ "$(tail -n 1 "$MX/seedbins")" = "/lane/target/matrix-seed/debug/matrix-seed" ]'
MX="$TMP/own3"
matrix_run "$MX" SHALE_MATRIX_SEED_TARGET=/override-seed
wait
lt_check "dev_011: SHALE_MATRIX_SEED_TARGET overrides where the seeding tool is built, and the suite gets that binary" \
  '[ "$(cat "$MX/rc")" = 0 ] && grep -Fq -- "--target-dir /override-seed" "$MX/calls" && [ "$(tail -n 1 "$MX/seedbins")" = "/override-seed/debug/matrix-seed" ]'
MX="$TMP/own4"
matrix_run "$MX" SHALE_MATRIX_TEST_SEED_BIN=/given/matrix-seed
wait
lt_check "dev_011: a SHALE_MATRIX_TEST_SEED_BIN of the caller is kept and nothing is built" \
  '[ "$(cat "$MX/rc")" = 0 ] && ! grep -Fq "tools/matrix-seed" "$MX/calls" && [ "$(tail -n 1 "$MX/seedbins")" = "/given/matrix-seed" ]'

if command -v flock >/dev/null 2>&1; then
  # the lock is held for the suite only, never for a build: the warm-up and the seeding tool's build see it free, the suite sees
  # it held, with the builds first (SHALE_ENV_TESTS_BUILD_FIRST=yes, #1087) and after the (here: no) stacks (the default)
  for bf in yes no; do
    MX="$TMP/bf-$bf"
    matrix_run "$MX" SHALE_ENV_TESTS_BUILD_FIRST=$bf
    wait
    lt_check "dev_011: SHALE_ENV_TESTS_BUILD_FIRST=$bf: the builds run without the Matrix lock, the suite with it, and it is free again" \
      '[ "$(cat "$MX/rc")" = 0 ] && grep -qx "programs free" "$MX/lockstate" && grep -qx "warmup free" "$MX/lockstate" && grep -qx "seedbuild free" "$MX/lockstate" && grep -qx "suite held" "$MX/lockstate" && ! grep -q "^\(programs\|warmup\|seedbuild\) held" "$MX/lockstate" && flock -n "$SHALE_MATRIX_ENV_LOCK_FILE" true && [ ! -f "$SHALE_MATRIX_ENV_LOCK_FILE.who" ]'
  done

  # a failing suite frees the lock and takes its note away
  MX="$TMP/mxfail"
  matrix_run "$MX" FAKE_MX_FAIL=yes
  wait
  lt_check "dev_011: a failing Matrix suite frees the lock and removes its note" \
    '[ "$(cat "$MX/rc")" != 0 ] && flock -n "$SHALE_MATRIX_ENV_LOCK_FILE" true && [ ! -f "$SHALE_MATRIX_ENV_LOCK_FILE.who" ]'
  # a failing build of the seeding tool never takes the lock
  MX="$TMP/mxbuildfail"
  matrix_run "$MX" FAKE_FAIL_SEED=yes
  wait
  lt_check "dev_011: a failed seeding build does not touch the lock" \
    '[ "$(cat "$MX/rc")" != 0 ] && ! mx_ran "$MX" && flock -n "$SHALE_MATRIX_ENV_LOCK_FILE" true && [ ! -f "$SHALE_MATRIX_ENV_LOCK_FILE.who" ]'

  # an interrupted run (TERM) frees the lock and removes its note, also while the suite hangs
  MX="$TMP/mxterm"; mkdir -p "$MX"; : > "$MX/calls"
  env -u SHALE_ENV_TESTS_SUITES FAKE_MX_HANG=yes SHALE_ENV_TESTS_SUITES=matrix_env PATH="$TMP/runbin:$PATH" SCENARIO="$MX" SHALE_TEX_FAILED_LOGS="$MX/failed" \
    sh "$SCRIPT" run podman > "$MX/out" 2>&1 &
  RUNPID=$!
  lt_wait_for "$MX/hanging" hanging
  lt_check "dev_011: a running Matrix suite holds the lock and says who" 'grep -Eq "^pid [0-9]+ since [0-9-]+ [0-9:]+ in " "$SHALE_MATRIX_ENV_LOCK_FILE.who" && ! flock -n "$SHALE_MATRIX_ENV_LOCK_FILE" true'
  kill -TERM "$RUNPID"
  wait "$RUNPID" 2>/dev/null
  # no waiting for the lock here (DEV-130): `run` ends its jobs before it exits, so the lock is free the moment `run` is gone
  lt_check "dev_011: an interrupted Matrix run frees the lock and removes its note" \
    'flock -n "$SHALE_MATRIX_ENV_LOCK_FILE" true && [ ! -f "$SHALE_MATRIX_ENV_LOCK_FILE.who" ] || { lt_lock_report "$SHALE_MATRIX_ENV_LOCK_FILE"; false; }'

  # matrix-exec (the seeding tool's sub-commands, a lane's single test, a hand run) takes the same lock as the suite: it waits for a holder
  MX="$TMP/ex1"; mkdir -p "$MX"
  (exec 8>>"$SHALE_MATRIX_ENV_LOCK_FILE"; flock 8; echo "pid 4343 in /holder/checkout" > "$SHALE_MATRIX_ENV_LOCK_FILE.who"
   while [ ! -f "$MX/release" ]; do sleep 0.05; done) &
  HOLDER=$!
  lt_wait_for "$SHALE_MATRIX_ENV_LOCK_FILE.who" "pid 4343"
  # with an fd 9 of the caller's (a landing holds its lock on one): the words still go to stderr
  (sh "$SCRIPT" matrix-exec sh -c 'echo ran > "$1"; cat "$2" > "$3"' x "$MX/ran" "$SHALE_MATRIX_ENV_LOCK_FILE.who" "$MX/who" > "$MX/out" 2>&1 9> "$MX/fd9"; echo $? > "$MX/rc") &
  lt_wait_for "$MX/out" "waiting for the Matrix test stack"
  lt_check "dev_011: matrix-exec waits for a running Matrix run and names its holder" 'grep -Fq "holder: pid 4343 in /holder/checkout" "$MX/out" || { echo "it said: $(cat "$MX/out")"; false; }'
  sleep 1
  lt_check "dev_011: matrix-exec does not run its command while the lock is held" '[ ! -f "$MX/ran" ] && [ ! -f "$MX/rc" ]'
  touch "$MX/release"
  wait "$HOLDER"
  lt_wait_for "$MX/rc" 0
  lt_check "dev_011: matrix-exec runs its command when the lock is free, with its own holder note (pid, time, folder), removed again afterwards" \
    '[ "$(cat "$MX/rc")" = 0 ] && [ -f "$MX/ran" ] && grep -Eq "^pid [0-9]+ since [0-9-]+ [0-9:]+ in $REPO_ROOT\$" "$MX/who" && [ ! -f "$SHALE_MATRIX_ENV_LOCK_FILE.who" ]'
  wait

  # the command of matrix-exec keeps the exit status, and does not inherit the lock descriptor (a daemon it starts cannot keep the lock)
  MX="$TMP/ex4"; mkdir -p "$MX"
  sh "$SCRIPT" matrix-exec sh -c '(sleep 3 &) ; exit 7' > "$MX/out" 2>&1; echo $? > "$MX/rc"
  lt_check "dev_011: matrix-exec returns the status of its command, and a process it left behind does not keep the lock" \
    '[ "$(cat "$MX/rc")" = 7 ] && flock -n "$SHALE_MATRIX_ENV_LOCK_FILE" true && [ ! -f "$SHALE_MATRIX_ENV_LOCK_FILE.who" ]'

  # a Matrix suite and a matrix-exec at the same time take turns: the one that comes second waits for the first
  MX="$TMP/ex2"; mkdir -p "$MX"
  (sh "$SCRIPT" matrix-exec sh -c 'echo first-start >> "$1"; while [ ! -f "$2" ]; do sleep 0.05; done; echo first-end >> "$1"' x "$MX/order" "$MX/release" > "$MX/first.out" 2>&1) &
  FIRST=$!
  lt_wait_for "$MX/order" "first-start"
  matrix_run "$MX/second"
  lt_wait_for "$MX/second/out" "waiting for the Matrix test stack"
  lt_check "dev_011: a Matrix suite run waits for a matrix-exec (one lock for every Matrix run) and does not start" '! mx_ran "$MX/second" && [ ! -f "$MX/second/rc" ]'
  touch "$MX/release"
  wait "$FIRST"
  lt_wait_for "$MX/second/rc" 0
  lt_check "dev_011: the suite starts only after the matrix-exec ended" '[ "$(cat "$MX/second/rc")" = 0 ] && mx_ran "$MX/second" && grep -Fq first-end "$MX/order"'
  wait

  # a command run by a holder (the suite's own tests, or a matrix-exec inside a matrix-exec) does not wait for the lock it is under
  MX="$TMP/ex3"; mkdir -p "$MX"
  (sh "$SCRIPT" matrix-exec sh "$SCRIPT" matrix-exec sh -c 'echo nested > "$1"' x "$MX/nested" > "$MX/out" 2>&1; echo $? > "$MX/rc") &
  lt_wait_for "$MX/rc" 0
  lt_check "dev_011: a matrix-exec under a holder does not wait for its own lock" '[ "$(cat "$MX/rc")" = 0 ] && [ -f "$MX/nested" ] && ! grep -Fq waiting "$MX/out"'
  wait
else
  echo "ok - dev_011: skipped, flock is not installed here"
fi


# --- the guard against ignored tests that no suite runs (`check-covered`, DEV-173, #1345): no cargo, fixture trees in a temp folder ---
# cc_tree <name>: a fresh git tree $CC with a root package and one crate that is a default member; the tests below add files
cc_tree() {
  CC="$TMP/cc-$1"
  mkdir -p "$CC/src/mail" "$CC/crates/ok/src" "$CC/.forgejo/scripts"
  printf '[workspace]\nmembers = ["crates/ok", "crates/out"]\ndefault-members = [".",\n  "crates/ok"]\n' > "$CC/Cargo.toml"
  # a suite name in the fn name, reasons on the attribute, attributes and a doc comment between #[ignore] and fn
  printf '/// doc\n#[test]\n#[ignore = "needs the stack"]\n#[cfg(unix)]\n/// more doc\npub fn matrix_env_a() {}\n' > "$CC/crates/ok/src/lib.rs"
  # a suite name in the module path (src/mail/env_tests.rs is mail::env_tests, the suite is mail_env: only the fn name matches it)
  printf '// #[ignore]\n//! #[ignore]\nfn text() { let s = "#[ignore]"; }\n#[ignore]\n#[test]\nfn mail_env_b() {}\n' > "$CC/src/mail/env_tests.rs"
}
# cc_run: runs the check on $CC (git-tracked as it is), sets OUT and CODE
cc_run() {
  git -C "$CC" init -q 2>/dev/null
  git -C "$CC" add -A
  OUT=$(sh "$SCRIPT" check-covered "$CC" 2>&1)
  CODE=$?
}
cc_check() { # <name> <exit code wanted> <text that must be in the output, or empty>
  if [ "$CODE" = "$2" ] && { [ -z "$3" ] || printf '%s\n' "$OUT" | grep -Fq -- "$3"; }; then echo "ok - dev_173: $1"; else echo "not ok - dev_173: $1 (exit $CODE, wanted $2 and '$3'): $OUT"; FAILED=1; fi
}

cc_tree good
cc_run
cc_check "check-covered: ignored tests run by a suite pass, and attributes in comments and strings are not tests" 0 "checked 2 ignored tests"

cc_tree outside
mkdir -p "$CC/crates/out/src"
printf '#[test]\n#[ignore]\nfn matrix_env_c() {}\n' > "$CC/crates/out/src/lib.rs"
cc_run
cc_check "check-covered: a crate with an ignored test outside default-members fails and names file, test and what to do" 1 "crates/out/src/lib.rs:2:"
cc_check "check-covered: ... and says to add it to default-members" 1 'add "crates/out" to default-members'

cc_tree nobody
printf '#[test]\n#[ignore = "by hand"]\nfn nobody_runs_this() {}\n' > "$CC/src/lonely.rs"
cc_run
cc_check "check-covered: an ignored test that no suite matches fails, names file and test, and says how to list it" 1 'src/lonely.rs:2: the ignored test nobody_runs_this'
cc_check "check-covered: ... with the line to add" 1 'add the line "src/lonely.rs::nobody_runs_this | <who runs it and how>"'

cc_tree listed
printf '#[test]\n#[ignore = "by hand"]\nfn nobody_runs_this() {}\n#[test]\n#[ignore]\nfn nobody_runs_that() {}\n' > "$CC/src/lonely.rs"
printf '# a comment\n\nsrc/lonely.rs::nobody_runs_* | by hand: cargo test -- --ignored nobody\n' > "$CC/.forgejo/scripts/env-tests-elsewhere.txt"
cc_run
cc_check "check-covered: a listed test (a prefix line covers two) passes" 0 "checked 4 ignored tests"

cc_tree stale
printf 'src/gone.rs::old_test | by hand\nsrc/mail/env_tests.rs::mail_env_b | by hand\nno reason here\n' > "$CC/.forgejo/scripts/env-tests-elsewhere.txt"
cc_run
cc_check "check-covered: a stale line fails, names file, test and line, and says what to do" 1 'line 1: src/gone.rs::old_test matches no ignored test any more: remove the line'
cc_check "check-covered: a line for a test that a suite runs is stale too" 1 'src/mail/env_tests.rs::mail_env_b is listed, but the suite mail_env runs it: remove the line'
cc_check "check-covered: a line with no reason is refused" 1 'line 3: "no reason here" is not'

# the module path counts: a suite name in the path of the file runs the tests of that file (the zammad suite's filter is a path)
cc_tree path
mkdir -p "$CC/src/addon_zammad/env_tests" "$CC/tests"
printf '#[test]\n#[ignore]\nfn in_process() {}\n' > "$CC/src/addon_zammad/env_tests/cases.rs"
printf '#[test]\n#[ignore]\nfn xwiki_env_x() {}\n#[test]\n#[ignore]\nfn mail_x() {}\n' > "$CC/tests/some.rs"
cc_run
cc_check "check-covered: a suite name in the module path of the file or in an integration test's fn name matches" 1 "tests/some.rs:5: the ignored test mail_x (mail_x) is run by no suite"
if ! printf '%s\n' "$OUT" | grep -Fq "addon_zammad"; then echo "ok - dev_173: check-covered: addon_zammad/env_tests/cases.rs matches zammad::env_tests by its path"; else echo "not ok - dev_173: check-covered: a path match was missed: $OUT"; FAILED=1; fi

# a guard that reads nothing must fail, never pass (DEV-173): no git repository, no ignored test, a tracked file missing on disk
cc_tree nogit
OUT=$(sh "$SCRIPT" check-covered "$CC" 2>&1); CODE=$?
cc_check "check-covered: a folder that is no git repository fails and says what could not be read" 1 "git could not list the tracked files"
cc_tree noignored
rm -f "$CC/crates/ok/src/lib.rs" "$CC/src/mail/env_tests.rs"
printf 'fn plain() {}\n' > "$CC/src/plain.rs"
cc_run
cc_check "check-covered: a git tree with no ignored test fails (0 found)" 1 "no #[ignore]d test was found"
cc_tree missing
git -C "$CC" init -q 2>/dev/null; git -C "$CC" add -A
rm -f "$CC/src/mail/env_tests.rs"
OUT=$(sh "$SCRIPT" check-covered "$CC" 2>&1); CODE=$?
cc_check "check-covered: a tracked file that is missing on disk fails and names it" 1 "src/mail/env_tests.rs: tracked by git but cannot be read"

# the real tree: every ignored test of this checkout is run by a suite or listed in env-tests-elsewhere.txt
OUT=$(cd "$(dirname "$SCRIPT")/../.." && sh "$SCRIPT" check-covered 2>&1)
CODE=$?
cc_check "check-covered: this checkout passes" 0 "checked "

exit "$FAILED"
