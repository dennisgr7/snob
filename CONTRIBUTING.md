# Contributing to snob

Thank you for helping. This page tells you how to set up, what a change must keep, and how to send it.

- [Before you start](#before-you-start)
- [Set up](#set-up)
- [Branches and pull requests](#branches-and-pull-requests)
- [Changes to the app's look](#changes-to-the-apps-look)
- [The rules every change keeps](#the-rules-every-change-keeps)
- [Tests](#tests)
- [Commits](#commits)
- [AI agents](#ai-agents)

## Before you start

- **English or Spanish.** Issues, pull requests and their discussion can be in either. The code, its tests, the docs and the commit messages stay in English.
- **Open an issue first** for anything larger than a fix: a new command, a new screen, a change to what snob sends to Instagram. It saves you work if the answer is no.
- **Read the doc of the area you touch**, in [`docs/`](docs):

| You touch | Read |
|---|---|
| an action, a rule, storage, secrets, automations, updates | [engine](docs/engine.md) |
| anything sent to Instagram | [instagram](docs/instagram.md) |
| a command or its output | [cli](docs/cli.md) |
| the MCP server | [mcp](docs/mcp.md) |
| the desktop app (`apps/desktop`) | [app](docs/app.md) |
| the app icon | [icons](docs/icons.md) |
| the website (`web/`) | [web](docs/web.md) |
| a command or a tool the agent skills use (they live in [snob-plugins](https://github.com/dennisgr7/snob-plugins)) | [plugins](docs/plugins.md) |
| tests, CI, a checkout | [testing](docs/testing.md) |
| packaging and releases | [release](docs/release.md) |

## Set up

```bash
git clone https://github.com/dennisgr7/snob
cd snob
bash tools/setup.sh          # --help says what it sets up; --mold speeds up linking on Linux
```

You need:

- the Rust toolchain `rust-toolchain.toml` names (rustup installs it on the first build)
- a C compiler
- Chrome, Edge, Brave or Chromium
- for `web/`: Node and pnpm

`cargo xtask` lists every test flow. The app is a workspace of its own: `cd apps/desktop`, then `cargo try` builds a copy you can run.

## Branches and pull requests

- **Branch from `dev`, and open the pull request against `dev`.** `main` only receives releases.
- **One change per pull request.** A fix and a refactor go in two.
- **Fill in the template**: what changes for the person using snob, why, and how you checked it.
- **CI must be green**: `CI`, `Desktop` and the supply-chain checks.
- **Never hand-edit `Formula/`, `bucket/` or `packaging/winget/`**: the release writes them.
- **Never commit what snob produces**: downloads, sessions, logs, telemetry exports.

## Changes to the app's look

**Any pull request that changes what the app shows carries pictures of it before and after.**

1. Run the visual suite, with the windows hidden:

   ```bash
   cd apps/desktop
   cargo harness visual --window hidden
   ```

   It compares every screen with the approved pictures in `tests/approved/` and writes, for each one that differs, the new picture and a `.diff.png` marking what changed, under `target/harness/`. `target/harness/report.html` shows them all.
2. Check that every difference is one you meant.
3. Approve those, and only those:

   ```bash
   cargo harness visual <screen> --approve --window hidden
   ```

4. In the pull request, add for each screen you changed:
   - **Before**: the approved picture as it was
   - **After**: the new one
   - the `.diff.png`, when the change is small enough to miss

   The approved pictures you commit also show before and after in the pull request's file view.

Approved pictures are taken on Windows. On macOS or Linux, attach screenshots of `cargo try` before and after your change instead, in the light and the dark theme, and say so in the pull request.

## The rules every change keeps

**Toward Instagram**

- Nothing you run reaches Instagram or the real keyring, touches your own browser, or opens a window on the desktop. Tests use the fake Instagram and the harness runs hidden.
- Slower is always acceptable. Going faster is argued for in [docs/instagram.md](docs/instagram.md) ("Pace"), by the constant's name.
- Never retry against push-back.
- A write goes out only on a person's act, or an agent's under the person's own settings.
- Ask before reading someone else's lists.

**In the code**

- A new action is a use case in `snob-engine`, offered on each front (command line, MCP, app) or left out with its reason in its `SPEC`.
- A JSON shape someone reads is a contract: add fields, never remove or redefine one.
- English, US spelling.
- **No comments.** What code does is read in the code and its tests; the why of a rule goes in the doc of its area. Kept: `// SAFETY:` and `# Safety`, the doc comments that become `--help`, doctests, and the markers a test reads (`// contract:`, `i18n-allow`, `spelling-allow`, `layout-allow`, `keyring-allow`).
- **A rule is a test.** The rules that span files are the guards in `crates/snob-core/tests/` and `crates/snob-engine/tests/parity.rs`. When one fails, its message states the rule: change the code, or, when the design really changes, the guard in the same commit, saying why.

## Tests

| When | Run |
|---|---|
| while you work | `cargo xtask test <part> --fast` |
| before each commit | `cargo xtask affected` |
| before a pull request | `cargo xtask ci` |
| the app's screens | `cd apps/desktop && cargo harness quick --window hidden` |
| the website | `cd web && pnpm check && pnpm test` |

- Everything that resolves dependencies takes `--locked`.
- Never export `RUSTFLAGS`: it rebuilds everything and changes what is tested.
- A test that fails only sometimes is a bug: say so in the pull request rather than re-running it until it passes.

## Commits

- **Subject**: an English sentence in the imperative, saying what the change does for the person using snob.
  - Good: `Show who stopped following you since the last scan`
  - Not: `Fix bug`, `Refactor diff module`, `WIP`
- **Body**: why. What was wrong, or what the person could not do before.
- Keep each commit buildable.

## AI agents

[AGENTS.md](AGENTS.md) holds the same rules, for coding agents. A pull request made with an agent is welcome and is held to this page like any other: you are its author, and you answer for it.

## License

By contributing, you agree that your contribution is licensed under the [MIT License](LICENSE), as snob is.
