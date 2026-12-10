#!/usr/bin/env bash
# Smoke test of a Mirage container image (for the platform of the Docker host).
#
# Runs the image with its default command and a fresh named volume on /data, then checks: the
# health endpoint, the embedded web UI, token authentication, that the process runs as the
# unprivileged user, that /data is writable (a configuration change is persisted), that the
# image's HEALTHCHECK reports healthy, and a clean exit on `docker stop`.
#
# Usage: smoke-test-image.sh <image> [host-port]
set -euo pipefail

image=$1
port=${2:-18081}
name=mirage-smoke-$$
volume=mirage-smoke-data-$$
token=smoke-test-token-0123456789abcdef
base="http://127.0.0.1:${port}"

cleanup() {
  docker rm -f "$name" >/dev/null 2>&1 || true
  docker volume rm -f "$volume" >/dev/null 2>&1 || true
}
trap cleanup EXIT

fail() {
  echo "::error::image smoke test: $*"
  echo '--- container logs ---'
  docker logs "$name" 2>&1 || true
  exit 1
}

docker run -d --name "$name" -p "127.0.0.1:${port}:8080" -v "$volume:/data" -e "MIRAGE_TOKEN=$token" -e "MIRAGE_PEER_PORT=51413" "$image" >/dev/null

for _ in $(seq 1 100); do
  if curl -fsS "$base/api/v1/health" >/dev/null 2>&1; then
    break
  fi
  [ "$(docker inspect -f '{{.State.Running}}' "$name")" = true ] || fail "the container exited during startup"
  sleep 0.3
done

# Bodies are captured first: `curl | grep -q` can fail under pipefail when grep exits early.
body=$(curl -fsS "$base/api/v1/health") || fail "GET /api/v1/health failed"
grep -q '"status":"ok"' <<<"$body" || fail "unexpected health response: $body"
body=$(curl -fsS "$base/") || fail "GET / failed"
grep -q 'id="app"' <<<"$body" || fail "the web UI is not embedded (placeholder page served)"
code=$(curl -s -o /dev/null -w '%{http_code}' "$base/api/v1/state")
[ "$code" = 401 ] || fail "GET /api/v1/state without a token returned $code, expected 401"
body=$(curl -fsS -H "Authorization: Bearer $token" "$base/api/v1/state") || fail "GET /api/v1/state with the token failed"
grep -q '"version"' <<<"$body" || fail "unexpected /api/v1/state response"
logs=$(docker logs "$name" 2>&1)
grep -q 'port=51413' <<<"$logs" || fail "MIRAGE_PEER_PORT was not applied"

# `docker top` needs the PID column in whatever ps format it is given.
uid=$(docker top "$name" -eo pid,uid | awk 'NR > 1 { print $2 }' | sort -u)
[ "$uid" = 65532 ] || fail "the process runs as uid '$uid', expected 65532"

# Goes through the running instance (found via /data/instance.json), which rewrites
# /data/config.json as uid 65532.
docker exec "$name" mirage config set simultaneous-seed=3 >/dev/null || fail "mirage config set failed"
value=$(docker exec "$name" mirage config get simultaneous-seed) || fail "mirage config get failed"
[ "$value" = 3 ] || fail "the configuration change was not persisted (got '$value')"

for _ in $(seq 1 30); do
  health=$(docker inspect -f '{{.State.Health.Status}}' "$name")
  [ "$health" = healthy ] && break
  [ "$health" = unhealthy ] && fail "HEALTHCHECK reports unhealthy"
  sleep 2
done
[ "$health" = healthy ] || fail "HEALTHCHECK did not report healthy (status: $health)"

docker stop -t 20 "$name" >/dev/null
exit_code=$(docker inspect -f '{{.State.ExitCode}}' "$name")
[ "$exit_code" = 0 ] || fail "the container exited with status $exit_code after docker stop"

echo "image smoke test passed"
