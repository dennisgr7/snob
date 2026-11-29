# Platforms, packaging and releases

> First draft, 2026-11-29: the sections below `Moved from the old AGENTS.md` were moved
> here whole and not yet rewritten. Where one of them and the code differ, the code is right.

---

Moved from the old AGENTS.md:

## Platforms

Releases: `x86_64-pc-windows-msvc` (`x86-64-v2`, Windows 11 only),
`aarch64-pc-windows-msvc`, `x86_64-unknown-linux-musl`,
`aarch64-unknown-linux-musl` (static), `aarch64-apple-darwin`; no Intel macOS.
The five triples appear in `ci.yml`, `release.yml`, `deny.toml` and
`packaging/render.sh`: a new target touches all four. The desktop edition
adds `x86_64-unknown-linux-gnu` and `aarch64-unknown-linux-gnu` for the app
alone (`release.yml`'s job `desktop`,
`platform::update::edition::APP_TARGET`, `install.sh`).

Platform code compiles only on that OS's CI job. The engine's is under
`platform/system/`, but for what a browser alone needs (`browser/`) and the
relay (`runtime/relay/`):

| File | Windows (`windows-sys`) | Unix (`libc`) |
|---|---|---|
| `platform/system/pipe.rs` | handle list and job object | CDP pipe on fds 3 and 4, own process group |
| `platform/system/child.rs` | a job each, joined suspended; `CREATE_NO_WINDOW`; a pipe one frame large | own process group; `F_SETPIPE_SZ` (Linux) |
| `platform/system/detach.rs` | own handle list, out of the job | `setsid` |
| `platform/system/local_socket.rs` | named pipe, user DACL (`store/windows_user.rs`) | `0600` socket, `peer_cred` |
| `browser/owner/end_of_session.rs` | hidden window hearing the session end | |
| `platform/system/parent.rs` | ToolHelp, `OpenProcess`, `WaitForSingleObject` | `pidfd` (Linux), `kqueue` (macOS), `getppid` |
| `browser/headless/`, `browser/cdp/` | | `kill(pid, 0)`, `gethostname`, refusing root |
| `runtime/relay/`, `snob-mcp`'s `http/socket.rs` | | `peer_cred` against `geteuid` |
| `platform/system/power/` | power requests, EcoQoS | logind inhibitor, `SCHED_BATCH` (Linux); `caffeinate` (macOS) |
| `store/paths.rs`, `store/fs_security.rs` | the data directory's DACL | scratch root opened with `O_NOFOLLOW`, `0700` |
| `store/disk.rs` | `GetDiskFreeSpaceExW` | `statvfs` |
| `snob_ig::awake` | `QueryUnbiasedInterruptTime` | |
| `platform/update/` | | `access(W_OK)`, `exec` |

Static CRT and `/Brepro` on Windows come from `.cargo/config.toml`.

## Release and packaging

1. Changes land on `dev` by pull request; Dependabot targets `dev` weekly
   (cargo updates lockfile-only).
2. A release commit sets the version (subject `Snob CLI X.Y.Z`); `dev` goes to
   `main` by pull request, reviewed by `claude-code-review.yml`. **The
   release after 0.9.0's commit also moves `packaging/render.sh`'s
   description to the three writes**, in the `.deb`'s words: CI renders the
   released version's manifests and fails on any difference, and 0.9.0's
   say two.
3. Push a tag `vX.Y.Z` on `main`. `release.yml` refuses one that is not an
   ancestor of `origin/main` or disagrees with `Cargo.toml`, builds the five
   targets reproducibly, publishes `SHA256SUMS` and a provenance attestation,
   runs `packaging/render.sh`, commits "Point the formula and the manifest at
   vX.Y.Z" to `main` and cherry-picks it onto `dev`.
4. `Formula/snob.rb` and `bucket/snob.json` are read straight from this
   repository; `packaging/winget/` goes to `microsoft/winget-pkgs` by hand.
   All three install the cli edition. `packaging/install.sh` and
   `install.ps1` install the latest release (`SNOB_VERSION`,
   `SNOB_INSTALL_DIR`, `SNOB_EDITION=desktop|cli`): the desktop edition
   where `SHA256SUMS` lists it for the machine, else the cli edition, said
   so. A release up to 0.9.0 is verified as signed in `dennisgr7/snob-cli`,
   the repository's name then.

**Two editions of one release**, archived by `packaging/package.sh` alone
(the one definition of what each holds; it rebuilds 0.9.0's archives byte
for byte):

| Edition | Archive | Holds | Targets |
|---|---|---|---|
| desktop | `snob-desktop-v<version>-<target>` | `snob-desktop`, `snob` and `ffmpeg` (with its LGPL v2.1 license and source offer) | the two Windows ones, and Linux as `-gnu` (GPUI needs glibc); no macOS until there is a bundle |
| cli | `snob-v<version>-<target>`, and the `.deb` | `snob` | the five |

- The cli archive keeps the name every released snob updates from and
  Homebrew, Scoop and WinGet install from.
- The desktop edition's `snob` is the file the cli archive for that machine
  holds, taken out of it, never built twice; on Linux, the static one.
- The desktop edition's `ffmpeg` is a minimal LGPL build made per target by
  `packaging/ffmpeg/build.sh` from the source archive pinned (URL and SHA-256)
  in `packaging/ffmpeg/source.env`.
- **The app ships only when `apps/desktop/Cargo.toml` says the tag's
  version**; at `0.0.0` job `desktop` is skipped and the release is the cli
  edition's alone. Any other version is refused by `check` and by
  `crates/snob-core/tests/layers.rs`.
- `packaging/docker/Dockerfile` builds the cli edition into an image from a
  released binary checked against `SHA256SUMS`: Chromium, no root, no
  keyring (`--no-keyring`, `SNOB_MCP_KEY`), no self-update, data under
  `/data`. `release.yml`'s job `image` publishes it for each release, for
  amd64 and arm64, as `ghcr.io/dennisgr7/snob:<version>`, and `:latest`
  when it is the newest version, attested like the archives.

Workflows pin every action to a commit SHA with its version in a comment, and
start from `permissions: contents: read`. `claude.yml` and
`claude-code-review.yml` take effect only once identical on `main`.

## Git

- Work goes to `dev`; `main` takes only what `dev` has. Topic branches are named
  by kind and subject (`feat/ssh-remote-login`, `deps/rustls-0.23.46`) and
  merged into `dev` by pull request.
- Commit subjects are English sentences in the imperative, saying what the
  change does for the person using snob, with no type prefix and no final
  period ("Bind the tunnel's near end to loopback by name"). The body, wrapped
  at about 72 columns, says why: the failure, the change, what was measured.
  Dependency bumps name the advisories they answer.
- Never commit what snob produces (exports at the root, `tools/capture/out/`,
  anything under `/docs/`). A new root-level `.md` is ignored unless
  `.gitignore` lists it.

## Comments

**Few, only the necessary ones:**

- every `// SAFETY:`;
- where a magic number came from (a capture and its date, a measurement, a
  paper);
- a non-obvious why the code cannot say;
- the guard escapes;
- one short `//!` header per module: what it is for, which rule it keeps;
- one short sentence on a public item whose name does not say it.

No narration, no history, no rationale repeated in several places: one home per
rule. Bold marks the claim a reader must not miss.

## Language

English, **US spelling**. A test enforces it (`language.rs`).
