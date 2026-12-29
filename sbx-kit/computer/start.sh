#!/usr/bin/env bash
set -euo pipefail

export DISPLAY="${DISPLAY:-:1}"
export HOME="${HOME:-/home/agent}"
SCREEN_SIZE="${SAYDO_SCREEN_SIZE:-1280x800x24}"
CONTROL_PORT="${SAYDO_CONTROL_PORT:-6081}"
NOVNC_PORT="${SAYDO_NOVNC_PORT:-6080}"

mkdir -p "$HOME" /tmp/saydo /tmp/fluxbox-home/.fluxbox

XVFB_PID=""
shutdown() {
  trap - TERM INT
  if [[ -n "$XVFB_PID" ]]; then
    kill -TERM "$XVFB_PID" 2>/dev/null || true
  fi
  kill -TERM -- -1 2>/dev/null || true
  if [[ -n "$XVFB_PID" ]]; then
    wait "$XVFB_PID" 2>/dev/null || true
  fi
  exit 0
}
trap shutdown TERM INT

rm -f /tmp/.X1-lock /tmp/.X11-unix/X1

Xvfb "$DISPLAY" -screen 0 "$SCREEN_SIZE" -ac +extension RANDR +render -noreset >/tmp/saydo/xvfb.log 2>&1 &
XVFB_PID=$!

ready=0
for _ in $(seq 1 100); do
  if xdpyinfo -display "$DISPLAY" >/dev/null 2>&1; then
    ready=1
    break
  fi
  sleep 0.1
done
if [[ "$ready" -ne 1 ]]; then
  echo "Xvfb failed to start" >&2
  cat /tmp/saydo/xvfb.log >&2 || true
  exit 1
fi

xsetroot -solid "#09090b" >/dev/null 2>&1 || true
HOME=/tmp/fluxbox-home fluxbox >/tmp/saydo/fluxbox.log 2>&1 &

# View-only by default; human input stays behind Saydo's auth proxy.
x11vnc -display "$DISPLAY" -forever -shared -nopw -listen 127.0.0.1 -rfbport 5900 -xkb -ncache 0 >/tmp/saydo/x11vnc.log 2>&1 &

if [[ -d /usr/share/novnc ]]; then
  PYTHONNOUSERSITE=1 /usr/bin/websockify --heartbeat=30 --web=/usr/share/novnc "0.0.0.0:${NOVNC_PORT}" 127.0.0.1:5900 >/tmp/saydo/novnc.log 2>&1 &
fi

if [[ -z "${SAYDO_COMPUTER_CONTROL_TOKEN:-}" ]]; then
  echo "SAYDO_COMPUTER_CONTROL_TOKEN is required" >&2
  exit 1
fi

PYTHONNOUSERSITE=1 /usr/bin/python3 -I /usr/local/bin/saydo-computer-control --port "$CONTROL_PORT" >/tmp/saydo/control.log 2>&1 &

wait "$XVFB_PID"
echo "Xvfb exited" >&2
exit 1
