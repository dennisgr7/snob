# snob's command line and MCP server in a container: the cli edition, with no
# app (`snob_engine::update::edition`).
#
#     docker run --rm -it -v snob-data:/data --security-opt seccomp=seccomp.json \
#       --shm-size=1g ghcr.io/dennisgr7/snob login --paste
#     docker run --rm -i -v snob-data:/data --security-opt seccomp=seccomp.json \
#       --shm-size=1g -e SNOB_MCP_KEY ghcr.io/dennisgr7/snob mcp
#
# Kept running, the monitor on `watch.toml` (`snob watch setup`) with a
# restart policy and a health check: compose.yaml beside this file.
#
# Published by `release.yml` (job `image`) for every release, as
# `ghcr.io/dennisgr7/snob:<version>` and `:latest`, with a provenance
# attestation; or built here from any released version:
#
#     docker build --build-arg VERSION=0.9.0 -t snob packaging/docker
#
# The binary is the static one of the release, checked against its
# SHA256SUMS before anything else is done with it.
#
# What a container changes, and why:
# - No keyring: sessions are kept with `--no-keyring` (the entrypoint says it
#   for every command), a 0600 file under /data. The MCP key is never kept in
#   a file: hand it in as `SNOB_MCP_KEY`; a webhook's signing key likewise,
#   as `SNOB_SIGNING_KEY`.
# - Chromium builds its sandbox from user namespaces, which Docker's default
#   seccomp profile refuses ("No usable sandbox!", and snob says the browser
#   exited with code 1): seccomp.json beside this file is that default with
#   `clone`, `unshare` and `setns` allowed. snob never turns the sandbox off.
#   Chromium also wants more of /dev/shm than a container's 64 MB.
# - ffmpeg is in, for `--quality best`.
# - `snob mcp` serves over standard input and output (`docker run -i`).
#   `--listen` binds loopback only, which is the container's own: reach it
#   from a container sharing its network (`--network container:<name>`), or
#   with `--listen socket` through the volume, as the user snob runs as.
# - Never root: the browser refuses it. `snob` (snob.sh) starts as root, hands
#   /data to its user and runs as that user: PUID and PGID, or else the owner
#   of /data, so a bind mount works as whoever owns it on the host. With
#   `--user`, that user, which must own /data already.
# - tini is process 1: the browser's helpers outlive it, and without a
#   process 1 that reaps them each browser leaves a handful of zombies.
# - No self-update: a container is replaced by a newer image, which keeps
#   everything under /data.
# - Every file snob keeps is under the volume at /data.

FROM debian:trixie-slim

LABEL org.opencontainers.image.source="https://github.com/dennisgr7/snob"       org.opencontainers.image.description="snob's command line and MCP server: Instagram from the terminal and for AI agents"       org.opencontainers.image.licenses="MIT"

# The release to install; required.
ARG VERSION
# Set by `docker build` for the platform being built.
ARG TARGETARCH
# Where the releases are downloaded from.
ARG RELEASES=https://github.com/dennisgr7/snob/releases/download

# Chromium is the browser snob sends its requests from; the fonts are what
# it renders a page with; tini reaps what the browser leaves. Nothing else is
# needed at run time.
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl chromium fonts-liberation tini \
 && rm -rf /var/lib/apt/lists/*

# ffmpeg joins a video's best tracks (`--quality best`): the minimal LGPL one
# of the desktop edition, built for the same machine, when the release has
# that edition; Debian's otherwise, which weighs some 160 MB more.
RUN set -eu; \
    test -n "$VERSION" || { echo "--build-arg VERSION=<version> is required" >&2; exit 1; }; \
    case "$TARGETARCH" in \
      amd64) target=x86_64-unknown-linux-musl; desktop_target=x86_64-unknown-linux-gnu ;; \
      arm64) target=aarch64-unknown-linux-musl; desktop_target=aarch64-unknown-linux-gnu ;; \
      *) echo "snob has no build for $TARGETARCH" >&2; exit 1 ;; \
    esac; \
    name="snob-v$VERSION-$target"; \
    desktop="snob-desktop-v$VERSION-$desktop_target"; \
    base="$RELEASES/v$VERSION"; \
    cd /tmp; \
    curl -fsSLO "$base/$name.tar.gz"; \
    curl -fsSLO "$base/SHA256SUMS"; \
    grep " $name.tar.gz\$" SHA256SUMS | sha256sum -c -; \
    tar -xzf "$name.tar.gz"; \
    install -D -m 755 "$name/snob" /usr/local/lib/snob/snob; \
    if grep -q " $desktop.tar.gz\$" SHA256SUMS; then \
      curl -fsSLO "$base/$desktop.tar.gz"; \
      grep " $desktop.tar.gz\$" SHA256SUMS | sha256sum -c -; \
      tar -xzf "$desktop.tar.gz" "$desktop/ffmpeg" "$desktop/COPYING.LGPLv2.1" "$desktop/FFMPEG-SOURCE.txt"; \
      install -m 755 "$desktop/ffmpeg" /usr/local/bin/ffmpeg; \
      install -D -m 644 -t /usr/local/share/doc/ffmpeg "$desktop/COPYING.LGPLv2.1" "$desktop/FFMPEG-SOURCE.txt"; \
    else \
      apt-get update; \
      apt-get install -y --no-install-recommends ffmpeg; \
      rm -rf /var/lib/apt/lists/*; \
    fi; \
    rm -rf /tmp/*; \
    /usr/local/lib/snob/snob --version; \
    ffmpeg -hide_banner -version | head -n 1

COPY --chmod=755 snob.sh /usr/local/bin/snob

RUN useradd --create-home --uid 10001 snob \
 && mkdir /data && chown snob:snob /data

# Root until `snob` (snob.sh) hands /data to its user and drops to it.
ENV XDG_CONFIG_HOME=/data/config \
    XDG_DATA_HOME=/data/share \
    SNOB_NO_UPDATE_CHECK=1
VOLUME /data

ENTRYPOINT ["tini", "--", "snob", "--no-keyring"]
CMD ["--help"]
