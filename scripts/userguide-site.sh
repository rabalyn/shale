#!/bin/sh
# The user guide (docs/userguide, DEV-020) as a website (BUILD-050, DEV-018, rabalyn/shale#831): the
# program's own site export of the guide vault, built by Hugo, indexed by Pagefind, with the version
# switcher of the theme (SITE-088) on and the address of this version as its base.
#
#   scripts/userguide-site.sh --version 0.9.0 --out shale-userguide-site-0.9.0.tar.gz
#       the release file: the folder `public/` as a tar.gz (what the page of the release workflow
#       unpacks to guide/0.9.0/)
#   scripts/userguide-site.sh --check
#       the check of scripts/land.sh: the same export and build without Pagefind and without a file;
#       fails when the publishing rules of the guide leave out a note, or the build fails. Needs `hugo`;
#       without it the check says so and passes (BUILD-018)
#
# The version `dev` is the preview of `main` (BUILD-057, SITE-098, #1085): its pages carry `<meta name="robots" content="noindex">`
# and a line saying it is the unreleased development version (the Hugo parameter `preview`, set only for this version).
#
# SHALE=path/to/shale uses that program instead of `cargo run --locked`. SHALE_GUIDE_URL is the address of
# the guide folder (default https://rabalyn.github.io/shale/guide/): a version lives below it.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
guide=$root/docs/userguide
url=${SHALE_GUIDE_URL:-https://rabalyn.github.io/shale/guide/}
version="" out="" check=no
while [ $# -gt 0 ]; do
  case $1 in
    --version) version=${2:?--version needs a version}; shift 2 ;;
    --out) out=${2:?--out needs a file}; shift 2 ;;
    --check) check=yes; shift ;;
    *) echo "userguide-site.sh: unknown argument $1" >&2; exit 2 ;;
  esac
done
if [ "$check" = yes ]; then
  version=check
elif [ -z "$version" ] || [ -z "$out" ]; then
  echo "usage: userguide-site.sh --version <X.Y.Z> --out <file.tar.gz> | --check" >&2
  exit 2
fi
test -f "$guide/Start here.md" || { echo "userguide-site.sh: no guide at $guide" >&2; exit 1; }
if ! command -v hugo >/dev/null 2>&1; then
  if [ "$check" = yes ]; then
    echo "userguide-site.sh: skipping the guide site check, hugo is not installed (scripts/install-hugo.sh)"
    exit 0
  fi
  echo "userguide-site.sh: hugo is not installed (scripts/install-hugo.sh)" >&2
  exit 1
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# the export draws the guide's diagrams, and the diagram helper keeps its fonts in the cache (MERM-021): that cache is this
# run's own, not the caller's, and so are the data folder (the lock on the vault lies there), the settings and the state: a check
# leaves no `shale` folder in the person's (or the landing's sandbox) folders (DEV-047)
own() {
  env XDG_CACHE_HOME="$tmp/cache" XDG_DATA_HOME="$tmp/data" XDG_CONFIG_HOME="$tmp/config" XDG_STATE_HOME="$tmp/state" "$@"
}
if [ -n "${SHALE:-}" ]; then
  own "$SHALE" export site "$tmp/site" --vault "$guide" > "$tmp/export.txt" 2> "$tmp/export.err" || { cat "$tmp/export.err" >&2; exit 1; }
else
  (cd "$root" && own cargo run --locked -q -- export site "$tmp/site" --vault "$guide") > "$tmp/export.txt" 2> "$tmp/export.err" || { cat "$tmp/export.err" >&2; exit 1; }
fi
cat "$tmp/export.txt"
echo "($(grep -c '^shale: warning' "$tmp/export.err" || true) warnings of the export, as for any export of this guide)"

# every note of the guide is on the site: the rules of the settings choose all of them
notes=$(find "$guide" -name '*.md' -not -name '*.excalidraw.md' -not -path '*/.trash/*' | wc -l | tr -d ' ')
case $(tail -n 1 "$tmp/export.txt") in
  "Wrote $notes notes,"*) ;;
  *) echo "userguide-site.sh: the guide has $notes notes, the export says: $(tail -n 1 "$tmp/export.txt")" >&2; exit 1 ;;
esac

# the address of this version is the base; the switcher reads versions.json in the folder above it
index=$(printf '%s' "$url" | sed 's|^[A-Za-z]*://[^/]*||')
# the parameter `preview` exists for the version dev only: every other build leaves it unset
if [ "$version" = dev ]; then
  export HUGO_PARAMS_PREVIEW=true
else
  unset HUGO_PARAMS_PREVIEW
fi
HUGO_CACHEDIR="$tmp/hugo-cache" HUGO_PARAMS_VERSIONINDEX="$index" HUGO_PARAMS_VERSION="$version" \
  hugo --source "$tmp/site" --destination "$tmp/public" --baseURL "$url$version/" --noBuildLock --quiet
test -f "$tmp/public/index.html" || { echo "userguide-site.sh: hugo wrote no index.html" >&2; exit 1; }
grep -q 'class="versions"' "$tmp/public/index.html" || { echo "userguide-site.sh: the version switcher is not in the pages" >&2; exit 1; }

if [ "$check" = yes ]; then
  echo "the guide builds as a site: $notes notes"
  exit 0
fi

command -v pagefind >/dev/null 2>&1 || { echo "userguide-site.sh: pagefind is not installed (scripts/install-pagefind.sh)" >&2; exit 1; }
pagefind --site "$tmp/public" --quiet
case $out in /*) file=$out ;; *) file=$PWD/$out ;; esac
tar --sort=name --owner=0 --group=0 --numeric-owner --mtime='2000-01-01 00:00:00' -C "$tmp/public" -czf "$file" .
echo "$file"
