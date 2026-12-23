# syntax=docker/dockerfile:1
# The shell-docker template is the sbx platform floor (bash, the agent user,
# git, CA store). The saydo binary is built for Linux beforehand and copied
# next to this file; see sbx-kit/README.md. It links the desktop-capture
# libraries (GBM, Wayland, xcb), which the template does not ship.
FROM dhi.io/sbx-templates:shell-docker
USER root
RUN apt-get update \
	&& apt-get install -y --no-install-recommends libgbm1 libwayland-client0 libxcb1 \
	&& rm -rf /var/lib/apt/lists/*
COPY --chmod=755 saydo /usr/local/bin/saydo
USER agent
ENTRYPOINT ["bash"]
CMD ["-l"]
