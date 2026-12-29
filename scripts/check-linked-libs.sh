#!/bin/sh
# Checks which shared libraries a Linux build needs (spec BUILD-078, #1422, #1318): reads the NEEDED entries of each
# program with `readelf -d` and compares them with the allow list below. A library that is not on the list fails, so a
# new dependency is noticed in the change that brings it, not on a computer that lacks the library (BUILD-077: a build once
# needed the system's libcrypto-awslc.so.1 and did not start where it was missing).
#
#   sh scripts/check-linked-libs.sh <program>...
#
# Exit codes: 0 every program needs only listed libraries; 1 a library is not listed, or a program is no ELF file, has no
# dynamic section or has no allow list; 2 no readelf, or wrong usage. A POSIX `sh` script. Linux ELF files only (macOS
# and Windows build with their own system libraries).
set -u

# ---- THE ALLOW LIST: the one place; a reason for every library ----
# Libraries of glibc and the compiler runtime, on every Linux the program runs on.
BASE_LIBS="
libc.so.6
libm.so.6
libgcc_s.so.1
ld-linux-x86-64.so.2
ld-linux-aarch64.so.1
libdl.so.2
libpthread.so.0
librt.so.1
"
# libc.so.6, libm.so.6: glibc. libgcc_s.so.1: the unwinder of Rust (package gcc-libs).
# ld-linux-x86-64.so.2 and ld-linux-aarch64.so.1: the program loader of glibc, x86_64 and arm64.
# libdl.so.2, libpthread.so.0, librt.so.1: parts of glibc, listed as separate libraries only by glibc before 2.34
# (older targets); newer glibc has them inside libc.so.6.
#
# Only the program itself (not the add-on helpers): libasound.so.2 is ALSA, the sound output (the audio code of the
# program). The helpers (`shale-source-*`) have no business with sound.
SHALE_ONLY_LIBS="
libasound.so.2
"
# The window libraries (Wayland, X11, xkbcommon, OpenGL) are not on the list on purpose: the program loads them with
# dlopen when the window opens, so they are no NEEDED entry.
# ---- end of the allow list ----

usage() {
  echo "usage: check-linked-libs.sh <program>..." >&2
  exit 2
}
[ $# -ge 1 ] || usage

if ! command -v readelf >/dev/null 2>&1; then
  echo "check-linked-libs.sh: readelf is not installed (it is part of binutils, which a Rust build on Linux needs for its linker anyway): cannot check the libraries, so this is a failure, not a pass" >&2
  exit 2
fi

in_list() { # in_list <library> <list>
  for l in $2; do
    [ "$l" = "$1" ] && return 0
  done
  return 1
}

PACKAGING="packaging/aur/shale-bin/PKGBUILD (depends), scripts/install.sh (the hint of missing libraries), tests/ui-env/Containerfile"
FAILED=0

check_one() { # check_one <program>
  prog=$1
  name=$(basename "$prog")
  case $name in
    shale) allowed="$BASE_LIBS $SHALE_ONLY_LIBS" ;;
    shale-source-*) allowed=$BASE_LIBS ;;
    *)
      echo "check-linked-libs.sh: $prog: no allow list for a program called $name (only shale and shale-source-*): add one in scripts/check-linked-libs.sh" >&2
      return 1
      ;;
  esac
  [ -f "$prog" ] || {
    echo "check-linked-libs.sh: $prog: no such file" >&2
    return 1
  }
  if ! out=$(LC_ALL=C readelf -d "$prog" 2>&1); then
    echo "check-linked-libs.sh: $prog: readelf cannot read it, it is probably no ELF file: $out" >&2
    return 1
  fi
  case $out in
    *"no dynamic section"*)
      echo "check-linked-libs.sh: $prog: no dynamic section: it is not a dynamically linked program (a static build, or a wrong file): this check cannot say what it needs; if a static program is meant, the check has to learn it" >&2
      return 1
      ;;
  esac
  libs=$(printf '%s\n' "$out" | sed -n 's/.*(NEEDED).*Shared library: \[\(.*\)\].*/\1/p')
  if [ -z "$libs" ]; then
    echo "check-linked-libs.sh: $prog: a dynamic section but no NEEDED entry was found: either the program needs no shared library at all (a static-pie build) or readelf printed them in a form this check does not read; this check cannot say which, so it fails: look at \`readelf -d $prog\` and teach the check" >&2
    return 1
  fi
  bad=0
  count=0
  for lib in $libs; do
    count=$((count + 1))
    if ! in_list "$lib" "$allowed"; then
      echo "check-linked-libs.sh: $name: the build needs $lib, which is not on the allow list ($prog)." >&2
      echo "  Build that library from source or link it statically (as BUILD-077 does for the crypto library), so no new library has to be on the computer." >&2
      echo "  If it is wanted: add it to the list in scripts/check-linked-libs.sh with a reason AND to the packaging: $PACKAGING." >&2
      bad=1
    fi
  done
  [ "$bad" -eq 0 ] || return 1
  echo "ok $name: $count shared libraries, all on the list"
}

for p in "$@"; do
  check_one "$p" || FAILED=1
done
exit "$FAILED"
