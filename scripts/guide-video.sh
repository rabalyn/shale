#!/usr/bin/env bash
# Records review videos of the features of Shale (DEV-145, #1263): one take per recipe of docs/screenshots/videos.conf, each in a
# folder of its own OUTSIDE the repository, for a person to watch before a video is promoted into the user guide
# (scripts/promote-video.sh) or published.
#
#   scripts/guide-video.sh                  every recipe
#   scripts/guide-video.sh link-completion  only these (by recipe name)
#   scripts/guide-video.sh --list           the recipe names
#   scripts/guide-video.sh --coverage       which spec rows and FEATURES sections no recipe shows (DEV-175, guide-video-report.sh)
#   scripts/guide-video.sh --stale <folder> which takes of a review folder must be recorded again (DEV-176, guide-video-report.sh)
#
# A take is the folder `<review folder>/<name>-<UTC yyyymmdd-hhmmss>/` with
#   video.webm      the recording (VP9, the size of the recipe, captions in a strip below the picture and a drawn pointer)
#   events.jsonl    the event log of the run, with content (DEV-132, DEV-137)
#   result.json     the report of the script (DEV-083)
#   run.log         what the program said
#   manifest.json   {"version":1,"name","title","feature","spec":[...],"commit","build","size":"WxH","frames":n,["overlay":"keys",]"video_sha256"}
#                   commit: the git commit of HEAD, with "-dirty" added when the working tree has changes; build: the first 12
#                   hex digits of the SHA-256 of the program that recorded
# A take that fails keeps `result.json`, `run.log` and `video-failed.png` (the window as it was when a check failed), but no video
# and no manifest. The take's folder is printed on stdout, one per line; what went wrong goes to stderr; the exit code is 1 when a
# take failed. For each take made, stderr also says how long its picture stands still (in total and the longest stretch), with a
# warning above 2 s.
#
# The review folder is $SHALE_REVIEW_DIR, else `shale-review` in the person's videos folder: `xdg-user-dir VIDEOS` when that tool
# exists and names a folder of its own, else $HOME/Videos. It is never inside the repository (the script refuses that).
#
# Environment (as in regen.sh): SHALE the program (default target/release/shale, else target/debug/shale); SHALE_FAKE_NOW the frozen
# clock (default 2026-11-15T10:00:00, UTC); SHALE_REGEN_DISPLAY=host to use the display of the session instead of a private Xvfb.
# Every take has a fresh profile (DEV-087): see regen.sh. Needs ffmpeg (the program encodes with it) and, unless the display is the
# session's, xvfb-run.
#
# A recipe may ask for the fence of the UI tests (DEV-222, DEV-174, #1347): `fence = yes`, `stacks = …`, `config = …`, `secrets = …`
# and `addons = …` (the keys are described in docs/screenshots/videos.conf). A fenced take is made by `tests/ui-env/ui-env.sh run`
# (a container with no way out but the test stacks, a fresh profile in memory, ffmpeg and xvfb in the image: the host needs neither for
# it) and gives the same take folder. The script starts no stack: bring the recipe's stacks up first (tests/<stack>-env/<stack>-env.sh
# up). SHALE_GUIDE_VIDEO_UI_ENV names another fence script (default tests/ui-env/ui-env.sh; the tests use it); SHALE_ADDONS_DIR the
# folder the helpers of `addons` are taken from (default: the folder of the program).
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/.." && pwd -P)
shots="$root/docs/screenshots"
recipes="${SHALE_GUIDE_VIDEO_RECIPES:-$shots/videos.conf}"  # another recipe file: one whose secrets are generated per take

# the two reports need no program, ffmpeg or display (DEV-175, DEV-176)
case "${1:-}" in --coverage | --stale) exec "$here/guide-video-report.sh" "$@" ;; esac

# prints one recipe per line as: name^Asize^Aview^Asteps^Avault^Aenv^Atitle^Afeature^Aspec^Alimit^Aoverlay^Afence^Astacks^Aconfig^Asecrets^Aaddons^Amount
read_recipes() {
    awk '
        function flush() { if (name != "") print name "\001" size "\001" view "\001" steps "\001" vault "\001" env "\001" title "\001" feature "\001" spec "\001" limit "\001" overlay "\001" fence "\001" stacks "\001" config "\001" secrets "\001" addons "\001" mount }
        /^[ \t]*(#|$)/ { next }
        /^\[.*\]$/ { flush(); name = substr($0, 2, length($0) - 2); size = "1920x1080"; view = ""; steps = ""; vault = ""; env = ""; title = ""; feature = ""; spec = ""; limit = ""; overlay = ""; fence = ""; stacks = ""; config = ""; secrets = ""; addons = ""; mount = ""; next }
        {
            i = index($0, "=")
            k = substr($0, 1, i - 1); v = substr($0, i + 1)
            gsub(/^[ \t]+|[ \t]+$/, "", k); gsub(/^[ \t]+|[ \t]+$/, "", v)
            if (k == "size") size = v
            else if (k == "view") view = v
            else if (k == "steps") steps = v
            else if (k == "vault") vault = v
            else if (k == "env") env = v
            else if (k == "title") title = v
            else if (k == "feature") feature = v
            else if (k == "spec") spec = v
            else if (k == "limit") limit = v
            else if (k == "overlay") overlay = v
            else if (k == "fence") fence = v
            else if (k == "stacks") stacks = v
            else if (k == "config") config = v
            else if (k == "secrets") secrets = v
            else if (k == "addons") addons = v
            else if (k == "mount") mount = v
        }
        END { flush() }
    ' "$recipes"
}

if [ "${1:-}" = "--list" ]; then
    read_recipes | cut -d$'\001' -f1
    exit 0
fi

# the person's videos folder
videos_dir() {
    local d=
    if command -v xdg-user-dir >/dev/null 2>&1; then
        d=$(xdg-user-dir VIDEOS 2>/dev/null) || d=
        # the tool prints $HOME when the person has no videos folder
        if [ -z "$d" ] || [ "$d" = "$HOME" ] || [ "$d" = "$HOME/" ]; then d=; fi
    fi
    echo "${d:-$HOME/Videos}"
}

# json_string <text>: the text as a JSON string
json_string() {
    local s=$1
    s=${s//\\/\\\\}
    s=${s//\"/\\\"}
    s=${s//$'\t'/ }
    s=$(printf '%s' "$s" | tr -d '\000-\037')
    printf '"%s"' "$s"
}

# standstill <video> <seconds>: how long the picture of the take stands still, in total and in one go, and a warning when one
# stretch is longer than 2 s (a viewer waits for something to happen). Nothing without ffmpeg (a take of the fence).
standstill() {
    command -v ffmpeg >/dev/null || return 0
    { ffmpeg -hide_banner -nostdin -i "$1" -vf "fps=10,scale=960:-2,freezedetect=n=0.00003:d=0.7" -map 0:v -f null - 2>&1 || true; } |
        awk -v length_s="$2" '
            function add(d) { total += d; if (d > longest) longest = d }
            /lavfi\.freezedetect\.freeze_start:/ { start = $NF; open = 1 }
            /lavfi\.freezedetect\.freeze_duration:/ { add($NF); open = 0 }
            # a stretch that goes on to the end of the clip has no duration of its own
            END {
                if (open && length_s > start) add(length_s - start)
                printf "standstill: %.1f s of %.1f s, longest %.1f s\n", total, length_s, longest
                if (longest > 2.0) print "guide-video: warning: the picture stands still for more than 2 s"
            }' >&2
}

sha256_of() {
    if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi
}

shale=${SHALE:-}
if [ -z "$shale" ]; then
    for c in "$root/target/release/shale" "$root/target/debug/shale"; do
        [ -x "$c" ] && shale=$c && break
    done
fi
[ -n "$shale" ] || { echo "guide-video: no shale binary; run cargo build --release or set SHALE" >&2; exit 1; }
# an old build may not know the pacing steps (BUILD-019)
newer=$(find "$root/src" "$root/Cargo.toml" "$root/Cargo.lock" -type f -newer "$shale" -print -quit 2>/dev/null || true)
[ -z "$newer" ] || { echo "guide-video: $shale is older than ${newer#"$root"/}; build it again (or set SHALE)" >&2; exit 1; }
wanted=("$@")
names=$(read_recipes | cut -d$'\001' -f1)
for w in "${wanted[@]}"; do
    grep -qx -- "$w" <<< "$names" || { echo "guide-video: no recipe named $w (see --list)" >&2; exit 1; }
done

# the fence of the UI tests, for the recipes that ask for it (DEV-222)
ui_env=${SHALE_GUIDE_VIDEO_UI_ENV:-$root/tests/ui-env/ui-env.sh}
# the folder the helpers of `addons` come from: the folder of the program, unless the person names another (DEV-174)
addon_dir=${SHALE_ADDONS_DIR:-$(dirname "$shale")}

refuse() { echo "guide-video: [$1]: $2; no take is made" >&2; exit 1; }

is_wanted() {
    [ ${#wanted[@]} -eq 0 ] && return 0
    [[ " ${wanted[*]} " == *" $1 "* ]]
}

# fixture_file <recipe> <key> <file>: <file> is a file below docs/screenshots/fixtures/ (no absolute path, no `..`, no link out of it)
fixture_file() {
    local name=$1 key=$2 rel=$3 base real
    case $rel in
        /* | .. | ../* | */.. | */../*) refuse "$name" "$key = $rel is not a file below docs/screenshots/fixtures/ (no absolute path, no ..)" ;;
    esac
    [ -f "$shots/fixtures/$rel" ] || refuse "$name" "$key = $rel: there is no file docs/screenshots/fixtures/$rel"
    base=$(cd "$shots/fixtures" && pwd -P)
    real=$(realpath -- "$shots/fixtures/$rel")
    case $real in "$base"/*) ;; *) refuse "$name" "$key = $rel leads out of docs/screenshots/fixtures/" ;; esac
}

# secrets_file <recipe> <file>: every line is a comment, empty, or `application|server|user|value` (tests/ui-env/seed-secrets); only the
# number of a bad line is told, never its text
secrets_file() {
    local bad
    bad=$(awk -F'|' '/^$/ { next } /^#/ { next } NF < 4 || $1 == "" || $2 == "" || $3 == "" || ($4 == "" && NF == 4) { print NR; exit }' "$2")
    [ -z "$bad" ] || refuse "$1" "secrets: line $bad of $2 is not application|server|user|value"
}

# the stacks the fence knows, asked of the fence script (one list: its own)
known_stacks=""
check_stacks() {
    local name=$1 s
    shift
    [ -n "$known_stacks" ] || known_stacks=$(bash "$ui_env" stacks 2>/dev/null) || refuse "$name" "the fence script $ui_env does not list its stacks"
    for s in "$@"; do
        case " $known_stacks " in *" $s "*) ;; *) refuse "$name" "stacks: $s is not a known stack (known: $known_stacks)" ;; esac
    done
}

# check_addons <recipe> <id>...: the helper and its manifest are built (DEV-174)
check_addons() {
    local name=$1 id
    shift
    for id in "$@"; do
        if [ ! -f "$addon_dir/shale-source-$id" ] || [ ! -f "$addon_dir/shale-source-$id.toml" ]; then
            refuse "$name" "addons: $addon_dir/shale-source-$id (and its .toml) is missing; build it with cargo build -p shale-addon-$id (SHALE_ADDONS_DIR names another folder)"
        fi
    done
}

# What a recipe may say, checked before any take: `overlay` is `keys` (the pressed keys drawn at the bottom right, KEY-082) or absent;
# `fence` is `yes` or absent; `stacks` name stacks of the fence, which it implies; `config` and `secrets` are files below
# docs/screenshots/fixtures/ and `secrets` needs the fence, so a real keyring is never touched; `addons` are built. Any other value is an
# error, and no take is made.
host_needed=no
fence_needed=no
while IFS=$'\001' read -r name _ _ _ _ _ _ _ _ _ overlay fence stacks config secrets addons mount; do
    case $overlay in
        "" | keys) ;;
        *) echo "guide-video: [$name]: overlay = $overlay is not known (the only overlay is keys); no take is made" >&2; exit 1 ;;
    esac
    case $fence in
        "" | yes) ;;
        *) refuse "$name" "fence = $fence is not known (the only value is yes)" ;;
    esac
    read -ra stack_words <<< "${stacks//,/ }"
    read -ra addon_words <<< "${addons//,/ }"
    for w in $mount; do
        case $w in
            /* | *..* | *:*:* | *:) refuse "$name" "mount: $w is not <file in the checkout>:<absolute path in the fence>" ;;
            *:/*) [ -f "$root/${w%%:*}" ] || refuse "$name" "mount: ${w%%:*} is not a file of the checkout" ;;
            *) refuse "$name" "mount: $w is not <file in the checkout>:<absolute path in the fence>" ;;
        esac
    done
    [ -z "$mount" ] || [ "$fence" = yes ] || [ ${#stack_words[@]} -gt 0 ] || refuse "$name" "mount needs the fence (fence = yes, or stacks)"
    for id in "${addon_words[@]}"; do
        case $id in
            "" | -* | *[!a-z0-9_-]*) refuse "$name" "addons: $id is no add-on id (a-z, 0-9, - and _)" ;;
        esac
    done
    [ -z "$config" ] || fixture_file "$name" config "$config"
    if [ -n "$secrets" ]; then
        fixture_file "$name" secrets "$secrets"
        secrets_file "$name" "$shots/fixtures/$secrets"
        if [ "$fence" != yes ] && [ ${#stack_words[@]} -eq 0 ]; then
            refuse "$name" "secrets needs the fence (fence = yes, or stacks); a take outside it never touches a keyring"
        fi
    fi
    if [ ${#addon_words[@]} -gt 0 ] && [ -n "$config" ] && grep -Eq '^[[:space:]]*enabled_addons[[:space:]]*=' "$shots/fixtures/$config"; then
        refuse "$name" "config = $config names enabled_addons itself; addons = switches the add-ons on"
    fi
    is_wanted "$name" || continue
    if [ ${#stack_words[@]} -gt 0 ]; then check_stacks "$name" "${stack_words[@]}"; fi
    if [ ${#addon_words[@]} -gt 0 ]; then check_addons "$name" "${addon_words[@]}"; fi
    if [ "$fence" != yes ] && [ ${#stack_words[@]} -eq 0 ]; then host_needed=yes; else fence_needed=yes; fi
done < <(read_recipes)

# the host encodes and has a display only for the takes that are not in the fence (its image has ffmpeg and Xvfb)
if [ "$host_needed" = yes ]; then
    command -v ffmpeg >/dev/null || { echo "guide-video: ffmpeg is missing; it encodes the videos (apt install ffmpeg, brew install ffmpeg, ...)" >&2; exit 1; }
    if [ "${SHALE_REGEN_DISPLAY:-}" != host ]; then
        command -v xvfb-run >/dev/null || { echo "guide-video: xvfb-run is missing (or SHALE_REGEN_DISPLAY=host to use this session's display)" >&2; exit 1; }
    fi
fi
if [ "$fence_needed" = yes ] && [ ! -f "$ui_env" ]; then
    echo "guide-video: the fence script $ui_env is missing" >&2
    exit 1
fi

review=${SHALE_REVIEW_DIR:-$(videos_dir)/shale-review}
case $review in /*) ;; *) review=$PWD/$review ;; esac
# nothing is made inside the repository: the name is checked before the folder is made, and its real path after
inside_repo() {
    case "$1/" in "$root"/*) echo "guide-video: the review folder $1 is inside the repository; videos stay out of git (set SHALE_REVIEW_DIR)" >&2; exit 1 ;; esac
}
inside_repo "$review"
mkdir -p "$review"
review=$(cd "$review" && pwd -P)
inside_repo "$review"

if [ -n "$(git -C "$root" status --porcelain 2>/dev/null || true)" ]; then dirty=-dirty; else dirty=; fi
commit="$(git -C "$root" rev-parse HEAD 2>/dev/null || echo unknown)$dirty"
build=$(sha256_of "$shale")
build=${build:0:12}

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
# the fixtures a recipe uses come from a copy: a file dropped on the window shows its path
fixtures="$tmp/fixtures"
cp -R "$shots/fixtures" "$fixtures"

# the files of add-on <id> that ship beside its helper: the helper, its manifest and its data folders (EXT-106, EXT-272), one per line
addon_files() {
    local f
    for f in "$addon_dir/shale-source-$1" "$addon_dir/shale-source-$1".*; do
        echo "$f"
    done
}

# host_program <recipe> <id>...: a folder of its own with a copy of the program and exactly these add-ons beside it (Shale lists the
# `shale-source-<id>` files in the folder of its own program as installed, EXT-083); prints the program in it (DEV-174)
host_program() {
    local name=$1 dir id f
    shift
    dir="$tmp/program-$name"
    rm -rf "$dir"
    mkdir -p "$dir"
    # a hard link keeps the program's own path in its folder; a copy when the folders are on different file systems
    ln "$shale" "$dir/shale" 2>/dev/null || cp -p "$shale" "$dir/shale"
    for id in "$@"; do
        while IFS= read -r f; do cp -pR "$f" "$dir/"; done < <(addon_files "$id")
    done
    echo "$dir/shale"
}

# launch_host: the take as a program on this computer, in a fresh profile (DEV-087); uses what the take's loop made: args, env, take,
# profile, cfgfile, run_shale
launch_host() {
    local w
    # shellcheck disable=SC2174 # every folder listed is the deepest of its own path
    mkdir -p -m 0700 "$profile/home" "$profile/config" "$profile/data" "$profile/cache" "$profile/state" "$profile/run"
    runner=(env -u DBUS_SESSION_BUS_ADDRESS -u SSH_AUTH_SOCK -u GNOME_KEYRING_CONTROL -u GPG_AGENT_INFO
        "HOME=$profile/home" "XDG_CONFIG_HOME=$profile/config" "XDG_DATA_HOME=$profile/data"
        "XDG_CACHE_HOME=$profile/cache" "XDG_STATE_HOME=$profile/state")
    [ "${SHALE_REGEN_DISPLAY:-}" = host ] || runner+=("XDG_RUNTIME_DIR=$profile/run")
    runner+=(TZ=UTC "SHALE_FAKE_NOW=${SHALE_FAKE_NOW:-2026-11-15T10:00:00}")
    if [ -n "$cfgfile" ]; then
        # the settings of the recipe (DEV-222): the same copy the fence makes, kept by the run
        mkdir -m 0700 "$profile/config/shale"
        cp "$cfgfile" "$profile/config/shale/config.toml"
        chmod 0600 "$profile/config/shale/config.toml"
        runner+=(SHALE_KEEP_CONFIG=1)
    fi
    read -ra words <<< "$env"
    for w in "${words[@]}"; do
        runner+=("${w//\{fixtures\}/$fixtures}")
    done
    if [ "${SHALE_REGEN_DISPLAY:-}" = host ]; then
        launch=("${runner[@]}" "$run_shale" "${args[@]}")
    else
        launch=(env -u WAYLAND_DISPLAY xvfb-run -a -s "-screen 0 1920x1200x24" "${runner[@]}" "$run_shale" "${args[@]}")
    fi
}

# launch_fence: the take in the fence of the UI tests (DEV-222): `ui-env.sh run` with the same arguments of the program, the paths inside
# (/out is the take's folder, /vault the copy of the vault, /fixtures the copy of the fixtures); uses what the take's loop made
launch_fence() {
    local w f id
    local fargs=(run --out "$take" --shale "$shale" --env TZ=UTC --env "SHALE_FAKE_NOW=${SHALE_FAKE_NOW:-2026-11-15T10:00:00}")
    if [ ${#stack_words[@]} -gt 0 ]; then fargs+=(--stacks "${stack_words[*]}"); fi
    if [ -n "$vault_copy" ]; then fargs+=(--vault "$vault_copy"); fi
    if [ "$uses_fixtures" = yes ]; then fargs+=(--mount "$fixtures:/fixtures"); fi
    if [ -n "$cfgfile" ]; then fargs+=(--config "$cfgfile"); fi
    if [ -n "$secrets" ]; then fargs+=(--secrets "$shots/fixtures/$secrets"); fi
    for w in $mount; do fargs+=(--mount "$root/${w%%:*}:${w#*:}:ro"); done
    # the add-ons beside the program in the image, read-only (EXT-083)
    for id in "${addon_words[@]}"; do
        while IFS= read -r f; do fargs+=(--mount "$f:/usr/local/bin/$(basename "$f"):ro"); done < <(addon_files "$id")
    done
    read -ra words <<< "$env"
    for w in "${words[@]}"; do
        w=${w//\{fixtures\}//fixtures}
        # the program and the pretend keyring are in /usr/local/bin of the image
        case $w in PATH=*) case ":${w#PATH=}:" in *:/usr/local/bin:*) ;; *) w+=":/usr/local/bin" ;; esac ;; esac
        fargs+=(--env "$w")
    done
    launch=(bash "$ui_env" "${fargs[@]}" -- "${args[@]}")
}

failed=()
made=0
stamp=$(date -u +%Y%m%d-%H%M%S)
while IFS=$'\001' read -r name size view steps vault env title feature spec limit overlay fence stacks config secrets addons mount; do
    is_wanted "$name" || continue
    take="$review/$name-$stamp"
    n=1
    while ! mkdir "$take" 2>/dev/null; do
        n=$((n + 1))
        take="$review/$name-$stamp-$n"
    done
    read -ra stack_words <<< "${stacks//,/ }"
    read -ra addon_words <<< "${addons//,/ }"
    fenced=no
    if [ "$fence" = yes ] || [ ${#stack_words[@]} -gt 0 ]; then fenced=yes; fi
    # the paths the program sees: its own folders in the fence, the copies on this computer outside it
    out_dir=$take
    fx=$fixtures
    if [ "$fenced" = yes ]; then
        out_dir=/out
        fx=/fixtures
    fi
    uses_fixtures=no
    case "$steps$env" in *"{fixtures}"*) uses_fixtures=yes ;; esac
    steps=${steps//\{fixtures\}/$fx}
    args=(--record "$out_dir/video.webm" --size "$size" --result "$out_dir/result.json" --events "$out_dir/events.jsonl" --events-content)
    [ -n "$view" ] && args+=(--view "$view")
    [ -n "$steps" ] && args+=(--keys "$steps")
    [ -n "$limit" ] && args+=(--record-limit "$limit")
    [ -n "$overlay" ] && args+=(--overlay "$overlay")
    vault_copy=""
    if [ -n "$vault" ]; then
        rm -rf "$tmp/vault-$name"
        mkdir -p "$tmp/vault-$name"
        cp -R "$shots/$vault" "$tmp/vault-$name/"
        if [ -d "$tmp/vault-$name/$(basename "$vault")/dot-git" ]; then mv "$tmp/vault-$name/$(basename "$vault")/dot-git" "$tmp/vault-$name/$(basename "$vault")/.git"; fi
        if [ -f "$tmp/vault-$name/$(basename "$vault")/dot-gitignore" ]; then mv "$tmp/vault-$name/$(basename "$vault")/dot-gitignore" "$tmp/vault-$name/$(basename "$vault")/.gitignore"; fi
        vault_copy="$tmp/vault-$name/$(basename "$vault")"
        if [ "$fenced" = yes ]; then args+=(--vault /vault); else args+=(--vault "$vault_copy"); fi
    fi
    # the settings file of the take: the recipe's own, with `enabled_addons` in front when it names add-ons (a script run does not switch
    # on what ships switched on, so the list is written; DEV-222, DEV-174)
    cfgfile=""
    if [ -n "$config" ]; then cfgfile="$shots/fixtures/$config"; fi
    if [ ${#addon_words[@]} -gt 0 ]; then
        cfgfile="$tmp/config-$name.toml"
        list=""
        for id in "${addon_words[@]}"; do list+="${list:+, }\"$id\""; done
        {
            printf 'enabled_addons = [%s]\n' "$list"
            if [ -n "$config" ]; then cat "$shots/fixtures/$config"; fi
        } > "$cfgfile"
    fi
    run_shale=$shale
    if [ "$fenced" = no ] && [ ${#addon_words[@]} -gt 0 ]; then run_shale=$(host_program "$name" "${addon_words[@]}"); fi
    echo "== $name" >&2
    profile="$tmp/profile-$name"
    rm -rf "$profile"
    if [ "$fenced" = yes ]; then launch_fence; else launch_host; fi
    status=0
    # no standard input: the list of the recipes is the one of this loop, and a program that reads it would end the loop
    "${launch[@]}" </dev/null >"$take/run.log" 2>&1 || status=$?
    # SHALE_GUIDE_VIDEO_KEEP_VAULT=yes keeps the take's copy of the vault as <take>/vault: a next recipe can go on from it
    if [ "${SHALE_GUIDE_VIDEO_KEEP_VAULT:-}" = yes ] && [ -n "$vault_copy" ]; then cp -a "$vault_copy" "$take/vault"; fi
    rm -rf "$profile" "$tmp/program-$name" "$tmp/config-$name.toml"
    if [ "$status" -eq 0 ] && [ -s "$take/video.webm" ]; then
        frames=$(sed -n 's/^record: \([0-9][0-9]*\) frames.*/\1/p' "$take/run.log" | tail -n 1)
        specs=""
        IFS=',' read -ra ids <<< "$spec"
        for id in "${ids[@]}"; do
            id=${id//[[:space:]]/}
            [ -z "$id" ] || specs+="${specs:+,}$(json_string "$id")"
        done
        {
            printf '{"version":1,"name":%s,"title":%s,"feature":%s,"spec":[%s],' "$(json_string "$name")" "$(json_string "$title")" "$(json_string "$feature")" "$specs"
            printf '"commit":%s,"build":%s,"size":%s,"frames":%s,%s"video_sha256":"%s"}\n' "$(json_string "$commit")" "$(json_string "$build")" "$(json_string "$size")" "${frames:-0}" "${overlay:+\"overlay\":$(json_string "$overlay"),}" "$(sha256_of "$take/video.webm")"
        } > "$take/manifest.json"
        made=$((made + 1))
        standstill "$take/video.webm" "$(awk -v n="${frames:-0}" 'BEGIN { print n / 30 }')"
        echo "$take"
    else
        rm -f "$take/video.webm" "$take/video.webm.part"
        grep -E "^(script|--keys|--size|--record|could not|screenshot|record|shale|ui-env)" "$take/run.log" >&2 || true
        echo "guide-video: $name FAILED (exit code $status); the result and the log are in $take" >&2
        failed+=("$name")
        echo "$take"
    fi
done < <(read_recipes)

echo "$made take(s) made${failed:+, failed: ${failed[*]}}" >&2
[ ${#failed[@]} -eq 0 ]
