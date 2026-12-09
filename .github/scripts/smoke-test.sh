#!/usr/bin/env bash
# Smoke test of a built `mirage` binary.
#
# Serves the web UI on a loopback port with a scratch data directory (seeding paused, so no
# tracker is contacted), then checks: the health endpoint, that the real web UI is embedded (not
# the build-time placeholder), token authentication, instance discovery by `mirage status`, and a
# clean exit on SIGTERM that removes instance.json.
#
# Usage: smoke-test.sh <path/to/mirage> [port]
set -euo pipefail

bin=$1
port=${2:-18080}
token=smoke-test-token-0123456789abcdef
base="http://127.0.0.1:${port}"
work=$(mktemp -d)
data="$work/data"
log="$work/mirage.log"

fail() {
  echo "::error::smoke test: $*"
  echo '--- mirage output ---'
  cat "$log" || true
  exit 1
}

"$bin" --version

"$bin" --data-dir "$data" --color never serve --paused --bind "127.0.0.1:${port}" --token "$token" >"$log" 2>&1 &
pid=$!
trap 'kill "$pid" 2>/dev/null || true; rm -rf "$work"' EXIT

for _ in $(seq 1 100); do
  if curl -fsS "$base/api/v1/health" >/dev/null 2>&1; then
    break
  fi
  kill -0 "$pid" 2>/dev/null || fail "mirage exited during startup"
  sleep 0.2
done

# Bodies are captured first: `curl | grep -q` can fail under pipefail when grep exits early.
body=$(curl -fsS "$base/api/v1/health") || fail "GET /api/v1/health failed"
grep -q '"status":"ok"' <<<"$body" || fail "unexpected health response: $body"
body=$(curl -fsS "$base/") || fail "GET / failed"
grep -q 'id="app"' <<<"$body" || fail "the web UI is not embedded (placeholder page served)"

code=$(curl -s -o /dev/null -w '%{http_code}' "$base/api/v1/state")
[ "$code" = 401 ] || fail "GET /api/v1/state without a token returned $code, expected 401"
body=$(curl -fsS -H "Authorization: Bearer $token" "$base/api/v1/state") || fail "GET /api/v1/state with the token failed"
grep -q '"seeding":false' <<<"$body" || fail "GET /api/v1/state did not return a paused snapshot"

"$bin" --data-dir "$data" --color never status >/dev/null || fail "mirage status could not reach the instance"

kill -TERM "$pid"
status=0
wait "$pid" || status=$?
[ "$status" = 0 ] || fail "mirage exited with status $status after SIGTERM"
[ ! -e "$data/instance.json" ] || fail "instance.json was not removed on exit"

echo "smoke test passed"
