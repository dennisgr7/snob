#!/usr/bin/env bash
# What the container runs: the same commands the Linux lint and test
# jobs run, in the same order, against the same target. Keep this in step with
# .github/workflows/ci.yml -- a local check that drifts from the remote one
# is a check that passes here and fails there.
set -euo pipefail

# The musl target is the container's own architecture. On an ARM64 host the
# image is arm64, its `musl-gcc` is aarch64, and asking for x86_64 fails in
# every C build script -- aws-lc-sys, zstd-sys, libsqlite3-sys -- with
# "unrecognized command-line option '-m64'" before a test binary is ever
# linked, and a test binary of the wrong architecture could only run emulated
# anyway. `aarch64-unknown-linux-musl` is a shipped target, so an ARM64 host
# tests it here as the ARM64 runner does remotely.
target="$(uname -m)-unknown-linux-musl"

cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo clippy -p snob-cli --all-targets --no-default-features --locked -- -D warnings
cargo test --doc -p snob-ig --locked

# The keyring daemon needs a session bus, and the suite needs the daemon:
# without one the secret store falls back to a file and the backend under
# test is not the one users get. Same as CI.
#
# The image installs ffmpeg (Dockerfile), so the tests that play a reel
# through it must run, as on the Linux runners.
export SNOB_TEST_REQUIRE_FFMPEG=1
dbus-run-session -- bash -c '
  set -euo pipefail
  echo "" | gnome-keyring-daemon --unlock --components=secrets
  cargo nextest run --profile ci --workspace --locked --target '"$target"'
  cargo nextest run --profile ci --workspace --all-features --locked --target '"$target"'
'
