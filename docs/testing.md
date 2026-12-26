# Testing

## The flows

`cargo xtask` is the one way in and its help is the description of record, with measured
times and an `If you touch` table. Pick the cheapest flow that can see your change:
`test <part> --fast` while iterating (it skips integration and binary-level tests, so it
never replaces `affected`), `affected` before each commit (`--lint` adds CI's clippy),
`verify` before handing over what a person would see, `quick-ci` while a branch is under
way (it leaves out the two lines that build snob as it ships, which CI still runs, so run
`ci` after touching default features), `ci` before a pull request, and `docker` only for a
change Linux may take differently.

`affected` runs the app's tests when the app, a crate it links or what builds both changed,
and only the harness's own when nothing of the app changed but `examples/harness/` and the
pictures it compares (`tests/approved/`): the app's library and `tests/` name neither.
`affected`, `ci` and `quick-ci` build the app's tests beside the workspace's last test build
when each workspace has a target directory of its own (not under one `CARGO_TARGET_DIR`,
where each would wait on the other's lock), and run every test one after the other as
before: the app's tests are slowed by load, and nextest takes every thread.

## Setting up a checkout

`bash tools/setup.sh --help` is the description of what it sets up.

Linking is most of an incremental build on Linux, and `--mold` roughly halves it. Measured
on a 4-core ARM64 Linux machine (gcc 14, mold 2.37), warm, against GNU ld: after touching
snob-engine, the workspace's tests build in 51 s instead of 93 and the app's in 73 s
instead of 179; one test binary relinks in 2.6 s instead of 7.2.

A tool that makes a worktree runs the same file when it is told to: Cursor does through
`.cursor/worktrees.json`. No git hook runs it. Each worktree compiles its own `target`
(15 to 25 GB).

## What CI runs

- Bump `rust-toolchain.toml`'s channel together with `tools/ci/Dockerfile`, and the
  `cargo-nextest` pin together in `ci.yml`, `weekly.yml` and the Dockerfile.
- `tools/ci/ci.sh` stays in step with `ci.yml`.
- `tools/ci/changes.sh` decides what a pull request's paths run, for `ci.yml` and
  `desktop.yml`; its samples are its test (`--self-test`), and a path it does not know runs
  everything. Documentation, the fuzzers and the workflows other than `ci.yml` run the source
  guards alone; `packaging/` and `tools/` run the root workspace's tests on Linux alone. The
  harness runs on the three systems for the app and what it links, and its behavior and
  accessibility on Linux alone for `snob-cli` and `snob-mcp`, which the app only starts. A
  push to `dev` or `main` runs every platform, and is never canceled.
- A branch requires `CI`, `Desktop` and the jobs of `supply-chain.yml`, by those names
  (the repository's settings, not a file here).
- Never hand-edit `Formula/`, `bucket/` or `packaging/winget/`: CI diffs them against
  `render.sh` once the version is released, not before.
- Every `ignore` in either `deny.toml` says why and when it goes.
- `CARGO_PROFILE_DEV_DEBUG=0` is set in `ci.yml` and `desktop.yml` and never in
  `Cargo.toml` or `release.yml`; `release.yml` never has a cache (a cache is an input to
  what ships).

## The guards

Source-reading tests in `crates/snob-core/tests/` hold the rules that span files; each
one's failure message says the rule and what to do. A guard changes only when the
architecture legitimately changes, in the same commit, saying so. They read
`apps/desktop` too. `unsafe_reasons.rs` holds that every `unsafe` says why it is sound
(`// SAFETY:`, or `# Safety` on an `unsafe fn`); `citations.rs` holds that a section a
doc, a manifest, a script or a string cites by name is a heading of the doc it names.
`design.rs` holds the app's views to its tokens and parts (docs/DESIGN.md, "The guard").

## Tests

- **Unit tests** sit in `#[cfg(test)] mod tests` at the bottom of the file, or in a
  `tests.rs` of the module's own (`#[cfg(test)] mod tests;`); every guard reads both as
  test code.
- **A test name is a sentence stating the property**
  (`only_a_walk_against_a_test_server_skips_the_waits`).
- **No test reaches Instagram; never walk a real account's lists without the limiter.**
  HTTP is `wiremock` or `testing/fake-ig`. Waits are decided by address
  (`IgClient::is_live`), never by a caller; so is the tab's moment after a page loads
  (`headless::tab::navigate`).
- **Binary-level tests use `--sandbox-root`**: every file the run touches is under one
  directory.
- **Never narrow the CI line with `--test`**: it skips the binary's own unit tests.
- **A test that starts a job stops it and waits for its lock before its `TempDir`
  drops**, a panic included.
- **Under plain `cargo test`, give browser tests `--test-threads=1`.**
- **A test listens on loopback only**: Windows Firewall prompts for every new test binary
  that listens elsewhere. The one wildcard test (`snob-mcp`'s `http.rs`) runs on CI or with
  `SNOB_TEST_WILDCARD=1`.
- **A test that needs snob to record removes `telemetry::setting::VARIABLES`** from the
  process it starts; CI sets `CI`, which records nothing. One that records in its own
  process runs again without them (`snob-engine`'s `tests/common`), never skips.
- **A new parser of outside input gets a `proptest`** (it never panics on any input).
- **A changed `.snap` is a contract change** (docs/cli.md, "Output contract"): regenerate
  with `INSTA_UPDATE=always` only on purpose, and read the diff. Not pinned yet: `watch
  status`, `update`, the monitor's printed report (`PRINTED_SCHEMA`) and `status`'s
  `update` key.
