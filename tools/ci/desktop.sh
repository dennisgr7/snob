#!/usr/bin/env bash
set -euo pipefail
cd /src/apps/desktop

cargo fmt --check
cargo clippy --all-targets --features testing --locked -- -D warnings
cargo clippy --all-targets --locked -- -D warnings

(( $# )) || set -- quick
xvfb-run -a bash ../../tools/ci/with-a-window-manager.sh \
  cargo run --quiet --locked --features testing --example harness -- "$@"
