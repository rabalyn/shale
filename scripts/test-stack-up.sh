#!/bin/bash
# Tests the time limit of the `up` of the podman test stacks (spec DEV-061, #833): copies of the real scripts run in a
# throwaway tree with a fake compose command that never returns (like `podman wait` on a container stuck in Created)
# and a fake podman, so no container is needed. Linux only (needs GNU `timeout`), like the stacks.
#   bash scripts/test-stack-up.sh
set -u
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
FAILED=0
N=0
check() { # check <name> <command>
  N=$((N + 1))
  if eval "$2"; then echo "ok $N - $1"; else echo "not ok $N - $1"; FAILED=1; fi
}
unset SHALE_ENV_LOCK_TOKEN
export SHALE_ENV_LOCK_FILE="$TMP/env-stacks.lock"
export SHALE_ENV_UP_TIMEOUT=2

mkdir -p "$TMP/tree/tests" "$TMP/bin"
for s in mail caldav forgejo; do
  mkdir -p "$TMP/tree/tests/$s-env"
  cp "$ROOT/tests/$s-env/$s-env.sh" "$ROOT/tests/$s-env/compose.yaml" "$TMP/tree/tests/$s-env/"
  printf '#!/bin/sh\nexit 0\n' > "$TMP/tree/tests/$s-env/setup-certs.sh"
  chmod +x "$TMP/tree/tests/$s-env/setup-certs.sh"
done
cp "$ROOT/tests/env-lock.sh" "$ROOT/tests/env-up.sh" "$TMP/tree/tests/"
# the compose command hangs, as podman-compose does on a container that stays Created
printf '#!/bin/sh\nexec sleep 600\n' > "$TMP/bin/compose-hangs"
printf '#!/bin/sh\nexit 125\n' > "$TMP/bin/compose-fails"
# a podman whose container cannot start for a netavark reason
cat > "$TMP/bin/podman" <<'PODMAN'
#!/bin/sh
case "$1" in
  ps) printf 'shale-mail-env_oauth_1\tCreated\nshale-mail-env_ok_1\tUp 3 seconds\n' ;;
  start) echo "Error: netavark: nftables error" >&2; exit 125 ;;
  logs) echo "no log yet" ;;
esac
PODMAN
chmod +x "$TMP/bin/"*
export PATH="$TMP/bin:$PATH"

for s in mail caldav forgejo; do
  var="SHALE_$(echo $s | tr a-z A-Z)_ENV_COMPOSE"
  start=$SECONDS
  out=$(env "$var=$TMP/bin/compose-hangs" sh "$TMP/tree/tests/$s-env/$s-env.sh" up 2>&1); rc=$?
  check "dev_061: $s up gives up on a hanging compose within the limit (rc $rc, $((SECONDS - start))s)" '[ "$rc" -ne 0 ] && [ $((SECONDS - start)) -lt 20 ]'
  check "dev_061: $s up says it was the time limit" 'echo "$out" | grep -q "did not start within 2s"'
done
out=$(SHALE_MAIL_ENV_COMPOSE="$TMP/bin/compose-hangs" sh "$TMP/tree/tests/mail-env/mail-env.sh" up 2>&1)
check "dev_061: the stuck container's state and the podman start error are printed" 'echo "$out" | grep -q "oauth_1 is not running" && echo "$out" | grep -q "netavark: nftables error"'
check "dev_061: a running container is not blamed" '! echo "$out" | grep -q "ok_1 is not running"'
check "dev_061: the netavark hint names podman stop -a" 'echo "$out" | grep -q "podman stop -a"'
out=$(SHALE_MAIL_ENV_COMPOSE="$TMP/bin/compose-fails" sh "$TMP/tree/tests/mail-env/mail-env.sh" up 2>&1); rc=$?
check "dev_061: a failing compose (exit 125) still fails up, with the diagnosis" '[ "$rc" -ne 0 ] && echo "$out" | grep -q "exit 125"'
out=$(SHALE_ENV_UP_TIMEOUT=abc SHALE_MAIL_ENV_COMPOSE="$TMP/bin/compose-hangs" sh "$TMP/tree/tests/mail-env/mail-env.sh" up 2>&1); rc=$?
check "dev_061: a bad SHALE_ENV_UP_TIMEOUT is refused" '[ "$rc" -ne 0 ] && echo "$out" | grep -q "positive whole number"'

[ "$FAILED" = 0 ] && echo "all passed" || { echo "FAILED"; exit 1; }
