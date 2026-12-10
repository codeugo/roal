#!/usr/bin/env bash
# Launch test of a built `mirage-desktop` binary (Linux).
#
# Starts the app on a private Xvfb display, with a scratch home (settings, state and logs) and an
# empty scratch data directory (no torrent, so no tracker is contacted), checks that it is still
# running after a few seconds, then asks it to quit with `--quit` and checks that it exits with
# status 0.
#
# Usage: smoke-test-desktop.sh <path/to/mirage-desktop> [seconds]
set -euo pipefail

bin=$(realpath "$1")
seconds=${2:-8}
work=$(mktemp -d)
data="$work/data"
log="$work/mirage-desktop.log"
xvfb=
app=

cleanup() {
  if [ -n "$app" ]; then kill "$app" 2>/dev/null || true; fi
  if [ -n "$xvfb" ]; then kill "$xvfb" 2>/dev/null || true; fi
  rm -rf "$work"
}
trap cleanup EXIT

fail() {
  echo "::error::desktop smoke test: $*"
  echo '--- mirage-desktop output ---'
  cat "$log" 2>/dev/null || true
  exit 1
}

# Sets `status` to the exit status of the app, which has ended.
reap() {
  status=0
  wait "$app" || status=$?
  app=
}

Xvfb -displayfd 3 -screen 0 1280x800x24 -nolisten tcp 3>"$work/display" 2>"$work/xvfb.log" &
xvfb=$!
for _ in $(seq 1 100); do
  [ -s "$work/display" ] && break
  sleep 0.1
done
[ -s "$work/display" ] || { tail -n 20 "$work/xvfb.log"; fail "Xvfb did not start"; }

export DISPLAY=":$(cat "$work/display")" GDK_BACKEND=x11 HOME="$work/home"
unset WAYLAND_DISPLAY XDG_CONFIG_HOME XDG_DATA_HOME XDG_CACHE_HOME XDG_STATE_HOME
mkdir -p "$HOME" "$data"

"$bin" --data-dir "$data" >"$log" 2>&1 &
app=$!
sleep "$seconds"
if ! kill -0 "$app" 2>/dev/null; then
  reap
  fail "mirage-desktop exited during startup (status $status)"
fi
echo "mirage-desktop is running after ${seconds}s"

"$bin" --quit --data-dir "$data" >>"$log" 2>&1 || fail "mirage-desktop --quit failed"
for _ in $(seq 1 150); do
  kill -0 "$app" 2>/dev/null || break
  sleep 0.1
done
kill -0 "$app" 2>/dev/null && fail "mirage-desktop still running 15s after --quit"
reap
[ "$status" -eq 0 ] || fail "mirage-desktop exited with status $status after --quit"
echo "mirage-desktop quit cleanly"
