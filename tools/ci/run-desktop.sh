#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
source tools/ci/volumes.sh

root="$(pwd -W 2>/dev/null || pwd)"
export MSYS_NO_PATHCONV=1

read -r mem_bytes cpus < <(docker info --format '{{.MemTotal}} {{.NCPU}}')
jobs=$(( mem_bytes / (2 * 1024 * 1024 * 1024) ))
(( jobs < 1 )) && jobs=1
(( jobs > cpus )) && jobs=$cpus

docker build -q -t snob-ci tools/ci >/dev/null
docker build -q -t snob-ci-desktop -f tools/ci/desktop.Dockerfile tools/ci >/dev/null
own_volumes snob-ci-desktop snob-ci-cargo:/cargo snob-ci-target-desktop:/target-desktop
mapfile -t browser < <(browser_options "$root")
exec docker run --rm \
    -e CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-$jobs}" \
    "${browser[@]}" \
    -v "$root:/src" \
    -v snob-ci-cargo:/cargo \
    -v snob-ci-target-desktop:/target-desktop \
    snob-ci-desktop bash /src/tools/ci/desktop.sh "$@"
