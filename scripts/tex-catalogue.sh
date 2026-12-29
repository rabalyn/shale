#!/usr/bin/env bash
# The template catalogue test ground (TEX-061, TEX-062, #706): exports one thesis-shaped note through
# real-world LaTeX templates with Shale's real writer and compile path, in the podman TeX image.
# The fixtures are the sets of the LaTeX add-on's package (crates/shale-addon-latex/sets/, EXT-272). See tests/tex-catalogue/README.md.
#
#   scripts/tex-catalogue.sh fetch [id…]   fetch the pinned upstream files of the fixtures and assemble target/tex-catalogue/<id>/
#   scripts/tex-catalogue.sh image         build the image shale-tex-catalogue: shale-tex-env plus the fixtures' TeX Live packages
#   scripts/tex-catalogue.sh run [id…]     run the ignored test; its results are in target/tex-catalogue-out/ (summary.md)
#
# SHALE_TEX_ENV_ENGINE=docker selects Docker; SHALE_TEX_ENV_IMAGE the base image of `image` (default shale-tex-env);
# SHALE_BUILD_SLOT is a wrapper the cargo command of `run` goes through (a build-slot script of the machine).
set -euo pipefail

cd "$(dirname "$0")/.."
root=$(pwd)
engine=${SHALE_TEX_ENV_ENGINE:-podman}
fixtures=$root/crates/shale-addon-latex/sets
src_root=$root/target/tex-catalogue-src
assembled=$root/target/tex-catalogue
image_name=shale-tex-catalogue

usage() {
  echo "usage: $0 fetch [id…] | image | run [id…]" >&2
  exit 2
}

# the ids to work on: the arguments, else every fixture folder
ids_of() {
  if [ $# -gt 0 ]; then
    for id in "$@"; do
      [ -f "$fixtures/$id/set.toml" ] || { echo "no fixture $id (crates/shale-addon-latex/sets/$id/set.toml)" >&2; exit 1; }
      echo "$id"
    done
  else
    # a fixture has a set.toml; the entry of TU Darmstadt has none and is no fixture
    for f in "$fixtures"/*/set.toml; do
      [ -e "$f" ] || continue
      basename "$(dirname "$f")"
    done
  fi
}

# upstream.toml of a fixture: `up <id> <key>` prints a string, or the lines of a list ("a<TAB>b" for a pair)
up() {
  python3 -I -c '
import sys, tomllib
with open(sys.argv[1], "rb") as f:
    d = tomllib.load(f)
v = d.get(sys.argv[2], "")
for x in v if isinstance(v, list) else [v]:
    print("\t".join(x) if isinstance(x, list) else x)
' "$fixtures/$1/upstream.toml" "$2"
}

# a path inside a folder: not absolute, no `..` component
safe_path() {
  case "$1" in
    "" | /* | .. | ../* | */.. | */../*) return 1 ;;
  esac
}

fetch_one() {
  local id=$1 repo commit zip sha src out
  repo=$(up "$id" repo)
  commit=$(up "$id" commit)
  zip=$(up "$id" zip)
  sha=$(up "$id" sha256)
  src=$src_root/$id
  out=$assembled/$id
  if [ -z "$zip" ] && [ -z "$repo" ] && [ -n "$(up "$id" ctan)" ]; then
    # a TeX Live package (`packages`): nothing to fetch
    echo "$id: the class comes from TeX Live ($(up "$id" ctan))"
  elif [ -n "$zip" ]; then
    # a pinned archive: refused when its checksum differs or a member would leave the folder
    [[ $sha =~ ^[0-9a-f]{64}$ ]] || { echo "$id: sha256 is not a 64-digit checksum" >&2; return 1; }
    commit=${sha:0:12}
    if [ "$(cat "$src/.shale-sha256" 2>/dev/null || true)" != "$sha" ]; then
      echo "$id: downloading $zip"
      rm -rf "$src"
      mkdir -p "$src"
      curl -fsSL -o "$src.zip" "$zip" || { echo "$id: $zip could not be downloaded" >&2; return 1; }
      if [ "$(sha256sum "$src.zip" | cut -d' ' -f1)" != "$sha" ]; then
        echo "$id: the checksum of $zip differs from sha256 in upstream.toml" >&2
        rm -f "$src.zip"
        return 1
      fi
      python3 -I -c '
import sys, zipfile
z = zipfile.ZipFile(sys.argv[1])
for n in z.namelist():
    if n.startswith("/") or n.startswith("\\") or ".." in n.replace("\\", "/").split("/"):
        sys.exit("refused: the archive has the path " + n)
z.extractall(sys.argv[2])
' "$src.zip" "$src" || { echo "$id: the archive was refused" >&2; return 1; }
      rm -f "$src.zip"
      echo "$sha" > "$src/.shale-sha256"
    else
      echo "$id: the archive is already fetched"
    fi
  else
    [[ $commit =~ ^[0-9a-f]{40}$ ]] || { echo "$id: commit is not a full 40-digit sha" >&2; return 1; }
    if [ "$(git -C "$src" rev-parse HEAD 2>/dev/null || true)" != "$commit" ]; then
      echo "$id: fetching $repo at ${commit:0:7}"
      rm -rf "$src"
      mkdir -p "$src"
      git -C "$src" init -q
      git -C "$src" remote add origin "$repo"
      git -C "$src" fetch -q --depth 1 origin "$commit"
      git -C "$src" checkout -q FETCH_HEAD
    else
      echo "$id: ${commit:0:7} is already fetched"
    fi
  fi

  rm -rf "$out"
  mkdir -p "$out"
  cp -a "$fixtures/$id/." "$out/"
  local from to
  while IFS=$'\t' read -r from to; do
    [ -n "$from" ] || continue
    if ! safe_path "$from" || ! safe_path "$to"; then
      echo "$id: the copy path $from -> $to is absolute or has .." >&2
      return 1
    fi
    [ -e "$src/$from" ] || { echo "$id: $from is not in the repository at ${commit:0:7}" >&2; return 1; }
    if [ -d "$src/$from" ]; then
      mkdir -p "$out/$to"
      cp -a "$src/$from/." "$out/$to/"
    else
      mkdir -p "$(dirname "$out/$to")"
      cp -a "$src/$from" "$out/$to"
    fi
  done < <(up "$id" copy)

  local ins
  while IFS= read -r ins; do
    [ -n "$ins" ] || continue
    safe_path "$ins" || { echo "$id: the .ins path $ins is absolute or has .." >&2; return 1; }
    [ -f "$out/$ins" ] || { echo "$id: $ins is not in the assembled set" >&2; return 1; }
    echo "$id: docstrip $ins"
    (cd "$(dirname "$out/$ins")" && sh "$root/tests/tex-env/tex-env.sh" exec "$out" -- pdftex -interaction=nonstopmode -halt-on-error -no-shell-escape "$(basename "$ins")" >/dev/null) \
      || { echo "$id: tex $ins failed" >&2; return 1; }
  done < <(up "$id" ins)

  local ref
  ref=$(up "$id" reference_pdf)
  if [ -n "$ref" ]; then
    case "$ref" in
      http://* | https://*) curl -fsSL -o "$out/reference.pdf" "$ref" || echo "$id: the reference PDF $ref could not be downloaded" >&2 ;;
      *)
        safe_path "$ref" || { echo "$id: the reference path $ref is absolute or has .." >&2; return 1; }
        cp "$src/$ref" "$out/reference.pdf" || echo "$id: $ref is not in the repository" >&2
        ;;
    esac
  fi
}

cmd_fetch() {
  local failed=0 id
  for id in $(ids_of "$@"); do
    fetch_one "$id" || failed=1
  done
  return "$failed"
}

cmd_image() {
  local base=${SHALE_TEX_ENV_IMAGE:-shale-tex-env}
  [ "$engine" != podman ] || [[ $base == */* ]] || base=localhost/$base
  local packages id
  packages=$(for id in $(ids_of); do up "$id" packages; done | sort -u | tr '\n' ' ')
  packages=${packages% }
  echo "packages: ${packages:-none}"
  local ctx
  ctx=$(mktemp -d)
  # shellcheck disable=SC2064
  trap "rm -rf '$ctx'" RETURN
  cat > "$ctx/Containerfile" <<'CONTAINERFILE'
ARG BASE
FROM ${BASE}
ARG PACKAGES=""
# one package at a time: a package TeX Live does not know is written to /etc/shale-tex-catalogue-missing and
# does not stop the others; the script says so after the build
RUN : > /etc/shale-tex-catalogue-missing \
 && for p in $PACKAGES; do \
      tlmgr install "$p" >/tmp/tlmgr-$p.log 2>&1 || tlmgr install "$p" >/tmp/tlmgr-$p.log 2>&1 || true; \
      tlmgr info --only-installed --data name "$p" >/dev/null 2>&1 || echo "$p" >> /etc/shale-tex-catalogue-missing; \
    done \
 && rm -f /tmp/tlmgr-*.log
CONTAINERFILE
  "$engine" build --build-arg "BASE=$base" --build-arg "PACKAGES=$packages" -t "$image_name" "$ctx"
  local missing
  missing=$("$engine" run --rm "$image_name" cat /etc/shale-tex-catalogue-missing | tr '\n' ' ')
  if [ -n "${missing// /}" ]; then
    echo "WARNING: these packages are not installed in $image_name (unknown to TeX Live, or the mirror failed): $missing" >&2
  fi
  echo "image $image_name is ready"
}

cmd_run() {
  local only
  only=$(ids_of "$@" | paste -sd, -)
  if { "$engine" image exists "$image_name" 2>/dev/null || "$engine" image inspect "$image_name" >/dev/null 2>&1; }; then
    export SHALE_TEX_ENV_IMAGE=$image_name
  else
    echo "the image $image_name is not built (scripts/tex-catalogue.sh image): using ${SHALE_TEX_ENV_IMAGE:-shale-tex-env}" >&2
  fi
  [ $# -eq 0 ] || export SHALE_TEX_CATALOGUE_ONLY=$only
  local cmd=(cargo test --locked --bin shale -- --ignored tex_catalogue --nocapture)
  if [ -n "${SHALE_BUILD_SLOT:-}" ]; then
    cmd=("$SHALE_BUILD_SLOT" "${cmd[@]}")
  fi
  "${cmd[@]}"
}

[ $# -ge 1 ] || usage
sub=$1
shift
case "$sub" in
  fetch) cmd_fetch "$@" ;;
  image)
    [ $# -eq 0 ] || usage
    cmd_image
    ;;
  run) cmd_run "$@" ;;
  *) usage ;;
esac
