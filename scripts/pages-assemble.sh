#!/bin/sh
# The whole GitHub Pages site in one folder (BUILD-051, BUILD-052, BUILD-053, rabalyn/shale#831): the
# keymap page at the root and every online version of the user guide below guide/<version>/, each taken
# from the file `shale-userguide-site-<version>.tar.gz` of its release (BUILD-050). A deployment replaces
# the whole site, so this is what every deployment holds.
#
#   scripts/pages-assemble.sh --out <folder> --keymap <index.html> --archive <userguide-versions.toml> [--preview <file.tar.gz>] [--no-issue]
#
# - the versions are the releases `vX.Y.Z` of the repository (a check tag is no release), newest first, minus
#   the ones the archive list names (`archived = ["0.1.0"]`, docs/userguide-versions.toml, edited by the owner);
# - a release without the site file (the ones before #831) is left out with a note; a release that has the
#   file but whose download or checksum fails stops the script, so a deployment never loses a guide by chance;
# - it writes guide/versions.json (newest first, which one is the latest), guide/versions.html (the same as a
#   plain list), and the redirects guide/index.html and guide/latest/index.html to the newest version;
# - `--preview <file.tar.gz>` (BUILD-057, #1085) is the guide of `main`, made by the workflow's own job: it gets the same
#   checks of the archive (no path outside its folder, an index.html) and is unpacked to guide/dev/. It is listed last in
#   versions.json (`"unreleased":true`, never the latest) and in versions.html; while no release has a guide, guide/index.html
#   and guide/latest/ lead to it. It counts in the size but is never named as a version to archive. The file is only
#   unpacked, never run;
# - it measures the site: at 80 % of the Pages limit it opens an issue that names the oldest versions to
#   archive (BUILD-053), above the limit it opens the issue and stops with exit 1, and it never drops a version
#   itself.
#
# Environment: GH (the GitHub CLI, default `gh`), GITHUB_REPOSITORY (default rabalyn/shale),
# SHALE_PAGES_LIMIT_BYTES (default 1073741824, the 1 GB limit of a Pages site), SHALE_GUIDE_URL (default
# https://rabalyn.github.io/shale/guide/), GITHUB_STEP_SUMMARY (a line is added when set).
set -eu

gh=${GH:-gh}
repo=${GITHUB_REPOSITORY:-rabalyn/shale}
limit=${SHALE_PAGES_LIMIT_BYTES:-1073741824}
guide_url=${SHALE_GUIDE_URL:-https://rabalyn.github.io/shale/guide/}
# the size of a folder in bytes, as GNU `du -sb` says it; BSD `du` (macOS) has no `-b`, so there the bytes of its files are added up
bytes_of() {
  if du -sb "$1" >/dev/null 2>&1; then
    du -sb "$1" | cut -f1
  else
    find "$1" -type f -exec cat {} + | wc -c | tr -d ' '
  fi
}
out="" keymap="" archive="" preview="" issues=yes
while [ $# -gt 0 ]; do
  case $1 in
    --out) out=${2:?--out needs a folder}; shift 2 ;;
    --keymap) keymap=${2:?--keymap needs a file}; shift 2 ;;
    --archive) archive=${2:?--archive needs a file}; shift 2 ;;
    --preview) preview=${2:?--preview needs a file}; shift 2 ;;
    --no-issue) issues=no; shift ;;
    *) echo "pages-assemble.sh: unknown argument $1" >&2; exit 2 ;;
  esac
done
[ -n "$out" ] && [ -n "$keymap" ] && [ -n "$archive" ] || { echo "usage: pages-assemble.sh --out <folder> --keymap <index.html> --archive <toml> [--preview <file.tar.gz>] [--no-issue]" >&2; exit 2; }
[ -f "$keymap" ] && [ "$(head -c 15 "$keymap")" = "<!doctype html>" ] || { echo "pages-assemble.sh: $keymap is not the keymap page" >&2; exit 1; }
[ -f "$archive" ] || { echo "pages-assemble.sh: $archive is missing" >&2; exit 1; }
[ -z "$preview" ] || [ -f "$preview" ] || { echo "pages-assemble.sh: the preview file $preview is missing" >&2; exit 1; }
case $limit in '' | *[!0-9]*) echo "pages-assemble.sh: SHALE_PAGES_LIMIT_BYTES is not a number" >&2; exit 2 ;; esac

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
rm -rf "$out"
mkdir -p "$out/guide"
cp "$keymap" "$out/index.html"

# a guide archive into guide/<name>/ (a release file and the preview alike): no absolute name and no `..` in it, and an index.html
unpack() { # <file> <name>
  if tar -tzf "$1" | grep -Eq '(^|/)\.\.(/|$)|^/'; then
    echo "pages-assemble: $(basename "$1") has a path outside its folder" >&2
    exit 1
  fi
  mkdir -p "$out/guide/$2"
  tar -xzf "$1" -C "$out/guide/$2" --no-same-owner
  [ -f "$out/guide/$2/index.html" ] || { echo "pages-assemble: $(basename "$1") has no index.html" >&2; exit 1; }
}

# the archived versions: every x.y.z in the array `archived = [ ... ]` (also over several lines), comments left out
sed 's/#.*//' "$archive" | awk '/^[[:space:]]*archived[[:space:]]*=/ { on = 1 } on { print } on && /\]/ { on = 0 }' | grep -Eo '[0-9]+\.[0-9]+\.[0-9]+' > "$tmp/archived" || true

# the releases, newest first
"$gh" release list -R "$repo" --limit 1000 --json tagName --jq '.[].tagName' > "$tmp/tags"
grep -E '^v[0-9]+\.[0-9]+\.[0-9]+$' "$tmp/tags" | sed 's/^v//' | sort -t. -k1,1nr -k2,2nr -k3,3nr > "$tmp/releases" || true

: > "$tmp/versions"
while IFS= read -r v; do
  if grep -qx "$v" "$tmp/archived"; then
    echo "pages-assemble: $v is archived, left out"
    continue
  fi
  file="shale-userguide-site-$v.tar.gz"
  assets=$("$gh" release view "v$v" -R "$repo" --json assets --jq '.assets[].name')
  if ! printf '%s\n' "$assets" | grep -qx "$file"; then
    echo "pages-assemble: $v has no $file (a release from before the online guide), left out"
    continue
  fi
  mkdir -p "$tmp/dl/$v"
  "$gh" release download "v$v" -R "$repo" --pattern "$file" --pattern "$file.sha256" --dir "$tmp/dl/$v"
  (cd "$tmp/dl/$v" && sha256sum -c "$file.sha256")
  # built by this repository's release workflow (BUILD-014): a file that is not is left out, never deployed
  if "$gh" attestation verify --help >/dev/null 2>&1; then
    if ! "$gh" attestation verify "$tmp/dl/$v/$file" --repo "$repo" --signer-workflow "$repo/.github/workflows/build.yml" --deny-self-hosted-runners > "$tmp/attest.txt" 2>&1; then
      cat "$tmp/attest.txt" >&2
      echo "::warning::pages-assemble: $file has no valid attestation, $v is left out" >&2
      echo "pages-assemble: $file has no valid attestation, $v is left out" >&2
      continue
    fi
  else
    echo "pages-assemble: this gh has no \`attestation\` command, the attestation of $file is not checked"
  fi
  unpack "$tmp/dl/$v/$file" "$v"
  echo "$v" >> "$tmp/versions"
done < "$tmp/releases"

# the preview of main (BUILD-057): below the releases, never one of them
have_preview=no
if [ -n "$preview" ]; then
  unpack "$preview" dev
  have_preview=yes
fi

# the artifact of Pages holds no link of any kind
if [ -n "$(find "$out" -type l)" ] || [ -n "$(find "$out" -type f -links +1)" ]; then
  echo "pages-assemble: the site has a symbolic or a hard link, which Pages does not take:" >&2
  find "$out" \( -type l -o \( -type f -links +1 \) \) >&2
  exit 1
fi

# versions.json, versions.html and the redirects
latest=$(head -n 1 "$tmp/versions")
page_head='<!doctype html>
<html lang="en">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">'
# the preview (BUILD-057) is listed after the releases, as "dev", and is never the latest
if [ -n "$latest" ] || [ "$have_preview" = yes ]; then
  {
    if [ -n "$latest" ]; then printf '{"latest":"%s","versions":[' "$latest"; else printf '{"latest":null,"versions":['; fi
    sep=""
    while IFS= read -r v; do
      [ -n "$v" ] || continue
      printf '%s{"version":"%s","path":"%s/"}' "$sep" "$v" "$v"
      sep=","
    done < "$tmp/versions"
    [ "$have_preview" = no ] || printf '%s{"version":"dev","path":"dev/","unreleased":true}' "$sep"
    printf ']}\n'
  } > "$out/guide/versions.json"
  {
    printf '%s\n<title>Shale user guide: versions</title>\n<h1>Shale user guide</h1>\n<p>The guide of every version that is online:</p>\n<ul>\n' "$page_head"
    while IFS= read -r v; do
      [ -n "$v" ] || continue
      printf '<li><a href="%s/">Version %s</a>%s</li>\n' "$v" "$v" "$([ "$v" = "$latest" ] && printf ' (latest)')"
    done < "$tmp/versions"
    [ "$have_preview" = no ] || printf '<li><a href="dev/">dev</a> (unreleased: the guide of the development version, the preview of main)</li>\n'
    printf '</ul>\n<p><a href="https://rabalyn.github.io/shale/">The keymap</a></p>\n'
  } > "$out/guide/versions.html"
  # where /guide/ and /guide/latest/ lead: the newest release, and while there is none the preview
  if [ -n "$latest" ]; then
    target=$latest
    what="version $latest"
  else
    target=dev
    echo "pages-assemble: no release has a user guide site yet; /guide/ leads to the preview"
    what="the preview of the unreleased development version (no release has a guide yet)"
  fi
  printf '%s\n<title>Shale user guide</title>\n<meta http-equiv="refresh" content="0; url=%s/">\n<link rel="canonical" href="%s%s/">\n<p>The newest guide is <a href="%s/">%s</a>. <a href="versions.html">All versions</a>.</p>\n' "$page_head" "$target" "$guide_url" "$target" "$target" "$what" > "$out/guide/index.html"
  mkdir -p "$out/guide/latest"
  printf '%s\n<title>Shale user guide</title>\n<meta http-equiv="refresh" content="0; url=../%s/">\n<link rel="canonical" href="%s%s/">\n<p>The newest guide is <a href="../%s/">%s</a>. <a href="../versions.html">All versions</a>.</p>\n' "$page_head" "$target" "$guide_url" "$target" "$target" "$what" > "$out/guide/latest/index.html"
else
  echo "pages-assemble: no release has a user guide site yet; the guide folder holds a notice only"
  printf '{"latest":null,"versions":[]}\n' > "$out/guide/versions.json"
  printf '%s\n<title>Shale user guide</title>\n<h1>Shale user guide</h1>\n<p>The online guide comes with the next release. <a href="https://rabalyn.github.io/shale/">The keymap</a></p>\n' "$page_head" > "$out/guide/index.html"
  cp "$out/guide/index.html" "$out/guide/versions.html"
fi

# the size (BUILD-053)
total=$(bytes_of "$out")
pct=$((total * 100 / limit))
mb() { awk -v b="$1" 'BEGIN { printf "%.1f", b / 1048576 }'; }
echo "pages-assemble: the site is $(mb "$total") MB, $pct % of the limit of $(mb "$limit") MB, with $(wc -l < "$tmp/versions" | tr -d ' ') guide version(s)$([ "$have_preview" = no ] || printf ' and the preview')"
[ -z "${GITHUB_STEP_SUMMARY:-}" ] || echo "Pages site: $(mb "$total") MB, $pct % of the limit ($(mb "$limit") MB); guide versions: $(tr '\n' ' ' < "$tmp/versions")$([ "$have_preview" = no ] || printf 'and the preview (dev)')" >> "$GITHUB_STEP_SUMMARY"

if [ $((total * 100)) -ge $((limit * 80)) ]; then
  # the oldest versions first, until the rest is under 60 % of the limit; the newest is never named
  target=$((limit * 60 / 100))
  oldest_first=$(sort -t. -k1,1n -k2,2n -k3,3n "$tmp/versions")
  rest=$total
  : > "$tmp/drop"
  for v in $oldest_first; do
    [ "$rest" -gt "$target" ] || break
    [ "$v" != "$latest" ] || break
    size=$(bytes_of "$out/guide/$v")
    printf '%s\t%s\n' "$v" "$size" >> "$tmp/drop"
    rest=$((rest - size))
  done
  title="GitHub Pages site size: $pct % of the limit"
  {
    echo "The Pages site (the keymap and the user guide of every version that is online) is **$(mb "$total") MB, $pct % of the limit of $(mb "$limit") MB**. Nothing has been removed. A deployment above the limit is stopped."
    echo
    echo "To get back under 60 % ($(mb "$target") MB) the oldest versions would have to go:"
    echo
    echo "| Version | Size |"
    echo "|---|---|"
    while IFS="$(printf '\t')" read -r v size; do
      echo "| $v | $(mb "$size") MB |"
    done < "$tmp/drop"
    echo
    echo "That leaves the site at $(mb "$rest") MB ($((rest * 100 / limit)) %)."
    if [ "$rest" -gt "$target" ]; then
      echo
      echo "Warning: even without these versions the site is still above 60 %. The newest version is never named here."
    fi
    echo
    echo "How to archive a version (the owner checks the list first):"
    echo
    echo "1. In \`docs/userguide-versions.toml\`, add the versions to the list \`archived\`, e.g. \`archived = [$(cut -f1 "$tmp/drop" | sed 's/.*/"&"/' | paste -sd, - | sed 's/,/, /g')]\`, and commit it to \`main\`."
    echo "2. Run the workflow \`pages\` by hand (or wait for the next release). The deployment leaves the archived versions out."
    echo
    echo "The release files stay on the release pages, so an archived guide can still be downloaded. This issue is not opened again while it is open."
  } > "$tmp/issue.md"
  if [ "$issues" = yes ]; then
    open=$("$gh" issue list -R "$repo" --state open --search 'GitHub Pages site size in:title' --json number --jq 'length') || open=""
    if [ "$open" = 0 ]; then
      "$gh" issue create -R "$repo" --title "$title" --body-file "$tmp/issue.md" || echo "pages-assemble: the issue could not be opened" >&2
    elif [ -n "$open" ]; then
      echo "pages-assemble: an issue about the size is open already, no new one"
    else
      echo "pages-assemble: could not look for an open issue about the size" >&2
    fi
  else
    cat "$tmp/issue.md"
  fi
  if [ "$total" -gt "$limit" ]; then
    echo "pages-assemble: the site is above the limit of $(mb "$limit") MB: the deployment is stopped and no version is dropped. Archive the oldest versions (see the issue) and run the workflow again." >&2
    exit 1
  fi
fi
