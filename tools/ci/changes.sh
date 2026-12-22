#!/usr/bin/env bash
set -euo pipefail

usage="usage: tools/ci/changes.sh ci|desktop <event> [<base>] | --self-test"

root_reach() {
  case "$1" in
    AGENTS.md|docs/user/watch.md) echo linux ;;
    docs/*|LICENSE|.gitignore|.gitattributes|*.md) echo docs ;;
    .github/workflows/ci.yml|tools/ci/flaky.sh) echo every ;;
    .github/*|fuzz/*) echo guards ;;
    packaging/*|Formula/*|bucket/*|tools/*|deny.toml) echo linux ;;
    *) echo every ;;
  esac
}

app_reach() {
  if [[ "$1" =~ ^(crates|testing)/[^/]+/tests/ ]]; then
    echo none
    return
  fi
  case "$1" in
    crates/snob-cli/*|crates/snob-mcp/*) echo beside ;;
    apps/desktop/*|crates/*|testing/*) echo whole ;;
    Cargo.toml|rust-toolchain.toml|.cargo/*) echo whole ;;
    tools/ci/desktop*|tools/ci/with-a-window-manager.sh) echo whole ;;
    .github/workflows/desktop.yml) echo whole ;;
    *) echo none ;;
  esac
}

ci() {
  local event="$1" path reach rust=false every=false
  local three='["ubuntu-latest","windows-latest","macos-latest"]'
  local five='["ubuntu-latest","ubuntu-24.04-arm","windows-latest","windows-11-arm","macos-latest"]'
  while IFS= read -r path; do
    [[ -n "$path" ]] || continue
    reach="$(root_reach "$path")"
    case "$reach" in
      docs) ;;
      guards) [[ "$event" == pull_request ]] || rust=true ;;
      linux) rust=true ;;
      *) rust=true every=true ;;
    esac
  done
  echo "rust=$rust"
  if [[ "$event" != pull_request ]]; then
    echo "systems=$five"
  elif [[ "$every" == true ]]; then
    echo "systems=$three"
  else
    echo 'systems=["ubuntu-latest"]'
  fi
}

group() {
  printf '{"os":"%s","group":"%s","suites":"%s","lints":%s}' "$@"
}

desktop() {
  local event="$1" path reach app=none jobs=() os systems
  while IFS= read -r path; do
    [[ -n "$path" ]] || continue
    reach="$(app_reach "$path")"
    if [[ "$reach" == whole ]]; then
      app=whole
    elif [[ "$reach" == beside && "$app" == none ]]; then
      app=beside
    fi
  done
  [[ "$event" == pull_request ]] || app=whole
  if [[ "$app" == whole ]]; then
    systems=(windows-latest ubuntu-latest)
    [[ "$event" == pull_request ]] || systems+=(windows-11-arm ubuntu-24.04-arm)
    for os in "${systems[@]}"; do
      jobs+=("$(group "$os" visual visual false)")
      jobs+=("$(group "$os" behavior-accessibility "behavior accessibility" false)")
      jobs+=("$(group "$os" logic-privacy "logic privacy" true)")
    done
    jobs+=("$(group macos-latest quick quick true)")
  else
    jobs+=("$(group ubuntu-latest behavior-accessibility "behavior accessibility" false)")
  fi
  echo "app=$app"
  (IFS=,; echo "harness=[${jobs[*]}]")
}

self_test() {
  local failed=0 workflow event paths want got
  while IFS='|' read -r workflow event paths want; do
    got="$(tr ' ' '\n' <<<"$paths" | "$workflow" "$event" | summary)"
    if [[ "$got" != "$want" ]]; then
      echo "self-test: $workflow on $event of '$paths': expected '$want', got '$got'" >&2
      failed=1
    fi
  done <<'SAMPLES'
ci|pull_request|docs/engine.md README.md|rust=false ubuntu-latest
ci|pull_request|.github/workflows/release.yml fuzz/Cargo.lock|rust=false ubuntu-latest
ci|pull_request|AGENTS.md|rust=true ubuntu-latest
ci|pull_request|docs/user/watch.md|rust=true ubuntu-latest
ci|pull_request|apps/desktop/src/main.rs docs/app.md|rust=true ubuntu-latest windows-latest macos-latest
ci|pull_request|packaging/render.sh|rust=true ubuntu-latest
ci|pull_request|.github/workflows/ci.yml|rust=true ubuntu-latest windows-latest macos-latest
ci|pull_request|docs/cli.md crates/snob-cli/src/main.rs|rust=true ubuntu-latest windows-latest macos-latest
ci|pull_request|apps/desktop/src/main.rs crates/snob-core/tests/layers.rs|rust=true ubuntu-latest windows-latest macos-latest
ci|pull_request|Cargo.lock|rust=true ubuntu-latest windows-latest macos-latest
ci|pull_request|something-new/file|rust=true ubuntu-latest windows-latest macos-latest
ci|push|docs/engine.md|rust=false ubuntu-latest ubuntu-24.04-arm windows-latest windows-11-arm macos-latest
ci|push|.github/workflows/release.yml|rust=true ubuntu-latest ubuntu-24.04-arm windows-latest windows-11-arm macos-latest
ci|push|apps/desktop/src/main.rs|rust=true ubuntu-latest ubuntu-24.04-arm windows-latest windows-11-arm macos-latest
desktop|pull_request|docs/app.md .github/workflows/ci.yml Cargo.lock|app=none ubuntu-latest:behavior-accessibility
desktop|pull_request|crates/snob-engine/tests/login.rs|app=none ubuntu-latest:behavior-accessibility
desktop|pull_request|crates/snob-cli/src/main.rs crates/snob-mcp/src/lib.rs|app=beside ubuntu-latest:behavior-accessibility
desktop|pull_request|crates/snob-ig/src/tests/x.rs|app=whole windows-latest:visual windows-latest:behavior-accessibility windows-latest:logic-privacy ubuntu-latest:visual ubuntu-latest:behavior-accessibility ubuntu-latest:logic-privacy macos-latest:quick
desktop|pull_request|apps/desktop/tests/approved/linux/home.png|app=whole windows-latest:visual windows-latest:behavior-accessibility windows-latest:logic-privacy ubuntu-latest:visual ubuntu-latest:behavior-accessibility ubuntu-latest:logic-privacy macos-latest:quick
desktop|pull_request|apps/desktop/locales/en/app.ftl crates/snob-cli/src/main.rs|app=whole windows-latest:visual windows-latest:behavior-accessibility windows-latest:logic-privacy ubuntu-latest:visual ubuntu-latest:behavior-accessibility ubuntu-latest:logic-privacy macos-latest:quick
desktop|push|crates/snob-cli/src/main.rs|app=whole windows-latest:visual windows-latest:behavior-accessibility windows-latest:logic-privacy ubuntu-latest:visual ubuntu-latest:behavior-accessibility ubuntu-latest:logic-privacy windows-11-arm:visual windows-11-arm:behavior-accessibility windows-11-arm:logic-privacy ubuntu-24.04-arm:visual ubuntu-24.04-arm:behavior-accessibility ubuntu-24.04-arm:logic-privacy macos-latest:quick
SAMPLES
  if [[ "$failed" -ne 0 ]]; then
    exit 1
  fi
  echo "self-test: ok"
}

summary() {
  sed -E \
    -e 's/^(systems|harness)=\[(.*)\]$/\2/' \
    -e 's/\{"os":"([^"]*)","group":"([^"]*)","suites":"[^"]*","lints":[a-z]*\}/\1:\2/g' \
    -e 's/"//g' -e 's/,/ /g' | paste -sd ' ' -
}

if [[ "${1:-}" == --self-test ]]; then
  self_test
  exit 0
fi

workflow="${1:?$usage}"
event="${2:?$usage}"
base="${3:-}"
case "$workflow" in
  ci|desktop) ;;
  *) echo "$usage" >&2; exit 2 ;;
esac

if [[ "$event" == pull_request ]] && git rev-parse --verify --quiet 'HEAD^2' >/dev/null; then
  base="$(git rev-parse 'HEAD^1')"
fi
changed=""
if [[ -n "$base" ]] && git cat-file -e "$base^{commit}" 2>/dev/null; then
  changed="$(git diff --name-only --no-renames "$base" HEAD)"
fi
if [[ -z "$changed" ]]; then
  changed="crates/unknown"
fi
printf 'changed:\n%s\n' "$changed" >&2
"$workflow" "$event" <<<"$changed"
