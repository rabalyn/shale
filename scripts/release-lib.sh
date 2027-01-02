#!/bin/bash
# Shared by scripts/make-tag.sh (check tags, FORGE-013) and scripts/make-release.sh (releases,
# FORGE-014), ADR-0018: work out the version, bump it on a branch from `origin/main`, land the
# branch with scripts/land.sh, tag the landed merge and push the tag to Forgejo, whose CI then
# runs its light checks and, when green, sends `main` (and a release tag) on to GitHub (BUILD-016). The tag's message holds
# the full check of the code, without which nothing is tagged (tested-here.sh, FORGE-042, ADR-0094).
# Sourced, not run. Environment, for scripts/test-release.sh: RELEASE_REMOTE (default origin),
# RELEASE_GH (the GitHub CLI, default gh), RELEASE_REPO (default rabalyn/shale), RELEASE_DATE
# (the date of a changelog section, default today); LAND_* is passed on to land.sh. A release also
# runs scripts/bench-release.sh (BUILD-034): BENCH_SKIP=yes leaves it out, BENCH_ALLOW=yes lets a
# performance regression pass (make-release.sh --skip-bench, --allow-perf-regression).
# coverage_record_check (DEV-128, #979) asks scripts/coverage-check.sh (in this folder) for a passed check of the code of origin/main.
# SHALE_PREV_PUBLISHED, when set (also empty), is used instead of asking gh for the last published
# release (published_release below).

REMOTE=${RELEASE_REMOTE:-origin}
GH=${RELEASE_GH:-gh}
GH_REPO=${RELEASE_REPO:-rabalyn/shale}
LIB_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

# take_land_lock: the lock of scripts/land.sh (<git dir>/land/lock), held until this script ends
# (the file descriptor closes with it), so no other landing slips in between the cut of the
# release branch and the tag (#348). A second landing or release waits, as land.sh does.
take_land_lock() {
  local common
  common=$(git rev-parse --path-format=absolute --git-common-dir)
  mkdir -p "$common/land"
  exec 8>"$common/land/lock"
  if ! flock -n 8; then
    echo "Another landing is running; waiting for it…"
    flock 8
  fi
}

# the worktree and branch of a run that has not landed yet, removed when the run stops
CLEAN_WT=""
CLEAN_BRANCH=""
cleanup() {
  if [ -n "$CLEAN_WT" ] && [ -e "$CLEAN_WT" ]; then git worktree remove --force "$CLEAN_WT" >/dev/null 2>&1 || rm -rf "$CLEAN_WT"; fi
  git worktree prune
  [ -z "$CLEAN_BRANCH" ] || git branch -q -D "$CLEAN_BRANCH" 2>/dev/null || true
  CLEAN_WT=""
  CLEAN_BRANCH=""
}

die() {
  echo "$(basename "$0"): $*" >&2
  cleanup
  exit 1
}

SEMVER='^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-[0-9A-Za-z.-]+)?$'
is_semver() { [[ $1 =~ $SEMVER ]]; }
is_pre() { [[ $1 == *-* ]]; }
core() { echo "${1%%-*}"; }

# bump <patch|minor|major> <x.y.z>
bump() {
  local level=$1 major minor patch
  IFS=. read -r major minor patch <<< "$(core "$2")"
  case $level in
    patch) echo "$major.$minor.$((patch + 1))" ;;
    minor) echo "$major.$((minor + 1)).0" ;;
    major) echo "$((major + 1)).0.0" ;;
  esac
}

# the version in Cargo.toml of a commit
version_at() {
  git show "$1:Cargo.toml" | sed -n 's/^version = "\(.*\)"/\1/p' | head -1
}

# the highest release tag (no pre-release part), without the v; empty when there is none
last_release() {
  git tag --list 'v*' | sed 's/^v//' | grep -E '^[0-9]+\.[0-9]+\.[0-9]+$' | sort -t. -k1,1n -k2,2n -k3,3n | tail -n 1 || true
}

# set_version <folder> <version>: the one version of Shale and of every first-class add-on (FORGE-038, #1270): the first
# `version = "..."` line of the root Cargo.toml (`[workspace.package]`; a plain `[package]` version in older layouts), the
# `version` of every crates/*/manifest.toml, and the entries of Cargo.lock of the package `shale` and of every `shale-*` crate
# (the add-ons and the protocol crate, which say `version.workspace = true`). The internal crates (serde_yaml, test-dir) keep theirs.
set_version() {
  local dir=$1 v=$2 m
  sed -i "0,/^version = \".*\"/s//version = \"$v\"/" "$dir/Cargo.toml"
  for m in "$dir"/crates/*/manifest.toml; do
    [ -f "$m" ] || continue
    sed -i "0,/^version = \".*\"/s//version = \"$v\"/" "$m"
  done
  awk -v v="$v" '
    /^\[\[package\]\]/ { on = 0 }
    /^name = "shale(-[^"]*)?"$/ { on = 1; print; next }
    on && /^version = / { print "version = \"" v "\""; on = 0; next }
    { print }
  ' "$dir/Cargo.lock" > "$dir/Cargo.lock.new"
  mv "$dir/Cargo.lock.new" "$dir/Cargo.lock"
}

# PREV_PUBLISHED: the last release with a published GitHub release page; published_release sets it
# and only the two release checks get it, as SHALE_PREV_PUBLISHED (never exported to land.sh and
# the tests it runs, #406). Without a lookup it is what the person's environment says.
PREV_PUBLISHED=${SHALE_PREV_PUBLISHED-}

# published_release: sets PREV_PUBLISHED, the last release with a published GitHub release
# page (empty when there is none yet), which .github/check-release.sh and .github/release-notes.sh
# read (BUILD-013): GitHub publishes the notes of every version since it, so the local check must
# look at the same text. A value already set in the environment is used as it is (the tests); a
# gh that cannot answer stops the script: a guess could pass a check that GitHub then fails.
published_release() {
  [ -z "${SHALE_PREV_PUBLISHED+x}" ] || return 0 # PREV_PUBLISHED has that value already
  local tag
  tag=$("$GH" release view -R "$GH_REPO" --json tagName -q .tagName) \
    || die "gh could not tell the last published release of $GH_REPO (needed for the release check, BUILD-013); set SHALE_PREV_PUBLISHED=<tag> to name it"
  PREV_PUBLISHED=$tag
}

# main_check_linux: reads the jobs of one main-check run (status, conclusion, name; tab-separated) and prints
# `<verdict>\t<the Linux jobs that are not green>\t<the other red jobs>` (`-` for an empty list). Linux x86_64 are
# the jobs of the called workflow `linux` (`linux / archive`, `linux / run (N)`), never `linux-arm64`.
# Verdicts: green, red, pending (not finished, its test parts not all listed yet), skipped (every one), none.
main_check_linux() {
  awk -F '\t' '
    function add(list, name) { return list == "" ? name : list ", " name }
    $3 == "linux" || index($3, "linux / ") == 1 {
      n++
      if (index($3, "linux / run") == 1) parts++
      if ($1 != "completed") { open++; next }
      if ($2 == "success") ok++
      else if ($2 == "skipped") skipped++
      else if ($2 == "cancelled") { cancelled++; bad = add(bad, $3) }
      else { failed++; bad = add(bad, $3) }
      next
    }
    $2 == "failure" || $2 == "cancelled" || $2 == "timed_out" || $2 == "startup_failure" { other = add(other, $3) }
    END {
      if (failed) v = "red"
      else if (cancelled) v = "cancelled"
      else if (open) v = "pending"
      else if (!n) v = "none"
      else if (skipped == n) v = "skipped"
      else if (ok == n) v = "green"
      else v = "red"
      print v "\t" (bad == "" ? "-" : bad) "\t" (other == "" ? "-" : other) "\t" parts + 0
    }'
}

# github_main_check <dry-run: yes|no>: GitHub's workflow main-check.yml (BUILD-039, ADR-0025) tests `main`
# for every green check tag. Only Linux x86_64 is released (ADR-0095), so a release is stopped by the jobs
# of `linux` in its latest run alone: a red or unfinished one stops it, and so does a finished run that has
# none or ran none (a release commit skips them). A red macOS, Windows or Linux arm64 job prints a note
# and stops nothing. A cancelled or skipped run that has no finished Linux result was replaced by a newer
# push and does not count. No run at all passes with a note (a repository that never had one). A gh that
# cannot answer stops it as well; --ignore-github-check (RELEASE_IGNORE_GH_CHECK=yes) skips the whole
# check. A dry run only says what it would do.
github_main_check() {
  local dry=$1 out jobs id status conclusion sha url verdict bad other parts msg="" seen=no
  if [ "${RELEASE_IGNORE_GH_CHECK:-no}" = yes ]; then
    echo "note: --ignore-github-check: the main-check run on GitHub is not looked at"
    return 0
  fi
  if ! out=$("$GH" run list -R "$GH_REPO" --workflow main-check.yml --branch main --limit 10 \
    --json databaseId,status,conclusion,headSha,url \
    -q '.[] | [.databaseId, .status, (if (.conclusion // "") == "" then "-" else .conclusion end), .headSha, .url] | @tsv'); then
    msg="gh could not list the main-check runs of $GH_REPO (needed to see whether the Linux tests pass on GitHub's main, BUILD-039); fix gh or say --ignore-github-check"
  else
    # the latest run that was not replaced by a newer one decides
    while IFS=$'\t' read -r id status conclusion sha url; do
      [ -n "$id" ] || continue
      [ "$conclusion" != skipped ] || continue
      if ! jobs=$("$GH" run view "$id" -R "$GH_REPO" --json jobs \
        -q '.jobs[] | [.status, (if (.conclusion // "") == "" then "-" else .conclusion end), .name] | @tsv'); then
        msg="gh could not list the jobs of the main-check run $url; fix gh or say --ignore-github-check"
        break
      fi
      IFS=$'\t' read -r verdict bad other parts < <(printf '%s\n' "$jobs" | main_check_linux)
      # a cancelled run without a finished Linux result tells nothing
      if [ "$conclusion" = cancelled ]; then
        case $verdict in green | red) ;; *) continue ;; esac
      fi
      seen=yes
      # in a run that goes on, the test parts are listed only after the tests are compiled
      if [ "$status" != completed ] && [ "$verdict" = green ] && [ "$parts" = 0 ]; then verdict=pending; fi
      [ "$other" = - ] || echo "note: red on GitHub's main (${sha:0:7}), which does not stop a release (ADR-0095): $other: $url"
      case $verdict in
        green)
          echo "GitHub's main-check is green for ${sha:0:7} (Linux x86_64)"
          return 0 ;;
        red | cancelled) msg="the latest main-check run of GitHub's main (${sha:0:7}) is failure for Linux x86_64 ($bad): $url; fix it first (a branch, landed, a new check tag), or say --ignore-github-check" ;;
        *)
          if [ "$status" != completed ]; then
            msg="the Linux x86_64 tests of GitHub's main (${sha:0:7}) are still $status: $url; wait for them, or say --ignore-github-check"
          else
            msg="the latest main-check run of GitHub's main (${sha:0:7}) ran no Linux x86_64 test (a release commit skips them): $url; make a check tag, or say --ignore-github-check"
          fi ;;
      esac
      break
    done <<< "$out"
    if [ -z "$msg" ] && [ "$seen" = no ]; then
      echo "note: GitHub has no main-check run yet"
      return 0
    fi
  fi
  if [ "$dry" = yes ]; then
    echo "(--dry-run) a release would stop here: $msg"
    return 0
  fi
  die "$msg"
}

# github_code_scanning <dry-run: yes|no>: GitHub's code scanning (CodeQL, BUILD-058, FORGE-036) must have
# no open alert of severity high or critical on `main`, and its newest Rust analysis (the slowest one) must be of
# the commit that GitHub's `main` is at (an older analysis has not seen the latest changes, or is
# still running). Alerts are private: only the count and the address of the page are printed, never
# a finding. All pages of the alerts are read. No analysis at all passes with a note. A gh that cannot
# answer stops it as well (code scanning switched off or no access included); --ignore-code-scanning
# (RELEASE_IGNORE_CODE_SCANNING=yes) skips the whole check. A dry run only says what it would do.
github_code_scanning() {
  local dry=$1 alerts analysed head n msg="" page="https://github.com/$GH_REPO/security/code-scanning"
  if [ "${RELEASE_IGNORE_CODE_SCANNING:-no}" = yes ]; then
    echo "note: --ignore-code-scanning: the code scanning alerts on GitHub are not looked at"
    return 0
  fi
  if ! alerts=$("$GH" api --paginate "repos/$GH_REPO/code-scanning/alerts?state=open&ref=refs/heads/main&per_page=100" \
    -q '.[] | select(.rule.security_severity_level == "high" or .rule.security_severity_level == "critical") | .number') \
    || ! analysed=$("$GH" api "repos/$GH_REPO/code-scanning/analyses?ref=refs/heads/main&tool_name=CodeQL&per_page=100" -q 'map(select(.category == "/language:rust"))[0].commit_sha // empty') \
    || ! head=$("$GH" api "repos/$GH_REPO/commits/main" -q .sha); then
    msg="gh could not read the code scanning of $GH_REPO (needed to see whether a high or critical alert is open on GitHub's main, FORGE-036); fix gh or say --ignore-code-scanning"
  else
    n=$(printf '%s\n' "$alerts" | awk 'NF { n++ } END { print n + 0 }')
    if [ "$n" -gt 0 ]; then
      msg="$n code scanning alert(s) of severity high or critical are open on GitHub's main: $page; fix them or dismiss them there, or say --ignore-code-scanning"
    elif [ -n "$analysed" ] && [ "$analysed" != "$head" ]; then
      msg="the newest CodeQL analysis of the Rust code of GitHub's main is of ${analysed:0:7}, but main is at ${head:0:7}: it is still running or has not run, so alerts of the latest changes are unknown; wait for it ($page), or say --ignore-code-scanning"
    elif [ -z "$analysed" ]; then
      echo "note: GitHub has no CodeQL analysis of main yet"
      return 0
    else
      echo "GitHub's code scanning has no open high or critical alert on main (${head:0:7})"
      return 0
    fi
  fi
  if [ "$dry" = yes ]; then
    echo "(--dry-run) a release would stop here: $msg"
    return 0
  fi
  die "$msg"
}

# hayro_watch_note: a reminder, never a check (BUILD-071, #1278). hayro publishes its hangs and crashes as ordinary issues, not as
# advisories, so `cargo audit` does not see them; a release asks for a look at the issues closed upstream since the vendored version
# and at the three open ones Shale waits for. Printed only, because the look needs the network and a person's judgement.
hayro_watch_note() {
  local v
  v=$(git show "refs/remotes/$REMOTE/main:Cargo.toml" 2>/dev/null | sed -n 's|^hayro = { path = "vendor/hayro-\([0-9][0-9.]*\)".*|\1|p' | head -n 1) || true
  [ -n "$v" ] || return 0
  echo "note: hayro $v is vendored (BUILD-071): read the issues LaurenzV/hayro closed since its release and the open ones #1052, #1588, #1865:"
  echo "  gh api 'repos/LaurenzV/hayro/issues?state=closed&since=<date of hayro $v>&per_page=100' -q '.[] | \"#\\(.number) \\(.title)\"'"
  echo "  gh issue view 1052 -R LaurenzV/hayro; and 1588, 1865; a Shale patch of vendor/PATCHES.md is dropped when its fix is released"
}

# release_issue <x.y.z>: the number of the open issue "Release x.y.z", made when there is none
release_issue() {
  local title="Release $1" n url
  n=$("$GH" issue list -R "$GH_REPO" --state open --search "\"$title\" in:title" --json number,title \
    -q ".[] | select(.title == \"$title\") | .number" | head -n 1) || die "gh could not list the issues"
  if [ -n "$n" ]; then
    echo "$n"
    return
  fi
  url=$("$GH" issue create -R "$GH_REPO" --title "$title" \
    --body "Check tags (\`scripts/make-tag.sh\`, FORGE-013) and the release (\`scripts/make-release.sh\`, FORGE-014) of $1 refer to this issue (ADR-0018). Close it when the release page is up.") \
    || die "gh could not create the issue \"$title\""
  echo "${url##*/}"
}

NEEDS_UPDATE="the changelog needs an update first: add entries to docs/changelog-pending/ (or to [Unreleased] in CHANGELOG.md) and land them"

# merge_changelog <folder> <version|""> <date>: [Unreleased] and docs/changelog-pending/*.md are
# merged by heading; with a version they become its section under a new empty [Unreleased]
# (a release, FORGE-014), without one they stay [Unreleased] (a check tag, FORGE-013). The
# pending files are removed with git rm.
merge_changelog() {
  local dir=$1 v=$2 date=$3 work cat f out
  local order=(Added Changed Deprecated Removed Fixed Security)
  work=$(mktemp -d)
  # the body of [Unreleased], then each pending file, cut into one file per heading
  awk '/^## \[/ { if (on) exit; if ($0 == "## [Unreleased]") { on = 1; next } } /^\[[^]]+\]: / { if (on) exit } on { print }' \
    "$dir/CHANGELOG.md" > "$work/0-unreleased"
  local sources=("$work/0-unreleased")
  if [ -d "$dir/docs/changelog-pending" ]; then
    while IFS= read -r f; do sources+=("$f"); done \
      < <(find "$dir/docs/changelog-pending" -maxdepth 1 -name '*.md' | sort -V)
  fi
  for f in "${sources[@]}"; do
    awk -v w="$work" -v src="${f#"$dir"/}" '
      function flush() { if (cat != "") { while (n > 0 && buf[n] ~ /^[[:space:]]*$/) n--; for (i = 1; i <= n; i++) print buf[i] >> (w "/cat-" cat); close(w "/cat-" cat) } n = 0 }
      /^### / { flush(); cat = substr($0, 5); gsub(/[^A-Za-z0-9 _-]/, "", cat); if (!(cat in seen)) { seen[cat] = 1; print cat >> (w "/order") } next }
      /^[[:space:]]*$/ && n == 0 { next }
      cat == "" { if (src ~ /0-unreleased$/) src = "the [Unreleased] section"; print "a changelog line outside a ### heading in " src ": " $0 > "/dev/stderr"; bad = 1; exit 1 }
      { buf[++n] = $0 }
      END { if (!bad) flush() }
    ' "$f" || { rm -rf "$work"; die "fix the changelog entry above; nothing was landed or tagged"; }
  done
  [ -s "$work/order" ] || { rm -rf "$work"; die "$NEEDS_UPDATE ([Unreleased] and docs/changelog-pending/ are empty)"; }
  local all=("${order[@]}")
  while IFS= read -r cat; do
    case " ${order[*]} " in *" $cat "*) ;; *) all+=("$cat") ;; esac
  done < <(awk '!s[$0]++' "$work/order")
  out="$work/section"
  if [ -n "$v" ]; then
    printf '## [Unreleased]\n\n## [%s] - %s\n' "$v" "$date" > "$out"
  else
    printf '## [Unreleased]\n' > "$out"
  fi
  for cat in "${all[@]}"; do
    [ -s "$work/cat-$cat" ] || continue
    printf '\n### %s\n\n' "$cat" >> "$out"
    cat "$work/cat-$cat" >> "$out"
  done
  printf '\n' >> "$out"
  # the new file: what is before [Unreleased], the new section, the older sections and the links
  awk -v sec="$out" -v v="$v" '
    $0 == "## [Unreleased]" { while ((getline l < sec) > 0) print l; skip = 1; next }
    skip && /^## \[/ { skip = 0 }
    skip && /^\[[^]]+\]: / { skip = 0 }
    skip { next }
    v != "" && /^\[Unreleased\]: .*\/compare\/.*\.\.\.HEAD$/ {
      base = $0; sub(/^\[Unreleased\]: /, "", base); sub(/\/compare\/.*/, "", base)
      prev = $0; sub(/.*\/compare\//, "", prev); sub(/\.\.\.HEAD$/, "", prev)
      print "[Unreleased]: " base "/compare/v" v "...HEAD"
      print "[" v "]: " base "/compare/" prev "...v" v
      next
    }
    { print }
  ' "$dir/CHANGELOG.md" > "$dir/CHANGELOG.md.new"
  mv "$dir/CHANGELOG.md.new" "$dir/CHANGELOG.md"
  if [ -d "$dir/docs/changelog-pending" ] && [ -n "$(find "$dir/docs/changelog-pending" -maxdepth 1 -name '*.md' -print -quit)" ]; then
    git -C "$dir" rm -q -- 'docs/changelog-pending/*.md'
  fi
  rm -rf "$work"
}

# has_entries <commit>: [Unreleased] of CHANGELOG.md or a file of docs/changelog-pending/ has a line
has_entries() {
  [ -n "$(git ls-tree --name-only "$1" docs/changelog-pending/ | grep '\.md$' || true)" ] && return 0
  # awk reads all of it (a flag, no exit): an early exit kills `git show` with SIGPIPE under pipefail (#466)
  git show "$1:CHANGELOG.md" 2>/dev/null | awk '
    done { next }
    /^## \[/ { if (on) { done = 1; next } if ($0 == "## [Unreleased]") { on = 1; next } }
    /^\[[^]]+\]: / { if (on) { done = 1; next } }
    on && /[^[:space:]]/ && !/^### / { found = 1 }
    END { exit !found }'
}

# size_report <worktree> <version> <date>
# The binary size report of BUILD-045 in the release worktree, before the version commit, so that
# docs/size-report.md and its charts are part of it. SHALE_SIZE_REPORT_CMD (run by `sh -c` in the
# worktree, with SHALE_VERSION and SHALE_DATE set) replaces scripts/size-report.sh; the build goes
# to SIZE_REPORT_TARGET_DIR (default: <git dir>/release/size-target, kept between runs, warm).
size_report() {
  local wt=$1 v=$2 date=$3 common
  echo "size report (BUILD-045) for $v"
  if [ -n "${SHALE_SIZE_REPORT_CMD:-}" ]; then
    (cd "$wt" && SHALE_VERSION=$v SHALE_DATE=$date sh -c "$SHALE_SIZE_REPORT_CMD") || die "the size report failed (see above); nothing was landed or tagged"
  else
    common=$(git rev-parse --path-format=absolute --git-common-dir)
    CARGO_TARGET_DIR=${SIZE_REPORT_TARGET_DIR:-$common/release/size-target} bash "$LIB_DIR/size-report.sh" --root "$wt" --date "$date" "$v" \
      || die "the size report failed (see above); nothing was landed or tagged"
  fi
}

# released_ids_note <commit> (--dry-run, SHAPE-004): how many shape ids a release would add to the list, or why it would stop
released_ids_note() {
  local out
  if out=$(bash "$LIB_DIR/released-shape-ids.sh" added "$1" 2>&1); then
    echo "(--dry-run) $out"
  else
    echo "(--dry-run) the release would stop here: $out"
  fi
}

# tag_and_push <kind: check|release> <version> <issue|""> <dry-run: yes|no>
# The whole run of FORGE-013 / FORGE-014 once the version is known.
# extension_version_check <commit>: the web clipper extension (extension/) has a higher manifest version than in the last
# release when it changed since then (BUILD-049, #620): a store takes an upload only under a new version, and a release
# carries the packages of the extension. Nothing to check without an earlier release or an extension in it.
extension_version_check() {
  local main=$1 last old new
  last=$(last_release)
  [ -n "$last" ] || return 0
  git cat-file -e "refs/tags/v$last:extension/manifest.json" 2>/dev/null || return 0
  git cat-file -e "$main:extension/manifest.json" 2>/dev/null || return 0
  git diff --quiet "refs/tags/v$last" "$main" -- extension && return 0
  old=$(git show "refs/tags/v$last:extension/manifest.json" | sed -n 's/^  "version": "\(.*\)",$/\1/p' | head -1)
  new=$(git show "$main:extension/manifest.json" | sed -n 's/^  "version": "\(.*\)",$/\1/p' | head -1)
  [ "$old" != "$new" ] && [ "$(printf '%s\n%s\n' "$old" "$new" | sort -V | tail -n 1)" = "$new" ] && return 0
  die "the extension changed since v$last but its version in extension/manifest.json is $new (v$last had $old): raise it, a store takes an upload only with a higher version"
}

# coverage_record_check <kind> <commit> <dry-run: yes|no> (DEV-128, #979): the total line coverage may not be more than
# 0.5 points below the baseline, and no CI job of a tag measures it (ADR-0094). So no tag is made, and nothing changed, unless
# scripts/coverage-check.sh holds a passed check for the code of the commit (a land.sh that measured made it; the hash of the code ignores the
# version, the changelog and documents, so the version bump of this very run keeps it valid). A dry run only says it.
coverage_record_check() {
  local out
  if out=$(bash "$LIB_DIR/coverage-check.sh" passed "$2" 2>&1); then
    echo "$out"
    return 0
  fi
  if [ "$3" = yes ]; then
    echo "(--dry-run) the $1 would stop here: $out"
    return 0
  fi
  die "$out; nothing was changed or tagged"
}

# tested_record_check <kind> <commit> <dry-run: yes|no> (FORGE-042): no tag without a full check on this computer of what the tag
# will hold; scripts/tested-here.sh writes the proof into the tag. A dry run only says it.
tested_record_check() {
  local out
  if out=$(bash "$LIB_DIR/tested-here.sh" message "$2" 2>&1); then
    echo "full check: $(sed -n 's/^Tested-Commit: //p' <<< "$out")"
    return 0
  fi
  if [ "$3" = yes ]; then
    echo "(--dry-run) the $1 would stop here: $out"
    return 0
  fi
  die "$out; nothing was changed or tagged"
}

tag_and_push() {
  local kind=$1 v=$2 issue=$3 dry=$4 tag="v$2" common wt branch base bump_commit merge tip msg note bench_rc
  is_semver "$v" || die "$v is not a semver version (x.y.z or x.y.z-rc.n)"
  if [ "$kind" = check ]; then
    is_pre "$v" || die "a check tag is a pre-release (x.y.z-rc.n); a release is scripts/make-release.sh"
  else
    is_pre "$v" && die "a release has no pre-release part; a check tag is scripts/make-tag.sh"
  fi
  git rev-parse -q --verify "refs/tags/$tag" >/dev/null && die "the tag $tag exists already (a pushed tag is never moved: take the next version)"
  [ -z "$(git ls-remote --tags "$REMOTE" "refs/tags/$tag")" ] || die "the tag $tag exists on $REMOTE already"
  local main prev
  main=$(git rev-parse "refs/remotes/$REMOTE/main")
  coverage_record_check "$kind" "$main" "$dry"
  tested_record_check "$kind" "$main" "$dry"
  if [ "$(version_at "$main")" = "$v" ]; then
    # the bump of an earlier run landed but was not tagged (its check failed, #348): tag it now
    echo "$kind tag: $tag (the version $v is on $REMOTE/main already, an earlier run landed it without a tag; this run checks and tags $(git rev-parse --short "$main"))"
    if [ "$dry" = yes ]; then
      echo "(--dry-run: nothing was changed)"
      return 0
    fi
    [ -n "$issue" ] || issue=$(release_issue "$(core "$v")")
    [[ $issue =~ ^[0-9]+$ ]] || die "the release issue \"$issue\" is not a number"
    finish_tag "$kind" "$v" "$issue" "$main"
    return 0
  fi
  if [ "$kind" = check ]; then
    # a check tag needs a changelog change since the previous tag
    prev=$(git describe --tags --abbrev=0 --match 'v[0-9]*' "$main" 2>/dev/null || true)
    if [ -n "$prev" ] && git diff --quiet "$prev" "$main" -- CHANGELOG.md docs/changelog-pending; then
      die "$NEEDS_UPDATE (nothing changed in them since $prev)"
    fi
  fi
  has_entries "$main" || die "$NEEDS_UPDATE ([Unreleased] and docs/changelog-pending/ are empty)"
  if [ "$kind" = release ]; then extension_version_check "$main"; fi
  echo "$kind tag: $tag"
  if [ "$dry" = yes ]; then
    [ "$kind" != release ] || released_ids_note "$main"
    echo "(--dry-run: nothing was changed)"
    return 0
  fi

  [ -n "$issue" ] || issue=$(release_issue "$(core "$v")")
  [[ $issue =~ ^[0-9]+$ ]] || die "the release issue \"$issue\" is not a number"
  echo "release issue: #$issue"

  common=$(git rev-parse --path-format=absolute --git-common-dir)
  wt="$common/release/worktree"
  branch="release/$tag"
  base=$(git rev-parse "refs/remotes/$REMOTE/main")
  git rev-parse -q --verify "refs/heads/$branch" >/dev/null && die "the branch $branch exists (an earlier run that did not land?); delete it or land it first"
  mkdir -p "$common/release"
  if [ -e "$wt" ]; then git worktree remove --force "$wt" >/dev/null 2>&1 || rm -rf "$wt"; fi
  git worktree prune
  git worktree add -q -b "$branch" "$wt" "$base"
  CLEAN_WT=$wt
  CLEAN_BRANCH=$branch
  set_version "$wt" "$v"
  if [ "$kind" = release ]; then
    merge_changelog "$wt" "$v" "${RELEASE_DATE:-$(date +%F)}"
    # the ids of the shipped shapes stay for good (SHAPE-004): in the release commit, so the landing's tests check them
    (cd "$wt" && bash "$LIB_DIR/released-shape-ids.sh" write "$v") || die "the released shape ids could not be written (see above); nothing was landed or tagged"
    # the performance of the release: stored, compared with the last release, and in the release commit (BUILD-034)
    if [ "${BENCH_SKIP:-no}" != yes ]; then
      # a flagged time regression is measured again by the step (#408); its numbers go into the release issue
      # whatever they say, also when the step stops the release
      note="$common/release/bench-recheck.md"
      rm -f "$note"
      bench_rc=0
      bash "$LIB_DIR/bench-release.sh" "$wt" "$v" --note "$note" ${BENCH_ALLOW:+--allow-perf-regression} || bench_rc=$?
      if [ -s "$note" ]; then
        { printf '### Performance check of %s: flagged scenarios measured again\n\n' "$v"; cat "$note"; } > "$note.body"
        "$GH" issue comment "$issue" -R "$GH_REPO" --body-file "$note.body" >/dev/null \
          || echo "note: gh could not comment the performance numbers on #$issue"
      fi
      case $bench_rc in
        0) ;;
        1) die "performance regression (see above); nothing was landed or tagged" ;;
        *) die "the performance step failed (see above); nothing was landed or tagged" ;;
      esac
    else
      echo "note: --skip-bench: the performance of $v is not measured"
    fi
    msg="Release $v (Refs #$issue)"
  else
    merge_changelog "$wt" "" ""
    msg="Version $v (check tag, Refs #$issue)"
  fi
  # the size of the binary at this version: in the version commit (BUILD-045)
  size_report "$wt" "$v" "${RELEASE_DATE:-$(date +%F)}"
  git -C "$wt" add -A
  git -C "$wt" commit -q -m "$msg" -m "Made by scripts/make-$([ "$kind" = check ] && echo tag || echo release).sh (FORGE-01$([ "$kind" = check ] && echo 3 || echo 4), ADR-0018)."
  # BUILD-013 before anything is landed: the same check Forgejo and GitHub run on the tag
  [ "$kind" = check ] || published_release
  (cd "$wt" && SHALE_PREV_PUBLISHED="$PREV_PUBLISHED" sh .github/check-release.sh "$v") || die "the release check failed; nothing was landed or tagged"
  bump_commit=$(git -C "$wt" rev-parse HEAD)
  git worktree remove --force "$wt"
  CLEAN_WT=""

  # the lock is ours (take_land_lock): land.sh must not wait for it, but only when we are its parent
  if ! SHALE_LAND_LOCK_HELD=$$ bash "$LIB_DIR/land.sh" --release "$branch"; then
    die "landing the version bump failed, so main itself does not pass the checks (or it moved meanwhile); nothing was tagged. Fix main (a branch, landed) and run this again."
  fi

  git fetch -q "$REMOTE"
  merge=$(git log --merges --format='%H %P' "$base..refs/remotes/$REMOTE/main" | awk -v c="$bump_commit" '$3 == c && !n++ { print $1 }')
  [ -n "$merge" ] || die "the landed merge of $branch is not on $REMOTE/main"
  # land.sh commits the lines-of-code report on top of the merge (DEV-045): the tag goes on that
  # commit, the tip of what was landed, which also names the merge it counted
  # the whole list first (#1837): `| head` kills git on a long one, and pipefail then ends the script before the tag
  tip=$(git rev-list --first-parent --reverse "$merge..refs/remotes/$REMOTE/main")
  tip=${tip%%$'\n'*}
  if [ -n "$tip" ] && [ "$(git rev-parse "$tip^")" = "$merge" ] && [[ $(git log -1 --format=%s "$tip") == "no-issue: lines-of-code report for "*" (DEV-045)" ]]; then
    merge=$tip
  fi
  finish_tag "$kind" "$v" "$issue" "$merge"
}

# finish_tag <kind> <version> <issue> <commit>: checks the commit that is on `origin/main` as the
# CI will (BUILD-013, in a worktree of it), and only then tags it and pushes the tag (#348). A
# release also needs docs/changelog-pending/ empty in it. When something is missing nothing is
# tagged and the way out is printed: the version is on main already, so the entry is added in a
# branch, landed, and the script run again for the same version (it then tags `origin/main`).
finish_tag() {
  local kind=$1 v=$2 issue=$3 merge=$4 tag="v$2" common chk landed out pending="" problems=""
  landed=$(version_at "$merge")
  [ "$landed" = "$v" ] || die "$merge has version $landed, not $v; nothing was tagged"
  common=$(git rev-parse --path-format=absolute --git-common-dir)
  chk="$common/release/check"
  mkdir -p "$common/release"
  if [ -e "$chk" ]; then git worktree remove --force "$chk" >/dev/null 2>&1 || rm -rf "$chk"; fi
  git worktree prune
  git worktree add -q --detach "$chk" "$merge"
  CLEAN_WT=$chk
  [ "$kind" = check ] || published_release
  out=$(cd "$chk" && SHALE_PREV_PUBLISHED="$PREV_PUBLISHED" sh .github/check-release.sh "$v" 2>&1) || problems=$out
  if [ "$kind" = release ]; then
    pending=$(git ls-tree --name-only "$merge" docs/changelog-pending/ | command grep '\.md$' || true)
    [ -z "$pending" ] || problems="$problems
docs/changelog-pending/ still has files in the landed commit (landed while this ran?): $(tr '\n' ' ' <<< "$pending")"
  fi
  if [ -n "$problems" ]; then
    echo "$problems" >&2
    echo >&2
    echo "$(basename "$0"): $tag was NOT tagged: the landed commit $(git rev-parse --short "$merge") on $REMOTE/main does not pass the release check (BUILD-013)." >&2
    echo "The version $v is on $REMOTE/main now. To recover, in a branch from $REMOTE/main add what is missing to the section of $v in CHANGELOG.md" >&2
    echo "(and git rm what is left in docs/changelog-pending/), land it with scripts/land.sh, then run $(basename "$0") $v again: it tags $REMOTE/main." >&2
    cleanup
    exit 1
  fi
  git worktree remove --force "$chk"
  CLEAN_WT=""
  local proof subject="Shale $v"
  [ "$kind" = release ] || subject="Shale $v (check tag, FORGE-013)"
  proof=$(bash "$LIB_DIR/tested-here.sh" message "$merge") || die "$tag was not tagged (FORGE-042, see above)"
  git tag -a "$tag" -m "$subject" -m "$proof" "$merge"
  git push -q "$REMOTE" "refs/tags/$tag"
  cleanup
  echo "tagged $(git rev-parse --short "$merge") as $tag and pushed the tag to $REMOTE"
  "$GH" issue comment "$issue" -R "$GH_REPO" --body "Tagged \`$tag\` on \`$(git rev-parse --short "$merge")\` (scripts/make-$([ "$kind" = check ] && echo tag || echo release).sh); Forgejo CI checks it now." >/dev/null \
    || echo "note: gh could not comment on #$issue"
  echo
  echo "Forgejo CI runs for $tag now: fj --host git.home.rabalyn.de actions tasks"
  if [ "$kind" = release ]; then
    echo "When it is green, its mirror job pushes main and $tag to GitHub, which publishes the release."
    echo "When the release page is up: $GH issue close $issue -R $GH_REPO -c \"Released $tag\""
  else
    echo "When it is green, its mirror job pushes main to GitHub; the tag stays on Forgejo."
  fi
  echo "A red run: fix it in a branch, land it and make the next tag (a pushed tag is never moved)."
}

# preflight: the folder this runs in has no uncommitted changes (they would not be in the tag)
preflight() {
  [ -z "$(git status --porcelain --untracked-files=no)" ] || die "this checkout has uncommitted changes: commit and land them first, or run from a clean checkout"
  git fetch -q --tags "$REMOTE"
}
