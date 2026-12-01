# shellcheck shell=sh
# Sourced (`. …/env-up.sh`, POSIX sh) by the `up` of the podman test stacks (DEV-005, DEV-088, #833):
# tests/{mail,caldav,forgejo,smb,syncthing}-env/*.sh.
#
# shale_env_limited <engine> <container-name-part> <command…>
#   runs the command that starts a stack's containers (`podman-compose … up -d`, `podman run -d …`) with a
#   time limit, SHALE_ENV_UP_TIMEOUT seconds (default 180, a positive whole number). A container that cannot
#   start (rootless networking broken after a podman upgrade: it stays "Created" and `podman wait` never
#   returns) made `up` wait for ever, 78 minutes inside scripts/land.sh. When the limit passes, or the command
#   fails, it prints what is wrong with every container whose name contains <container-name-part> and is not
#   running (its state, the output of `podman start`, the end of its log), with a hint for netavark/nftables
#   errors, and returns 1, so the caller exits non-zero and env-tests.sh reports the stack as "did not come up",
#   as it does for exit 125. The limit uses `timeout` (GNU coreutils; the stacks run on Linux only, where it is
#   there); without it the command runs unlimited, with a note.
# The command's own file descriptors are the caller's business (`… 7>&-`, the lock of env-lock.sh).
shale_env_diagnose() { # engine name-part
  # <engine> may be the compose command (podman-compose, docker): the container engine is docker for docker*, else podman
  case ${1##*/} in docker*) set -- docker "$2" ;; *) set -- podman "$2" ;; esac
  command -v "$1" >/dev/null 2>&1 || return 0
  _names=$("$1" ps -a --filter "name=$2" --format '{{.Names}}	{{.Status}}' 2>/dev/null) || return 0
  printf '%s\n' "$_names" | while IFS='	' read -r _n _st; do
    [ -n "$_n" ] || continue
    case $_st in Up*) continue ;; esac
    echo "container $_n is not running (state: $_st)" >&2
    _start=$(timeout -k 2 20 "$1" start "$_n" 2>&1 </dev/null || true)
    _logs=$("$1" logs --tail 10 "$_n" 2>&1 </dev/null || true)
    echo "  $1 start: $_start" >&2
    [ -z "$_logs" ] || printf '  last log lines:\n%s\n' "$_logs" >&2
    case "$_start$_logs" in *netavark*|*nftables*) echo "hint: the container network failed (netavark/nftables). Stop all rootless containers (podman stop -a) and retry: podman rebuilds its network namespace." >&2 ;; esac
  done
  return 0
}

shale_env_limited() { # engine name-part command…
  _engine=$1
  _part=$2
  shift 2
  _limit=${SHALE_ENV_UP_TIMEOUT:-180}
  case $_limit in
    ''|*[!0-9]*|0) echo "SHALE_ENV_UP_TIMEOUT must be a positive whole number of seconds, not '$_limit'" >&2; return 1 ;;
  esac
  if ! command -v timeout >/dev/null 2>&1; then
    echo "(timeout is not installed: starting the stack without a time limit)" >&2
    "$@"
    return
  fi
  _rc=0
  timeout -k 5 "$_limit" "$@" || _rc=$?
  [ "$_rc" -ne 0 ] || return 0
  case $_rc in
    124|137) echo "the stack did not start within ${_limit}s (SHALE_ENV_UP_TIMEOUT sets the limit): $*" >&2 ;;
    *) echo "starting the stack failed (exit $_rc): $*" >&2 ;;
  esac
  shale_env_diagnose "$_engine" "$_part"
  return 1
}
