# The command line

`crates/snob-cli`: the `snob` binary, its commands, its output and its terminal views. A
command is a front on the engine (docs/engine.md): it parses, asks, calls a use case and
prints its document.

## Which account a command acts as

The one `--account` or `SNOB_ACCOUNT` names, else the active one, else the only one.
**Several signed in, none active and none named refuses a command that acts as an
account** (exit 1, "none is active"), `watch start` among them, as the run it would start
(`watch once`) refuses. What acts as no account goes on: `watch automations`, `watch
status`, `watch deliver`, `watch unit`, `watch library` and `account list` (a use case
says so with `UseCase::who`; docs/engine.md, "A use case").

## Output contract

- **Standard output carries data only**; progress, prompts, warnings and full-screen
  views go to standard error.
- **`--format json|ndjson|csv|xlsx|md|table` and `-o <file>`** for lists and documents;
  `--json` for status commands; `-o -` is standard output. Not a terminal means JSON and
  no view; `--no-interactive` forces printing.
- **The JSON shapes are the documents of `snob_core::doc`** and the models they carry
  (`snob_core::model`), apart from `snob-ig`'s wire models. A shape change is a contract
  change: fields are added, never removed or redefined, and each shape is pinned by a
  snapshot (docs/testing.md, "Tests").
- **A value that depends on the route says so in its doc.** `pinned` on a post read from
  the posts grid or the reels tab is pinned by the account read to its posts grid (the
  reels tab's own pin is not read), never on the tagged and reposts tabs; on a post read
  alone, pinned by any of its authors. A list's account carries `pfp_anonymous`,
  `you_follow` and `you_requested` only when known. A post carries `views` beside
  `plays`, which are not the same count. A post's `ai_label` is said where the answer
  carried the label, a grid's or a tab's, and a post read alone by its link may say
  none. A liker carries `is_private` only from the REST read, never from the likers
  dialog's query a browser sends.
- **A like's `--json` document** (`snob_core::doc::writes::Liked`, pinned by
  `a_like_serializes_to_the_contract_shape`) carries `action` (`like` or `unlike`),
  `reel` (`{code, pk}`, with `pk` as text, as a post's pk is), `outcome`
  (`LikeOutcome::token`: `liked`, `unliked`, `already_liked`, `not_liked`, `declined`
  with exit 130, `unchanged`), `changed`, `liked` and `viewer`. In `snob status --agents
  --json`, each act carries `reel` (`{code}` for a like or unlike, else `null`), with
  `target.username` `null` for a like, so a code is never presented as a username.
- **When the result would have been JSON, a failure is also one JSON object on the last
  line of standard error** (`report::error_json_for`, the document
  `snob_core::doc::error`): `code`, `exit`, `message`, `hint`, `url`, `cooldown_until`
  and `retry_at` (epoch seconds), and a finer `reason`, one of
  `snob_core::doc::error::Reason`: `busy`, `mcp_write_cap`, `walked_elsewhere`,
  `nothing_stored`, `stored_moments`, `different_moments`, `budget_wait`,
  `consent_required`, `declined`, `no_such_account`, `no_such_snapshot`,
  `not_delivered`, `not_this_account`, `too_many_jobs`, `job_stopping`, `no_such_job`,
  `refused_argv`, `list_limited`, `not_a_reel`, `not_for_this_call` (a yes given for
  another account or call), `no_helper` (no `snob` to start), `engine_open` (the engine
  of this process was opened another way), `account_moved` (the account changed between
  the question and the read), `not_all_saved` (a `-d --json` with a file that failed,
  its document printed first), `not_a_username`, `flags_fixed` (a change of a development
  flag in a released build) and `blocks_viewer` (a profile shown to anybody signed out
  and to nobody signed in as the account: it blocks the account).

| Exit | Token | Means |
|---|---|---|
| 0 | `ok` | worked (a list cut short by `--limit` or `--max-pages` too) |
| 1 | `error` | failed, or a result refused as incomplete |
| 2 | | bad command line (clap); nothing done |
| 3 | `no_session` | no session, a dead one, or signed out here |
| 4 | `challenge` | the account needs verifying |
| 5 | `rate_limited` | throttled or in cooldown (`snob status` exits 5 in cooldown whatever was asked) |
| 130 | `interrupted` | Ctrl+C, a confirmation not given, a wait past `--max-wait`, standard input closing under `--stop-when-stdin-closes`, the driving program gone |

One vocabulary for `foundations/exit.rs`, `snob_core::outcome::Outcome`,
`watch_runs.outcome` and the `--json` `outcome`.

- **Every string another person wrote goes through `snob_core::model::printable`**
  before a terminal, a JSON list or a report. It removes `Cc`, `Cf` and every
  `Default_Ignorable_Code_Point`, keeping a variation selector only after a symbol that
  takes one (`takes_a_presentation`) or a keycap base.
- **No at sign in a command handed over to be typed back**: PowerShell eats an unquoted
  one, and the command answers about the user's own account.

## What snob records

`snob telemetry` (the same as `status`), `status`, `show [--last N]`, `on`, `off`,
`forget` and `export [--depth stats|failures|full] [-o FILE]`, each with `--json` (the
documents `telemetry`, `telemetry_recorded` and `telemetry_exported`), run
`api::telemetry` (docs/engine.md, "Telemetry"). `export` writes the file (the contract
`telemetry_export`, at `failures` unless told) where `-o` says, never over a file that
is there, else into the current directory under a name of snob's own, and says where on
standard error; with `--json` the document saying where is the one thing on standard
output. `forget` stops the recorder of its own
process after it, so the command that forgot leaves nothing behind.

- **The notice** (`telemetry::notice::TEXT`) is said once, on standard error, at the
  start of a command a person typed, when standard error is a terminal and the answer
  is in prose. Nothing is added to standard output, nor to standard error in JSON
  wording, nor by a process nobody watches. Not said, it stays due.
- **An export is suggested in one line** under the same conditions, after the error of
  a command a person typed, when the error is worth one (`worth_offering`), this
  process records, and none was suggested in the last day
  (`telemetry::offer::suggest_after`, `SUGGEST_EVERY`): `snob recorded what led to this
  on this computer only; "snob telemetry export" writes it to a file you can hand
  over.` Every process that ends in an error records `Failed` first. The offer that
  error raised then counts as shown on the command line.
- **An export waiting after a failure nobody watched, or a crash**, is said once at the
  start of the next command a person types, the same way (`offer::due`,
  `offer::shown`). **A line is a mention, not an answer**: the command line never
  says that offer again, and it stays for the app until the person exports from any
  front, says "Not now" in the app, or what raised it leaves the file.
- Every run records what it is (`snob_cli::telemetry::process`), the command and flags
  typed (`Used`), and how it ended. A command needs its `CliCommand` token
  (`every_command_has_its_telemetry_name`).

## Development flags

`snob flags` lists each flag (its id, on or off, where that came from, what it shows) and
says whether the build's flags are fixed; `snob flags on <id>...`, `off <id>...` and
`reset [<id>...]` (every flag when none is named) change what is kept. Each takes
`--json` (the document `flags`) and runs `api::flags` (docs/engine.md, "Flags"). An id
this build does not know is a bad command line (exit 2), and nothing is written. In a
released build the listing says the flags are fixed and a change fails (exit 1,
`flags_fixed`).

## Terminal UI

- **`ratatui` draws**; keys come through `ui/browser/input.rs`, never
  `console::Term::read_key`. `ui::tui::Tui` is the one claim on the terminal, restored on
  drop; a frame leaves in one write, and an unchanged one writes nothing.
- **A color is named by its role** (`ui/theme.rs`: accent, ok, warn, error, info), each
  one of the 16 ANSI colors; `SNOB_THEME=brand` is the one exception. The selection is
  reverse video.
- **A view entered from another is lent its guard and scratch directory**; from the
  profile card never call `ui::stories::browse` or `ui::highlights::browse`.
- **A fetch a key starts runs under a `Busy`** (`ui/browser/busy.rs`) that says what is
  going on and that `q` or Ctrl+C stops it.
- **A view's keys are in a table beside its binding** (`KEYS`, shown by `?`), and a test
  presses every key it names: change both together. `h j k l` are the arrows.
- **`stories` and `highlights` are separate commands** because a highlight has a tray
  level and an items level (`snob highlights someone 2`); `posts` has both too. Shared
  flags: `cli::MediaActionArgs`.

## Stories are handed to the system viewer

A view writes the file into the session's scratch directory (`ui/browser/scratch.rs`)
and opens it with `opener` in the user's own viewer. **The one thing drawn in the
terminal is a still picture** (`ui/preview.rs`, feature `preview`): on `p`, or small
beside the text once the cursor rests. Never a video, never anything marked as seen.
Where the terminal is known to draw pixels it gets kitty's protocol, iTerm2's images or
sixel (`ui/graphics.rs`), elsewhere half blocks; the terminal is never asked, and
`SNOB_IMAGES` overrides the guess.

## Hidden workers

The engine starts `snob` itself for its own processes, each with the line an
`exe::Work` builds (docs/engine.md, "Workspace map"): `__browser-owner`, `__job start`
and `__job run`, a job's walk, `watch once --automation <id>`, and `__update fetch` and
`__update apply`. The three hidden commands (`__browser-owner`, `__job`, `__update`)
are not in the help; `watch once --automation` is a command a person may type too.
`tests/worker_lines.rs` holds every line to a command `snob` takes, and
`tests/mcp_lines.rs` the lines the MCP server builds.
