# Saydo container computer kit

Gives a Saydo agent an isolated virtual desktop (Xvfb + Fluxbox + noVNC + token-authenticated HTTP control), modeled on Rakazo's `infra/sandboxes/computer`.

## Build

```bash
docker build -t saydo-computer ./sbx-kit/computer
```

## Run one desktop per agent

Bind both ports to loopback on your host and pass a random control token (at least 12 characters):

```bash
export SAYDO_COMPUTER_CONTROL_TOKEN="$(openssl rand -hex 24)"
docker run -d --name saydo-agent-1 \
  -p 127.0.0.1:6080:6080 \
  -p 127.0.0.1:6081:6081 \
  -e SAYDO_COMPUTER_CONTROL_TOKEN="$SAYDO_COMPUTER_CONTROL_TOKEN" \
  saydo-computer
```

- **Control API:** `http://127.0.0.1:6081` (`POST /control` with `Authorization: Bearer <token>`)
- **Live viewer (noVNC):** `http://127.0.0.1:6080/vnc.html?autoconnect=1`

## Connect in Saydo

1. Open **Settings → Desktop**.
2. Set **Computer backend** to **Isolated container**.
3. Enter the **Control URL** (`http://127.0.0.1:6081`), optional **Viewer URL**, and the control token (stored in memory only).
4. Use **Take control** / **Release control** to pause agent input while you interact with the screen directly.
