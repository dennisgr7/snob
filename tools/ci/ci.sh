#!/usr/bin/env bash
# What the container runs: the Linux lint and test jobs of
# .github/workflows/ci.yml, in the same order, against the same target.
# Keep the commands in step with it: a local check that drifts from the
# remote one passes here and fails there.
#
# **It differs from them on purpose in one way**: the image has a browser
# and the runners none, so here every browser-driven test runs, and must
# (SNOB_TEST_REQUIRE_BROWSER). Each test line is therefore run in two halves
# (the `ci-no-display` and `ci-display` profiles of .config/nextest.toml):
# every test with no display, as on the runner, so a test that needs one
# fails here as it would there; then browser_pipe alone, whose login window
# is never headless, on a display that exists nowhere (Xvfb).
#
# And in a second: its second test line runs every test with the seam, where
# the runner's runs only those the first did not (`cargo xtask seam`), which
# knows nothing of the two halves.
#
# Arguments are nextest's, and run one part alone: the test line with every
# feature, and no lint (`bash tools/ci/run.sh -E 'binary(headless)'`); a
# filterset narrows both halves.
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
# test is not the one users get. Same as CI. The image installs ffmpeg and
# Chromium (Dockerfile), so the tests that play a reel through one and those
# driven through the other must run.
export SNOB_TEST_REQUIRE_FFMPEG=1
export SNOB_TEST_REQUIRE_BROWSER=1
unset DISPLAY WAYLAND_DISPLAY
dbus-run-session -- bash -c '
  set -euo pipefail
  echo "" | gnome-keyring-daemon --unlock --components=secrets
  target="$1"
  shift
  # One line, in its two halves. With arguments given, a half they leave
  # empty is said and goes on, and both left empty fail (nextest exits 4
  # when it runs no test), so a mistyped filterset is not a pass.
  line() {
    local half status empty=0 wrap
    for half in no-display display; do
      wrap=()
      [[ $half == display ]] && wrap=(xvfb-run -a)
      status=0
      "${wrap[@]}" cargo nextest run --profile "ci-$half" --workspace --locked \
        --target "$target" "${features[@]}" --no-tests=fail "$@" || status=$?
      if (( status == 4 && $# )); then
        echo "tools/ci: no test of the ci-$half half matches the arguments" >&2
        empty=$((empty + 1))
      elif (( status )); then
        return "$status"
      fi
    done
    if (( empty == 2 )); then
      echo "tools/ci: no test matches the arguments" >&2
      return 4
    fi
  }
  if (( $# == 0 )); then
    features=()
    line
  fi
  features=(--all-features)
  line "$@"
' ci "$target" "$@"
