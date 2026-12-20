# Platforms, packaging and releases

## Platforms

No Intel macOS, and Windows 11 only: both are decisions, with their reasons in
`.cargo/config.toml` and `ci.yml`. The release triples are the matrices of `ci.yml` and
`release.yml`; a new target also touches `deny.toml` and `packaging/render.sh`, and for
the app `apps/desktop/deny.toml` and `platform::update::edition::APP_TARGET`.

Platform code compiles only on that OS's CI job. The engine's is under
`platform/system/`, but for what a browser alone needs (`browser/`) and the relay
(`accounts/relay/`); each file's `cfg` blocks say its two halves.

## Release and packaging

1. A release commit sets the version (subject `Snob CLI X.Y.Z`), in the workspace's
   `Cargo.toml` and in the plugin's three manifests (`plugins/snob`, docs/plugins.md,
   "Plugins"), which a test holds to it; `dev` goes to `main` by pull request. **`packaging/render.sh`'s description of what
   snob writes is the `.deb`'s** (docs/instagram.md, "Hard lines"): CI renders the
   manifests of the version in `Cargo.toml` once it is released and fails on any
   difference, so a change to that text goes in a release commit, and the manifests of an
   earlier version keep saying what that version did.
2. A tag `vX.Y.Z` on `main` starts `release.yml`, which waits for a person to approve
   the environment `release` before publishing, and sends WinGet its packages ("WinGet").

`packaging/package.sh` alone archives both editions. **The cli archive keeps its name**, which every released snob updates from and
Homebrew, Scoop and WinGet install from; five places build it independently
(`package.sh`, `platform::update::edition`, `render.sh`, `install.sh`/`install.ps1`, the
image's `Dockerfile`), and changing one breaks self-update.

### WinGet

Two packages, one per edition: `dennisgr7.snob` (the cli zip, portable `snob.exe`) and
`dennisgr7.snob.Desktop` (the Windows installer). `release.yml`'s job `winget` sends
every version to `microsoft/winget-pkgs` with the secret `WINGET_TOKEN` of the
environment `winget-pkgs`: an update of a package already there (`komac update`), or,
for one that is not, its first version whole from the manifests `packaging/render.sh`
renders (`komac submit`). The token is a classic one with `public_repo` alone (Komac
forks winget-pkgs into the token's account; a fine-grained token cannot open the pull
request). **That account accepts Microsoft's CLA once**, on its first pull request,
by answering the bot there; until then no pull request of it is merged.

### The Windows installer

It asks one page of choices, in the language Windows is set to (Spanish, else English),
without a language dialog: the desktop app (on), a desktop shortcut and opening at sign-in
(both off, and only with the app), and `snob` on the PATH (on). `snob.exe` and `ffmpeg.exe`
are always installed, since the app runs `snob.exe` for its own work (the browser's owner,
jobs, automations, updates); leaving the app out is the command line alone, which `snob
update` then treats as the cli edition (`Edition::of`). A silent install (WinGet) takes the
defaults. An upgrade asks nothing: it keeps the app if `snob-desktop.exe` is there rather
than trusting the previous task list (an install from before the choice has no `app` task
in it), and makes the desktop shortcut and the Run value only on a first install, so one the
person removed, or turned off in the app's settings, stays gone.

The data directory and the automations' scheduled task stay on uninstall: they are the
person's (`snob watch unit --remove` removes the task). `snob update` replaces the
installer's files itself, and changes the version its entry in the person's installed apps
shows, which WinGet reads too (`platform::update::integrate`). The installer is unsigned, as the
archives are: SmartScreen warns about a download few have run. Signing is to come from
SignPath Foundation, or not at all.

### The macOS bundle

- **No Developer ID and no notarization**: Gatekeeper refuses a download's first open
  until the person allows it (System Settings, Privacy & Security, Open Anyway).
- **Apple silicon runs no code whose signature does not match its bytes**, so nothing
  writes into Snob.app: an update is a new download.
- **Opened from the `.dmg` or from Downloads**, macOS runs it from a random read-only
  copy (App Translocation), and "Start with the system" turned on then names that copy:
  it belongs in Applications first.
- **The release publishes the `.dmg` alone.** `package.sh` also writes the bundle as a
  `.zip`, the form that gives the same bytes twice (`hdiutil` writes identifiers and times
  of its own); no install or update reads it.
- **What a bundle makes possible, not done**: `SMAppService` for "Start with the system"
  instead of the launch agent, the Dock's menu, `Assets.car` compiled from `snob.icon`
  (docs/icons.md). Notifications already go through `UNUserNotificationCenter`, from
  inside a bundle only (docs/app.md, "Notifications").

### A rehearsal

`gh workflow run Release --ref <branch> -f rehearsal=true` builds and packages everything
a release would and publishes nothing; the header of `release.yml` says what it relaxes.

### Debug symbols

No install, update or manifest reads the `.symbols` archives, and none of their names
matches what those look for. The release publishes them as one asset,
`snob-v<version>-symbols.tar`, each target's archive inside as it was built: a tar, since
those are compressed already. The archives are copied with `cp -RL`: cargo leaves
`target/<triple>/release/*.dSYM` as a link into its build directory, and macOS's `cp -R`
would archive the dangling link.

**Not `split-debuginfo = "packed"` on Linux**: its `.dwp` holds no line table (those stay
in the binary, which `strip` empties), so `addr2line` reads `??:0` from it. Measured on
`aarch64-unknown-linux-gnu`, `snob-cli` (2026-12-02): the stripped binary grows from
15,553,688 to 15,581,152 bytes (+0.18%: debug information moves a little code under
fat LTO), answers the same, and `snob.debug` is 71 MB, 18 MB gzipped.

## Git

- **Work goes to `dev`; `main` takes only what `dev` has.** Topic branches are named by
  kind and subject (`feat/ssh-remote-login`, `deps/rustls-0.23.46`).
- **A commit subject is an English sentence in the imperative**, saying what the change
  does for the person using snob ("Bind the tunnel's near end to loopback by name"). The
  body, wrapped at about 72 columns, says why: the failure, the change, what was
  measured. Dependency bumps name the advisories they answer.
- **Never commit what snob produces**: exports at the root, `tools/capture/out/`, working
  notes; `.gitignore` keeps them out unless forced.

## Comments

**None.** To know what code does, read the code and its tests; a rule is held by a
deterministic test (a guard in `crates/snob-core/tests/`, a snapshot, a compile check),
never by prose beside the code. Where a magic number came from (a capture and its date, a
measurement, a paper) and why a rule stands go in the doc of their area. What stays:

- **`// SAFETY:`** on every `unsafe`, or a `# Safety` section in the doc of an `unsafe fn`
  (`unsafe_reasons.rs` reads them).
- **Doc comments a macro compiles into the product**: those on the types that derive
  `Args`, `Parser`, `Subcommand` or `ValueEnum` in `snob-cli` and `snob-mcp` are the
  `--help` text, and a snapshot pins them.
- **Doctests**: a doc comment holding a code block `cargo test --doc` runs, such as the
  `compile_fail` ones of `snob-ig`.
- **Markers a guard reads**: `// contract:` above a key a document leaves out
  (`documents.rs`); `i18n-allow`, `spelling-allow` and `layout-allow` (`language.rs`);
  `keyring-allow` (`keyring.rs`).
- **Directives**: a shebang, `# shellcheck`, `// @ts-check` and the JSDoc types it reads.

## Language

English, **US spelling** (`crates/snob-core/tests/language.rs`); other languages only in
the app's `.ftl` files.
