# Install, update and remove

## Install

| System | Command |
|---|---|
| **Windows** ([Scoop](https://scoop.sh)) | `scoop bucket add snob https://github.com/dennisgr7/snob` then `scoop install snob` |
| **macOS, Linux** ([Homebrew](https://brew.sh)) | `brew tap dennisgr7/snob https://github.com/dennisgr7/snob` then `brew install snob` |
| **Debian, Ubuntu** | the `.deb` from the [releases page](https://github.com/dennisgr7/snob/releases): `sudo apt install ./snob-v<version>-x86_64-unknown-linux-musl.deb` |

Or with the install script, which installs the app where your machine has one:

```bash
curl -fsSL https://raw.githubusercontent.com/dennisgr7/snob/main/packaging/install.sh | sh
```

```powershell
irm https://raw.githubusercontent.com/dennisgr7/snob/main/packaging/install.ps1 | iex
```

## Editions and requirements

- **Two editions, one release.** The desktop edition is the app, the command line and a minimal LGPL v2.1 build of `ffmpeg` (license and source offer beside it). The command-line edition is `snob` alone, with the MCP server and the monitor in it.
- **The install scripts** read `SNOB_EDITION`: `cli` installs the command line alone; `desktop` installs the app too, and stops with an error where the release has no app for your machine. Unset, they install the app where there is one.
- **Platforms**: Windows 11 and Linux on x86_64 and ARM64, macOS on Apple Silicon.
- **Requirements**: a Chromium-based browser (Chrome, Edge, Brave or Chromium). On Linux the app also needs `libasound.so.2` (ALSA).

## From source

With Rust and a C compiler:

```bash
cargo install --locked --git https://github.com/dennisgr7/snob snob-cli
```

## Update

- `snob update` updates snob the way it was installed: Homebrew, Scoop, WinGet, Cargo, the install script or the `.deb`.
- By itself, snob checks GitHub once a day, downloads a new release (checked against its `SHA256SUMS`) and applies it on its next start. `snob update --auto off|notify|download|apply` sets how much of that it does; `SNOB_NO_UPDATE_CHECK=1` turns it off.

## Remove

`snob purge` removes everything snob stored on the machine, sessions included. Run it before uninstalling.

## What snob records

snob keeps a record of how it runs, **on your computer only**: which commands ran, how each request went, and the shape of Instagram's answers, never a value in them. It names no account, person, address or file, and is sent nowhere.

- `snob telemetry` shows it; `snob telemetry off` stops it; `snob telemetry forget` removes it.
- `SNOB_TELEMETRY=0` or `DO_NOT_TRACK=1` stop it too.
- `snob telemetry export` writes it to a file you can read before attaching it to a bug report.
