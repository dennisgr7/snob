# Testing

Which tests to run while working, before a commit and before a pull request, what CI runs,
and the rules every test keeps.

## The flows

`cargo xtask <flow>` (`xtask/`, std-only) is the one way in. `cargo xtask` alone prints the
help, which is the description of record, with measured times. Each flow prints the
commands it runs and stops at the first that fails; `--print` runs nothing.

| When | Flow | What it runs |
|---|---|---|
| While working on a part | `cargo xtask test <part>... [--fast]` | That part's tests: `guards`, `core`, `ig`, `engine`, `mcp`, `cli`, `desktop`, `browser`, `all`. With `--fast`, runs the source-reading guards and unit tests (`--lib --bins`) only, skipping integration and binary-level tests while iterating; **does not replace full `affected` before a commit** |
| Before each commit | `cargo xtask affected [--lint] [--fast]` | Checks `cargo fmt` first (and `apps/desktop`'s when the app is reached), with `--lint` runs `cargo clippy` on the reached crates with CI's flags, then runs the tests the files changed since the merge base can reach (a change to a crate's `tests/` alone, that crate's tests; to `AGENTS.md`, the test holding its list of use cases to `api::entries()`), the source-reading guards, snob-ig's doc tests when snob-ig or snob-core changed, and the app's tests when the app or what it links changed. `--fast` runs `fmt`, guards and unit tests (`--lib --bins`) only while iterating and **does not replace full `affected` before a commit** |
| Before handing over a change a person would see | `cargo xtask verify [cli\|mcp\|browser\|app]` | The real binary against the fake Instagram |
| While a branch is under way | `cargo xtask quick-ci [--no-desktop]` | `ci` but the two lines that build snob as it ships (nextest without `--all-features`, snob-cli's clippy without default features), which CI still runs |
| Before a pull request | `cargo xtask ci [--no-desktop]` | Every line CI runs on this system, in CI's order |
| For a change Linux may take differently | `cargo xtask docker [cli\|desktop]` | The Linux job in a container |
| Reading exports people handed over (not a test) | `cargo xtask telemetry <export>...` | snob-engine's example `telemetry-summary` on them (docs/engine.md, "Reading what people handed over") |

For which flow to pick by area touched, with measured warm and cold times, run
`cargo xtask` and read the `If you touch` table at the bottom of its help
(`xtask/src/main.rs`).

- **Arguments after `--` reach nextest**; a filterset given there narrows the flow's own
  (`(<flow>) & (<yours>)`), never widens it.
- **On a branch far ahead of `dev`, name the base.** The merge base then makes
  `affected` run everything. `cargo xtask affected --base HEAD` runs what the uncommitted
  changes reach, and `--base <the work's first commit>^` what a stretch of work does.
- **A green run is quiet.** nextest's `agent` profile, which the flows use without
  `--browser`, prints a line only for a test that fails, is slow or flaky, the output of
  each failure once at the end, and the summary; the app's tests print a dot per test
  (`--format terse`). `-- --status-level pass` shows every test again.
- **No flow opens a window on the desktop.** The one test binary that starts a headful
  browser, `browser_pipe` (snob-engine), runs each test on Windows in a copy of itself on
  a desktop of its own, which nobody sees, in a job holding every process it starts. A
  watch on the person's desktop fails the test on any window of the job shown there or
  brought to the front, and one on the test's own must hear the login window
  (`tests/browser_pipe/desktop.rs`); so on Windows it runs with the browser-driven tests.
  Elsewhere nothing hides the window: every flow leaves it out unless
  `--open-browser-window` is given, the Linux container runs it on a virtual display,
  and run by hand there, nextest takes `-E 'not binary(browser_pipe)'`. Its login window
  opens on a page the test serves on a loopback port, never Instagram's: the build
  without the `testing` seam cannot point it there, and ignores that test.
- **The app's harness hides its windows on Windows and runs under `xvfb-run` on Linux**,
  with openbox on that display as CI runs it (`tools/ci/with-a-window-manager.sh`). It
  is refused, saying what to install, without `xvfb-run`, `openbox` or `xprop`: without a
  window manager no window is focused and no reel plays. It is refused on macOS, where
  nothing hides it (docs/app.md, "Its tests").
- **It works from anywhere in the repository** except below `apps/desktop` and in
  `fuzz/`.
- **Temporary files**: on Windows what a flow runs keeps its temporary files under
  `target/tmp/xtask`, so a test killed half-way leaves its sandbox where `cargo clean`
  removes it, never on the system's drive. Elsewhere a temporary directory longer than
  50 bytes, as an agent's harness may set, is replaced by `/tmp`: the sockets a test's
  sandbox makes below it would pass the 100 bytes snob takes for a socket's path. A bare
  `cargo nextest` still uses the system's temporary directory.

## Setting up a checkout

`bash tools/setup.sh` gets a checkout, or a new worktree, ready for the flows above: the
toolchain `rust-toolchain.toml` pins, the `cargo-nextest` version `ci.yml` pins, and both
workspaces' dependencies fetched with `--locked`. It is safe to run again, never uses
`sudo` without `--apt`, and never exports `RUSTFLAGS`. `--check` changes nothing and says
what is missing; `--deny` adds `cargo-deny` (minutes to compile); `--web` adds Node and
pnpm for `web/`; `--help` lists the rest.

**On Linux, link with mold.** Linking is most of an incremental build there. `bash
tools/setup.sh --mold` (with `--apt`, it installs mold too) adds to your own
`$CARGO_HOME/config.toml`, never the repository's, a `[target.<host>]` table with
`rustflags = ["-Clink-arg=-fuse-ld=mold"]`, which cargo joins with the repository's
tables. It is the machine's setting, not the project's: nothing of it is committed, and no
`RUSTFLAGS` is exported for it. The first build after it compiles everything again.
Measured on a 4-core ARM64 Linux machine (Raspberry Pi 5; gcc 14, mold 2.37), warm,
against GNU ld: after touching snob-engine, the workspace's tests build in 51 s instead of
93 and the app's in 73 s instead of 179; one test binary relinks in 2.6 s instead of 7.2.
The rebuild took 4.5 minutes for the workspace and 7.5 for the app.

Agent harnesses run the same file when they make a worktree: Cursor through
`.cursor/worktrees.json`, and T3 Code through a project script, set in its settings, with
"run on worktree creation" on. No hook runs it. Each worktree compiles its own `target`
(15 to 25 GB).

## What CI runs

The toolchain is pinned in `rust-toolchain.toml` (`1.100.0`); bump it together with
`tools/ci/Dockerfile`. `rust-version = "1.95"` is the floor for `cargo install --git`.
Everything that resolves dependencies takes `--locked`.

`.github/workflows/ci.yml` (pushes to `main`, `dev` and `feat/desktop-app`, every pull request):

```bash
# lint (ubuntu-latest)
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo clippy -p snob-cli --all-targets --no-default-features --locked -- -D warnings
cargo test --doc -p snob-ig --locked   # its compile-fail tests; nextest runs no doc test
bash packaging/render.sh <version> SHA256SUMS   # then git diff --exit-code on Formula, bucket, packaging/winget

# test: ubuntu-latest, windows-latest, macos-latest; and, off a pull request,
# ubuntu-24.04-arm and windows-11-arm
# Windows and macOS (Linux never compiles their cfg code):
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
SNOB_TEST_REQUIRE_BROWSER=1 cargo nextest run --profile ci --workspace --locked
SNOB_TEST_REQUIRE_BROWSER=1 cargo nextest run --profile ci --workspace --all-features --locked
# Linux, against musl, in a session bus with gnome-keyring unlocked, and the
# archive's ffmpeg installed (Windows and macOS install none yet):
SNOB_TEST_REQUIRE_FFMPEG=1 dbus-run-session -- bash -c '
  set -euo pipefail
  echo "" | gnome-keyring-daemon --unlock --components=secrets
  cargo nextest run --profile ci --workspace --locked --target "$(uname -m)-unknown-linux-musl"
  cargo nextest run --profile ci --workspace --all-features --locked --target "$(uname -m)-unknown-linux-musl"'
```

- **A change confined to `docs/`, `web/` or other Markdown skips the build and test
  matrix**; the source-reading guards still run (`language`, `docs`, `no_seen`,
  `keyring`, `sandbox`, `layers`, `nextest`). `AGENTS.md` and `README.md` count as Rust:
  the code cites one and a test reads the other.
- **The render check is skipped while the version is unreleased**; never hand-edit
  `Formula/`, `bucket/` or `packaging/winget/`.
- **The two ARM runners (`windows-11-arm`, `ubuntu-24.04-arm`) run on pushes, the
  schedule and `workflow_dispatch`, never on a pull request**, in `ci.yml`'s `test` and
  in `desktop.yml`: they are the slowest, and with them a pull request asked for more
  than the account's 20 simultaneous jobs, so all of it queued. What only ARM breaks
  shows on the push to `dev`; `gh workflow run CI --ref <branch>` (or `Desktop`) runs
  all five on a branch beforehand.
- **Of each pair of nextest lines**, the first runs snob as it ships and the second adds
  the `testing` seam and the binary-level tests. They need `cargo-nextest` (`cargo
  install --locked cargo-nextest@0.9.150`, the version CI pins).
- **Job `build`** (pushes only): `cargo build --release --locked --target <triple> -p
  snob-cli` for the five targets, `--version`, a static check of the musl binaries, and
  the `.deb` with `cargo-deb@3.8.0`.
- **Job `ci`** (`CI`) passes when every job of `ci.yml` passed or was skipped: the one
  name of this workflow a branch requires, since a matrix job skipped whole never
  reports under the names its runs have.
- **`supply-chain.yml`** (pushes, pull requests, Mondays): `cargo deny check advisories
  sources licenses`, never a bare `cargo deny check` (`bans` is off on purpose), on the
  root workspace (`deny.toml`) and, in a job of its own, on the app's
  (`--manifest-path apps/desktop/Cargo.toml`, `apps/desktop/deny.toml`: the same policy,
  the app's targets). Every `ignore` in either says why and when it goes. A job each
  reads the fuzzers' lockfile (`--manifest-path fuzz/Cargo.toml`, `advisories sources`:
  `snob-fuzz` is never published and declares no license) and the website's (`pnpm
  audit` in `web/`, which installs nothing). Another runs `zizmor` over
  `.github/workflows/`
  (the action and its version pinned, no code scanning): a finding fails it, and what is
  accepted is in `.github/zizmor.yml`, each with its reason. Locally,
  `zizmor .github/workflows/`; its prebuilt binary is on the project's releases page.
- **Every workflow checkout sets `persist-credentials: false`** (zizmor's `artipacked`),
  but the one job that pushes (`packaging` in `release.yml`); what an event, a matrix
  or a job's output gives a script reaches it through `env:`, never inside it.
- **`weekly.yml`** (Mondays, manual): `feature-powerset` (`cargo hack check --workspace
  --feature-powerset --no-dev-deps` on Linux and Windows, without `--locked`, which
  refuses the lockfile `--no-dev-deps` prunes); `fuzz` (`cargo-fuzz` in `fuzz/`, a
  workspace of its own for the parsers of outside input, built without `testing` under a
  pinned nightly: `cargo +nightly-2026-11-01 fuzz run <target>` on Linux and macOS);
  `mutants` (`cargo mutants --test-tool=nextest -p snob-core -p snob-ig`, report-only, so
  surviving equivalents do not fail CI); and `coverage` (`cargo llvm-cov nextest
  --workspace --all-features --locked` on Windows, which exports LCOV).
- **`desktop.yml`** runs the app's lines (docs/app.md, "Its tests"). On pushes, pull
  requests and default `workflow_dispatch` (`quick`), `harness` splits the five quick
  suites across three parallel jobs per system (`visual`, `behavior accessibility`, and
  `logic privacy` with fmt and clippy) and uploads each group as
  `harness-<os>-<group>`. Nightly schedules (`performance endurance`, plus `--window
  shown` on Windows, with `performance-history.jsonl` in `harness-<os>`) and custom
  `workflow_dispatch` suite runs use `harness-single` (one job per OS). Job `desktop`
  (`Desktop`) summarizes both as one stable check name. A pull request always starts
  the workflow, and job `changes` skips the harness when it touches nothing that builds
  the app (the paths of `push`): `Desktop` then passes at once, so a branch can require
  it of every pull request.
- **A branch requires** `CI`, `Desktop` and the jobs of `supply-chain.yml`, by those
  names (the repository's settings, not a file here): each reports on every pull
  request, whatever it changes.
- **The Rust cache** (`Swatinem/rust-cache`) is saved by pushes to `main`, `dev` and
  `feat/desktop-app` in `ci.yml`, and to `dev` and `feat/desktop-app` in `desktop.yml`
  (the `SAVE_RUST_CACHE` of each): a run restores what its own ref, its pull request's
  base and `main` saved, so a pull request never saves a copy nobody else reads.
  Windows, macOS, `desktop.yml` on Linux and `ci.yml`'s `lint` (shared with `changes`,
  which never saves) keep compiled dependency targets (`desktop.yml` caches both `.` and
  `apps/desktop` so the harness's `snob-cli` build stays warm); Linux `test` jobs set
  `cache-targets: false` (Cargo registry only) and the ARM runners save nothing, since
  no pull request restores it, so every active branch fits inside the repository's 10 GB
  limit. `gh workflow run CI --ref <branch>` or `Desktop --ref
  <branch>` refreshes a branch on demand. Both `ci.yml` and `desktop.yml` set
  `CARGO_PROFILE_DEV_DEBUG=0` (never in `Cargo.toml` or `release.yml`) so CI caches stay
  smaller and linking is faster while local builds keep `line-tables-only`. The `build`
  job has none; `release.yml` never has one (a cache is an input to what ships);
  `weekly.yml` restores one and never saves it (GitHub drops a cache unread for seven
  days, the workflow's own period).
- **Locally**, `cargo xtask ci` runs the lines of this system; on Windows they skip
  `cfg(unix)` code. `bash tools/ci/run.sh` runs the Linux job in Docker, and
  `tools/ci/ci.sh` stays in step with `ci.yml`.
- **Never export `RUSTFLAGS`**: it replaces `.cargo/config.toml` instead of merging,
  silently dropping `+crt-static` and `/Brepro` on Windows. Add a flag to a table there,
  or to a second config file as `release.yml` does.

## The guards

Source-reading tests in `crates/snob-core/tests/` hold the rules that span files. A guard
changes only when the architecture legitimately changes, in the same commit, saying so.
They read `apps/desktop` too, from the root.

| Guard | Holds |
|---|---|
| `layers.rs` | which crate may depend on which, from the manifests: the fronts only on `snob-engine` and `snob-core`, never naming `snob-ig`, `rusqlite` or `keyring-core` (`FORBIDDEN_IN_FRONTS`) nor `reqwest` in builds (`FORBIDDEN_IN_FRONT_BUILDS`); which part of the engine may name which, from its sources; that nothing outside `reels/` and `browser/` names the feed or the play report; and that `apps/desktop/src` names no crossing or filter of its own |
| `fronts.rs` | what a front may still name of the engine's insides: a count per file and name, an upper bound that only goes down; no way to send at all, and none re-exported by the engine outside a test build |
| `documents.rs` | every document of `snob_core::doc` is pinned by a snapshot and offered as its use case says |
| `reasons.rs` | every failure reason is one of `snob_core::doc::error::Reason` |
| `process_state.rs` | every process-wide static, each with its owner and why |
| `no_seen.rs` | nothing marks anything as seen: every known spelling of such a call fails but at its one opening (`OPENINGS`, each spelled once in its one file and used); the story seen and every other spelling none will ever let out are `NEVER_OPENED`. One escape: a test that a seen call is refused may build its spelling from pieces, said so beside it, in test code only |
| `persons_pace.rs` | the person's pace (`Pacer::clear_for_the_person`) is paid in `ask_page`'s arms of the section's asks, the play report and the like alone, and before each file of a reel in `reels/fetch.rs` and `reels/save.rs`; a reel's like is on no path to the write bucket |
| `keyring.rs`, `sandbox.rs` | no test touches the real keyring; no test seam outside the `testing` feature |
| `telemetry.rs` | what snob records holds no name, address, path or free text: `Anonymous` is said only in `anon.rs` and only of the types it lists, every type of `snob_core::telemetry` is declared through `anonymous!` or `closed!` (or is a unit struct or a newtype over an integer), no production line there names `String`, a path, a URL, an account, a secret or a borrowed `&str` outside a reader, every closed set is in `VOCABULARY`, and the engine sends the telemetry file no `INSERT` but those listed, handed no `params![...]` but those listed (integers, tokens, moments, an event's or a skeleton's JSON), from writers that must be where it reads |
| `flags.rs` | a development flag never widens a rule: nothing that owns the pace, the consent, the allowlist, the writes or the Reels feed names the flags (`NEVER_FLAGGED`); every flag is read outside its registry; no flag's id is written but there; and the kind of build is decided, `SNOB_FLAGS` read and a flag resolved in `local::flags` alone |
| `nextest.rs` | the nextest configuration |
| `language.rs` | scans `rs sql md toml yml yaml sh ps1 rb json` for Spanish (escape `i18n-allow`), British spelling (`spelling-allow`), runs of spaces in a sentence in `.rs` (`layout-allow`), and a `snob ...` command to type back containing an at sign (no escape); `.agents/` and `pnpm-lock.yaml` are skipped |
| `docs.rs` | `AGENTS.md` stays under 16,000 bytes and links every file of `docs/`, and no other |

Two more guards live beside the code they hold: `crates/snob-engine/tests/parity.rs`
(every use case is named by every front that offers it, and a front left out says why),
and `crates/snob-cli/tests/parity/` (the command line and the MCP server answer the same
document for the same action).

## Tests

- **Where tests go**: unit tests in `#[cfg(test)] mod tests` at the bottom of the file,
  or, where they outweigh the code, in a `tests.rs` of the module's own (`#[cfg(test)]
  mod tests;`), which every guard reads as test code. Integration tests in
  `crates/<crate>/tests/`, fixtures in `tests/common/`. The app's are in three binaries,
  its window's tests as modules of `apps/desktop/tests/app/` (docs/app.md, "Its tests").
- **A test name is a sentence stating the property**
  (`only_a_walk_against_a_test_server_skips_the_waits`).
- **No test reaches Instagram; never walk a real account's lists without the limiter.**
  HTTP is mocked with `wiremock` or served by the fake Instagram in `testing/fake-ig`
  (`world.rs`). `IgClient::is_live` decides by address: waits are off against a local
  server and on against instagram.com, and no caller can choose otherwise. The tab's
  moment after a page loads is the same (`headless::tab::navigate`): none on a test's
  own server, in a `testing` build alone.
- **No test touches the real keyring** (service `snob-ig`): every `SecretStore::new(` in
  test code has `.with_service(` in the same statement (`keyring.rs` reads the source).
  Binary-level tests use `--sandbox-root`: the file backend, a keyring namespace of its
  own, and every file the run touches under one directory.
- **The `testing` feature** (`snob-cli/testing` -> `snob-engine/testing` ->
  `snob-ig/testing`) is the only seam that points snob elsewhere (`--sandbox-root`,
  `--ig-base-url`, `--through-the-browser`, `point_every_client_at`, `SANDBOX_BASE`,
  `with_page`, and `snob_engine::sandbox`, which confines whichever program runs the
  engine to one directory). A release binary has none of it: `sandbox.rs` fails when a
  seam name appears without `#[cfg(feature = "testing")]` directly above it.
  `--workspace` alone runs no binary-level test; never narrow the CI line with `--test`,
  which skips the bin's own unit tests.
- **A test that starts a job stops it and waits for its lock before its `TempDir`
  drops**, a panic included.
- **Browser tests** skip when no browser starts, fail under
  `SNOB_TEST_REQUIRE_BROWSER=1`, and never run as root. Under nextest each test is a
  process of its own, so they run in parallel (measured on 16 and 4 cores) and the `ci`
  profile retries them, but for those that assert snob sent nothing more after a push-back
  or a stop, which are never retried; CI names each test that passed only on a retry
  (`tools/ci/flaky.sh`). `.config/nextest.toml` serializes the `keyring` group. Under
  `cargo test`, give them `--test-threads=1`.
- **Real-ffmpeg tests** (`crates/snob-engine/tests/ffmpeg_play.rs`, a reel played from
  clips made at test time) skip when no ffmpeg is found and fail under
  `SNOB_TEST_REQUIRE_FFMPEG=1`, which CI sets on the runners it installs one on (Linux,
  and `tools/ci/`); on Windows and macOS they skip on purpose until a pinned build is
  installed there. Every other ffmpeg test uses `common::fake_ffmpeg`.
- **The test that crashes on purpose** (`crates/snob-engine/tests/crash.rs`, a native
  crash's record) crashes a child process of itself, recording into a temporary
  directory; the child keeps no core and, on Windows, shows no error box
  (`SEM_NOGPFAULTERRORBOX`), so no window opens. It is skipped under Miri or a
  sanitizer, which take faults for themselves.
- **A test listens on loopback only**: Windows Firewall asks about any program listening
  elsewhere, and a test binary is a new program every build. The one test that must hold
  a wildcard (`snob-mcp`'s `http.rs`) runs on CI or with `SNOB_TEST_WILDCARD=1`.
- **Property tests** (`proptest`, in each parser's `mod tests`): a parser fed by a
  person, a browser or Instagram is checked never to panic on any input (the release
  profile aborts), with the rules its documentation states. A new parser of outside input
  gets one.
- **Contract snapshots** (`insta`, `.snap` files in `snapshots/` beside the test): one
  fully populated value of each main JSON shape a person, a script, an agent or a webhook
  reads. Every document of `snob_core::doc` has one (`documents.rs`), and so do the
  shapes beside them: an MCP list page, the webhook's payload, a running MCP job
  (`snob_mcp__job__tests__a_running_job_serializes_to_the_contract_shape`), the MCP
  server's base instructions (`snob_mcp__tests__the_base_instructions_are_pinned`) and
  its whole `tools/list`. Not pinned yet: `watch status`, `update`, the monitor's printed
  report (`PRINTED_SCHEMA`) and `status`'s `update` key. A changed `.snap` is a contract
  change (docs/cli.md, "Output contract"): regenerate with `INSTA_UPDATE=always` only on
  purpose, and read its diff. CI fails on a mismatch.
- **Migrations**: the `validate()` tests run the whole chain of both databases.
- **By hand**: `cargo test -p snob-cli --features testing --test headless
  serve_the_fake_world -- --ignored --nocapture` serves the fake Instagram for
  `SNOB_TEST_SERVE_SECS` (`serve_the_website_world` is what `web/video/record.sh`
  records); `cargo test -p snob-fake-ig --test drift -- --ignored --nocapture` compares
  `World` answers against `SNOB_CAPTURES` (or `tools/capture/out`) and prints the
  captures' keys missing from snob's dictionary (`snob_core::telemetry::KEYS`), to be
  appended there; the same file's `every_key_the_fake_answers_is_in_the_dictionary`
  runs with the rest and holds the fake's own keys to it; `tools/parity/tui.sh` diffs
  two builds' views in tmux.
