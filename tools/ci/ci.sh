#!/usr/bin/env bash
# What the container runs: the same commands the Linux lint and test
# jobs run, in the same order, against the same target. Keep this in step with
# .github/workflows/ci.yml -- a local check that drifts from the remote one
# is a check that passes here and fails there.
#
# Arguments are nextest's, and run one part alone: the test line with every
# feature, and no lint (`bash tools/ci/run.sh -E 'binary(headless)'`).
set -euo pipefail

# The musl target is the container's own architecture. On an ARM64 host the
# image is arm64, its `musl-gcc` is aarch64, and asking for x86_64 fails in
# every C build script -- aws-lc-sys, zstd-sys, libsqlite3-sys -- with
# "unrecognized command-line option '-m64'" before a test binary is ever
# linked, and a test binary of the wrong architecture could only run emulated
# anyway. `aarch64-unknown-linux-musl` is a shipped target, so an ARM64 host
# tests it here as the ARM64 runner does remotely.
target="$(uname -m)-unknown-linux-musl"

if (( $# == 0 )); then
  cargo fmt --all --check
  cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
  cargo clippy -p snob-cli --all-targets --no-default-features --locked -- -D warnings
  cargo test --doc -p snob-ig --locked
fi

# The keyring daemon needs a session bus, and the suite needs the daemon:
# without one the secret store falls back to a file and the backend under
# test is not the one users get. Same as CI.
#
# The image installs ffmpeg and Chromium (Dockerfile), so the tests that play
# a reel through one and those driven through the other must run. **Here
# the browser is required where the Linux runners have none**: a browser
# that does not start fails the run instead of skipping its tests. The
# login window is never headless, so the suite runs on a display that
# exists nowhere (Xvfb).
export SNOB_TEST_REQUIRE_FFMPEG=1
export SNOB_TEST_REQUIRE_BROWSER=1
dbus-run-session -- xvfb-run -a bash -c '
  set -euo pipefail
  echo "" | gnome-keyring-daemon --unlock --components=secrets
  target="$1"
  shift
  if (( $# == 0 )); then
    cargo nextest run --profile ci --workspace --locked --target "$target"
  fi
  cargo nextest run --profile ci --workspace --all-features --locked --target "$target" "$@"
' ci "$target" "$@"
