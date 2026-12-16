#!/usr/bin/env bash
set -euo pipefail

clip=$1
shot=$2
log=$3

# Force ALSA's default device to be absent even on runners with audio enabled.
ALSA_CONFIG_PATH=/dev/null mpc-app "$clip" >"$log" 2>&1 &
pid=$!
trap 'kill -TERM "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; cat "$log"' EXIT

sleep 3
kill -0 "$pid"
xdotool search --onlyvisible --name 'MPC-HC Rust.*clip\.mp4'
import -window root "$shot"
test "$(identify -format '%k' "$shot")" -gt 1
grep -E 'mpc-app: audio device unavailable .*; running silent' "$log"
if grep -E 'panicked|mpc-app: (audio|video) decode failed' "$log"; then
  exit 1
fi

kill -TERM "$pid"
status=0
wait "$pid" || status=$?
trap - EXIT
test "$status" -eq 143
if kill -0 "$pid" 2>/dev/null; then
  printf 'mpc-app (PID %s) did not exit\n' "$pid" >&2
  exit 1
fi