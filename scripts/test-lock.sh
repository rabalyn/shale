#!/bin/sh
# The machine-wide test lock (spec FORGE-031, #829): one test run at a time, so the 20 threads of a run
# (RUST_TEST_THREADS) do not compete with the 20 of another one (two runs at once take twice as long each,
# the pair finishes no sooner). Builds are not limited by it: they use the build slots.
#   scripts/test-lock.sh run [--] <command> [args…]   wait for the lock, hold it while the command runs, say
#                                                      who holds it while waiting; exits with the command's status
#   scripts/test-lock.sh probe                         yes | no | ?   is the lock held right now (? without flock)
#   scripts/test-lock.sh slots                         the number of build slots in use, or ? (no slot folder)
#   scripts/test-lock.sh who                           the .who line of the holder, empty when nobody holds it
# The lock is the file ${SHALE_TEST_LOCK:-$HOME/.cache/build-slot/test.lock} (flock, fd 6 of this script, which the
# command does not inherit: a daemon it starts cannot keep the lock). While it is held, `<lock>.who` has one line,
# in the format of the build slots' slotN.who files:
#   <pid> <start time, ISO 8601> <working directory> :: <command>
# and the script removes it when the command ends (also on TERM, INT and HUP). A .who whose pid is gone is stale
# and ignored. The build-slot folder is ${SHALE_BUILD_SLOTS_DIR:-$HOME/.cache/build-slot/build-slots}.
#
# What to run under it: the test run (`cargo nextest run`, `cargo test`, `cargo test --features bench bench::`),
# not its compile (`cargo nextest run --no-run` or `cargo test --no-run` first, under a build slot). scripts/land.sh
# does so for its test steps. A lane's test run is
#   CARGO_BUILD_JOBS=6 ~/.cache/build-slot/build-slot.sh cargo nextest run --locked --no-run …   (the build)
#   scripts/test-lock.sh run -- cargo nextest run --locked …                                      (the run)
#
# LOCK ORDER (no deadlock): land lock, then a build slot (a landing runs inside slot 3), then the test lock. The
# test lock is the LAST one: a process that holds it never waits for the land lock or a build slot, so a test run
# started by a lane takes ONLY the test lock, and never starts a build under a slot (nor a `build-slot.sh`) while it
# holds it. The same cargo command is not wrapped by both: compile under the slot first, then run under the test lock.
set -u
lock=${SHALE_TEST_LOCK:-$HOME/.cache/build-slot/test.lock}
who=$lock.who
slots_dir=${SHALE_BUILD_SLOTS_DIR:-$HOME/.cache/build-slot/build-slots}

# the pid of a who line that is still running, else nothing
live_pid() { # file
  _line=$(head -n 1 "$1" 2>/dev/null) || return 1
  _pid=${_line%% *}
  case $_pid in ''|*[!0-9]*) return 1 ;; esac
  [ -d "/proc/$_pid" ] || kill -0 "$_pid" 2>/dev/null || return 1
  printf '%s\n' "$_pid"
}

who_line() {
  live_pid "$who" >/dev/null || return 0
  head -n 1 "$who"
}

release() {
  _mine=$(head -n 1 "$who" 2>/dev/null)
  case $_mine in "$$ "*) rm -f "$who" "$who.tmp" ;; esac
}

case ${1:-} in
  probe)
    command -v flock >/dev/null 2>&1 || { echo '?'; exit 0; }
    [ -e "$lock" ] || { echo no; exit 0; }
    if (flock -n 6) 6<"$lock" 2>/dev/null; then echo no; else echo yes; fi
    ;;
  slots)
    [ -d "$slots_dir" ] || { echo '?'; exit 0; }
    n=0
    for f in "$slots_dir"/slot*.who; do
      [ -e "$f" ] || continue
      ! live_pid "$f" >/dev/null || n=$((n + 1))
    done
    echo "$n"
    ;;
  who)
    who_line
    ;;
  run)
    shift
    [ "${1:-}" != -- ] || shift
    [ $# -gt 0 ] || { echo "usage: test-lock.sh run [--] <command> [args…]" >&2; exit 2; }
    # a command started by a holder (a nested call) does not wait for the lock its own parent holds
    if [ -n "${SHALE_TEST_LOCK_HELD:-}" ] && [ "$(live_pid "$who")" = "$SHALE_TEST_LOCK_HELD" ]; then
      exec "$@"
    fi
    if ! command -v flock >/dev/null 2>&1; then
      echo "test-lock: flock is not installed: the tests run without the test lock" >&2
      exec "$@"
    fi
    mkdir -p "$(dirname "$lock")" || exit 2
    exec 6>>"$lock" || exit 2
    if ! flock -n 6; then
      holder=$(who_line)
      echo "test-lock: waiting for the test run of ${holder:-another process} (the lock is $lock)…" >&2
      t0=$(date +%s)
      flock 6
      echo "test-lock: taken after $(($(date +%s) - t0)) s" >&2
    fi
    printf '%s %s %s :: %s\n' "$$" "$(date -Iseconds 2>/dev/null || date)" "$PWD" "$*" | tr '\n' ' ' | sed 's/ $//' > "$who.tmp"
    printf '\n' >> "$who.tmp"
    mv -f "$who.tmp" "$who"
    SHALE_TEST_LOCK_HELD=$$
    export SHALE_TEST_LOCK_HELD
    # the command runs in the background and this script waits for it, so a TERM, INT or HUP is handled at once (a
    # shell runs its trap only when its foreground command ends): it is passed on to the command, then the
    # .who line goes. `<&0` keeps the command's standard input, which a background command would lose. A shell without
    # job control starts a background command with INT and QUIT ignored, and an ignored signal cannot be undone by the
    # command's own shell, so the INT passed on would never reach it: it is set back to its default first (GNU env, else
    # perl; without either the command keeps INT ignored).
    if env --default-signal=INT true 2>/dev/null; then
      env --default-signal=INT,QUIT -- "$@" 6>&- <&0 &
    elif command -v perl >/dev/null 2>&1; then
      perl -e '$SIG{INT} = $SIG{QUIT} = "DEFAULT"; exec { $ARGV[0] } @ARGV or die "test-lock: $ARGV[0]: $!\n"' -- "$@" 6>&- <&0 &
    else
      "$@" 6>&- <&0 &
    fi
    child=$!
    trap 'kill -TERM "$child" 2>/dev/null; wait "$child" 2>/dev/null; release; exit 143' TERM
    trap 'kill -INT "$child" 2>/dev/null; wait "$child" 2>/dev/null; release; exit 130' INT HUP
    trap release EXIT
    wait "$child"
    rc=$?
    exit "$rc"
    ;;
  *)
    echo "usage: test-lock.sh run [--] <command> [args…] | probe | slots | who" >&2
    exit 2
    ;;
esac
