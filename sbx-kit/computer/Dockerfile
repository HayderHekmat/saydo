FROM debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c

ENV DEBIAN_FRONTEND=noninteractive

RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    chromium \
    curl \
    dbus-x11 \
    fluxbox \
    fonts-liberation \
    fonts-noto-core \
    novnc \
    pcmanfm \
    python3 \
    scrot \
    x11-utils \
    x11vnc \
    xdotool \
    xterm \
    xvfb \
    websockify \
  && rm -rf /var/lib/apt/lists/* \
  && useradd --create-home --shell /bin/bash --uid 1000 agent

COPY --chmod=755 control.py /usr/local/bin/saydo-computer-control
COPY --chmod=755 start.sh /usr/local/bin/saydo-computer-start

USER agent
WORKDIR /home/agent

ENV DISPLAY=:1 \
    SAYDO_SCREEN_SIZE=1280x800x24 \
    SAYDO_CONTROL_PORT=6081 \
    SAYDO_NOVNC_PORT=6080 \
    HOME=/home/agent

EXPOSE 6080 6081

ENTRYPOINT ["/usr/local/bin/saydo-computer-start"]
