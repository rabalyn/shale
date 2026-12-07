#!/bin/sh
# Keeps the text of a release page below GitHub's limit (BUILD-013): a page of more than 125,000 characters is
# refused ("body is too long"), and the workflow adds its download section to these notes.
#   sh .github/short-notes.sh <notes file> <address of the full changelog> [max bytes, 110000]
# Notes of at most that many bytes are printed as they are. Longer ones are printed in a short form: a line that
# names the full changelog, then the first sentence of each entry (cut at a word, at most 160 bytes); the lines
# below an entry and the sections Internal and Tests are left out. Whole entries are dropped from the end should
# even that be too long.
set -eu
FILE="$1"
FULL="$2"
MAX="${3:-110000}"
if [ "$(wc -c < "$FILE")" -le "$MAX" ]; then
  cat "$FILE"
  exit 0
fi
LC_ALL=C awk -v max="$MAX" -v full="$FULL" '
  function out(s) { if (size + length(s) + 1 > max - 400) { cut = 1; return } size += length(s) + 1; print s }
  # the number of times mark is in s
  function marks(s, mark,   i, n) { while ((i = index(s, mark)) > 0) { n++; s = substr(s, i + length(mark)) } return n + 0 }
  function short(s,   i) {
    if ((i = match(s, /[.][*]* [A-Z]/)) > 0) s = substr(s, 1, i + RLENGTH - 3)
    if (length(s) > 160) {
      s = substr(s, 1, 160)
      sub(/ [^ ]*$/, "", s)
      s = s " ..."
    }
    # a cut inside code or bold text closes it
    if (marks(s, "`") % 2) s = s "`"
    if (marks(s, "**") % 2) s = s "**"
    return s
  }
  cut { next }
  # the AI notice (BUILD-015) stays as it is, up to the first heading of the changelog
  !said && (/^### / || /^## [0-9]/) { out("**This is the short list.** Every change in full: [CHANGELOG.md](" full ")."); said = 1 }
  !said { out($0); next }
  /^## / { skip = 0 }
  /^### / { skip = ($0 == "### Internal" || $0 == "### Tests") }
  skip { next }
  /^#/ { out(""); out($0); out(""); next }
  /^- / { out("- " short(substr($0, 3))) }
  END { if (cut) print "\nThe list goes on in the full changelog." }
' "$FILE"
