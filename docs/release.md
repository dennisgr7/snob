# Platforms, packaging and releases

## Platforms

No Intel macOS, and Windows 11 only: both are decisions, with their reasons in
`.cargo/config.toml` and `ci.yml`. The release triples are the matrices of `ci.yml` and
`release.yml`; a new target also touches `deny.toml` and `packaging/render.sh`, and for
the app `apps/desktop/deny.toml` and `platform::update::edition::APP_TARGET`.

Platform code compiles only on that OS's CI job. The engine's is under
`platform/system/`, but for what a browser alone needs (`browser/`) and the relay
(`accounts/relay/`); each file's `//!` and `cfg` blocks say its two halves.

## Release and packaging

1. A release commit sets the version (subject `Snob CLI X.Y.Z`); `dev` goes to `main` by
   pull request. **The release after 0.9.0's commit also moves `packaging/render.sh`'s
   description to the three writes**, in the `.deb`'s words: CI renders the released
   version's manifests and fails on any difference, and 0.9.0's say two. The places that
   state what snob writes move together (docs/instagram.md, "Hard lines").
2. `packaging/winget/` goes to `microsoft/winget-pkgs` by hand.

`packaging/package.sh` alone archives both editions; it rebuilt 0.9.0's archives byte for
byte. **The cli archive keeps its name**, which every released snob updates from and
Homebrew, Scoop and WinGet install from; five places build it independently
(`package.sh`, `platform::update::edition`, `render.sh`, `install.sh`/`install.ps1`, the
image's `Dockerfile`), and changing one breaks self-update.

### WinGet

**Two packages, one per edition**: `dennisgr7.snob`, the cli edition's zip with its
portable `snob.exe`, and `dennisgr7.snob.Desktop`, the Windows installer, per user, found
installed by its entry `dev.dennisgr7.snob_is1` however it got there. The cli edition keeps
the name `snob` on every channel, and the desktop edition is `snob-desktop`.

- **The first version of each goes by hand**: a pull request to `microsoft/winget-pkgs`
  with what `packaging/winget/<identifier>/` holds, checked first with `winget validate
  --manifest packaging/winget/<identifier>`, and the CLA signed.
- **Every later one is sent by `release.yml`'s job `winget`**, after `publish`, with
  Komac (pinned in `packaging/windows/komac.env`): one pull request per package, from the
  account whose token is the secret `WINGET_TOKEN` of the environment `winget-pkgs`. That
  token is a classic one with the `public_repo` scope alone, of an account kept for this
  (Komac forks winget-pkgs into it); fine-grained tokens cannot open the pull request. A
  package not in winget-pkgs yet is skipped, and without the secret nothing is sent.
- **snob and WinGet update the same install**: the installer's copy replaces itself
  ("Updates", docs/engine.md), and `winget upgrade` runs the next installer over it. The
  portable copy is upgraded by WinGet, which snob runs.

### The Windows installer

The data directory and the automations' scheduled task stay on uninstall: they are the
person's (`snob watch unit --remove` removes the task). The installer is unsigned, as the
archives are: SmartScreen warns about a download few have run.

### The macOS bundle

- **No Developer ID and no notarization**: Gatekeeper refuses a download's first open
  until the person allows it (System Settings, Privacy & Security, Open Anyway).
- **Apple silicon runs no code whose signature does not match its bytes**, so nothing
  writes into Snob.app: an update is a new download.
- **Opened from the `.dmg` or from Downloads**, macOS runs it from a random read-only
  copy (App Translocation), and "Start with the system" turned on then names that copy:
  it belongs in Applications first.
- **What a bundle makes possible, none of it done**: notifications with the app's own
  identity (`UNUserNotificationCenter`), `SMAppService` for "Start with the system"
  instead of the launch agent, the Dock's menu, `Assets.car` compiled from `snob.icon`
  (docs/icons.md).

### A rehearsal

`gh workflow run Release --ref <branch> -f rehearsal=true` builds and packages everything
a release would and publishes nothing; the header of `release.yml` says what it relaxes.

### Debug symbols

No install, update or manifest reads the `.symbols` archives, and none of their names
matches what those look for.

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

**Few, only the necessary ones:** where a magic number came from (a capture and its date,
a measurement, a paper); a non-obvious why the code cannot say; one short sentence on a
public item whose name does not say it. No narration, no history, no rationale repeated
in several places: one home per rule. Bold marks the claim a reader must not miss.

## Language

English, **US spelling** (`crates/snob-core/tests/language.rs`); other languages only in
the app's `.ftl` files.
