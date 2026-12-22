#!/usr/bin/env bash
set -euo pipefail

usage() {
  cat <<'EOF'
tools/setup.sh [--apt] [--check] [--no-desktop] [--deny] [--mold]
               [--install-rustup]

  --apt             run `sudo apt-get install` for the Linux packages the app
                    needs; without it they are only listed
  --check           change nothing; exit 1 when something is missing
  --no-desktop      leave apps/desktop out (its packages and its fetch)
  --deny            also install cargo-deny, which CI's supply-chain check
                    runs (it compiles for minutes)
  --mold            Linux: link this machine's builds with mold, in your own
                    $CARGO_HOME/config.toml (never the repository's); with
                    --apt it installs mold too. The first build after it
                    compiles everything again. docs/testing.md has the numbers
  --install-rustup  fetch rustup from https://sh.rustup.rs when there is none
EOF
}

APT=0 CHECK=0 DESKTOP=1 DENY=0 MOLD=0 GET_RUSTUP=0
for arg in "$@"; do
  case "$arg" in
    --apt) APT=1 ;;
    --check) CHECK=1 ;;
    --no-desktop) DESKTOP=0 ;;
    --deny) DENY=1 ;;
    --mold) MOLD=1 ;;
    --install-rustup) GET_RUSTUP=1 ;;
    -h|--help) usage; exit 0 ;;
    *) printf 'setup.sh: no option "%s"\n' "$arg" >&2; usage >&2; exit 2 ;;
  esac
done

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$here"
while [[ ! -f "$root/rust-toolchain.toml" && "$root" != "/" ]]; do
  root="$(dirname "$root")"
done
if [[ ! -f "$root/rust-toolchain.toml" ]]; then
  root="$(git rev-parse --show-toplevel 2>/dev/null || true)"
fi
if [[ -z "$root" || ! -f "$root/rust-toolchain.toml" ]]; then
  echo "setup.sh: not inside the snob repository" >&2
  exit 2
fi
cd "$root"

if [[ -n "${RUSTFLAGS:-}" || -n "${CARGO_ENCODED_RUSTFLAGS:-}" ]]; then
  echo "setup.sh: RUSTFLAGS is set; ignoring it here, and unset it for cargo builds" >&2
  unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS
fi

export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$HOME/.local/bin:$PATH"
os="$(uname -s)"
arch="$(uname -m)"
missing=0
started=$SECONDS

step() { printf '\n==> %s\n' "$*"; }
ok() { printf '    ok       %s\n' "$*"; }
did() { printf '    done     %s\n' "$*"; }
skip() { printf '    skipped  %s\n' "$*"; }
lack() { printf '    MISSING  %s\n' "$*"; missing=1; }
have() { command -v "$1" >/dev/null 2>&1; }

step "Rust toolchain (rust-toolchain.toml)"
if ! have rustup; then
  if (( GET_RUSTUP && ! CHECK )); then
    curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs \
      | sh -s -- -y --profile minimal --default-toolchain none
    export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
    did "installed rustup"
  else
    lack "rustup (rerun with --install-rustup, or see https://rustup.rs)"
  fi
fi
if have rustup; then
  ready() {
    rustup show active-toolchain >/dev/null 2>&1 \
      && cargo fmt --version >/dev/null 2>&1 \
      && cargo clippy --version >/dev/null 2>&1
  }
  if ready; then
    ok "$(rustc --version)"
  elif (( CHECK )); then
    lack "the pinned toolchain or its rustfmt and clippy"
  else
    rustup toolchain install --profile minimal
    did "$(rustc --version)"
  fi
fi

step "cargo-nextest"
want="$(grep -oE 'cargo-nextest@[0-9]+\.[0-9]+\.[0-9]+' .github/workflows/ci.yml | head -n1 | cut -d@ -f2 || true)"
have_nextest="$(cargo nextest --version 2>/dev/null | head -n1 | awk '{print $2}' || true)"
if [[ -z "$want" ]]; then
  lack "no cargo-nextest version found in .github/workflows/ci.yml"
elif [[ "$have_nextest" == "$want" ]]; then
  ok "cargo-nextest $want"
elif (( CHECK )); then
  lack "cargo-nextest $want (found: ${have_nextest:-none})"
else
  case "$os-$arch" in
    Linux-x86_64) plat=linux-musl ;;
    Linux-aarch64|Linux-arm64) plat=linux-arm-musl ;;
    Darwin-*) plat=mac ;;
    *) plat= ;;
  esac
  dest="${CARGO_HOME:-$HOME/.cargo}/bin"
  mkdir -p "$dest"
  if [[ -n "$plat" ]] && curl -fsSL "https://get.nexte.st/$want/$plat" | tar -xzf - -C "$dest" cargo-nextest 2>/dev/null; then
    did "cargo-nextest $want, prebuilt"
  else
    cargo install --locked "cargo-nextest@$want"
    did "cargo-nextest $want, compiled"
  fi
fi

step "cargo-deny"
if have cargo-deny; then
  ok "$(cargo deny --version)"
elif (( ! DENY )); then
  skip "not installed; --deny installs it"
elif (( CHECK )); then
  lack "cargo-deny"
else
  cargo install --locked cargo-deny
  did "$(cargo deny --version)"
fi

if [[ "$os" == "Linux" ]]; then
  step "System packages"
  if have cc; then ok "a C compiler: $(command -v cc)"; else lack "a C compiler (build-essential)"; fi
  if (( DESKTOP )) && have dpkg && [[ -f tools/ci/desktop.Dockerfile ]]; then
    wanted="$(awk '
      /apt-get install/ { on = 1; sub(/.*--no-install-recommends/, "") }
      on { line = $0; sub(/\\$/, "", line); n = split(line, w, " ")
           for (i = 1; i <= n; i++) print w[i]
           if ($0 !~ /\\$/) on = 0 }' tools/ci/desktop.Dockerfile | grep -E '^(lib|mesa-)' || true)"
    absent=()
    for pkg in $wanted; do dpkg -s "$pkg" >/dev/null 2>&1 || absent+=("$pkg"); done
    if (( ${#absent[@]} == 0 )); then
      ok "the app's libraries are installed"
    elif (( APT && ! CHECK )); then
      sudo apt-get update
      sudo apt-get install -y --no-install-recommends "${absent[@]}"
      did "installed ${#absent[@]} packages"
    else
      skip "not installed under the names CI's image uses (--apt installs them): ${absent[*]}"
    fi
  elif (( DESKTOP )); then
    skip "no dpkg here; see tools/ci/desktop.Dockerfile for what the app links"
  fi
  for tool in ffmpeg xvfb-run openbox xprop; do
    if have "$tool"; then ok "optional: $tool"; else skip "optional, not installed: $tool"; fi
  done
  if have chromium || have chromium-browser || have google-chrome; then
    ok "optional: a Chromium-based browser"
  else
    skip "optional, not installed: a Chromium-based browser (browser tests skip)"
  fi
elif [[ "$os" == "Darwin" ]]; then
  step "System packages"
  if xcode-select -p >/dev/null 2>&1; then ok "Xcode command line tools"; else lack "xcode-select --install"; fi
fi

if (( MOLD )); then
  step "mold (--mold)"
  user_config="${CARGO_HOME:-$HOME/.cargo}/config.toml"
  host="$(rustc -vV 2>/dev/null | sed -n 's/^host: //p')"
  if [[ "$os" != "Linux" ]]; then
    skip "Linux only"
  elif grep -qF 'fuse-ld=mold' "$user_config" 2>/dev/null; then
    ok "$user_config links with mold"
  elif [[ -z "$host" ]]; then
    lack "no rustc to name this machine's target with"
  else
    if ! have mold && (( APT && ! CHECK )); then
      sudo apt-get install -y --no-install-recommends mold
    fi
    if ! have mold; then
      lack "mold (--apt installs it)"
    elif (( CHECK )); then
      lack "$user_config does not link with mold yet"
    elif grep -qF "[target.$host]" "$user_config" 2>/dev/null; then
      lack "$user_config has a [target.$host] table already: add -Clink-arg=-fuse-ld=mold to its rustflags yourself"
    else
      mkdir -p "$(dirname "$user_config")"
      printf '\n# Link with mold on this machine (snob tools/setup.sh --mold).\n[target.%s]\nrustflags = ["-Clink-arg=-fuse-ld=mold"]\n' \
        "$host" >> "$user_config"
      did "$user_config links $host with mold $(mold --version | awk '{print $2}')"
    fi
  fi
fi

step "Cargo dependencies (--locked)"
if (( CHECK )); then
  skip "--check fetches nothing"
else
  if have rustup && ready; then
    cargo fetch --locked
    did "workspace at the root"
    if (( DESKTOP )); then
      (cd apps/desktop && cargo fetch --locked)
      did "apps/desktop, its own Cargo.lock"
    fi
  else
    lack "no toolchain to fetch with"
  fi
fi

printf '\n'
if (( missing )); then
  printf 'setup.sh: not ready (%ds). Fix the lines marked MISSING and run it again.\n' "$((SECONDS - started))"
  exit 1
fi
printf 'setup.sh: ready (%ds).\n' "$((SECONDS - started))"
cat <<'EOF'
  while working   cargo xtask test <part>
  before a commit cargo xtask affected
  `cargo xtask` lists every flow; docs/testing.md says when to use each.
EOF
