#!/usr/bin/env bash
# A cargo runner for the step `cargo test --release` of scripts/land.sh (spec FORGE-011, #1908, #1911). cargo starts it as
# `release-test-parts.sh <program> [args]` for every test program (and every doctest) of the run.
#
# `shale`'s test program (CARGO_PKG_NAME `shale`, file `shale-<16 hex digits>`, only `--quiet` as args) is not started once with
# all its tests but in SHALE_RELEASE_TEST_PARTS (default 6) parts one after another: as threads of one process 16,500 tests grow
# it to gigabytes and every fork gets slow. The names come from the program's own `--list`, so a new test can never be forgotten.
# Every other program is started as it is; a doctest (`rust_out`) goes through unnoted.
#
# What the runner writes into the file named by SHALE_PARTS_REPORT (land.sh reads it, step `every release test ran (#1908)`):
#   start <program>                          when a program starts
#   end <status> <named|unnamed> <program>   when it ended: `named` = it has a result line of its own and every failure has a name
#   parts ok <n> | parts incomplete: <why>   the verdict on `shale`'s parts (the last such line counts)
#
# From land.sh: SHALE_PARTS_RUNNER_VAR (the name of the CARGO_TARGET_<triple>_RUNNER variable), SHALE_PARTS_RUNNER (what that
# variable held before, unset when it was not set: a runner of the person, e.g. a memory cap, which starts every program here),
# SHALE_PARTS_ROOT (cargo's folder, for a relative runner). The program gets the environment as it was before.
# SHALE_RELEASE_TEST_PARTS sets the number of parts, SHALE_RELEASE_TEST_ARG_LIMIT the most bytes of names of one part.
set -u

# our own settings first; the names start with rtp_ so that no inherited variable is overwritten
rtp_var=${SHALE_PARTS_RUNNER_VAR:-}
rtp_old=${SHALE_PARTS_RUNNER-}
rtp_had=${SHALE_PARTS_RUNNER+yes}
rtp_report=${SHALE_PARTS_REPORT:-}
rtp_root=${SHALE_PARTS_ROOT:-$PWD}
if [ -n "$rtp_var" ]; then
  if [ -n "$rtp_had" ]; then export "$rtp_var=$rtp_old"; else unset "$rtp_var"; fi
fi
unset SHALE_PARTS_RUNNER_VAR SHALE_PARTS_RUNNER SHALE_PARTS_REPORT SHALE_PARTS_ROOT

# the person's runner, split into words as cargo does; a relative program with a folder is relative to cargo's folder
rtp_runner=()
if [ -n "$rtp_old" ]; then
  set -f
  # shellcheck disable=SC2206
  rtp_runner=($rtp_old)
  set +f
  case ${rtp_runner[0]:-} in
    /*) ;;
    */*) rtp_runner[0]=$rtp_root/${rtp_runner[0]} ;;
  esac
fi

[ $# -gt 0 ] || { echo "usage: release-test-parts.sh <program> [args…]" >&2; exit 2; }
rtp_program=$1
rtp_name=${rtp_program##*/}
# a doctest
if [ "$rtp_name" = rust_out ]; then exec ${rtp_runner[@]+"${rtp_runner[@]}"} "$@"; fi

note() { [ -z "$rtp_report" ] || printf '%s\n' "$1" >> "$rtp_report"; }

rtp_tmp=$(mktemp -d "${TMPDIR:-/tmp}/shale-release-parts-XXXXXX") || { echo "release-test-parts: no temp folder" >&2; exit 101; }
trap 'rm -rf "$rtp_tmp"' EXIT
rtp_child=""
rtp_stop=""
rtp_woken=""
# the program reads what cargo gave us (a shell would give a background command /dev/null)
exec 7<&0 || exec 7</dev/null
# a TERM or INT goes on to the running program, and no part is started after it
on_signal() { # exit-status signal
  rtp_woken=yes
  rtp_stop=$1
  [ -z "$rtp_child" ] || kill -"$2" "$rtp_child" 2>/dev/null
}
trap 'on_signal 143 TERM' TERM
trap 'on_signal 130 INT' INT
# a shell starts a background command with INT and QUIT ignored: set them back (as scripts/test-lock.sh does)
rtp_reset=()
! env --default-signal=INT true 2>/dev/null || rtp_reset=(env --default-signal=INT,QUIT --)

# run_kept <file> <command…>: the command's output (stdout and stderr) is shown live and kept in the file
run_kept() {
  local file=$1 rc tee_pid
  shift
  rm -f "$rtp_tmp/pipe"
  mkfifo "$rtp_tmp/pipe" || return 125
  tee "$file" < "$rtp_tmp/pipe" &
  tee_pid=$!
  ${rtp_reset[@]+"${rtp_reset[@]}"} "$@" <&7 7<&- > "$rtp_tmp/pipe" 2>&1 &
  rtp_child=$!
  while :; do
    rtp_woken=""
    wait "$rtp_child"
    rc=$?
    [ -n "$rtp_woken" ] || break
  done
  rtp_child=""
  wait "$tee_pid"
  return "$rc"
}

# the counts of the LAST `test result:` line of the output (a child of a test prints one too, earlier): rtp_p rtp_f rtp_i
result_of() { # file
  local line
  line=$(LC_ALL=C awk '/^test result:/ { l = $0 } END { print l }' "$1")
  [[ $line =~ ^test\ result:\ [A-Za-z]+\.\ ([0-9]+)\ passed\;\ ([0-9]+)\ failed\;\ ([0-9]+)\ ignored ]] || return 1
  rtp_p=${BASH_REMATCH[1]}
  rtp_f=${BASH_REMATCH[2]}
  rtp_i=${BASH_REMATCH[3]}
}
# how many names the last `failures:` list of the output holds (release_failures of land.sh reads the same list)
names_in() { # file
  LC_ALL=C awk '/^failures:[[:space:]]*$/ { n = 0; inl = 1; seen = 0; next }
    inl && /^    [^[:space:]]+[[:space:]]*$/ { n++; seen = 1; next }
    inl && !seen && /^[[:space:]]*$/ { next }
    { inl = 0 }
    END { print n + 0 }' "$1"
}

# whether to split: `shale`'s own test program, started by `cargo test` as it is
rtp_split=no
if [ "${CARGO_PKG_NAME:-}" = shale ] && [[ $rtp_name =~ ^shale-[0-9a-f]{16}$ ]]; then
  rtp_split=yes
  for a in "${@:2}"; do
    case $a in --quiet|-q) ;; *) rtp_split=no ;; esac
  done
fi

note "start $rtp_program"
if [ "$rtp_split" = no ]; then
  run_kept "$rtp_tmp/out" ${rtp_runner[@]+"${rtp_runner[@]}"} "$@"
  rc=$?
  named=unnamed
  if result_of "$rtp_tmp/out"; then
    if [ "$rc" = 0 ]; then
      named=named
    elif [ "$rc" = 101 ] && [ "$rtp_f" -gt 0 ] && [ "$(names_in "$rtp_tmp/out")" = "$rtp_f" ]; then
      named=named
    fi
  fi
  note "end $rc $named $rtp_program"
  if [ -n "$rtp_stop" ] && [ "$rc" = 0 ]; then rc=$rtp_stop; fi
  exit "$rc"
fi

# ends the run of `shale` before or between the parts: red, with the reason in the report
refuse() {
  echo "release-test-parts: $1" >&2
  note "parts incomplete: $1"
  note "end 101 unnamed $rtp_program"
  exit 101
}
note "parts incomplete: the run of the parts did not end"

want=${SHALE_RELEASE_TEST_PARTS-6}
[[ $want =~ ^[0-9]{1,9}$ ]] && [ "$((10#$want))" -ge 1 ] || refuse "SHALE_RELEASE_TEST_PARTS must be a whole number from 1 up, not '$want'"
want=$((10#$want))
limit=${SHALE_RELEASE_TEST_ARG_LIMIT:-}
if [ -z "$limit" ]; then
  arg_max=$(getconf ARG_MAX 2>/dev/null)
  if [[ $arg_max =~ ^[0-9]+$ ]]; then limit=$((arg_max / 4)); else limit=524288; fi
fi
[[ $limit =~ ^[0-9]+$ ]] || refuse "SHALE_RELEASE_TEST_ARG_LIMIT must be a number of bytes, not '$limit'"

${rtp_runner[@]+"${rtp_runner[@]}"} "$rtp_program" --list --format terse > "$rtp_tmp/list"
rc=$?
[ "$rc" = 0 ] || refuse "the list of the tests could not be read: --list ended with exit status $rc"
bad=$(LC_ALL=C awk 'length($0) && !/: test$/ { print; exit }' "$rtp_tmp/list")
[ -z "$bad" ] || refuse "a line of the list is not a test (benchmarks are not counted): $bad"
LC_ALL=C awk 'length($0) { sub(/: test$/, ""); print }' "$rtp_tmp/list" | LC_ALL=C sort > "$rtp_tmp/names"
[ -s "$rtp_tmp/names" ] || refuse "the list of the tests is empty"
twice=$(LC_ALL=C uniq -d "$rtp_tmp/names" | head -n 1)
[ -z "$twice" ] || refuse "a test is listed twice: $twice"
listed=$(($(wc -l < "$rtp_tmp/names")))

# contiguous parts of about equal size; a cut never falls inside a module (the name without its last `::` piece). Prints the
# number of parts, then `<part> <bytes of its names as arguments>` for each
LC_ALL=C awk -v want="$want" -v dir="$rtp_tmp" '
  { name[NR] = $0; m[NR] = match($0, /.*::/) ? substr($0, 1, RLENGTH - 2) : "" }
  END {
    p = want < NR ? want : NR
    k = 0; prev = 0
    for (i = 1; i < p; i++) {
      c = int(i * NR / p)
      if (c <= prev) continue
      while (c < NR && m[c + 1] == m[c]) c++
      if (c < NR) cut[++k] = c
      prev = c
    }
    cut[++k] = NR
    print k
    first = 1
    for (i = 1; i <= k; i++) {
      bytes = 0
      for (j = first; j <= cut[i]; j++) { print name[j] > (dir "/part" i); bytes += length(name[j]) + 9 }
      close(dir "/part" i)
      print i, bytes
      first = cut[i] + 1
    }
  }' "$rtp_tmp/names" > "$rtp_tmp/plan"
parts=$(head -n 1 "$rtp_tmp/plan")
big=$(awk -v limit="$limit" 'NR > 1 && $2 > limit { print "the names of part " $1 " are " $2 " bytes, the most for one command line is " limit; exit }' "$rtp_tmp/plan")
[ -z "$big" ] || refuse "$big: raise SHALE_RELEASE_TEST_PARTS"

passed=0
failed=0
ignored=0
incomplete=""
for ((k = 1; k <= parts; k++)); do
  if [ -n "$rtp_stop" ]; then
    incomplete="$incomplete $k"
    continue
  fi
  mapfile -t names < "$rtp_tmp/part$k"
  asked=${#names[@]}
  printf '\n== part %s of %s: %s tests, %s … %s\n' "$k" "$parts" "$asked" "${names[0]}" "${names[asked - 1]}"
  t0=$SECONDS
  run_kept "$rtp_tmp/out$k" ${rtp_runner[@]+"${rtp_runner[@]}"} "$@" --exact "${names[@]}"
  rc=$?
  seconds=$((SECONDS - t0))
  state=incomplete
  why="exit status $rc; $asked tests asked, no test result line"
  if result_of "$rtp_tmp/out$k"; then
    passed=$((passed + rtp_p))
    failed=$((failed + rtp_f))
    ignored=$((ignored + rtp_i))
    why="exit status $rc; $asked tests asked, $rtp_p passed + $rtp_f failed + $rtp_i ignored"
    if [ $((rtp_p + rtp_f + rtp_i)) = "$asked" ]; then
      if [ "$rc" = 0 ] && [ "$rtp_f" = 0 ]; then
        state=ok
      elif [ "$rc" != 0 ] && [ "$rtp_f" -gt 0 ] && [ "$(names_in "$rtp_tmp/out$k")" = "$rtp_f" ]; then
        state=FAILED
      fi
    fi
  fi
  if [ "$state" = incomplete ]; then
    incomplete="$incomplete $k"
    printf '\n== part %s of %s: incomplete after %s s (%s)\n' "$k" "$parts" "$seconds" "$why"
  else
    printf '\n== part %s of %s: %s after %s s\n' "$k" "$parts" "$state" "$seconds"
  fi
done

sum=$((passed + failed + ignored))
if [ -z "$incomplete" ] && [ "$sum" = "$listed" ]; then
  echo "== shale: $listed tests listed, $passed passed + $failed failed + $ignored ignored = $sum in $parts parts, all ran"
  note "parts ok $listed"
  named=named
  rc=0
  [ "$failed" = 0 ] || rc=101
else
  echo "== shale: $listed tests listed, $passed passed + $failed failed + $ignored ignored = $sum in $parts parts, NOT all ran"
  note "parts incomplete: $sum of $listed tests accounted for, incomplete parts:${incomplete:- none}"
  named=unnamed
  rc=101
fi
[ -z "$rtp_stop" ] || rc=$rtp_stop
note "end $rc $named $rtp_program"
exit "$rc"
