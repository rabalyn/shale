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
#   video.webm      the recording (VP9, the size of the recipe, a caption under the picture and a drawn pointer)
#   events.jsonl    the event log of the run, with content (DEV-132, DEV-137)
#   result.json     the report of the script (DEV-083)
#   run.log         what the program said
#   manifest.json   {"version":1,"name","title","feature","spec":[...],"commit","build","size":"WxH","frames":n,["overlay":"keys",]"video_sha256"}
#                   commit: the git commit of HEAD, with "-dirty" added when the working tree has changes; build: the first 12
#                   hex digits of the SHA-256 of the program that recorded
# A take that fails keeps `result.json`, `run.log` and `video-failed.png` (the window as it was when a check failed), but no video
# and no manifest. The take's folder is printed on stdout, one per line; what went wrong goes to stderr; the exit code is 1 when a
# take failed.
#
# The review folder is $SHALE_REVIEW_DIR, else `shale-review` in the person's videos folder: `xdg-user-dir VIDEOS` when that tool
# exists and names a folder of its own, else $HOME/Videos. It is never inside the repository (the script refuses that).
#
# Environment (as in regen.sh): SHALE the program (default target/release/shale, else target/debug/shale); SHALE_FAKE_NOW the frozen
# clock (default 2026-11-15T10:00:00, UTC); SHALE_REGEN_DISPLAY=host to use the display of the session instead of a private Xvfb.
# Every take has a fresh profile (DEV-087): see regen.sh. Needs ffmpeg (the program encodes with it) and, unless the display is the
# session's, xvfb-run.
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/.." && pwd -P)
shots="$root/docs/screenshots"
recipes="$shots/videos.conf"

# the two reports need no program, ffmpeg or display (DEV-175, DEV-176)
case "${1:-}" in --coverage | --stale) exec "$here/guide-video-report.sh" "$@" ;; esac

# prints one recipe per line as: name^Asize^Aview^Asteps^Avault^Aenv^Atitle^Afeature^Aspec^Alimit^Aoverlay
read_recipes() {
    awk '
        function flush() { if (name != "") print name "\001" size "\001" view "\001" steps "\001" vault "\001" env "\001" title "\001" feature "\001" spec "\001" limit "\001" overlay }
        /^[ \t]*(#|$)/ { next }
        /^\[.*\]$/ { flush(); name = substr($0, 2, length($0) - 2); size = "1920x1080"; view = ""; steps = ""; vault = ""; env = ""; title = ""; feature = ""; spec = ""; limit = ""; overlay = ""; next }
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
command -v ffmpeg >/dev/null || { echo "guide-video: ffmpeg is missing; it encodes the videos (apt install ffmpeg, brew install ffmpeg, ...)" >&2; exit 1; }
if [ "${SHALE_REGEN_DISPLAY:-}" != host ]; then
    command -v xvfb-run >/dev/null || { echo "guide-video: xvfb-run is missing (or SHALE_REGEN_DISPLAY=host to use this session's display)" >&2; exit 1; }
fi

wanted=("$@")
names=$(read_recipes | cut -d$'\001' -f1)
for w in "${wanted[@]}"; do
    grep -qx -- "$w" <<< "$names" || { echo "guide-video: no recipe named $w (see --list)" >&2; exit 1; }
done

# `overlay` is `keys` (the pressed keys drawn at the bottom right, KEY-082) or absent; any other value is an error, before any take
while IFS=$'\001' read -r name _ _ _ _ _ _ _ _ _ overlay; do
    case $overlay in
        "" | keys) ;;
        *) echo "guide-video: [$name]: overlay = $overlay is not known (the only overlay is keys); no take is made" >&2; exit 1 ;;
    esac
done < <(read_recipes)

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

failed=()
made=0
stamp=$(date -u +%Y%m%d-%H%M%S)
while IFS=$'\001' read -r name size view steps vault env title feature spec limit overlay; do
    if [ ${#wanted[@]} -gt 0 ] && [[ ! " ${wanted[*]} " == *" $name "* ]]; then
        continue
    fi
    take="$review/$name-$stamp"
    n=1
    while ! mkdir "$take" 2>/dev/null; do
        n=$((n + 1))
        take="$review/$name-$stamp-$n"
    done
    steps=${steps//\{fixtures\}/$fixtures}
    args=(--record "$take/video.webm" --size "$size" --result "$take/result.json" --events "$take/events.jsonl" --events-content)
    [ -n "$view" ] && args+=(--view "$view")
    [ -n "$steps" ] && args+=(--keys "$steps")
    [ -n "$limit" ] && args+=(--record-limit "$limit")
    [ -n "$overlay" ] && args+=(--overlay "$overlay")
    if [ -n "$vault" ]; then
        rm -rf "$tmp/vault-$name"
        mkdir -p "$tmp/vault-$name"
        cp -R "$shots/$vault" "$tmp/vault-$name/"
        if [ -d "$tmp/vault-$name/$(basename "$vault")/dot-git" ]; then mv "$tmp/vault-$name/$(basename "$vault")/dot-git" "$tmp/vault-$name/$(basename "$vault")/.git"; fi
        if [ -f "$tmp/vault-$name/$(basename "$vault")/dot-gitignore" ]; then mv "$tmp/vault-$name/$(basename "$vault")/dot-gitignore" "$tmp/vault-$name/$(basename "$vault")/.gitignore"; fi
        args+=(--vault "$tmp/vault-$name/$(basename "$vault")")
    fi
    echo "== $name" >&2
    # a fresh profile for this take (DEV-087)
    profile="$tmp/profile-$name"
    rm -rf "$profile"
    # shellcheck disable=SC2174 # every folder listed is the deepest of its own path
    mkdir -p -m 0700 "$profile/home" "$profile/config" "$profile/data" "$profile/cache" "$profile/state" "$profile/run"
    runner=(env -u DBUS_SESSION_BUS_ADDRESS -u SSH_AUTH_SOCK -u GNOME_KEYRING_CONTROL -u GPG_AGENT_INFO
        "HOME=$profile/home" "XDG_CONFIG_HOME=$profile/config" "XDG_DATA_HOME=$profile/data"
        "XDG_CACHE_HOME=$profile/cache" "XDG_STATE_HOME=$profile/state")
    [ "${SHALE_REGEN_DISPLAY:-}" = host ] || runner+=("XDG_RUNTIME_DIR=$profile/run")
    runner+=(TZ=UTC "SHALE_FAKE_NOW=${SHALE_FAKE_NOW:-2026-11-15T10:00:00}")
    read -ra words <<< "$env"
    for w in "${words[@]}"; do
        runner+=("${w//\{fixtures\}/$fixtures}")
    done
    if [ "${SHALE_REGEN_DISPLAY:-}" = host ]; then
        launch=("${runner[@]}" "$shale" "${args[@]}")
    else
        launch=(env -u WAYLAND_DISPLAY xvfb-run -a -s "-screen 0 1920x1200x24" "${runner[@]}" "$shale" "${args[@]}")
    fi
    status=0
    "${launch[@]}" >"$take/run.log" 2>&1 || status=$?
    rm -rf "$profile"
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
        echo "$take"
    else
        rm -f "$take/video.webm" "$take/video.webm.part"
        grep -E "^(script|--keys|--size|--record|could not|screenshot|record|shale)" "$take/run.log" >&2 || true
        echo "guide-video: $name FAILED (exit code $status); the result and the log are in $take" >&2
        failed+=("$name")
        echo "$take"
    fi
done < <(read_recipes)

echo "$made take(s) made${failed:+, failed: ${failed[*]}}" >&2
[ ${#failed[@]} -eq 0 ]
