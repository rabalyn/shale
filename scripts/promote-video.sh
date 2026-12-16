#!/usr/bin/env bash
# Takes a review video into the user guide (DEV-146, #1263):
#
#   scripts/promote-video.sh <take folder> <clip name> <guide note>
#
#   <take folder>  a take of scripts/guide-video.sh (it has video.webm and manifest.json)
#   <clip name>    the name of the clip in the guide: letters, digits and `-`, not used by another clip
#   <guide note>   the note of the user guide (below docs/userguide/, without .md) that will embed the clip
#
# It copies `video.webm` to `docs/userguide/z_media/clips/<clip name>.webm` and appends the section `[<clip name>]` to
# `docs/screenshots/clips.conf`: the recipe of the take (size, view, steps, vault, env of its section in videos.conf) and `note`, so
# `docs/screenshots/regen-clips.sh` makes the clip again. It refuses, with exit code 1 and the reason, when
#   - the video is 1,000,000 bytes or more (a clip of the guide stays below that, DEV-019, and below 1 MiB, BUILD-044),
#   - the video is bigger than 1280x720 (BUILD-044; record the recipe again with `size = 1280x720`),
#   - the recipe uses `fence`, `stacks`, `config`, `secrets` or `addons` (DEV-173, DEV-174): the clips are made again without them,
#   - the guide note does not exist, the clip name is not valid or taken, or the take is not a take.
# It does not upload anything and does not edit the note: embed the clip with `![[<clip name>.webm]]` in it yourself (a test checks that
# every clip is embedded by the note its recipe names).
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/.." && pwd -P)
clips_conf="$root/docs/screenshots/clips.conf"
videos_conf="$root/docs/screenshots/videos.conf"
media="$root/docs/userguide/z_media/clips"
LIMIT_BYTES=1000000

refuse() {
    echo "promote-video: $1" >&2
    exit 1
}

[ $# -eq 3 ] || { echo "usage: promote-video.sh <take folder> <clip name> <guide note>" >&2; exit 1; }
take=$1 clip=$2 note=$3

[ -d "$take" ] || refuse "$take is not a folder"
[ -f "$take/video.webm" ] || refuse "$take has no video.webm (a take that failed has none)"
[ -f "$take/manifest.json" ] || refuse "$take has no manifest.json; it is not a take of guide-video.sh"
[[ $clip =~ ^[A-Za-z0-9][A-Za-z0-9-]*$ ]] || refuse "the clip name $clip is not valid: letters, digits and - only"
[ -f "$root/docs/userguide/$note.md" ] || refuse "the guide note $note does not exist (docs/userguide/$note.md)"
if [ -e "$media/$clip.webm" ] || grep -qx -- "\[$clip\]" "$clips_conf"; then refuse "a clip named $clip exists already"; fi

bytes=$(wc -c < "$take/video.webm" | tr -d '[:space:]')
[ "$bytes" -lt "$LIMIT_BYTES" ] || refuse "the video is $bytes bytes; a clip of the guide stays below $LIMIT_BYTES (DEV-019, BUILD-044): make the recipe shorter or smaller and record it again"

size=$(sed -n 's/.*"size":"\([0-9]*x[0-9]*\)".*/\1/p' "$take/manifest.json" | head -n 1)
[ -n "$size" ] || refuse "the manifest of $take names no size"
if [ "${size%x*}" -gt 1280 ] || [ "${size#*x}" -gt 720 ]; then
    refuse "the video is $size; a clip of the guide is at most 1280x720 (BUILD-044): give the recipe \`size = 1280x720\` and record it again"
fi

name=$(sed -n 's/^{"version":1,"name":"\([^"]*\)".*/\1/p' "$take/manifest.json" | head -n 1)
[ -n "$name" ] || refuse "the manifest of $take names no recipe"
recipe=$(awk -v want="$name" '
    /^\[.*\]$/ { in_section = (substr($0, 2, length($0) - 2) == want); next }
    in_section && /^[ \t]*(size|view|steps|vault|env)[ \t]*=/ { print }
' "$videos_conf")
[ -n "$recipe" ] || refuse "the recipe [$name] of the take is not in docs/screenshots/videos.conf any more"
# a clip of the guide is made again by regen-clips.sh on this computer, with no fence, stacks, settings, secrets or add-ons of its own (DEV-173, DEV-174)
needs=$(awk -v want="$name" '
    /^\[.*\]$/ { in_section = (substr($0, 2, length($0) - 2) == want); next }
    in_section && /^[ \t]*(fence|stacks|config|secrets|addons)[ \t]*=/ { key = $0; sub(/[ \t]*=.*/, "", key); gsub(/[ \t]/, "", key); print key }
' "$videos_conf" | paste -sd, -)
[ -z "$needs" ] || refuse "the recipe [$name] uses $needs (the fence, stacks, settings, secrets or add-ons of a take); regen-clips.sh makes a clip on this computer without them, so it could not make this one again"

mkdir -p "$media"
cp "$take/video.webm" "$media/$clip.webm"
{
    printf '\n[%s]\n' "$clip"
    printf '%s\n' "$recipe"
    printf 'note = %s\n' "$note"
} >> "$clips_conf"
echo "promote-video: $media/$clip.webm ($bytes bytes) and [$clip] in docs/screenshots/clips.conf; now embed it in $note.md with ![[$clip.webm]]" >&2
