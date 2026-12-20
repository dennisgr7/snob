#!/usr/bin/env bash
set -euo pipefail

target="$(uname -m)-unknown-linux-musl"

if (( $# == 0 )); then
  cargo fmt --all --check
  cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
  cargo clippy -p snob-cli --all-targets --no-default-features --locked -- -D warnings
  cargo test --doc -p snob-ig --locked
fi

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
