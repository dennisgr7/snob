# The command line

## Which account a command acts as

Several signed in, none active and none named refuses a command that acts as an account
(exit 1, "none is active"), `watch start` among them. What acts as no account goes on
(`UseCase::who`): `watch automations`, `watch status`, `watch deliver`, `watch unit`,
`watch library` and `account list`.

## Output contract

What a person, a script or an agent reads is the documents of `snob_core::doc` and the
models they carry, each pinned by a snapshot (`crates/snob-core/tests/documents.rs`): a
change is a contract change, fields added and never removed or redefined. A failure's
`reason` is one of `snob_core::doc::error::Reason`; the exit numbers are
`snob_core::doc::error::exit_number`, and `snob --help` tells them. Every string another
person wrote goes through `snob_core::model::printable` before a terminal, a JSON list or
a report.

- **A failure asked for in JSON is the error object alone**: nothing on standard output,
  and one line on standard error, `{"error":{...,"exit":N,"reason":...},"viewer":...}`;
  `status --json` and `whoami --json` without a session too (a cooldown is a report, not a
  failure: its document on standard output, exit 5). A command line clap refuses is that
  object too when the line has `--json` or `--format json|ndjson` (reason `usage`, exit 2).
- **`--json` asks any command for its answer as JSON**: where `--format` chooses among
  several, `--json` is `--format json` (a default clap fills, so `--json` beside a
  `--format` is refused); `login`, `logout`, `purge`, `account use`, `watch unit` and
  `mcp key` print their document. `mcp key` never prints the key there: `new --json` keeps
  it in the system keyring or refuses. `stories`, `highlights` and `post` keep their
  download `--json`, and `posts` its `--format`, until that one becomes `--report`.
- **The exit number is the outcome's, but for two reasons** (`exit_number_of`):
  `consent_required` exits 6, where `-y` would have done it, and `budget_wait` (past
  `--max-wait`) exits 5, while their `code` stays `interrupted`. Whoever reads a number
  back reads it with the reason beside it (`outcome_told`): a job's, an MCP child's.
- **`-o` writes the whole file or none**: the answer goes to a part file beside it, then
  takes the name (`platform::files::write_bytes`), so a reader never sees half of it and a
  failed run leaves the file there as it was. A file of that name is replaced, as before.
- **No at sign in a command handed over to be typed back**: PowerShell eats an unquoted
  one, and the command answers about the user's own account.

## Asking nothing

`--no-input`, `SNOB_NO_INPUT=1` or `CI` (any value but an off word, as `env::flag` reads it)
make the run ask nothing and open no view, whatever terminals it has: a question takes the
answer it takes with no terminal (a walk or a write not confirmed with `-y` is refused,
`consent_required`), a listing prints, and `-i` is refused by name. A question is asked
only where standard input and standard error are both terminals (`ui::can_be_asked`): with
standard error redirected it would wait for an answer to a question nobody sees. A value
read from standard input (`login --paste`, a header in `watch setup`) is read from a pipe
under `--no-input` and refused from a terminal.

`--dry-run` says what a command would do and does none of it. On `follow`, `unfollow`,
`like` and `unlike` it is the confirmation card (`api::writes::Card`, the one an agent's
question shows), read from what is stored here and sending nothing; on `logout` it is the
sign-out's own survey (`sign_out::Request::dry_run`). `logout` asks before it signs out
where a question can be asked, and `-y` answers it; with nobody to ask it signs out as it
always did, since the app and scripts run it that way.

## What snob records

What the command line says and records of itself is `crates/snob-cli/src/telemetry.rs`;
`snob telemetry` is `crates/snob-cli/src/commands/telemetry.rs`.

## Development flags

`snob flags` is `api::flags` (docs/engine.md, "Flags"); `crates/snob-cli/tests/parity/flags.rs`
holds its exits.

## The agent skills

The skills in <https://github.com/dennisgr7/snob-plugins> hand agents commands of this command line
(`snob-cli`, `snob-setup`): **a command or flag renamed, removed or hidden is checked
against them and followed there by a pull request** (docs/plugins.md).

## What agents may do

`snob mcp settings --permission ACTION=STATE` (repeated) keeps what agents may do
(docs/mcp.md, "What agents may do"); `snob mcp settings` lists it. It never governs the
command line itself.

## The desktop app's settings

`snob app` is `api::app::Settings` (docs/engine.md, "The desktop app's settings"): it
shows them, and changes them only where the app is installed; a person at the terminal
is asked nothing. `crates/snob-cli/tests/parity/config.rs` holds it to `snob_config`.
`--incognito` changes only what the desktop app sends of what its person looks at; the
command line never marks anything as seen, whatever it says, and its help says so.

## Terminal UI

- **A view entered from another is lent its guard and scratch directory**; from the
  profile card never call `ui::stories::browse` or `ui::highlights::browse`.
- **A view's keys are in a table beside its binding** (`KEYS`, shown by `?`), and a test
  presses every key it names: change both together. `h j k l` are the arrows.
- **`tray` and `feed` print lines or `--json` and draw no view**: the Home screen is the
  desktop app's. `feed --pages` counts pages, as `posts --pages` does, and `--after` takes
  the `next` of a `--json` before; the lines print no cursor, a few kilobytes of text.
  `tray --state`, `--name` and `--limit` choose the rings shown from the tray read whole,
  each keeping its `number`, and `total` counts them all; `feed --no-suggested` leaves
  Instagram's suggestions out, counted (`suggested_left_out`). An
  account the tray did not name prints `(no name)`, never its pk: `snob stories` takes the
  username a tray line shows, and a pk would read as one. Only snob's browser reads
  either: a run without it (`SNOB_NO_BROWSER`) is refused with reason `browser_only`,
  nothing sent.
- **`stories` and `highlights` are separate commands** because a highlight has a tray
  level and an items level (`snob highlights someone 2`); `posts` has both too.

## Stories are handed to the system viewer

A view writes the file into the session's scratch directory (`ui/browser/scratch.rs`)
and opens it with `opener` in the user's own viewer. **The one thing drawn in the
terminal is a still picture** (`ui/preview.rs`): never a video, never anything marked as
seen.
