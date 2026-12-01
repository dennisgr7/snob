# The command line

`crates/snob-cli`: the `snob` binary, its commands, its output and its terminal views.
A command is a front on the engine (docs/engine.md): it parses, asks, calls a use case and
prints its document.

> First draft, 2026-11-29: the sections below `Moved from the old AGENTS.md` were moved
> here whole and not yet rewritten. Where one of them and the code differ, the code is right.

## Which account a command acts as

The one `--account` or `SNOB_ACCOUNT` names, else the active one, else the only one.
**Several signed in, none active and none named refuses a command that acts as an
account** (exit 1, "none is active"), `watch start` among them, as the run it would start
(`watch once`) refuses. What acts as no account goes on: `watch automations`, `watch
status`, `watch deliver`, `watch unit` and `account list` (a use case says so with
`UseCase::who`; docs/engine.md).

---

Moved from the old AGENTS.md:

## Output contract

- **Standard output carries data only**; progress, prompts, warnings and
  full-screen views go to standard error.
- `--format json|ndjson|csv|xlsx|md|table` and `-o <file>` for lists and
  documents; `--json` for status commands; `-o -` is standard output. Not a
  terminal means JSON and no view; `--no-interactive` forces printing.
- **The JSON shapes are the types in `snob-core` (`model.rs`)**, separate from
  `snob-ig`'s wire models. A shape change is a contract change; fields are
  added, never removed or redefined.
- **A value that depends on the route says so in its doc**: `pinned` on a
  post read from the posts grid or the reels tab is pinned by the account
  read to its posts grid (the reels tab's own pin is not read), never on the
  tagged and reposts tabs; on a post read alone, pinned by any of its
  authors. A
  list's account carries `pfp_anonymous`, `you_follow` and `you_requested`
  only when known; a post carries `views` beside `plays`, which are not the
  same count; a post's `ai_label` is said where the answer carried the label,
  a grid's or a tab's, and a post read alone by its link may say none; a
  liker carries `is_private` only from the REST read, never from the likers
  dialog's query a browser sends.
- **A like's `--json` object** (`commands/like.rs`'s `as_json`, pinned by
  `a_like_serializes_to_the_contract_shape`) carries `action` (`like` or
  `unlike`), `reel` (`{code, pk}`, with `pk` as text, as a post's pk is),
  `outcome` (`like::Outcome::token`: `liked`, `unliked`, `already_liked`,
  `not_liked`, `declined` with exit 130, `unchanged`), `changed`, `liked`
  and `viewer`. In `snob status --agents --json`, each act carries `reel`
  (`{code}` for a like or unlike, else `null`), with `target.username`
  `null` for a like so a code is never presented as a username.
- **When the result would have been JSON, a failure is also one JSON object on
  the last line of standard error** (`report::error_json_for`): `code`, `exit`,
  `message`, `hint`, `url`, `cooldown_until` and `retry_at` (epoch seconds), and
  a finer `reason` (`ExitError::with_reason`): `busy`, `mcp_write_cap`,
  `walked_elsewhere`, `nothing_stored`, `stored_moments`, `different_moments`,
  `budget_wait`,
  `consent_required`, `declined`, `no_such_account`, `no_such_snapshot`,
  `not_delivered`, `not_this_account`, `too_many_jobs`, `job_stopping`,
  `no_such_job`, `refused_argv`, `list_limited`, `not_a_reel`, `not_a_username`,
  `not_all_saved` (a `-d --json` with a file that failed, its document printed first).

| Exit | Token | Means |
|---|---|---|
| 0 | `ok` | worked (a list cut short by `--limit` or `--max-pages` too) |
| 1 | `error` | failed, or a result refused as incomplete |
| 2 | | bad command line (clap); nothing done |
| 3 | `no_session` | no session, a dead one, or signed out here |
| 4 | `challenge` | the account needs verifying |
| 5 | `rate_limited` | throttled or in cooldown (`snob status` exits 5 in cooldown whatever was asked) |
| 130 | `interrupted` | Ctrl+C, a confirmation not given, a wait past `--max-wait`, standard input closing under `--stop-when-stdin-closes`, the driving program gone |

One vocabulary for `foundations/exit.rs`, `snob_core::watch::RunOutcome`,
`watch_runs.outcome` and the `--json` `outcome`.

- **Every string another person wrote goes through
  `snob_core::model::printable`** before a terminal, a JSON list or a report. It
  removes `Cc`, `Cf` and every `Default_Ignorable_Code_Point`, keeping a
  variation selector only after a symbol that takes one
  (`takes_a_presentation`) or a keycap base.
- **No at sign in a command handed over to be typed back**: PowerShell eats an
  unquoted one, and the command answers about the user's own account.

## Terminal UI

- `ratatui` draws; keys come through `ui/browser/input.rs`, never
  `console::Term::read_key`. `ui::tui::Tui` is the one claim on the terminal,
  restored on drop; a frame leaves in one write, and an unchanged one writes
  nothing.
- **A color is named by its role** (`ui/theme.rs`: accent, ok, warn, error,
  info), each one of the 16 ANSI colors; `SNOB_THEME=brand` is the one
  exception. The selection is reverse video.
- A view entered from another is lent its guard and scratch directory; from
  the profile card never call `ui::stories::browse` or
  `ui::highlights::browse`.
- **A fetch a key starts runs under a `Busy`** (`ui/browser/busy.rs`) that says
  what is going on and that `q` or Ctrl+C stops it.
- **A view's keys are in a table beside its binding** (`KEYS`, shown by `?`),
  and a test presses every key it names: change both together. `h j k l` are
  the arrows.
- `stories` and `highlights` are separate commands because a highlight has a
  tray level and an items level (`snob highlights someone 2`); `posts` has both
  too. Shared flags: `cli::MediaActionArgs`.

## Stories are handed to the system viewer

A view writes the file into the session's scratch directory
(`ui/browser/scratch.rs`) and opens it with `opener` in the user's own viewer.
**The one thing drawn in the terminal is a still picture** (`ui/preview.rs`,
feature `preview`): on `p`, or small beside the text once the cursor rests.
Never a video, never anything marked as seen. Where the terminal is known to
draw pixels it gets kitty's protocol, iTerm2's images or sixel
(`ui/graphics.rs`), elsewhere half blocks; the terminal is never asked, and
`SNOB_IMAGES` overrides the guess.
