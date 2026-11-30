#!/usr/bin/env bash
# What the desktop app's container runs: the Linux lines of
# .github/workflows/desktop.yml, in the same order. Keep the two in step:
# the window manager below is the one line the workflow does not have yet.
#
# Arguments go to the harness in place of `quick`: `bash tools/ci/run-desktop.sh
# behavior` runs one suite.
set -euo pipefail
cd /src/apps/desktop

cargo fmt --check
cargo clippy --all-targets --features testing --locked -- -D warnings
cargo clippy --all-targets --locked -- -D warnings

# A display that exists nowhere, with Mesa's Vulkan on the CPU under it, and
# a window manager on it, which focuses each window as it opens: the app
# plays a reel only while its window is looked at. What the run writes stays
# in the container's own target directory: a scenario's root holds a socket,
# which a directory shared with a Windows host cannot.
(( $# )) || set -- quick
# What openbox says is kept, and printed when it does not answer.
xvfb-run -a bash -c '
  said=$(mktemp)
  openbox --sm-disable >/dev/null 2>"$said" &
  for _ in $(seq 100); do
    xprop -root _NET_SUPPORTING_WM_CHECK 2>/dev/null | grep -q "window id" && exec "$@"
    sleep 0.1
  done
  echo "tools/ci: no window manager answered on the display in 10 s; openbox said:" >&2
  cat "$said" >&2
  exit 1' with-a-window-manager \
  cargo run --quiet --locked --features testing --example harness -- "$@"
