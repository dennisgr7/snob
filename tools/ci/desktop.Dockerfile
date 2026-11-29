# The desktop app's Linux job, runnable on this machine: the image of the
# command line's job (tools/ci/Dockerfile) with what GPUI needs to build and
# to draw without a screen.
#
# **It starts from `snob-ci`, so the compiler is pinned in one place**:
# build that image first (`docker build -t snob-ci tools/ci`).
ARG BASE=snob-ci
FROM ${BASE}

# What GPUI and cpal link on Linux (xkbcommon, Wayland, XCB, fontconfig,
# ALSA), and a display and a GPU that exist nowhere: Xvfb, and Mesa's Vulkan
# on the CPU (lavapipe), which GPUI's renderer accepts as its last choice.
#
# And a browser: snob signs in as one that is installed, a pasted session
# ID included, so without one every scenario past the first screen ends on
# "snob needs Chrome, Edge, Brave or Chromium".
#
# And a window manager, as every desktop has: on a bare X server no window
# is ever focused, so the app is never told it is looked at, and Reels,
# which plays only while the window is, holds its first frame paused.
# desktop.sh starts it, and waits for it with `xprop` (x11-utils).
USER root
RUN apt-get update && apt-get install -y --no-install-recommends \
        libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
        libxcb1-dev libx11-xcb-dev libfontconfig1-dev libfreetype6-dev \
        libasound2-dev libvulkan1 mesa-vulkan-drivers xvfb xauth chromium \
        openbox x11-utils \
    && rm -rf /var/lib/apt/lists/*

# A target directory of its own: the app is glibc, the command line's job
# is musl, and one must not evict the other's cache. Owned by the base
# image's user, as its own are, and the harness runs as that user too.
RUN install -d -o snob -g snob /target-desktop \
    && install -o snob -g snob /dev/null /target-desktop/.volume
ENV CARGO_TARGET_DIR=/target-desktop
WORKDIR /src/apps/desktop
USER snob
ENTRYPOINT []
