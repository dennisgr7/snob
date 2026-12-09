#!/usr/bin/env bash
# Gets a checkout ready to program in: the pinned compiler, the test runner,
# every dependency of both workspaces fetched, and the skills of .agents/skills
# linked where Claude Code reads them. Safe to run again; a second
# run only checks. It never uses sudo unless given --apt, never opens a window,
# never touches a browser or the keyring, and never exports RUSTFLAGS.
#
#     bash tools/setup.sh              the Rust side, both workspaces
#     bash tools/setup.sh --web        and the website (Node and pnpm)
#     bash tools/setup.sh --check      change nothing, say what is missing
#
# `bash tools/setup.sh --help` lists the rest. Agent harnesses that set up a
# new worktree (Cursor's .cursor/worktrees.json, T3 Code's project scripts)
# run this same file; docs/testing.md says how.
set -euo pipefail

usage() {
  cat <<'EOF'
tools/setup.sh [--web] [--apt] [--check] [--no-desktop] [--deny] [--mold]
               [--install-rustup] [--install-node] [--persist-path]

  --web             also set up web/: Node (web/.node-version) and pnpm
                    (packageManager in web/package.json) through Corepack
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
  --install-node    with --web, unpack the pinned Node under
                    ~/.cache/snob-setup when the Node on PATH differs
  --persist-path    append one PATH line to ~/.bashrc so later shells find
                    the Node above and the pnpm shims (for machines made
                    only to work here, such as a cloud agent's)
EOF
}

WEB=0 APT=0 CHECK=0 DESKTOP=1 DENY=0 MOLD=0 GET_RUSTUP=0 GET_NODE=0 PERSIST=0
for arg in "$@"; do
  case "$arg" in
    --web) WEB=1 ;;
    --apt) APT=1 ;;
    --check) CHECK=1 ;;
    --no-desktop) DESKTOP=0 ;;
    --deny) DENY=1 ;;
    --mold) MOLD=1 ;;
    --install-rustup) GET_RUSTUP=1 ;;
    --install-node) GET_NODE=1 ;;
    --persist-path) PERSIST=1 ;;
    -h|--help) usage; exit 0 ;;
    *) printf 'setup.sh: no option "%s"\n' "$arg" >&2; usage >&2; exit 2 ;;
  esac
done

# The repository root is the nearest parent holding rust-toolchain.toml, so the
# script works from the root and from tools/; failing that, the checkout the
# shell stands in.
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

# A RUSTFLAGS in the environment replaces .cargo/config.toml (AGENTS.md rule 14).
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

sha256_of() {
  if have sha256sum; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi
}

# 1. The compiler, pinned by rust-toolchain.toml, with rustfmt and clippy.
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

# 2. cargo-nextest, at the version ci.yml pins (the one place it is written).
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

# 3. cargo-deny: supply-chain.yml runs `cargo deny check advisories sources licenses`.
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

# 4. Linux packages the app links, read from the image CI builds it in.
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
      # Not a failure: distributions name some of these differently (Debian's
      # libfontconfig-dev for libfontconfig1-dev), and the app may build without them.
      skip "not installed under the names CI's image uses (--apt installs them): ${absent[*]}"
    fi
  elif (( DESKTOP )); then
    skip "no dpkg here; see tools/ci/desktop.Dockerfile for what the app links"
  fi
  # Tools some tests use and skip without; nothing here is required. The
  # harness's step of `cargo xtask ci` asks for the last three
  # (tools/ci/with-a-window-manager.sh).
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

# 4b. mold as this machine's linker, asked for alone: a table of the user's
# cargo configuration, which cargo joins with the repository's (RUSTFLAGS
# would replace it).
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

# 5. Dependencies of both workspaces, from their lockfiles only.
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

# 6. The website: Node from web/.node-version, pnpm through Corepack.
if (( WEB )); then
  step "web/ (Node and pnpm)"
  node_want="$(tr -d '[:space:]' < web/.node-version)"
  pnpm_want="$(sed -n 's/.*"packageManager": *"pnpm@\([^"]*\)".*/\1/p' web/package.json | head -n1)"
  if [[ "$(node --version 2>/dev/null || true)" == "v$node_want" ]]; then
    ok "node v$node_want"
  elif (( GET_NODE && ! CHECK )); then
    case "$os-$arch" in
      Linux-x86_64) np=linux-x64 ;;
      Linux-aarch64|Linux-arm64) np=linux-arm64 ;;
      Darwin-arm64) np=darwin-arm64 ;;
      Darwin-x86_64) np=darwin-x64 ;;
      MINGW*-x86_64|MSYS*-x86_64) np=win-x64 ;;
      *) np= ;;
    esac
    if [[ -z "$np" ]]; then
      lack "no Node build for $os-$arch"
    else
      cache="${XDG_CACHE_HOME:-$HOME/.cache}/snob-setup"
      dir="$cache/node-v$node_want-$np"
      # Windows' archive is a zip with node.exe at its top, not under bin/.
      case "$np" in
        win-*) archive="node-v$node_want-$np.zip"; node_bin="$dir" ;;
        *) archive="node-v$node_want-$np.tar.gz"; node_bin="$dir/bin" ;;
      esac
      if [[ ! -x "$node_bin/node" && ! -x "$node_bin/node.exe" ]]; then
        tmp="$(mktemp -d)"
        base="https://nodejs.org/dist/v$node_want"
        curl -fsSL "$base/$archive" -o "$tmp/$archive"
        curl -fsSL "$base/SHASUMS256.txt" -o "$tmp/SHASUMS256.txt"
        expected="$(grep " $archive\$" "$tmp/SHASUMS256.txt" | cut -d' ' -f1)"
        [[ -n "$expected" && "$(sha256_of "$tmp/$archive")" == "$expected" ]] \
          || { rm -rf "$tmp"; echo "setup.sh: Node checksum mismatch" >&2; exit 1; }
        mkdir -p "$dir"
        case "$np" in
          win-*)
            unzip -q "$tmp/$archive" -d "$tmp"
            cp -R "$tmp/node-v$node_want-$np/." "$dir/"
            ;;
          *) tar -xzf "$tmp/$archive" -C "$dir" --strip-components=1 ;;
        esac
        rm -rf "$tmp"
        did "unpacked node v$node_want into $dir"
      fi
      # A drive letter's colon would split the entry in two.
      if have cygpath; then node_bin="$(cygpath -u "$node_bin")"; fi
      export PATH="$node_bin:$PATH"
      if [[ "$(node --version 2>/dev/null || true)" == "v$node_want" ]]; then
        ok "node v$node_want from $dir (add $node_bin to PATH to keep it)"
      else
        lack "node v$node_want: unpacked into $dir, but PATH still finds $(node --version 2>/dev/null || echo none)"
      fi
    fi
  else
    lack "node v$node_want (found: $(node --version 2>/dev/null || echo none)); rerun with --install-node"
  fi
  if have node && [[ "$(node --version)" == "v$node_want" ]]; then
    if (( CHECK )); then
      if have pnpm; then ok "pnpm $(pnpm --version) on PATH (want $pnpm_want)"; else lack "pnpm $pnpm_want"; fi
    else
      # The shims go to ~/.local/bin, so no root is needed wherever Node lives.
      mkdir -p "$HOME/.local/bin"
      corepack enable --install-directory "$HOME/.local/bin"
      export COREPACK_ENABLE_DOWNLOAD_PROMPT=0
      (cd web && pnpm install --frozen-lockfile)
      if (( PERSIST )); then
        line="export PATH=\"$HOME/.local/bin:${node_bin:+$node_bin:}\$PATH\" # snob setup.sh"
        grep -qF '# snob setup.sh' "$HOME/.bashrc" 2>/dev/null || printf '%s\n' "$line" >> "$HOME/.bashrc"
      fi
      did "pnpm $pnpm_want, web/ installed from pnpm-lock.yaml"
      skip "Playwright's browser is never fetched here: pnpm exec playwright install chromium"
    fi
  fi
fi

# 7. The skills of .agents/skills, linked where Claude Code looks for them.
# .claude/ is ignored, so each checkout links its own. A Windows junction holds
# an absolute path: one left pointing at a checkout that moved is linked again.
step "Skills for Claude Code (.claude/skills)"
if [[ ! -d .agents/skills ]]; then
  skip "no .agents/skills"
else
  for skill in .agents/skills/*/; do
    name="$(basename "$skill")"
    link=".claude/skills/$name"
    if [[ -f "$link/SKILL.md" ]]; then
      ok "$name"
    elif (( CHECK )); then
      skip "$name is not linked; --check links nothing"
    else
      mkdir -p .claude/skills
      case "$os" in
        MINGW*|MSYS*|CYGWIN*)
          # rmdir takes a junction away and never what it points at.
          if [[ -e "$link" || -L "$link" ]]; then
            cmd //c rmdir "$(cygpath -w "$link")" >/dev/null
          fi
          cmd //c mklink //J "$(cygpath -w "$link")" "$(cygpath -w "$root/.agents/skills/$name")" >/dev/null
          ;;
        *) ln -sfn "../../.agents/skills/$name" "$link" ;;
      esac
      did "$name"
    fi
  done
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
