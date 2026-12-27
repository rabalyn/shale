#!/usr/bin/env bash
# The two reports of the review videos (DEV-175, DEV-176, #1348). `scripts/guide-video.sh --coverage` and `--stale <takes folder>`
# hand over to this script before they look for ffmpeg, Xvfb or the program, so it needs none of them; it can also be run directly.
# It changes nothing, needs no network and no display; it needs awk, git and (for --stale) jq, and it runs in seconds.
#
#   scripts/guide-video-report.sh --coverage            which spec rows and FEATURES sections no recipe shows (DEV-175)
#   scripts/guide-video-report.sh --stale <folder>      which takes of <folder> must be recorded again (DEV-176)
#
# --coverage: every spec row with status IS NOW (the column starts with "IS NOW", also "IS NOW ⚠" and "IS NOW (#123)") in
# docs/spec/*.md and every `##` and `###` heading of docs/FEATURES.md is matched against the `spec =` (comma separated IDs) and
# `feature =` (a heading, spelled as it is) of every recipe of docs/screenshots/videos.conf; other keys of a recipe are ignored. The
# output starts with the errors, then counts per spec file and for FEATURES.md, then the uncovered rows (ID and the bold short title
# of the row) and the uncovered sections, then the totals. Exit code 1 when there is an error, else 0: uncovered rows are no error.
#   Errors: a recipe names a spec ID or a section that does not exist (a row of any status counts as existing); a line of the
#   not-showable list has no reason, names something that does not exist, or names something a recipe covers.
#   A `##` section that only groups `###` sections (no text of its own before its first `###`) is covered when a recipe names it or,
#   when none does, when each of its `###` sections is covered or not showable (and at least one is covered); every other section
#   is covered only when a recipe names it, so naming a `###` does not cover its `##`.
#   docs/screenshots/not-showable.conf lists what cannot be shown, one entry per line as `<target> | <reason>` (`#` starts a comment):
#   an ID (`EDIT-001`), `file <name>.md` (a whole spec file that is no user-facing behaviour, with the reason) or `feature <heading>`.
#   They are counted apart, not as uncovered. The files that are no user-facing spec (engineering.md, addon-api.md, ...) are
#   listed there with their reasons: the list of exceptions lives in that one file.
#
# --stale <folder>: <folder> holds takes (guide-video.sh: `<name>-<UTC time>/manifest.json`). Only the newest take of each recipe name
# counts (by the time in the folder's name); older ones are counted and skipped, a folder without manifest (a failed take) too, a
# damaged manifest (no JSON, no commit, no spec list) is named and does not stop the report. For each counted take it compares the
# manifest's `commit` (a trailing "-dirty" is cut off and mentioned: the tree had more changes than the commit) with the working tree:
#   - each spec row of the manifest: the RULE text (second column) now and at the commit; a changed or a removed row is stale. The
#     status, code and test columns are not compared (a flip to IS NOW, a renamed test or file does not change what a video shows).
#     A row is found by its ID in any spec file, so a row that moved to another file with the same text is not changed.
#   - the recipe's section of videos.conf (without blank and comment lines): changed, new since the commit or gone is stale.
# A commit that this repository does not know is "cannot tell", never fresh. The output ends with the names to record again (stale
# recipes that still exist), on one line to paste to guide-video.sh, then the cannot-tell names and the recipes that are gone.
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/.." && pwd -P)
shots="$root/docs/screenshots"
recipes="$shots/videos.conf"
notshowable="$shots/not-showable.conf"
features="$root/docs/FEATURES.md"
specdir="$root/docs/spec"

usage() {
    echo "usage: guide-video-report.sh --coverage | --stale <takes folder>" >&2
    exit 2
}

# awk functions shared by both reports: parse_row(line) reads a row of a spec table `| ID | rule | status | code | test |` into R_id,
# R_status, R_rule (whitespace collapsed; an escaped pipe stays \002) and R_title (the first bold text, else the start of the rule).
# The last three cells are cut off from the right, as tests/spec_refs.rs does, so a rule with an unescaped pipe is still read.
# shellcheck disable=SC2016 # the awk program is single-quoted on purpose
rowfn='
function trim(s) { gsub(/^[ \t]+|[ \t]+$/, "", s); return s }
function parse_row(line,    l, n, c, i) {
    if (substr(line, 1, 2) != "| ") return 0
    l = line; sub(/[ \t]+$/, "", l)
    if (substr(l, length(l)) != "|") return 0
    gsub(/\\\|/, "\002", l)
    n = split(l, c, "|")
    if (n < 7) return 0
    R_id = trim(c[2])
    if (R_id !~ /^[A-Z][A-Z0-9]*-[0-9]+$/) return 0
    R_status = trim(c[n - 3])
    R_rule = c[3]
    for (i = 4; i <= n - 4; i++) R_rule = R_rule "|" c[i]
    gsub(/[ \t]+/, " ", R_rule); R_rule = trim(R_rule)
    if (match(R_rule, /\*\*[^*]+\*\*/)) R_title = substr(R_rule, RSTART + 2, RLENGTH - 4)
    else R_title = substr(R_rule, 1, 70)
    gsub(/\002/, "|", R_title)
    sub(/[ .:;,]+$/, "", R_title)
    return 1
}
'

# shellcheck disable=SC2016 # the awk program is single-quoted on purpose
coverage_awk='
function note_error(msg) { err[++nerr] = msg }
# is the row `id` of the file `f` one of the family that its entry leaves out (`file <name>.md except <PREFIX>`)?
function excepted(f, id) { return nsExcept[f] != "" && index(id, nsExcept[f] "-") == 1 }
function pct(a, b) { return b > 0 ? sprintf("%.1f%%", 100 * a / b) : "-" }
kind == "spec" {
    if (FNR == 1) { n = split(FILENAME, p, "/"); base = p[n]; files[++nfiles] = base }
    if (!parse_row($0)) next
    if (!(R_id in rfile)) rfile[R_id] = base
    if (R_status ~ /^IS NOW/) { nrow[base]++; rows[base, nrow[base]] = R_id; title[R_id] = R_title; isnow[R_id] = 1 }
    next
}
kind == "feat" {
    if ($0 ~ /^```/) fence = !fence
    if (fence) next
    if ($0 ~ /^##[ \t]/ || $0 ~ /^###[ \t]/) {
        lvl = ($0 ~ /^###/) ? 3 : 2
        h = $0; sub(/^#+[ \t]+/, "", h); h = trim(h)
        nsec++; shead[nsec] = h; slvl[nsec] = lvl; sbody[nsec] = 0
        if (lvl == 2) { parent2 = nsec } else { sparent[nsec] = parent2; nkids[parent2]++ }
        hasHeading[h] = 1
        cur = nsec
        next
    }
    if (cur > 0 && $0 ~ /[^ \t]/) sbody[cur] = 1
    next
}
kind == "conf" {
    if ($0 ~ /^[ \t]*(#|$)/) next
    if ($0 ~ /^\[.*\]$/) { name = substr($0, 2, length($0) - 2); nrec++; next }
    i = index($0, "=")
    if (i == 0 || name == "") next
    k = trim(substr($0, 1, i - 1)); v = trim(substr($0, i + 1))
    if (k == "spec") {
        m = split(v, ids, ",")
        for (j = 1; j <= m; j++) { id = trim(ids[j]); if (id != "") { sref[++nsref] = name SUBSEP id; if (!(id in coveredBy)) coveredBy[id] = name } }
    } else if (k == "feature" && v != "") {
        fref[++nfref] = name SUBSEP v
        if (!(v in fcoveredBy)) fcoveredBy[v] = name
    }
    next
}
kind == "ns" {
    if ($0 ~ /^[ \t]*(#|$)/) next
    line = $0; i = index(line, " | ")
    nns++
    if (i == 0) { target = trim(line); reason = "" } else { target = trim(substr(line, 1, i - 1)); reason = trim(substr(line, i + 3)) }
    nstarget[nns] = target; nsreason[nns] = reason
    next
}
END {
    for (i = 1; i <= nsref; i++) {
        split(sref[i], q, SUBSEP)
        if (!(q[2] in rfile)) note_error("recipe [" q[1] "]: spec row " q[2] " does not exist")
    }
    for (i = 1; i <= nfref; i++) {
        split(fref[i], q, SUBSEP)
        if (!(q[2] in hasHeading)) note_error("recipe [" q[1] "]: feature section \"" q[2] "\" is not a ## or ### heading of docs/FEATURES.md")
    }
    for (i = 1; i <= nns; i++) {
        t = nstarget[i]
        if (nsreason[i] == "") { note_error("not-showable.conf: \"" t "\" has no reason (write `<target> | <reason>`)"); continue }
        if (t ~ /^file[ \t]+/) {
            f = t; sub(/^file[ \t]+/, "", f); f = trim(f)
            except = ""
            if (match(f, /[ \t]+except[ \t]+[A-Z]+$/)) { except = substr(f, RSTART); sub(/^[ \t]+except[ \t]+/, "", except); f = substr(f, 1, RSTART - 1) }
            ok = 0
            for (j = 1; j <= nfiles; j++) if (files[j] == f) ok = 1
            if (!ok) { note_error("not-showable.conf: file " f " is not a file of docs/spec"); continue }
            nsFile[f] = nsreason[i]; nsExcept[f] = except
            for (id in coveredBy) if (rfile[id] == f && !excepted(f, id)) note_error("not-showable.conf: file " f " is listed, but recipe [" coveredBy[id] "] covers " id)
        } else if (t ~ /^feature[ \t]+/) {
            f = t; sub(/^feature[ \t]+/, "", f); f = trim(f)
            if (!(f in hasHeading)) { note_error("not-showable.conf: feature section \"" f "\" is not a heading of docs/FEATURES.md"); continue }
            nsFeat[f] = nsreason[i]
            if (f in fcoveredBy) note_error("not-showable.conf: section \"" f "\" is listed, but recipe [" fcoveredBy[f] "] covers it")
        } else {
            if (!(t in rfile)) { note_error("not-showable.conf: spec row " t " does not exist"); continue }
            if (!(t in isnow)) { note_error("not-showable.conf: spec row " t " has no status IS NOW"); continue }
            nsID[t] = nsreason[i]
            if (t in coveredBy) note_error("not-showable.conf: " t " is listed, but recipe [" coveredBy[t] "] covers it")
        }
    }
    # classify the rows
    for (fi = 1; fi <= nfiles; fi++) {
        f = files[fi]
        for (r = 1; r <= nrow[f]; r++) {
            id = rows[f, r]
            if (id in coveredBy) { cov[f]++; tcov++ }
            else if ((id in nsID) || (f in nsFile && !excepted(f, id))) { nsh[f]++; tnsh++ }
            else { unc[f]++; tunc++; uncList[f, unc[f]] = id }
            ttot++
        }
    }
    # classify the sections: a ## that only groups ### sections counts through its children
    for (i = 1; i <= nsec; i++) {
        h = shead[i]; st = "unc"
        if (h in fcoveredBy) st = "cov"
        else if (h in nsFeat) st = "nsh"
        else if (slvl[i] == 2 && nkids[i] > 0 && !sbody[i]) {
            allacc = 1; anycov = 0
            for (j = 1; j <= nsec; j++) if (sparent[j] == i && slvl[j] == 3) {
                if (shead[j] in fcoveredBy) anycov = 1
                else if (!(shead[j] in nsFeat)) allacc = 0
            }
            if (allacc) st = anycov ? "cov" : "nsh"
        }
        sst[i] = st
        if (st == "cov") fcov++; else if (st == "nsh") fnsh++; else fnone++
    }
    if (nerr > 0) {
        printf "ERRORS (%d)\n", nerr
        for (i = 1; i <= nerr; i++) print "  " err[i]
        print ""
    }
    printf "Coverage of the review videos: %d recipe(s), %d spec file(s)\n\n", nrec, nfiles
    print "Spec rows with status IS NOW, per file (covered/total, not showable counted apart)"
    for (fi = 1; fi <= nfiles; fi++) {
        f = files[fi]
        if (f in nsFile && nsExcept[f] == "") printf "  %-24s %4d not showable (whole file: %s)\n", f, nrow[f], nsFile[f]
        else if (nrow[f] == 0) printf "  %-24s no IS NOW rows\n", f
        else printf "  %-24s %4d/%-4d covered %6s, %d not showable, %d uncovered\n", f, cov[f], nrow[f] - nsh[f], pct(cov[f], nrow[f] - nsh[f]), nsh[f], unc[f]
    }
    print ""
    printf "docs/FEATURES.md sections (## and ###): %d/%d covered %s, %d not showable, %d uncovered\n\n", fcov, nsec - fnsh, pct(fcov, nsec - fnsh), fnsh, fnone
    if (tunc > 0) {
        print "Uncovered spec rows"
        for (fi = 1; fi <= nfiles; fi++) {
            f = files[fi]
            if (unc[f] == 0) continue
            printf "  %s\n", f
            for (r = 1; r <= unc[f]; r++) printf "    %-10s %s\n", uncList[f, r], title[uncList[f, r]]
        }
        print ""
    }
    if (fnone > 0) {
        print "Uncovered FEATURES.md sections"
        for (i = 1; i <= nsec; i++) if (sst[i] == "unc") printf "  %s %s\n", (slvl[i] == 2 ? "##" : "###"), shead[i]
        print ""
    }
    printf "Totals: spec rows %d: %d covered, %d not showable, %d uncovered; FEATURES sections %d: %d covered, %d not showable, %d uncovered\n", ttot, tcov, tnsh, tunc, nsec, fcov, fnsh, fnone
    if (nerr > 0) exit 1
}
'

coverage() {
    [ -f "$recipes" ] || { echo "guide-video-report: $recipes is missing" >&2; exit 1; }
    [ -f "$features" ] || { echo "guide-video-report: $features is missing" >&2; exit 1; }
    local args=() f
    for f in "$specdir"/*.md; do args+=(kind=spec "$f"); done
    args+=(kind=feat "$features" kind=conf "$recipes")
    if [ -f "$notshowable" ]; then args+=(kind=ns "$notshowable"); fi
    awk "$rowfn$coverage_awk" "${args[@]}"
}

# rows_of <ids, one ERE alternation> [commit]: the table rows of these IDs in docs/spec, now or at the commit
rows_of() {
    local pattern="^\\| ($1) \\|"
    if [ -n "${2:-}" ]; then
        git -C "$root" grep -h -E -e "$pattern" "$2" -- docs/spec 2>/dev/null || true
    else
        grep -h -E -e "$pattern" "$specdir"/*.md 2>/dev/null || true
    fi
}

# recipe_section <name> [commit]: the section of videos.conf (no blank or comment lines, no trailing blanks), now or at the commit
recipe_section() {
    local text
    if [ -n "${2:-}" ]; then
        text=$(git -C "$root" show "$2:docs/screenshots/videos.conf" 2>/dev/null || true)
    else
        text=$(cat "$recipes" 2>/dev/null || true)
    fi
    awk -v want="$1" '
        /^[ \t]*(#|$)/ { next }
        /^\[.*\]$/ { on = (substr($0, 2, length($0) - 2) == want); if (on) print; next }
        on { sub(/[ \t]+$/, ""); print }
    ' <<< "$text"
}

# spec_verdicts <ids with |> <commit>: one line per row of the old text: "changed|removed|new ID" (nothing when unchanged)
spec_verdicts() {
    awk "$rowfn"'
        kind == "old" { if (parse_row($0) && !(R_id in old)) old[R_id] = R_rule; next }
        kind == "new" { if (parse_row($0) && !(R_id in cur)) cur[R_id] = R_rule; next }
        END {
            n = split(ids, want, "|")
            for (i = 1; i <= n; i++) {
                id = want[i]
                if (!(id in cur)) print "removed " id
                else if (!(id in old)) print "new " id
                else if (old[id] != cur[id]) print "changed " id
            }
        }
    ' ids="$1" kind=old <(rows_of "$1" "$2") kind=new <(rows_of "$1")
}

stale() {
    local dir=$1
    command -v jq >/dev/null || { echo "guide-video-report: jq is missing (apt install jq, brew install jq)" >&2; exit 1; }
    [ -d "$dir" ] || { echo "guide-video-report: $dir is not a folder" >&2; exit 2; }
    local take base manifest line commit specs name skipped=0 nomanifest=0 damaged=()
    local valid=()
    for take in "$dir"/*/; do
        take=${take%/}
        [ -d "$take" ] || continue
        base=$(basename "$take")
        manifest="$take/manifest.json"
        if [ ! -f "$manifest" ]; then nomanifest=$((nomanifest + 1)); continue; fi
        if line=$(jq -r 'if type == "object" and (.name | type) == "string" and (.commit | type) == "string" and (.spec | type) == "array" and all(.spec[]; type == "string") and (.spec | all(test("^[A-Z][A-Z0-9]*-[0-9]+$"))) then [.name, .commit, (.spec | join("|"))] | @tsv else error("fields missing") end' "$manifest" 2>/dev/null); then
            IFS=$'\t' read -r name commit specs <<< "$line"
            valid+=("$(printf '%s\t%s\t%s\t%s' "$name" "$base" "$commit" "$specs")")
        else
            damaged+=("$base")
        fi
    done
    # newest take of each name: the order of the folder names (the time is the end of the name)
    local sorted=() counted=()
    if [ ${#valid[@]} -gt 0 ]; then
        mapfile -t sorted < <(printf '%s\n' "${valid[@]}" | LC_ALL=C sort -t$'\t' -k1,1 -k2,2)
        mapfile -t counted < <(printf '%s\n' "${sorted[@]}" | awk -F'\t' '{ if ($1 != last && NR > 1) print prev; prev = $0; last = $1 } END { if (NR > 0) print prev }')
        skipped=$((${#sorted[@]} - ${#counted[@]}))
    fi
    echo "Takes in $dir"
    echo "  ${#counted[@]} counted (the newest of each recipe), $skipped older skipped, $nomanifest without manifest (failed takes) skipped, ${#damaged[@]} damaged"
    local d
    for d in ${damaged[@]+"${damaged[@]}"}; do echo "  DAMAGED manifest: $d (not JSON, or name, commit or spec list missing); it is not counted"; done
    echo ""
    local again=() unknown=() gone=() fresh=0 row
    local recipe_names
    recipe_names=$(awk '/^\[.*\]$/ { print substr($0, 2, length($0) - 2) }' "$recipes")
    for row in ${counted[@]+"${counted[@]}"}; do
        IFS=$'\t' read -r name base commit specs <<< "$row"
        local base_commit=${commit%-dirty} reasons=() dirtynote=
        [ "$base_commit" = "$commit" ] || dirtynote=" (recorded with uncommitted changes: the take may show more than the commit)"
        printf '%s  [%s] commit %s%s\n' "$base" "$name" "${base_commit:0:12}" "$dirtynote"
        if ! git -C "$root" cat-file -e "$base_commit^{commit}" 2>/dev/null; then
            echo "  cannot tell: the commit is not known to this repository"
            unknown+=("$name")
            continue
        fi
        local v
        if [ -n "$specs" ]; then
            while read -r v; do
                case $v in
                    "changed "*) reasons+=("spec row ${v#changed } changed its rule text") ;;
                    "removed "*) reasons+=("spec row ${v#removed } is removed") ;;
                    "new "*) reasons+=("spec row ${v#new } did not exist at the commit") ;;
                esac
            done < <(spec_verdicts "$specs" "$base_commit")
        fi
        local old_section new_section
        old_section=$(recipe_section "$name" "$base_commit")
        new_section=$(recipe_section "$name")
        local recipe_gone=0
        if ! grep -qxF -- "$name" <<< "$recipe_names"; then
            recipe_gone=1
            reasons+=("the recipe is gone from videos.conf")
        elif [ -z "$old_section" ]; then
            reasons+=("the recipe did not exist at the commit")
        elif [ "$old_section" != "$new_section" ]; then
            reasons+=("the recipe changed in videos.conf")
        fi
        if [ ${#reasons[@]} -eq 0 ]; then
            echo "  fresh"
            fresh=$((fresh + 1))
        else
            for v in "${reasons[@]}"; do echo "  STALE: $v"; done
            if [ "$recipe_gone" -eq 1 ]; then gone+=("$name"); else again+=("$name"); fi
        fi
    done
    echo ""
    echo "Summary: ${#counted[@]} take(s): $fresh fresh, $((${#again[@]} + ${#gone[@]})) stale, ${#unknown[@]} cannot tell, ${#damaged[@]} damaged manifest(s)"
    if [ ${#again[@]} -gt 0 ]; then echo "Record again: scripts/guide-video.sh ${again[*]}"; else echo "Record again: nothing"; fi
    if [ ${#gone[@]} -gt 0 ]; then echo "Stale, but the recipe is gone (nothing to record): ${gone[*]}"; fi
    if [ ${#unknown[@]} -gt 0 ]; then echo "Cannot tell (commit unknown here; fetch it, or record again to be sure): ${unknown[*]}"; fi
    return 0
}

case "${1:-}" in
    --coverage) [ $# -eq 1 ] || usage; coverage ;;
    --stale) [ $# -eq 2 ] || usage; stale "$2" ;;
    *) usage ;;
esac
