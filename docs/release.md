# Platforms, packaging and releases

What snob is built for, how a release is made and packaged, how work reaches `main`, and
how comments and prose are written.

## Platforms

Releases: `x86_64-pc-windows-msvc` (`x86-64-v2`, Windows 11 only),
`aarch64-pc-windows-msvc`, `x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl`
(static), `aarch64-apple-darwin`; no Intel macOS. The five triples appear in `ci.yml`,
`release.yml`, `deny.toml` and `packaging/render.sh`: a new target touches all four. The
desktop edition adds `x86_64-unknown-linux-gnu` and `aarch64-unknown-linux-gnu` for the
app alone (`release.yml`'s job `desktop`, `platform::update::edition::APP_TARGET`,
`install.sh`, and the app's own `apps/desktop/deny.toml`, which lists them with macOS),
and is a bundle on `aarch64-apple-darwin` ("The macOS bundle").

Platform code compiles only on that OS's CI job. The engine's is under
`platform/system/`, but for what a browser alone needs (`browser/`) and the relay
(`accounts/relay/`):

| File | Windows (`windows-sys`) | Unix (`libc`) |
|---|---|---|
| `platform/system/pipe.rs` | handle list and job object | CDP pipe on fds 3 and 4, own process group |
| `platform/system/child.rs` | a job each, joined suspended; `CREATE_NO_WINDOW`; a pipe one frame large | own process group; `F_SETPIPE_SZ` (Linux) |
| `platform/system/detach.rs` | own handle list, out of the job | `setsid` |
| `platform/system/local_socket.rs` | named pipe, user DACL (`store/windows_user.rs`) | `0600` socket, `peer_cred` |
| `browser/owner/end_of_session.rs` | hidden window hearing the session end | |
| `platform/system/parent.rs` | ToolHelp, `OpenProcess`, `WaitForSingleObject` | `pidfd` (Linux), `kqueue` (macOS), `getppid` |
| `platform/system/crash/` | `SetUnhandledExceptionFilter`, the image from `GetModuleHandleW` and `K32GetModuleInformation` | `sigaction` on an alternate stack, the faulting instruction from `ucontext_t` (x86-64 and ARM64), the image from `dl_iterate_phdr` (Linux) or `dladdr` and the Mach-O header (macOS) |
| `browser/headless/`, `browser/cdp/` | | `kill(pid, 0)`, `gethostname`, refusing root |
| `accounts/relay/`, `snob-mcp`'s `http/socket.rs` | | `peer_cred` against `geteuid` |
| `platform/system/power/` | power requests, EcoQoS | logind inhibitor, `SCHED_BATCH` (Linux); an IOKit power assertion (macOS) |
| `store/paths.rs`, `store/fs_security.rs` | the data directory's DACL | scratch root opened with `O_NOFOLLOW`, `0700` |
| `store/disk.rs` | `GetDiskFreeSpaceExW` | `statvfs` |
| `snob_ig::awake` | `QueryUnbiasedInterruptTime` | |
| `automation/automations/notify.rs` | a message-only window's notification-area icon (`Shell_NotifyIconW`, `NIF_INFO`) | `notify-send` (Linux), `osascript` (macOS) |
| `platform/system/service/` | `schtasks` with the task's XML | `geteuid`; `systemctl --user` and `loginctl` (Linux), `launchctl` (macOS) |
| `platform/update/` | | `access(W_OK)`, `exec` |

Static CRT and `/Brepro` on Windows come from `.cargo/config.toml`.

## Release and packaging

1. Changes land on `dev` by pull request; Dependabot targets `dev` weekly (cargo updates
   lockfile-only, the root, `apps/desktop` and `fuzz/` each with its own lockfile, the
   app's in one grouped pull request).
2. A release commit sets the version (subject `Snob CLI X.Y.Z`); `dev` goes to `main` by
   pull request. **The release after 0.9.0's commit also moves `packaging/render.sh`'s
   description to the three writes**, in the `.deb`'s words: CI renders the released
   version's manifests and fails on any difference, and 0.9.0's say two.
3. Push a tag `vX.Y.Z` on `main`. `release.yml` refuses one that is not an ancestor of
   `origin/main` or disagrees with `Cargo.toml`, builds the five targets reproducibly,
   publishes `SHA256SUMS` and a provenance attestation, runs `packaging/render.sh`,
   commits "Point the formula and the manifest at vX.Y.Z" to `main` and cherry-picks it
   onto `dev`.
4. `Formula/snob.rb` and `bucket/snob.json` are read straight from this repository;
   `packaging/winget/` goes to `microsoft/winget-pkgs` by hand. All three install the cli
   edition. `packaging/install.sh` and `install.ps1` install the latest release
   (`SNOB_VERSION`, `SNOB_INSTALL_DIR`, `SNOB_EDITION=desktop|cli`): the desktop edition
   where `SHA256SUMS` lists it for the machine, else the cli edition, said so. A release
   up to 0.9.0 is verified as signed in `dennisgr7/snob-cli`, the name the repository
   had for those releases.

**Two editions of one release**, archived by `packaging/package.sh` alone (the one
definition of what each holds; it rebuilds 0.9.0's archives byte for byte):

| Edition | Archive | Holds | Targets |
|---|---|---|---|
| desktop | `snob-desktop-v<version>-<target>` | `snob-desktop`, `snob` and `ffmpeg` (with its LGPL v2.1 license and source offer). On Linux, also `share/` with the hicolor icons and the desktop entry (docs/icons.md) | the two Windows ones, and Linux as `-gnu` (GPUI needs glibc); on macOS, Snob.app instead ("The macOS bundle") |
| cli | `snob-v<version>-<target>`, and the `.deb` | `snob` | the five |

The desktop edition also comes as `snob-desktop-v<version>-<target>-setup.exe` on the two
Windows targets: the same files, installed ("The Windows installer").

- **The cli archive keeps the name** every released snob updates from and Homebrew,
  Scoop and WinGet install from.
- **The desktop edition's `snob` is the file the cli archive for that machine holds**,
  taken out of it, never built twice; on Linux, the static one.
- **The desktop edition's `ffmpeg`** is a minimal LGPL build made per target by
  `packaging/ffmpeg/build.sh` from the source archive pinned (URL and SHA-256) in
  `packaging/ffmpeg/source.env`.
- **The app ships only when `apps/desktop/Cargo.toml` says the tag's version**; at
  `0.0.0` job `desktop` is skipped and the release is the cli edition's alone. Any other
  version is refused by `check` and by `crates/snob-core/tests/layers.rs`.
- **The image**: `packaging/docker/Dockerfile` builds the cli edition into an image from
  a released binary checked against `SHA256SUMS`: Chromium, no root, no keyring
  (`--no-keyring`, `SNOB_MCP_KEY`), no self-update, data under `/data`. `release.yml`'s
  job `image` publishes it for each release, for amd64 and arm64, as
  `ghcr.io/dennisgr7/snob:<version>`, and `:latest` when it is the newest version,
  attested like the archives.

Workflows pin every action to a commit SHA with its version in a comment, and start from
`permissions: contents: read`.

### The Windows installer

**`snob-desktop-v<version>-<target>-setup.exe` installs the desktop archive's files for
one person, without administrator rights.** Inno Setup compiles it
(`packaging/windows/snob.iss`) from what `package.sh desktop-installer` staged, the same
files the archive holds, every one dated the commit's time, so two builds give the same
bytes. The compiler is the release pinned with its SHA-256 in `packaging/windows/inno.env`,
unpacked by `inno.ps1` in Inno Setup's portable mode (no uninstaller, no entry, no
administrator).

- **Where**: `%LOCALAPPDATA%\Programs\snob`, fixed, the directory `install.ps1` uses
  too; a Start menu entry for the app; the person's PATH for `snob` (a task, on by
  default); an entry in their list of installed programs,
  `HKCU\...\Uninstall\dev.dennisgr7.snob_is1`.
- **One identity, `AppId=dev.dennisgr7.snob`**: a later installer upgrades in place.
  The Restart Manager closes the app, `snob` and `ffmpeg` running from there before
  their files are replaced (`CloseApplications=force`), and starts none again.
- **The uninstaller** stops what runs from that directory (it has no Restart Manager:
  PowerShell, matched by path), removes the files with what an update left beside them
  (`.new`, `.old`, `install.ps1`'s `.old-<guid>`), the Start menu entry, the PATH entry,
  and "Start with the system" with its Task Manager mark when it names that install's
  app. The data directory and the automations' scheduled task stay: they are the
  person's (`snob watch unit --remove` removes the task).
- **Architectures**: the x64 installer refuses Windows on ARM (`x64os`), which has its
  own; that one is Inno Setup's x64 program, run emulated, installing ARM64 binaries.
- **It updates as `install.ps1`'s copy does**, with `snob update` (docs/engine.md,
  "Updates", the method `installer`). The entry's version stays the installed one until
  the next installer runs.
- **Unsigned**, as the archives are: SmartScreen warns about a download few have run.
- `release.yml` installs it, upgrades it over a running copy and uninstalls it on its
  runner (`packaging/windows/check-installer.ps1`, which runs on GitHub Actions alone)
  before keeping it.

### The macOS bundle

**Snob.app is the desktop edition on `aarch64-apple-darwin`**, written by `package.sh
desktop-bundle` as `snob-desktop-v<version>-aarch64-apple-darwin.zip`, Snob.app at its
top and the same bytes twice, and as a `.dmg` holding Snob.app and a link to
`/Applications`, which differs from build to build (hdiutil writes its own identifiers
and times) around the same bundle.

- **Inside**: the three programs in `Contents/MacOS/`, beside each other as everywhere
  else (`snob-desktop` is `CFBundleExecutable`); `snob.icns` and the license texts in
  `Contents/Resources/`; `Contents/Info.plist` from `packaging/macos/Info.plist` with
  the release's version: `dev.dennisgr7.snob`, macOS 11 or later, which `ffmpeg` is
  built for too.
- **Signed ad hoc, inside out**: `snob` and `ffmpeg`, then the bundle, whose signature
  seals them and every resource; `codesign --verify --strict --deep` checks it in the
  build. No Developer ID and no notarization, so Gatekeeper refuses a download's first
  open until the person allows it (System Settings, Privacy & Security, Open Anyway).
  **Apple silicon runs no code whose signature does not match its bytes**: a file of
  the bundle changed in place stops it from opening, so nothing writes into it: a new
  version is a new Snob.app, downloaded by the person (docs/engine.md, "Updates", the
  method `bundle`).
- **Opened from the `.dmg` or from Downloads**, macOS runs it from a random read-only
  copy (App Translocation), and "Start with the system" turned on then names that
  copy: it belongs in Applications first.
- **Read by no install or update**: `install.sh` and Homebrew install the cli edition on
  macOS as before.
- **What a bundle makes possible, none of it done**: notifications with the app's own
  identity (`UNUserNotificationCenter`), `SMAppService` for "Start with the system"
  instead of the launch agent, the Dock's menu, `Assets.car` compiled from `snob.icon`
  (docs/icons.md).

### A rehearsal

**`gh workflow run Release --ref <branch> -f rehearsal=true` builds and packages
everything a release would, and publishes nothing.** Every job up to `assemble` runs as
in a release, from any branch, with the version `Cargo.toml` says: both editions, the
symbols, the `.deb`, `SHA256SUMS` and the notes, kept as the run's artifact `release`;
the manifests `packaging/render.sh` writes from that `SHA256SUMS` as the artifact
`manifests`. **The desktop edition is built even while the app says `0.0.0`**, the one
check a rehearsal relaxes besides the tag's ancestry and the tag itself. Skipped:
`publish` (no attestation, no release, no tag), `packaging` (no commit) and `image`,
which installs from the published release and so has nothing to install from. The
choice is `check`'s output `rehearsal`: the checks are skipped only on `true`, and the
jobs that publish run only on `false`, so a tag's push is always a release.

### Debug symbols

**Each release keeps the debug symbols of what it ships, attached to it** as one archive
per program and target, beside the archives, in `SHA256SUMS` and attested like them:
`snob-v<version>-<target>.symbols` and, when the app ships,
`snob-desktop-v<version>-<target>.symbols` (`.zip` on Windows, `.tar.gz` elsewhere,
written by `packaging/package.sh cli-symbols|desktop-symbols`). No install, update or
manifest reads them, and none of their names matches what those look for. They are
line tables only (`debug = "line-tables-only"`), set by `release.yml` in the second
config file, never in the manifest, and **the binaries ship as stripped as before**:

| System | In the archive | How it is made |
|---|---|---|
| Linux | `snob.debug`, `snob-desktop.debug` | linked into the binary (`strip = false` for that build), copied out with `objcopy --only-keep-debug`, then `objcopy --strip-all` (`snob`, as `strip = true`) or `--strip-debug` (the app, as cargo's default for its profile) |
| macOS | `snob.dSYM`, `snob-desktop.dSYM` | `split-debuginfo = "packed"`: `dsymutil` before the binary is stripped (`snob`) or keeps only its symbol table (the app) |
| Windows | `snob.pdb`, `snob_desktop.pdb` | the linker's `.pdb`; the executable holds only its name |

**Reading a native crash's address** (`offset` of a `crashed` event: the distance from
the start of the executable's image in memory; `cargo xtask telemetry` prints these
commands ready to run, docs/engine.md, "Reading what people handed over"). Take the
symbols of the exact version and target the crash names; the app's `snob` on Linux is
the static one, so its symbols are the musl target's.

- **Linux** (position-independent, its first segment at 0, so the offset is the ELF
  address): `addr2line -C -f -i -e snob.debug 0x<offset>`.
- **macOS**: add `__TEXT`'s address, `0x100000000`: `atos -o
  snob.dSYM/Contents/Resources/DWARF/snob -arch arm64 -l 0x100000000 0x<0x100000000 +
  offset>`.
- **Windows** (the offset is the relative virtual address): beside the release's
  `snob.exe` (or `snob-desktop.exe`) and its `.pdb`, `llvm-symbolizer --obj=snob.exe
  --relative-address 0x<offset>`.

The paths in them start at `/snob/`, the checkout as `--remap-path-prefix` names it.
**Not `split-debuginfo = "packed"` on Linux**: its `.dwp` holds no line table (those stay
in the binary, which `strip` empties), so `addr2line` reads `??:0` from it. Measured on
`aarch64-unknown-linux-gnu`, `snob-cli` (2026-12-02): the stripped binary grows from
15,553,688 to 15,581,152 bytes (+0.18%: debug information moves a little code under
fat LTO), answers the same, and `snob.debug` is 71 MB, 18 MB gzipped.

## Git

- **Work goes to `dev`; `main` takes only what `dev` has.** Topic branches are named by
  kind and subject (`feat/ssh-remote-login`, `deps/rustls-0.23.46`) and merged into
  `dev` by pull request.
- **A commit subject is an English sentence in the imperative**, saying what the change
  does for the person using snob, with no type prefix and no final period ("Bind the
  tunnel's near end to loopback by name"). The body, wrapped at about 72 columns, says
  why: the failure, the change, what was measured. Dependency bumps name the advisories
  they answer.
- **Never commit what snob produces**: exports at the root, `tools/capture/out/`, and
  the working notes `.gitignore` keeps beside the docs. A new root-level `.md` is ignored
  unless `.gitignore` lists it.

## Comments

**Few, only the necessary ones:**

- every `// SAFETY:`;
- where a magic number came from (a capture and its date, a measurement, a paper);
- a non-obvious why the code cannot say;
- the guard escapes;
- one short `//!` header per module: what it is for, which rule it keeps;
- one short sentence on a public item whose name does not say it.

No narration, no history, no rationale repeated in several places: one home per rule.
Bold marks the claim a reader must not miss.

## Language

English, **US spelling**, held by `crates/snob-core/tests/language.rs` (docs/testing.md,
"The guards"). The app's words in other languages live in its `.ftl` files alone
(docs/app.md).
