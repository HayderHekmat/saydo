#!/usr/bin/env bash
set -euo pipefail

export DISPLAY="${DISPLAY:-:1}"
export HOME="${HOME:-/home/agent}"
SCREEN_SIZE="${SAYDO_SCREEN_SIZE:-1280x800x24}"
CONTROL_PORT="${SAYDO_CONTROL_PORT:-6081}"
NOVNC_PORT="${SAYDO_NOVNC_PORT:-6080}"

mkdir -p "$HOME" "$HOME/workspace" /tmp/saydo /tmp/fluxbox-home/.fluxbox

# Silence fbsetbg wallpaper popup and give Fluxbox a clean dark desktop.
cat > /tmp/fluxbox-home/.fluxbox/init <<'EOF'
session.screen0.rootCommand: true
session.screen0.toolbar.visible: true
session.screen0.toolbar.placement: BottomCenter
session.screen0.toolbar.widthPercent: 100
session.screen0.toolbar.height: 28
session.screen0.workspaces: 1
session.menuFile: /tmp/fluxbox-home/.fluxbox/menu
session.styleFile: /usr/share/fluxbox/styles/Shade
EOF

cat > /tmp/fluxbox-home/.fluxbox/menu <<'EOF'
[begin] (Saydo Computer)
  [exec] (Browser) {chromium --no-sandbox --test-type --disable-dev-shm-usage --disable-gpu --no-first-run --disable-infobars --start-maximized}
  [exec] (Files) {pcmanfm /home/agent/workspace}
  [exec] (Terminal) {xterm -fa "DejaVu Sans Mono" -fs 11 -bg "#09090b" -fg "#f4f4f5"}
  [separator]
  [restart] (Restart Fluxbox)
[end]
EOF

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
HOME=/tmp/fluxbox-home fluxbox -rc /tmp/fluxbox-home/.fluxbox/init >/tmp/saydo/fluxbox.log 2>&1 &

# Optional start URL (e.g. https://blood-lang.org) opened in Chromium on boot.
if [[ -n "${SAYDO_START_URL:-}" ]]; then
  sleep 0.6
  setsid chromium --no-sandbox --test-type --disable-dev-shm-usage --disable-gpu --no-first-run --disable-infobars --start-maximized "$SAYDO_START_URL" >/tmp/saydo/chromium.log 2>&1 &
fi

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
