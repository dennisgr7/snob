# The Linux job of .github/workflows/ci.yml, runnable on this machine.
#
# It is the job that differs most from a developer's host: a musl target, a
# real Secret Service keyring behind a session bus, and a glibc-free link.
# It is no quicker than a remote runner: every browser-driven test runs
# here, where the runner has no browser (ci.sh says how it differs), and
# with its caches partly warm a whole run took about 18 minutes on Docker
# Desktop (the lints and the shipped line 7.5 of them, the line with every
# feature 10, measured 2026-11-28 on a 16-thread Windows host). The
# Windows and macOS jobs are not here, because a container cannot run
# either -- the host is the Windows job.
#
# The image pins the same compiler rust-toolchain.toml pins, so what is
# tested here is what ships. Bump the two together.
FROM rust:1.100.0-bookworm

# `ffmpeg` for the tests that play a reel through it, as ci.yml installs it
# on the Linux runners: the distribution's (bookworm's, the 5.1 series,
# which has the `-fps_mode` they pass), checked by apt against the archive's
# signed index.
#
# And `chromium`, the same way, so the browser-driven tests run here
# instead of skipping: the Linux runners have none, the container does.
# With a display that exists nowhere (`xvfb`), for the one test that opens
# the login window, which is never headless.
RUN apt-get update && apt-get install -y --no-install-recommends \
        musl-tools gnome-keyring dbus-x11 libdbus-1-3 file curl ca-certificates ffmpeg \
        chromium xvfb xauth \
    && rm -rf /var/lib/apt/lists/*
# Pinned to the version .github/workflows/ci.yml installs, into /usr/local/bin
# because run.sh mounts the registry volume over /cargo at start.
RUN set -eu; \
    case "$(uname -m)" in \
      x86_64)  sha="84f0f9ba75d0b6fa117bc418d49747ba78e20e4583057f6fa628f1b17c17234d" ;; \
      aarch64) sha="5a7fe62b64a9006e1e47422021df7b1d308cc76c528c9eaf4649a488615ed6fb" ;; \
      *) exit 1 ;; \
    esac; \
    curl -fsSL "https://github.com/nextest-rs/nextest/releases/download/cargo-nextest-0.9.150/cargo-nextest-0.9.150-$(uname -m)-unknown-linux-musl.tar.gz" \
      -o /tmp/nextest.tar.gz; \
    echo "$sha  /tmp/nextest.tar.gz" | sha256sum -c -; \
    tar -xzf /tmp/nextest.tar.gz -C /usr/local/bin cargo-nextest; \
    rm /tmp/nextest.tar.gz
# The musl target of whichever architecture this image is built for: x86_64
# on an Intel host, aarch64 on an ARM64 one. ci.sh picks the same string the
# same way, and `musl-tools` only ever installs the host's own musl-gcc.
RUN rustup target add "$(uname -m)-unknown-linux-musl" \
    && rustup component add rustfmt clippy

# **The suite runs as a user, not root**: the browser tests refuse root, as
# snob does, and Chromium will not sandbox itself as root. The registry and
# target directories are made here and owned by that user, each with a
# file in it, so a new named volume mounted over one is filled from it and
# starts owned by that user too; one an earlier run as root wrote to is
# handed to it before each run (volumes.sh). The source is a bind mount
# owned by somebody else, which git would otherwise refuse to read.
RUN useradd --create-home --uid 1000 snob \
    && install -d -o snob -g snob /cargo /target \
    && install -o snob -g snob /dev/null /cargo/.volume \
    && install -o snob -g snob /dev/null /target/.volume \
    && git config --system --add safe.directory /src

ENV CARGO_TERM_COLOR=always \
    CARGO_INCREMENTAL=0 \
    CARGO_HOME=/cargo \
    CARGO_TARGET_DIR=/target
WORKDIR /src
# Readable by the image's user whatever the checkout gave it: COPY keeps a
# file's mode and its ACL, with root as the owner, and a checkout under a
# default ACL without `other` gives 640, which `--chmod` leaves in the ACL.
COPY ci.sh /ci.sh
RUN chmod 0644 /ci.sh
USER snob
ENTRYPOINT ["bash", "/ci.sh"]
