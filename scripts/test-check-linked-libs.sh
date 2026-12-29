#!/bin/bash
# Tests scripts/check-linked-libs.sh (spec BUILD-078, #1422, #1318) with a fake `readelf` on PATH: the fake prints what the
# file it is given contains (the lines of the file are the library names; the first line decides the special cases).
#   bash scripts/test-check-linked-libs.sh
set -u
SCRIPT="$(cd "$(dirname "$0")" && pwd)/check-linked-libs.sh"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
FAILED=0
N=0

mkdir -p "$TMP/bin" "$TMP/empty" "$TMP/p"
cat > "$TMP/bin/readelf" <<'READELF'
#!/bin/sh
# readelf -d <file>: "NOT-ELF" in the file is the error of a file that is no ELF, "NO-DYNAMIC" a file without dynamic section
f=$2
if grep -q NOT-ELF "$f"; then echo "readelf: Error: Not an ELF file - it has the wrong magic bytes at the start" >&2; exit 1; fi
if grep -q NO-DYNAMIC "$f"; then echo "There is no dynamic section in this file."; exit 0; fi
if grep -q NO-NEEDED "$f"; then echo "Dynamic section at offset 0x1 contains 1 entries:"; echo " 0x000000000000000c (INIT)               0x1000"; exit 0; fi
echo "Dynamic section at offset 0x1 contains 3 entries:"
echo "  Tag        Type                         Name/Value"
while read -r lib; do
  printf ' 0x0000000000000001 (NEEDED)             Shared library: [%s]\n' "$lib"
done < "$f"
echo " 0x000000000000000c (INIT)               0x1000"
READELF
chmod +x "$TMP/bin/readelf"

# program <name> <library>...: a file of that name in a folder of its own, one library per line
program() {
  local name=$1
  shift
  mkdir -p "$TMP/p"
  printf '%s\n' "$@" > "$TMP/p/$name"
  echo "$TMP/p/$name"
}

# check <expected exit code> <expected text in the output> <path to use: bin|empty> <program>...
check() {
  local want=$1 text=$2 path=$3 got out
  shift 3
  if [ "$path" = bin ]; then
    out=$(PATH="$TMP/bin:$PATH" sh "$SCRIPT" "$@" 2>&1)
    got=$?
  else
    # no readelf at all: a PATH of a folder with only the tools the script itself needs
    out=$(PATH="$TMP/empty" /bin/sh "$SCRIPT" "$@" 2>&1)
    got=$?
  fi
  N=$((N + 1))
  if [ "$got" = "$want" ] && printf '%s' "$out" | grep -qF -- "$text"; then
    echo "ok $N - exit $want, '$text'"
  else
    echo "not ok $N - wanted exit $want and '$text', got exit $got: $out"
    FAILED=1
  fi
}

# the five libraries of today's shale pass
SHALE=$(program shale libasound.so.2 libgcc_s.so.1 libm.so.6 libc.so.6 ld-linux-x86-64.so.2)
check 0 "ok shale: 5 shared libraries" bin "$SHALE"
# the arm64 loader passes
mkdir -p "$TMP/arm"
printf '%s\n' libasound.so.2 libgcc_s.so.1 libm.so.6 libc.so.6 ld-linux-aarch64.so.1 > "$TMP/arm/shale"
check 0 "ok shale" bin "$TMP/arm/shale"
# the old glibc parts pass
OLD=$(program shale libasound.so.2 libdl.so.2 libpthread.so.0 librt.so.1 libm.so.6 libc.so.6)
check 0 "ok shale" bin "$OLD"
# a helper without libasound passes, several programs at once
HELPER=$(program shale-source-caldav libgcc_s.so.1 libm.so.6 libc.so.6 ld-linux-x86-64.so.2)
check 0 "ok shale-source-caldav" bin "$SHALE" "$HELPER"
# an extra library fails and is named, with what to do
EXTRA=$(program shale libasound.so.2 libcrypto-awslc.so.1 libc.so.6)
check 1 "needs libcrypto-awslc.so.1" bin "$EXTRA"
check 1 "packaging/aur/shale-bin/PKGBUILD" bin "$EXTRA"
# one bad program among good ones fails the run, the good one is still reported
check 1 "ok shale-source-caldav" bin "$EXTRA" "$HELPER"
# a helper with libasound fails
BADHELPER=$(program shale-source-zammad libasound.so.2 libc.so.6)
check 1 "shale-source-zammad: the build needs libasound.so.2" bin "$BADHELPER"
# no ELF, no dynamic section, no file, no allow list for the name
NOELF=$(program shale NOT-ELF)
check 1 "no ELF file" bin "$NOELF"
STATIC=$(program shale NO-DYNAMIC)
check 1 "no dynamic section" bin "$STATIC"
NONEEDED=$(program shale NO-NEEDED)
check 1 "no NEEDED entry" bin "$NONEEDED"
check 1 "no such file" bin "$TMP/empty/shale"
OTHER=$(program other libc.so.6)
check 1 "no allow list for a program called other" bin "$OTHER"
# no readelf: exit 2 with words, never a pass
check 2 "readelf is not installed" empty "$SHALE"
# no argument
check 2 "usage" bin

exit "$FAILED"
