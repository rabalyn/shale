#!/usr/bin/env bash
# Regenerates the screenshots of the user guide (docs/userguide/z_media/screenshots/) from the recipes
# in recipes.conf (DEV-007, BUILD-007). The recipes and their fixtures live here, the pictures in the guide vault.
#
#   docs/screenshots/regen.sh              all pictures
#   docs/screenshots/regen.sh mail-view    only these (by recipe name)
#   docs/screenshots/regen.sh --list       the recipe names
#   docs/screenshots/regen.sh --clips ...  the same for the short videos (DEV-019): recipes in
#                                          clips.conf, `shale --record`, into z_media/clips/ as .webm
#                                          (docs/screenshots/regen-clips.sh is this with --clips); needs ffmpeg
#   docs/screenshots/regen.sh --encode a.png b.png ...
#                                          encodes PNGs (e.g. a picture another branch brings) to lossless WebP
#                                          next to them, checks that the decoded pixels are the same, and removes
#                                          the PNG; needs ffmpeg with libwebp
#
# Environment:
#   SHALE      the program (default: target/release/shale, else target/debug/shale)
#   OUT        where the pictures go (default: docs/userguide/z_media/screenshots; with --clips .../z_media/clips)
#   SHALE_FAKE_NOW  the frozen clock of the pictures (default 2026-11-15T10:00:00, UTC): the status
#                   bar, the build stamp, the calendar's today and the ages in lists do not change
#                   between runs, so only real changes show in a diff (a recipe's env may override it)
#   SHALE_REGEN_DISPLAY=host   use the display of the session instead of a private Xvfb
#
# Every run has a profile of its own (DEV-087): HOME and the XDG folders are new, empty folders below a temporary one that is
# removed after the picture, and the session bus, the ssh agent and the keyring of the person are not passed on, so a recipe never
# sees their settings, accounts or secrets. (With SHALE_REGEN_DISPLAY=host the runtime folder stays theirs: the display socket is in it.)
# The network fence of the UI tests (tests/ui-env/ui-env.sh, DEV-084) is for scenarios that talk to servers; a picture needs none.
#
# Every picture is made by one `shale --screenshot` run of its own (a PNG in a temporary folder, which ffmpeg then
# encodes to the lossless WebP the guide keeps, DEV-007, BUILD-044), on a private X display
# (xvfb-run, so the person's desktop, theme and scale factor do not matter and nothing flashes
# on their screen). Needs xvfb-run and a Vulkan or OpenGL driver (Mesa's software ones do).
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/../.." && pwd)
mode=--screenshot
ext=png
kind=picture
recipes="$here/recipes.conf"

# the pictures are encoded by ffmpeg's libwebp: a missing one is said in words before any picture is made (BUILD-018)
need_webp() {
    # (the list is read whole: `grep -q` in a pipe would end ffmpeg early, which `pipefail` reports as a failure)
    local encoders
    encoders=$(ffmpeg -hide_banner -encoders 2>/dev/null) || encoders=
    if ! command -v ffmpeg >/dev/null || [[ $encoders != *libwebp* ]]; then
        echo "regen: ffmpeg with libwebp is missing; it encodes the pictures to lossless WebP (apt install ffmpeg, brew install ffmpeg, ...)" >&2
        exit 1
    fi
}

# encode_webp <in.png> <out.webp>: lossless, best compression (method 6, quality 100); the pixel format is bgra, so no
# YUV conversion happens, and libwebp stores a picture without a transparent pixel without alpha
encode_webp() {
    ffmpeg -v error -y -i "$1" -frames:v 1 -c:v libwebp -lossless 1 -compression_level 6 -quality 100 -pix_fmt bgra "$2"
}

# same_pixels <a> <b>: the decoded pictures are equal (the colour under a fully transparent pixel is not visible and does not count)
same_pixels() {
    local a b
    a=$(ffmpeg -v error -i "$1" -frames:v 1 -vf format=rgba,premultiply=inplace=1 -f md5 - 2>/dev/null) || return 1
    b=$(ffmpeg -v error -i "$2" -frames:v 1 -vf format=rgba,premultiply=inplace=1 -f md5 - 2>/dev/null) || return 1
    [ -n "$a" ] && [ "$a" = "$b" ]
}

if [ "${1:-}" = "--encode" ]; then
    shift
    [ $# -gt 0 ] || { echo "usage: regen.sh --encode file.png..." >&2; exit 1; }
    need_webp
    for f in "$@"; do
        case "$f" in *.png) ;; *) echo "regen: $f is not a .png file" >&2; exit 1 ;; esac
        [ -f "$f" ] || { echo "regen: $f is not a file" >&2; exit 1; }
        w="${f%.png}.webp"
        t="${f%.png}.new.webp"
        encode_webp "$f" "$t" || { rm -f "$t"; echo "regen: could not encode $f" >&2; exit 1; }
        if same_pixels "$f" "$t"; then
            mv "$t" "$w"
            rm -f "$f"
            echo "$w"
        else
            rm -f "$t"
            echo "regen: the pixels of $f changed in the encoding; it is kept as it is" >&2
            exit 1
        fi
    done
    exit 0
fi
media=screenshots
if [ "${1:-}" = "--clips" ]; then
    shift
    mode=--record ext=webm kind=clip recipes="$here/clips.conf" media=clips
    command -v ffmpeg >/dev/null || { echo "regen: ffmpeg is missing; it encodes the clips (apt install ffmpeg, brew install ffmpeg, ...)" >&2; exit 1; }
fi
out=${OUT:-$root/docs/userguide/z_media/$media}

shale=${SHALE:-}
if [ -z "$shale" ]; then
    for c in "$root/target/release/shale" "$root/target/debug/shale"; do
        [ -x "$c" ] && shale=$c && break
    done
fi

# prints one recipe per line as: name^Asize<TAB>view<TAB>steps<TAB>vault<TAB>env
read_recipes() {
    awk '
        function flush() { if (name != "") print name "\001" size "\001" view "\001" steps "\001" vault "\001" env }
        /^[ \t]*(#|$)/ { next }
        /^\[.*\]$/ { flush(); name = substr($0, 2, length($0) - 2); size = "1360x840"; view = ""; steps = ""; vault = ""; env = ""; next }
        {
            i = index($0, "=")
            k = substr($0, 1, i - 1); v = substr($0, i + 1)
            gsub(/^[ \t]+|[ \t]+$/, "", k); gsub(/^[ \t]+|[ \t]+$/, "", v)
            if (k == "size") size = v
            else if (k == "view") view = v
            else if (k == "steps") steps = v
            else if (k == "vault") vault = v
            else if (k == "env") env = v
        }
        END { flush() }
    ' "$recipes"
}

if [ "${1:-}" = "--list" ]; then
    read_recipes | cut -d$'\001' -f1
    exit 0
fi

[ -n "$shale" ] || { echo "regen: no shale binary; run cargo build --release or set SHALE" >&2; exit 1; }
# an old build may not know a newer option and take its value for something else (BUILD-019, #85)
newer=$(find "$root/src" "$root/Cargo.toml" "$root/Cargo.lock" -type f -newer "$shale" -print -quit 2>/dev/null || true)
[ -z "$newer" ] || { echo "regen: $shale is older than ${newer#"$root"/}; build it again (or set SHALE)" >&2; exit 1; }
if [ "${SHALE_REGEN_DISPLAY:-}" != host ]; then
    command -v xvfb-run >/dev/null || { echo "regen: xvfb-run is missing (or SHALE_REGEN_DISPLAY=host to use this session's display)" >&2; exit 1; }
fi

if [ "$kind" = picture ]; then need_webp; fi

wanted=("$@")
for w in "${wanted[@]}"; do
    read_recipes | cut -d$'\001' -f1 | grep -qx -- "$w" || { echo "regen: no recipe named $w (see --list)" >&2; exit 1; }
done
failed=()
made=0
tmp=$(mktemp -d)
# the fixtures are used from a copy in /tmp: a file dropped on the window shows its path
# (the import dialog), which must not be a path below the person's home folder
# (a fixed name, so the picture does not change from run to run; one regen at a time uses it)
fixtures="/tmp/shale-fixtures"
exec 8>"$fixtures.lock"
flock 8
rm -rf "$fixtures"
cp -r "$here/fixtures" "$fixtures"
trap 'rm -rf "$tmp" "$fixtures"' EXIT

# the recipes come on descriptor 3 and the programs in the loop get an empty input: ffmpeg reads its input and would swallow the
# recipes that follow (#1603)
while IFS=$'\001' read -r -u 3 name size view steps vault env; do
    if [ ${#wanted[@]} -gt 0 ] && [[ ! " ${wanted[*]} " == *" $name "* ]]; then
        continue
    fi
    steps=${steps//\{fixtures\}/$fixtures}
    args=("$mode" "$tmp/$name.$ext" --size "$size")
    [ -n "$view" ] && args+=(--view "$view")
    [ -n "$steps" ] && args+=(--keys "$steps")
    if [ -n "$vault" ]; then
        # a copy: the recipe may change the vault (an import), the folder in the repo stays as it is
        rm -rf "$tmp/vault-$name"
        mkdir -p "$tmp/vault-$name"
        cp -r "$here/$vault" "$tmp/vault-$name/"
        # a fixture cannot hold a `.git` folder (a repository inside a repository): it has `dot-git`, which becomes `.git` here
        if [ -d "$tmp/vault-$name/$(basename "$vault")/dot-git" ]; then
            mv "$tmp/vault-$name/$(basename "$vault")/dot-git" "$tmp/vault-$name/$(basename "$vault")/.git"
        fi
        # likewise a `.gitignore` would apply to the fixture folder inside this repository: `dot-gitignore`
        if [ -f "$tmp/vault-$name/$(basename "$vault")/dot-gitignore" ]; then
            mv "$tmp/vault-$name/$(basename "$vault")/dot-gitignore" "$tmp/vault-$name/$(basename "$vault")/.gitignore"
        fi
        args+=(--vault "$tmp/vault-$name/$(basename "$vault")")
    fi
    echo "== $name"
    # a fresh profile for this picture (DEV-087)
    profile="$tmp/profile-$name"
    rm -rf "$profile"
    # shellcheck disable=SC2174 # every folder listed is the deepest of its own path
    mkdir -p -m 0700 "$profile/home" "$profile/config" "$profile/data" "$profile/cache" "$profile/state" "$profile/run"
    runner=(env -u DBUS_SESSION_BUS_ADDRESS -u SSH_AUTH_SOCK -u GNOME_KEYRING_CONTROL -u GPG_AGENT_INFO
        "HOME=$profile/home" "XDG_CONFIG_HOME=$profile/config" "XDG_DATA_HOME=$profile/data"
        "XDG_CACHE_HOME=$profile/cache" "XDG_STATE_HOME=$profile/state")
    [ "${SHALE_REGEN_DISPLAY:-}" = host ] || runner+=("XDG_RUNTIME_DIR=$profile/run")
    runner+=(TZ=UTC "SHALE_FAKE_NOW=${SHALE_FAKE_NOW:-2026-11-15T10:00:00}")
    # the env words one by one; {fixtures} is the copy of this folder's fixtures, {root} the checkout (a path that may have spaces)
    read -ra words <<< "$env"
    for w in "${words[@]}"; do
        w=${w//\{fixtures\}/$fixtures}
        runner+=("${w//\{root\}/$root}")
    done
    if [ "${SHALE_REGEN_DISPLAY:-}" = host ]; then
        launch=("${runner[@]}" "$shale" "${args[@]}")
    else
        launch=(env -u WAYLAND_DISPLAY xvfb-run -a -s "-screen 0 1920x1200x24" "${runner[@]}" "$shale" "${args[@]}")
    fi
    status=0
    "${launch[@]}" 2>"$tmp/$name.log" || status=$?
    rm -rf "$profile"
    if [ "$status" -eq 0 ] && [ -s "$tmp/$name.$ext" ]; then
        mkdir -p "$out"
        if [ "$ext" = png ]; then
            if encode_webp "$tmp/$name.png" "$tmp/$name.webp" && mv "$tmp/$name.webp" "$out/$name.webp"; then
                made=$((made + 1))
            else
                rm -f "$tmp/$name.webp"  # the picture in the guide stays as it is
                echo "regen: $name could not be encoded" >&2
                failed+=("$name")
            fi
        else
            mv "$tmp/$name.$ext" "$out/$name.$ext"
            made=$((made + 1))
        fi
    else
        grep -E "^(script|--keys|--size|could not|screenshot|record|shale)" "$tmp/$name.log" >&2 || true
        echo "regen: $name FAILED" >&2
        failed+=("$name")
    fi
done 3< <(read_recipes) </dev/null

# a name that was asked for and gave neither a picture nor a failure was left out
asked=$(printf '%s\n' "${wanted[@]}" | sort -u | grep -c . || true)
if [ "$asked" -gt $((made + ${#failed[@]})) ]; then
    echo "regen: $asked asked for, only $((made + ${#failed[@]})) tried" >&2
    exit 1
fi

echo "$made $kind(s) made${failed:+, failed: ${failed[*]}}"
[ ${#failed[@]} -eq 0 ]
