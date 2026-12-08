# The engine

`crates/snob-engine` holds every action and every rule. The command line, the MCP server
and the desktop app are hosts of it. A new host (a phone app, a service) links
`snob-engine` and `snob-core`, opens the engine and calls use cases, and needs nothing
else. The crate's own map of its parts is the `//!` header of
`crates/snob-engine/src/lib.rs`.

## The door

```rust
let Opened { engine, .. } = Engine::open(EngineConfig::new(paths, secrets)).await?;
let whoami = engine.run::<api::accounts::Whoami>(Call::quiet(Who::Active), request).await?;
engine.close().await;
```

- **`Engine::open(EngineConfig)` is the only code that sets process-wide state**
  (`engine.rs`): what clients trust, the helper binary, where requests leave from
  (`Transport`), the old layout, whether somebody waits, where notices go, the root stop.
  A host fills the config and sets nothing else. A second open with another config is
  refused (`engine_open`). `crates/snob-core/tests/process_state.rs` lists every static.
- **The engine starts processes only through the helper** (`EngineConfig::helper`, the
  `snob` binary): the browsers' owner, a scan's job, an automation's run, the update
  fetch. With `helper: None` every start is refused (`no_helper`) and the browsers run in
  the host's own process: the case of a host with no `snob` beside it.
- **The engine installs no signal handler.** The host hands in its root stop
  (`EngineConfig::stop`), every call's cancel is a child of it, and a host leaving in
  order calls `Engine::close` first.
- **The engine asks nobody and draws nothing.** Each call carries its `Front`
  (`foundations::host`: `Progress`, `Ask`, `Notices`), the host's own.

## A use case

Every action is one type implementing `api::UseCase`, in one file
`api/<area>/<action>.rs`:

| Part | What it is |
|---|---|
| `SPEC` | its name, what it sends (`Nothing`, `Reads`, `Writes`), what it does in a cooldown (`WhenHeld`), and which fronts offer it (`Fronts`, each an `Offer`; **a front left out carries its reason there**) |
| `Request` | the arguments, typed and serializable (an agent's yes is bound to it); never a secret |
| `Out` | a `snob_core::doc::Document`: the one shape every front prints, answers or draws |
| `who` | which account the call acts as, out of the one it was given (`Call::who`); by default that one. `account list` takes `Who::ActiveIfChosen` (several signed in with none active is nobody, not a refusal) and `account use` the account it makes active |
| `ahead` | before anything is sent, from files alone: a refusal, an answer that needs no request, or the question the call needs a yes to |
| `run` | the action: glue over the free functions of the module that owns each rule, reaching its account only through `Cx` |

`Engine::run::<U>(call, request)` takes every call of every front through **one order of
checks** (`api/run.rs`): who the call acts as (`UseCase::who` of `Call::who`, from
files), `ahead`, the yes (`Call::yes`, asked through the front where it can ask, bound to
its account for an agent), then `run`. One line is logged, never the request.
`Engine::ahead` is the first two alone, which MCP calls before it asks.

- **A failure is one type**, `api::Failure`: an `ErrorDoc` (`snob_core::doc::error`: the
  JSON error object, its exit code and its `Reason`, a closed enum) and the error it came
  from. Every front reads it once (`Failure::of`).
- **A document is serialized one way** (`snob_core::doc::json`) and pinned by a snapshot
  beside it. The parity tests (`crates/snob-cli/tests/parity/`) hold the command line
  and MCP to the same document for the same action.

## Adding an action

1. Its document in `crates/snob-core/src/doc/<area>.rs`, with its populated sample and
   snapshot.
2. Its use case in `crates/snob-engine/src/api/<area>/<action>.rs`, listed in
   `api::entries()`. The rules it needs live in the module that owns them (`actions/`,
   `session/`, `accounts/`, `local/`, `agents/`, `automation/`, `jobs/`), never in the
   use case and never in a front.
3. On each front that offers it: a command (`crates/snob-cli/src/commands/`, which
   builds the request, runs `case::run` and prints the document), a tool
   (`crates/snob-mcp/src/tools/cases/`, answered through the single exit
   `answer::document`, where addresses an agent must not see are removed), and a backend
   call in the app (`apps/desktop/src/backend/engine/`).
4. A parity test in `crates/snob-cli/tests/parity/`.
5. AGENTS.md's list of use cases, rewritten by running
   `UPDATE_AGENTS_MD=1 cargo test -p snob-engine agents_md_lists_every_use_case_there_is`.

## Migration status

The use cases there are, are the list AGENTS.md keeps between its `api::entries()`
markers, written from `api::entries()` and held to it by
`agents_md_lists_every_use_case_there_is`. **A new action is written as a use case;
nothing is added to the older path.**

What still runs outside a use case, as a command or a view calling the engine's modules
itself, works and is tested:

- `login` (its readiness, check and welcome are the engine's, `accounts::login`),
  `import dyi` and `update`;
- the monitor's commands (`watch once`, `watch status`, `watch deliver`, `watch unit`,
  `watch setup`);
- a person's own `-d` (files named by the listing's numbers, `-o FILE`, `-o -`, whole
  highlights through `actions::highlights::save_highlights`, which keeps the pace between
  them and stops at the first refusal), a post looked into from a grid, and the terminal
  views;
- the app's profile tabs read on as their end nears, and its Reels section.

**No front holds a way to send.** The engine's functions take an `Acting`, never a
client. `Acting::client`, `Acting::client_shared` and `browser::cdp` are the engine's
own (a login watched from another machine is `accounts::login::remotely`), and
`foundations::ig` and `foundations::pace` re-export values alone. The client, the pacer
and the browser's protocol reach another crate only in a test build (`fronts.rs`,
`the_engine_reexports_values_and_never_a_way_to_send`). `fronts.rs` also counts, per file
and name, what a front still names of the engine's insides (`BOUNDS`); a count only goes
down, and the end state is no row.

## One engine, every front

- **One engine.** `snob-engine` holds every action and every rule. The command line
  (`snob-cli`), the MCP server (`snob-mcp`) and the desktop app (`apps/desktop`) are
  fronts on it. A front carries no action, check or limit of its own, and never reaches
  Instagram or a database another way.
- **Every action reaches every front.** A new action is built in the engine first, then
  offered on each front: a command, an MCP tool and a control in the app.
- **A front left out of a use case says why on the use case** (`Offer::No` in its
  `SPEC`). `crates/snob-engine/tests/parity.rs` fails when a front that offers a use case
  does not name it at a call site, or one left out gives no reason: **an unlisted gap is
  a failing test.**

What is not a use case is left out of a front for these reasons, and a new exception of
that kind goes in this list in the same change:

- **The Reels section is the app's alone** (the engine's `reels/`): the feed, the report
  of each play start and the reels each page names as shown, a reel's comments as
  `/reels/` reads them, and a reel of the feed saved into the app's downloads folder
  (`reels::save`). The feed is a queue handed out to be watched: every page past its
  first, and every play report, tells Instagram what the viewer showed, which only a
  front with a screen can say. The command line and MCP read a reel by its link
  (`snob post`, `snob_post`, and a profile's with `snob posts --tab reels`), its
  comments through the REST reads, save it as any post (`snob post -d`,
  `snob_post_download`) and like it (`snob like`, `snob_like`).
- **MCP never offers `login`**: signing in is the person's, in snob's own browser window
  or with a session they paste.
- **MCP never offers `import dyi`**: its argument is a path, and an agent never names a
  file.
- **MCP never offers `update`**: it replaces the binary the server runs, which then
  refuses every call (`upgraded`); `snob_status` says whether one is waiting.
- **MCP never takes a path or file name as an argument, nor sets up or changes an
  automation** (`watch setup`, the app's editor): it lists them and starts a run.
- **The app alone suggests names as one is typed** (`ProfileBackend::known_accounts`,
  on `snob_engine::session::cache::known_named`, read from the account's database,
  nothing sent). The command line and MCP take a name as written.
- **The app alone copies** a username, a profile's link or ID, a reel's link
  (`https://www.instagram.com/reel/<code>/`, built locally by the app's
  `system::reel_address`, nothing sent), or the usernames of the rows chosen in a list,
  and shows "About this account", whose rows the engine does not read yet. A view alone
  (the terminal list's `w`, the app's profile menu) opens a profile in the system's
  browser. None is an action of the engine and none sends anything: the command line
  prints the username and pk (the link too in its table, md and xlsx outputs), and MCP
  answers the username and pk.

## Workspace map

Rust 2024, resolver 3. Dependencies point one way:
`snob-cli -> snob-mcp -> snob-engine -> snob-ig -> snob-core`, and `apps/desktop`, a
GPUI workspace of its own, links `snob-engine` and `snob-core` in process.
**`snob-engine` is the one door for all three fronts**: `snob-cli`, `snob-mcp` and
`apps/desktop` depend only on `snob-engine` and `snob-core`, never naming `snob-ig`,
`rusqlite` or `keyring-core` (`FORBIDDEN_IN_FRONTS`) nor `reqwest` in builds
(`FORBIDDEN_IN_FRONT_BUILDS`). `snob-ig` never depends on `snob-engine`, `snob-mcp`,
`snob-cli`, `rusqlite` or `keyring-core`, and `snob-engine` depends on no terminal crate.
`crates/snob-core/tests/layers.rs` reads the manifests.

| Crate | Holds | Must not |
|---|---|---|
| `snob-core` | The domain: `Pk`, the models (the JSON contract), the documents every front answers (`doc/`), set arithmetic, filters (`filters.rs`), the development flags' registry and resolution (`flags.rs`), an automation (`automation.rs`), the monitor's diff and schedule (`watch/`), webhook signing and the one constant-time comparison (`watch::sign::same`), `Secret`, `Session`, the `RateBudget` trait and cooldown policy, `clock`, the vocabulary of what snob records of its own use (`telemetry/`), and pure `watch.toml` parsing and rendering (`watch::config`, feature `watch-config`, for `snob-engine` and `fuzz/`) | Do I/O: no file, database, network or directory (`clock` excepted) |
| `snob-ig` | The Instagram web client, hidden from all three fronts: `client/` (transport, headers, reads, the one writer `write.rs`, the CDN), `web/` (the page's request shapes and the Reels section's calls), `allowlist/`, `pager.rs`, `pace.rs`, `graphql.rs`, `error.rs` (the classifier of answers), `http.rs` (the one place `reqwest` is configured), `client_hints.rs`, `page_values.rs`, `login/`, and the readers of what Instagram answers (`model/`) | Touch SQLite or the keyring, or drive a browser: it only defines the page's request shapes |
| `snob-engine` | The door and every part below it, mapped in `src/lib.rs`: `api/`, `engine.rs`, `foundations/`, `session/`, `accounts/`, `local/`, `agents/`, `actions/`, `reels/`, `automation/`, `jobs/`, `browser/`, `platform/`, `telemetry/`, the private `store/`, `sandbox` (feature `testing`) and `fixtures` (feature `fixtures`) | Depend on `clap`, `console`, `indicatif`, `ratatui`, `crossterm`, `dialoguer`, `snob-mcp` or `snob-cli`; ask anybody anything; decide how anything looks |
| `snob-mcp` | `snob mcp`: the server over stdio and, with its feature `http`, over HTTP (`http.rs`); `tools/` by area, with `tools/cases/` for the tools on use cases; `answer.rs`, `front.rs` (`ServerEnv`, `McpFront`), `seal.rs`, `tasks.rs`, `card.rs`, `limits.rs`, `config.rs`, `args.rs` | Build an Instagram client or open a database; depend on `snob-cli`, its tests included (the lines it builds are parsed in `crates/snob-cli/tests/mcp_lines.rs`) |
| `snob-cli` | The `snob` binary and its library: `cli.rs`, `main.rs`, `commands/`, `output/`, `report.rs`, `progress.rs`, `front.rs`, `ui/`, the clap-tied half of jobs (`jobs/argv.rs`, `jobs/start.rs`, `jobs/dispatch.rs`), `snob mcp`, and the hidden workers the engine starts (`__browser-owner`, `__job start\|run`, `__update`, `watch once --automation`) | |
| `apps/desktop` | The app, linking `snob-engine` in process (docs/app.md) | Depend on `snob-ig`, `rusqlite`, `keyring-core`, `reqwest` in builds, a terminal crate, `snob-mcp` or `snob-cli` (`layers.rs`) |
| `snob-fake-ig` | `testing/fake-ig`: the fake Instagram the tests talk to (`world.rs`; its reels feed, documents, play report, like and comments, `clips.rs`) and a tab on it with no browser (`tab.rs`). Never published | Depend on anything above `snob-ig`; be named outside `[dev-dependencies]` (`layers.rs`) |

Inside the engine:

- **Which part a piece belongs to** is a question each part answers, in its `//!`:
  - `foundations`: does every other part stand on it, naming nothing above it but the
    store? What the host hands in (`host`), a failure (`exit`), a run's facts, the
    engine's sentences, and the values of Instagram's protocol a front may name (`ig`,
    `pace`, `pager`, `shortcode`, `tls`).
  - `session`: does it live as long as a call acting as one account? The `Acting`,
    which account that is, its budget and cooldown, the views' cache.
  - `accounts`: does it change or report which accounts are signed in, as a sequence of
    its own? Logins (`relay` from another machine), whose session is stored, an
    account's card, `status`, sign-outs and purges.
  - `local`: is it the safe face of what is kept on this computer, read with no account
    in use and nothing sent? Directories, secrets, private files and locks, the disk,
    the old layout, `watch.toml`, the development flags, storage.
  - `agents`: is it about AI agents alone? The MCP server's settings, key and client
    configurations, and the acts agents asked for.
- **An account is reached through an `Acting`**, opened by the engine for a use case
  (`Cx`). A front opens none itself but where `fronts.rs` still counts one
  (`commands/common.rs`, `snob-mcp`'s `front.rs`).
- **`actions::lists` returns data and where it came from, never how it looks.** The
  sentences it returns are `foundations::sentences`, plain text; the commands' wording
  and printing live in `commands` and `report.rs`. Every list comes out of
  `actions::lists::list`, its checks in a fixed order (cooldown, `--offline`, consent,
  cooldown again, counter poll, freshness, walk); it knows nothing of delivery.
- **A stored scan is `actions::lists::cross::kept`**: the newest pair of whole captures
  of one moment, served as `serve_stored` serves a list, sending nothing
  (`scan --offline`). Its sets and their counts under each narrowing are `cross::set` and
  `Scanned::tallies`, never a front's. The pairs last crossed are kept by the engine
  (`cross::Crossings`, in `Engine::kept`), by the ids of the captures they were read
  from, so the app's page of a scan reads its lists once for every set it shows.
- **The engine is handed what it needs from the front**, never reaches for it: who
  watches a walk and who answers the consent question (`foundations::host::Front`), where
  a notice goes (`foundations::host::with_notices` per task, `tell_notices_to` as
  fallback), what to undo before a forced exit
  (`platform::system::interrupt::before_a_forced_exit`), and the binary to start for its
  own processes (`platform::system::exe::start_as`, this binary unless told).
- **A job's stored command line is read by the engine alone** (`jobs::line::read`,
  clap-free, whose flags the command line's `argv::check` shares; a test holds the two to
  one answer). **Whether a walk may start among an account's jobs is `jobs::vet`**, for
  every front: the job running the same walk (`Walk::key`: the command, the account in
  any case, and the flags that shape what is read or answered, never how a yes was
  given) is handed back, another is refused. `jobs::check_ahead` asks the same reading
  only, ahead of a start.
- **Every process the engine starts takes `platform::system::exe::globals()` first**:
  empty but in a test app, where they are its sandbox (`exe::start_with`); the command
  line passes its own and sets none. **What follows them is an `exe::Work`'s line**
  (`Work::argv`: the owner, a job's start, its supervisor and its walk, an automation's
  run, the updater's fetch and apply), one builder that `snob-cli`'s
  `tests/worker_lines.rs` holds to commands `snob` takes. A test build logs each process
  it starts, which the app harness's privacy suite holds to the sandbox.
- **The parts stand on each other one way**, held by `crates/snob-core/tests/layers.rs`
  from the sources (`ENGINE_MAY_NAME`, `ENGINE_NAMED_ONLY_BY`). `store`,
  `foundations::host`, `foundations::exit` and `foundations::facts` name nothing else in
  the engine. `platform::system` names only `foundations::host` and `store`;
  `platform::files` only `foundations::host`; `platform::ffmpeg` only `platform::system`;
  `platform::log` only `platform::system`, `store` and `telemetry`; `telemetry` only
  `store`, `platform::system` and `foundations::exit`; `platform::update` only
  `platform::files`, `platform::system`, `foundations::exit`, `foundations::host` and
  `store`. `foundations::sentences` names only `foundations::exit`, `foundations::facts`
  and `store`; `browser` only `platform::system`, `foundations::host`,
  `foundations::sentences` and `store`. `actions::lists` names nothing of
  `automation::monitor`, `automation::automations`, `actions::posts`, `actions::media` or
  `actions::profile`; `actions::media` names no post. `automation::monitor` is named by
  `automation::automations` alone, and `automation::automations`, `reels`,
  `actions::writes` and `actions::writes::like` by no other part. A part held to such
  parts alone reaches nothing else through them either.
- **Nothing of the feed or the play report is named outside `reels/` and `browser/`**:
  not by the command line, MCP, the monitor, an automation or any other part
  (`FEED_AND_REPORT`, read by `the_feed_and_the_report_are_the_apps_alone` and
  `the_feed_is_kept_out_of_the_engine_but_the_section_and_its_browser`), so nothing of
  theirs can name a reel as shown. The command line's like reaches the reels tab through
  `actions::writes::like` alone.
- **A name that points up fails.** Move what is shared down, as
  `platform::system::sync::lock`, `platform::system::env::flag`,
  `foundations::sentences::label`, `actions::lists::retention`, `actions::media::Bounds`
  and `foundations::facts` are.
- **A log line's target is its module.** Moving one changes what a saved `SNOB_LOG`
  selects, so it gets a row in `platform::log::MOVED_IN_THE_ENGINE`.
- **Prose and protocol are apart.** `commands/watch/say.rs` is prose, reworded freely;
  `automation/monitor/payload.rs` is protocol (`SENT_SCHEMA = 1`, `PRINTED_SCHEMA = 2`),
  and an edit there is an integration change.

## Secrets, network and local data

### Secrets

- **Sessions** live in the system keyring (Credential Manager with
  `CRED_PERSIST_LOCAL_MACHINE`, Keychain, Secret Service), or with `--no-keyring` in a
  `0600` file in a `0700` directory (DPAPI-sealed on Windows), one per account. A stored
  session that does not parse, or that holds what no login can have stored
  (`held_to_shape`), is reported naming the field and never quoting it
  (`store/secrets.rs`); `session.json` is read up to 64 KiB.
- **Credentials are `Secret`**: `Debug` prints `<hidden>`, zeroized on drop, read only
  through `expose()` (keep it greppable), `==` in constant time. Never log or print a
  token. The headers that carry one (`Cookie`, `X-CSRFToken`, `X-FB-LSD`, a webhook's
  stored `Authorization`) are marked sensitive.
- **The MCP key** (`agents::mcp_server::key`, the one home of its form and of where it is read from; `snob mcp key` in `snob-cli`'s `commands/mcp_key.rs` says what the use cases answer):
  `snob_mcp_` and 43 base64url characters, nothing else accepted. Keyring only, whatever
  `--no-keyring` says; where there is none, `SNOB_MCP_KEY` in the server's environment,
  which wins wherever it is set. Clients read theirs from `SNOB_MCP_TOKEN`. Printed only
  to a terminal unless `--print` (the command line's alone), otherwise named by a 12-digit
  fingerprint; the command line and the app copy it for the person (`api::mcp::Key`, the
  key beside its document, never in its JSON), and make, replace or revoke it in the
  keyring alone (`api::mcp::KeyChange`, a key made handed over the same way, once; one
  for `SNOB_MCP_KEY` is made and kept nowhere). Neither variable reaches a child
  (`jobs::NEVER_INHERITED`).
- **The webhook's token and signing key** live in the keyring, never in `watch.toml`,
  and stay `Secret` until the request is made (`automation::monitor::webhook::Webhook`).
  **Each webhook of an app automation has its own** (`WebhookSecret`, entries
  `automation.<id>.<step>.token` and `.signing-key`), keyring only, never in its file;
  they go with the automation (`automations::remove_with`) and with `purge`.

### Network clients

`reqwest` is configured only in `snob_ig::http`. **No cookie jar**: the `cookies` feature
is off workspace-wide, so `.cookie_store(true)` does not compile; the session is an
explicit header on the one client meant to carry it.

| Client | Rules |
|---|---|
| Instagram API | carries the session; redirects followed by the transport, inside instagram.com |
| CDN (`client/cdn.rs`, `http::plain`) | HTTPS, CDN hosts only, never instagram.com; no credential argument exists |
| Webhook (`automation/monitor/webhook.rs`, `http::plain`) | no redirect; `User-Agent: snob/<version>`; `http://` only to private networks; `X-Snob-Signature: sha256=<hex>` over the exact bytes; retried, since it is the user's server |
| Updater (`platform/update/github.rs`, `http::plain_download`) | HTTPS to GitHub's release hosts only, every redirect held to them |

- **A webhook body** is `format` under `[webhook]` or `--webhook-format`
  (`automation::monitor::payload::outgoing`): snob's JSON, or the summary alone for
  Slack, Discord, ntfy or text (Discord's with its link syntax escaped: the words are
  another person's). A queued row keeps its content type, so a retry goes out as queued.
- **TLS**: rustls (`prefer-post-quantum`) on four targets, schannel on Windows ARM64,
  where rustls does not build without LLVM. HTTP/2 is required (HTTP/1.1 draws 429s).
  The platform's roots by default; `--strict-roots` narrows to Mozilla's (refused on
  Windows ARM64) and `--tls-extra-root` adds PEM files; neither reaches the webhook. The
  provider under rustls is `aws-lc-rs`, which `prefer-post-quantum` needs; signing is
  RustCrypto's `hmac` and `sha2`.

### Local processes

- **The browser's DevTools protocol is on a pipe** (`platform/system/pipe.rs`), never a
  port: a port hands the session to any local process.
- **The owner's socket admits the same user only** (`platform/system/local_socket.rs`;
  Unix: `0600` and `peer_cred`; Windows: a named pipe with a DACL for this user), and a
  connection that does not say who it is within 10 s is let go
  (`browser/owner/server.rs`).
- **`login --remote`'s relay page** gets JPEG frames and posts input, behind a one-visit
  token and a key in the URL fragment; the protocol never crosses the tunnel. It listens
  on a `0600` Unix socket, on a loopback port only where `ssh -L` cannot forward one
  (`accounts::relay::can_be_forwarded`).
- **Rotated cookies are written back** from the browser when a command leaves it
  (`browser/headless/write_back.rs`); a login is authoritative.

### Local data

- **Per user, never per directory** (`store/paths.rs` and `store/fs_security.rs`, app
  name `snob-ig`). On Windows the Local directory, not Roaming (WAL on a synced folder
  corrupts SQLite), with a user-only DACL written once a process per directory and read
  back after (`windows_acl`).
- **Per account** under `accounts/<pk>/`; `shared.db` for what accounts share. Kept a
  week: `answers` (`snob status --answers`, by call name, never path) and `mcp_acts`
  (`snob status --agents`). `watch_posts`, written only by `watch::commit_report`:
  thirty days, and each account's newest 36.
- **Jobs** under `accounts/<pk>/jobs/<id>/`, `0600` on Unix: a result kept a day
  (`jobs::KEEP_RESULT`), a job a week, at most 50.
- **Automations** (`store::automations`, reached through `automation::automations`): one
  JSON file each in the configuration directory's `automations/`, written whole under a
  lock and named by its id. Their runs are in `shared.db` (`automation_runs`, the newest
  100 each), each with what it found in sentences and as data (`automations::found`) and
  a sign of life every 20 s while it goes, which tells a run going from one killed
  (`AutomationRun::running`). What each action found last is in the reading account's
  database (`automation_marks`). Removing an automation forgets its runs.
- **An app's log** (`logs/`, `platform::log`): one JSON object a line, five files of
  1 MiB, nothing older than fourteen days; a command still writes its lines to standard
  error. Every string of a line goes through `log::scrub`, the second net under
  `Secret`, which also hides a reel's tracking values, a play's id and the CDN's query
  keys (`log::TRACKING_NAMES`). A crash report stays there too, and is sent nowhere;
  a panic is also recorded by where it happened, never its words ("Telemetry").
- **What snob records of its own use** (`telemetry/telemetry.db`, `store::telemetry`):
  thirty days and at most 128 MiB, sent nowhere ("Telemetry").
- **A reel's files for the player** (`reels::fetch::Fetcher`): whole files from the CDN
  into the scratch directory the front hands in, each written as a `.part` file removed
  on every path, a fetch dropped half-way included. Addresses older than
  `fetch::REFRESH_AFTER` (30 h, by the wall clock) are read again before fetching
  (`fetch::refreshed`); the files of the `fetch::KEPT` (5) nearest reels, three of them
  behind, are kept as the viewer moves, and all go on leaving the section, a sign-out and
  a switch of account.
  Nothing of the feed is stored, and the views' cache is unchanged by it. Saving a reel
  of the feed (`reels::save`) fetches each file after `clear_for_the_person`, with the
  two best tracks held to `media::MAX_BEST_BYTES` together, falling back to the
  progressive file (`posts::MAX_POST_BYTES`), said so, when declared heavier.
- **An account's card** (`accounts/<pk>/viewer.json`, `store::viewer`): its name, bio
  and the address of its small picture, kept from what a login's check was answered
  (`login::validate_seeing`), and read again from the browser's tab after the app's
  login and its day's check of the session, which sends nothing
  (`accounts::viewer::look_again`). **Asked for once only, right after the app's
  login**: the account's own profile (`accounts::viewer::read_after_login`, one request,
  both through `accounts::login::welcome`), which fills the card and the cache with its
  counters and downloads its small and largest pictures, so the welcome, the menu and its
  own page draw at once. The picture (the cache's `pictures/<pk>.jpg`) is one download
  from the CDN when its address changes (`accounts::viewer::picture`). The app draws the
  kept one at once, and a new one comes in once read. Both go on a sign-out.
- **The views' cache** (`accounts/<pk>/cache/`, `store::cache`, `session::cache`): what
  the account was last shown of each account, by pk (`profiles/<pk>.json`: names, bio,
  counts, how the two stand, and where its largest picture is, `cache::Addresses`, never
  handed to an agent), its highlights (`trays/<pk>.json`), the first page of each of its
  tabs (`grids/<pk>-<tab>.json`), the small pictures it was shown (`pictures/<pk>.jpg`),
  and the other pictures a view drew (`cache::Drawing`: an account's largest, a
  highlight's cover, a post's thumbnail), so a view shows the last known values at once
  while its usual requests run.
  - **It adds no request, and spares none but a picture already kept**, which is not
    downloaded again: a post's thumbnail, which never changes (`Keeper::fetch_thumb`),
    and the small and the largest picture the app draws of an account
    (`api::content::ProfilePage`, the app's `pictures`, and `actions::profile::largest`,
    which finds the largest from where the last profile read named it, after a restart
    too), so a changed one is shown once the kept one is swept. A highlight's cover is
    downloaded again, as it can change. Without a browser (`SNOB_NO_BROWSER`) a kept
    largest picture also spares the by-id request that names its address.
  - **It is filled only where an answer already arrives**: `Acting::profile_named`
    (which a list's resolve, a profile read and the monitor read through), the tray
    `actions::profile::read` asks for, the first page `actions::posts::first_page`
    reads, the counter poll, and a picture a view downloads from the CDN
    (`Keeper::fetch_picture`, `fetch_drawing` and `fetch_thumb`, the small pictures of a
    list's rows looked at and the thumbnails of a tab's later pages included). **But for
    those pictures it is never read to decide whether to ask**, so it has no refresh rule
    but the sweep.
  - **It is kept by the account that saw it**, so what a private account showed one
    account is never another's. Nothing is kept once the session is signed out, and the
    directory is never made where the account's is not. One sweep: 30 days unrenewed,
    then the oldest past 32 MiB (`cache::KEPT_FOR`, `AT_MOST`). It goes whole on a
    sign-out and a `purge`.
- **What is kept, measured** (`local::storage::measure`): by kind (databases, cache,
  browser profiles, jobs, logs, update, scratch, other, telemetry) and per account,
  **from metadata only**, no database opened. `storage::clear_cache` removes the cache and nothing else:
  never a session, a stored list or capture, `watch.toml`, `accounts.toml`, a job or its
  result, a log, a browser profile (each holds a session) or a downloaded update. The
  disk it is all on is asked its size and free room (`local::disk::volume`).
- **Forgetting an account's history** (`local::storage::forget_history`) deletes from
  its database what it walked and what the monitor made of it (`snapshot_members`,
  `snapshot_pages`, `scan_pairs`, `snapshots`, `watch_marks`, `watch_runs`,
  `watch_deliveries`, `watch_renames`, `watch_renames_sent`, `watch_posts`,
  `own_writes`, `automation_marks`, `username_history`, `accounts`, `users`), its jobs
  and their results and its cache, then `VACUUM`s. **It keeps everything a rule reads
  before sending**: `rate_budget`, `sitting`, `cooldowns`, `account_reads`, `answers`,
  `mcp_acts`, `watch_post_marks` (and the account rows it names), `watch_state` and
  `meta` (`store::db::forget`, whose test fails on a table in neither list), and the
  session, the browser profile, the card, `accounts.toml`, `watch.toml` and `shared.db`.
  It is refused while a job runs or its `spend.lock` or jobs lock is held, and holds both
  while it works.
- **One writer at a time**: `session.json` and `watch.toml` are replaced under a lock on
  `<temporary>.lock` (`fs_security::replace_private_alone`); `accounts.toml` changes
  only through `Registry::update`, under `accounts.toml.lock`. `watch.toml` and
  `accounts.toml` are written from a template, tested to round-trip.
- **`save_to` is written by the person only**, in `watch.toml`, never a flag; snob never
  writes over a file already there.
- **Reading for a report writes nothing of the account's**: `status`, `snapshots`,
  `changes`, `scans` and `--dry-run` use `Store::read_existing` (no create,
  `query_only`, an older schema migrated in memory), which leaves no `-wal` or `-shm`
  file that was not there before; while another process has the database open they
  stay, and nothing is folded in.
- `snob purge` removes everything but the binary.

### Signing in

**Where the session goes is settled before anything is asked or captured**
(`accounts::login::ready_store`, which every front calls first): the keyring, or a
private file where none answers (`Ready::fell_back`, which a front says), and a data
directory that takes a file. A browser login and a paste check the directory again before
a window opens or the session is sent, so nobody finishes a two-factor login with nowhere
to keep it.

**A browser login's profile takes the account's place only once nothing runs on it**
(`browser::owner::make_way`, then `headless::profile::ProfileSwap`): the login claims
both profiles with a file beside each (`profile::Claim`), so no browser starts on them;
the owner closes its own, and a command running its browsers itself (`SNOB_NO_OWNER`)
closes the account's within two seconds and the request it has in flight, as it does for
a sign-out, or at its next request, whichever comes first, and starts it again on the new
profile. The claims go once the profile is marked as the login's, so a browser started
for a walk still holding the older session keeps the login's (`sync_cookies`). The login
waits up to thirty seconds, as a sign-out does; past them it keeps the session, leaves
the profile it happened in where it is and says so, and moves nothing.

### Signing out

`logout`, `purge` and an agent's `snob_logout` are one sequence
(`accounts::logout::stop_jobs` and `sign_out_everywhere`). **Which accounts leave is
decided from files before anything is asked** (`Leaving::who`): a name is that account,
and only the one the call acts as, or a refusal (`not_this_account`,
`no_such_account`); it never becomes every account. Only a call as `Who::Active` with no
name (`snob logout`) signs out every account found when it acts as none; the app names
the pk it signs out. From the command line, every account (`logout --all`) and a purge of
everything act as no account (`Who::Nobody`), so a list of accounts that is gone or
damaged never keeps them from running; over MCP they act as the resolved account, to
which the yes is bound (docs/mcp.md, "Accounts and hints").

1. Stop the account's jobs and **hold its jobs lock until the session is gone**.
2. **Sign it out for every other process** (`browser::owner::sign_out`): its `signed-in`
   list is emptied, under `signed-in.lock`, and a killed save's `.session.json.tmp`
   removed. A walk, the monitor or an agent still holding the session is refused its next
   request with exit 3, `IgError::SignedOutHere` ("signed out on this computer", never
   "expired").
3. Release the browsers; remove the profiles once nothing uses them: no browser runs on
   one and none is still leaving it. Chromium lets go of its own lock before it has
   finished writing the profile, so the snob process that started a browser holds
   `snob-browser.lock` in the profile until every process of that browser is gone
   (`headless::profile::BROWSER_LOCK`), and a browser is not started on a profile while
   another snob holds it. **The lock outlives a snob that dies first**: on Linux and
   macOS its browser closes itself once its pipe is gone, writing the profile for about
   a tenth of a second, so a keeper forked with it holds the lock until the last of
   them is gone, giving it five seconds and the kill (`pipe::BrowserProcess::hand_down`);
   on Windows the job ends the browser with it.

- **A sign-out holds through any later login**, which admits its own session only
  (`AccountPaths::admit_session`). A stored session signed out of is refused by every
  command at its start (`foundations::sentences::SIGNED_OUT_HERE`).
- **An account directory never exists without its `signed-in` list**: a new one is
  built as `accounts/<pk>.making-<pid>-<n>` with the empty list inside and renamed into
  place (`paths::make_signed_out`), so it starts with nobody signed in. A directory made
  without the list refuses nobody until its first sign-out or login.

### Migrations

A published migration is never edited; add the next numbered file in `store/db/sql/`
(`store/db/sql/shared/` for `shared.db`). No `PRAGMA foreign_keys` in a migration;
rebuild a table by create, copy, drop, rename (`SQLITE_DBCONFIG_DEFENSIVE` forbids
`writable_schema`). Counts are not `u64` columns (`fallible_uint` is off on purpose):
they go through `store::db::count_to_sql` and `count_from_sql`, and a negative one reads
as not known.

## Updates

- **How snob was installed decides how it is updated** (`platform/update/how.rs`):
  Homebrew, Scoop, WinGet and Cargo by their own command; a script install by replacing
  itself; the `.deb` only by `apt` as root (run on a terminal, printed otherwise). A
  build in a Cargo `target` directory never updates.
- **The desktop edition's two packages** (docs/release.md). The Windows installer's copy
  (`installer`, its uninstaller `unins000.exe` beside `snob`) replaces itself from the
  desktop archive as a script install does; the person's list of installed programs
  keeps the installer's version until the next installer runs. **Snob.app's (`bundle`,
  `<name>.app/Contents/MacOS/` with an `Info.plist` naming `dev.dennisgr7.snob`) is
  never written into**: on Apple silicon a file changed in a signed bundle stops it from
  opening, and the release has no archive of the app for macOS. `snob update`, its
  `--check` and the day's check say where the new app is (`open
  https://github.com/dennisgr7/snob/releases/latest`), download nothing and exit 0.
- **Every command takes part first** (`platform::update::at_start`): it applies a staged
  version when no other snob runs (`running.lock`) and starts the day's check detached
  (`__update fetch`). `snob mcp`, the owner and jobs take no part.
- **Checked against the release's `SHA256SUMS`** on download and before it is applied;
  unpacked by the system's `tar`. Never backward, never a pre-release.
- **State** in `update.json` (`snob update --status`, and `update` in `snob status
  --json`), with `--auto off|notify|download|apply` (default `apply`).
- **Never** in a sandbox (but a `testing` build with `SNOB_TEST_UPDATE_ORIGIN`), with
  `CI` or `SNOB_NO_UPDATE_CHECK` set, or on a pre-release build. No retry.
- **An install is updated as the edition it is** (`platform/update/edition.rs`): the
  app's file beside `snob` makes the desktop edition, never a setting. Its three binaries
  (`ffmpeg`, `snob-desktop`, `snob`) come from one archive and are written whole beside
  theirs before any is swapped (`apply::replace_all`): `ffmpeg` first, the app next and
  `snob` last. An install without `ffmpeg` gains it in the same step; an archive without
  it still updates the other two. The app counts as a running snob while it is open
  (`Role::Counted`), so nothing is applied under it. `edition` is in `snob update
  --status --json` and `snob status --json`.

## Flags

A development flag decides whether a build offers something still being made, and how
it is shown: a section of the app, a control, a way a page is laid out. **It never widens
a rule of the engine**: no flag adds a write, quickens the pace, skips a consent, marks
anything as seen or lets a call out of the allowlist. `crates/snob-core/tests/flags.rs`
keeps every name of the flags out of `snob-ig` and out of the engine's pace, consent,
writes and Reels feed (`NEVER_FLAGGED`).

- **The registry is `snob_core::flags::Flag`**: a closed enum, a variant a flag, each
  with its `id` (a lowercase token), the value it ships with (`ships`) and one sentence
  saying what it shows (`shows`). Code names a variant, never an id: an id is written in
  the registry alone (the guard). It holds `Search` (`search`), shipped off: the app's
  Search section.
- **Two kinds of build**, decided at compile time in one place
  (`local::flags::BUILD`): a **released** build, the release profile without the
  `testing` feature, which is all `release.yml` packages, and a **development** build,
  one with `debug_assertions` or the `testing` seam. A released build's flags are fixed:
  each is what it ships, no file or variable is read, and a change is refused before
  anything is written (`flags_fixed`).
- **In a development build**, `SNOB_FLAGS` wins over the file, which wins over the
  registry (`snob_core::flags::resolve`, pure, taking the kind of build as an argument,
  so both kinds are tested from a debug run). `SNOB_FLAGS=search,-other`: a name turns
  its flag on, a leading `-` turns it off, the last word on a flag wins; an unknown name
  is ignored and logged. The file is `<config>/flags.json`
  (`{"schema": 1, "set": {"search": true}}`), per user and not per account, written whole
  under a lock as `telemetry.json` is. It keeps only what was changed (a reset removes
  the key) and **keeps an id this build does not know** when it is written again, so a
  newer snob's flag is neither lost nor a reason the file does not read. A file that
  does not read is the registry's values, said in the log, and the next change writes it
  again.
- **The engine reads them at its open and keeps the snapshot** (`Engine::flags`, a value
  of the engine, no static); `Engine::read_flags_again` reads the file and the variable
  again, as the app does when its window is looked at again. A front reads the snapshot
  and resolves no flag itself. `api::flags::Flags` lists every flag (its id, on or off,
  where that came from, its sentence, and whether the build's flags are fixed: the
  document `doc::flags::Flags`) and `api::flags::FlagChange` turns flags on, off or back
  to the build. Both send nothing and act as nobody. **Only the command line offers
  them** (docs/cli.md, "Development flags"): an agent never changes what the person is
  offered, and the app follows the flags without a page of them.
- **Adding a flag**: its variant and its three arms in the registry, shipped off, and
  the code that reads it (`Flags::on`), which the guard requires: a flag nothing reads
  fails it. **Removing one**, once what it gates ships or is dropped: the code reading
  it keeps the branch that stays, then the variant goes. A file still naming its id is
  left as it is, and an older snob reading it still knows it.

## Rust

- **Errors**: `thiserror` enums in the libraries below the engine, `anyhow` in
  `snob-engine`, `snob-mcp` and `snob-cli`, with `ExitError` for anything with an exit
  code (`exit::exit_code_for`). Instagram's answers are classified in `snob_ig::error`
  (status codes lie; the body says why); everything in `snob_ig::model` but `pk` is
  optional.
- **Lints**: `undocumented_unsafe_blocks` and `return_self_not_must_use`, each added for
  a defect this codebase had; no `pedantic` or `nursery`. The one `unsafe fn` is
  `snob_engine::store::windows_user::User::of`.
- **Dependencies**: every dependency and feature in a `Cargo.toml` says why it is there
  and why its features are what they are; features are narrowed to what is used. No
  OpenSSL and no `ring` on any target; `aws-lc-rs` only as the provider under rustls, on
  the four targets that build it.
- **Release profile**: `opt-level = "s"`, fat LTO, one codegen unit, stripped,
  **`panic = "abort"`**: no destructor runs on a panic, so durable state is committed as
  it is made, and code fed by a browser never panics. The app's release profile
  (`apps/desktop/Cargo.toml`) aborts too, so a panic never leaves it running without one
  of its tasks.
- **Crash reports**: every process nobody watches keeps one in the log's directory, sent
  nowhere (`log::keep_crashes`): the app, which offers it at the next start, `snob mcp`,
  and the processes the commands, the app and a timer start (`unwatched` in `main.rs`).
  A command a person typed shows its panic on the terminal. **A native crash** (a
  signal on Unix, an exception nothing handled on Windows) leaves a record of 40 bytes
  while the process records (`platform::system::crash`, installed by
  `telemetry::begin`): the signal or the exception's code, and the faulting
  instruction's distance from the start of snob's executable in memory when it lies
  there, which the release's symbols turn into a line. No minidump: one carries stack
  memory, which may hold a name or a token. The handler allocates nothing, takes no
  lock and formats nothing, runs on the thread's alternate stack, and hands the fault on
  to what was installed before it (Rust's stack-overflow guard, the default action), so
  the process dies as it would have; a panic's abort is not recorded twice.
- **`tokio` with exactly two workers** (`main.rs`), so a blocked task cannot starve the
  Ctrl+C handler.
- **Every future `main`, `run` and `dispatch` awaits goes through `boxed`** (`main.rs`),
  a new command's arm included, or a debug build overflows the 1 MiB main stack on
  Windows.

## The monitor

`automation::monitor` runs `snob watch` and a timer's `watch once`.

- **A run compares against what was last reported** (`watch_marks`), not the newest
  capture; a report is queued before its mark moves.
- **A post is new when its pk was never seen and it was taken after the newest one
  seen** (`snob_core::watch::posts`); a first read lays a baseline and says nothing. A
  `taken_at` more than a day ahead of this machine's clock never becomes that floor
  (`automation::monitor::posts`'s `AHEAD_AT_MOST`). **`counts.total` does not count posts.**
- **The delivery queue is drained once per run**, after every account; a report is owed
  for a week. `watch once` exits 1 (`not_delivered`) when one it tried did not arrive;
  `watch deliver` is the drain alone, sending nothing to Instagram. Receivers deduplicate
  on `run_id`, never on the queue's reused row id.
- **`watch unit` prints a unit running `watch once --when-due` every 15 minutes**, and
  with `--install`, `--remove` and `--status` puts it in place, takes it out and asks
  after it (`platform::system::service`; see "Automations", "The system timer"). The
  schedule is evaluated only in snob, and a run not due reads no session and sends
  nothing. **A scheduler's `--when-due` with no schedule in `watch.toml` (or no file) has
  nothing due for the monitor and is not an error**: it still runs the automations that are
  due, and with none it exits 0 and says nothing, so the app's tick and a timer never fail
  on a machine where the monitor was never set up (a terminal is told, as a note, that nothing
  is scheduled). Naming an account beside it (`watch once <account> --when-due`) still refuses
  with the hint to run `snob watch setup`. **A run counts from its start**, but for one that ended for want of a network
  (`automations::run::offline`): the next look runs it again.
- **A schedule**: `--every` is a floor from the last run; `--on/--at`,
  `--days/--months/--at` or `--cron` a calendar. The next run is on the calendar and
  past the floor (`--every 2w --on mon`, `--days "first mon"`, which cron cannot say),
  on the wall clock. Cron's day of the month and day of the week combine with OR;
  `--days` (dates and weekdays of the month, either one) beside `--on` is refused, and
  `--months` narrows either. `watch.toml` says `schema = 3` only when it has `days` or
  `months`.
- **A run records when it was due, began and ended** (`RunTiming`); late is past
  `automation::monitor::LATE_AFTER` (30 min) beyond its jitter. What it reports as spent is what the
  pacer was charged.

What it reads of posts, and how often, is docs/instagram.md, "The monitor's posts".

## Automations

`snob watch` and the app's automations are one thing: steps on a canvas joined by arrows
(`snob_core::automation`), triggers to actions to filters to outputs (`can_join`), a
disabled step left out of a run.

- **The canvas runs what it draws**: each output an action reaches gets what the filters
  of its own way there let through (`Planned::routes`; two ways into one output share
  what both let through), and an automation may have several. The history keeps what
  the widest way lets through (`Planned::only`). The monitor's reads that reach the same
  outputs through the same filters are one tick, and each output is sent the tick
  narrowed by its filters (`TickReport::narrowed`, `delivery::deliver_routed`), every
  report queued with the marks in one transaction. `watch.toml` holds one webhook, so a
  second is `NotInWatchToml` there.

- **`watch.toml` is the automation `watch`** (`store::automations::from_watch`), and
  `snob watch` builds its entries from it (`automation::automations::watched`). The app
  writes it back only when the file can hold it (`to_watch`, else
  `Problem::NotInWatchToml`). The others are JSON files under the configuration
  directory's `automations/`, no secret in them.
- **What an action reads**: lists and posts are the monitor's tick; the rest
  (`automation::automations::read`: unfollowers, fans, friends, the friends two accounts
  have in common, who of the people you follow follow an account, a profile picture)
  read every list through `actions::lists::list`. **Nothing writes to Instagram.** An
  account's lists or posts are read by one automation at most (`clashes_with`), since
  what has been reported of them is kept once.
- **Only what changed** is a read's setting (`Step::Read`'s `changes`), and "changes"
  a filter as files drawn before it say it; a read with no setting follows that filter.
  The lists and posts always tell what changed. **Filters**: verified, unverified,
  public, private (`filters::Filter`), and "changes": what came and went since the last
  report, against the mark `automation_marks` keeps in
  the reading account's database, moved in the transaction that queues the report. **The
  mark is every account the action found, before its filters**, and who came and went is
  worked out over it and filtered after: under "public" an account that turns private
  has not gone. A mark kept of a filtered set, as older runs left it, reads as it is.
  **They act on every action that finds accounts**: behind "followers and following"
  they narrow who came and went in the report, its summary, what the history keeps and
  the webhook, while `watch_marks` still name the whole captures. Posts and a profile
  picture find none, so no filter follows them (`Unjoined::NothingToFilter`, and
  `Problem::NothingToFilter` for a file drawn before).
- **When**: each schedule trigger is a `watch.toml` schedule (`Spec`, built in one
  place). `snob watch` (the scheduled mode) and a timer's `watch once --when-due` run
  every automation that is due, from its last start in `shared.db`'s `automation_runs`.
  **An automation runs once at a time** (`automations::claim`, a lock on
  `automations/<id>.lock` in the data directory): a run holds it from before it asks
  whether it is due until it ends, so a system timer and the app asking together run it
  once; a scheduled run that finds it held leaves the automation to its holder, and one by
  hand ("Run now", `watch start`) waits for it to end and runs after.
- **A run that found no network** (no name resolved, no connection, a page that never
  loaded, and nothing found; `foundations::exit::for_want_of_a_network`) is marked so in
  `automation_runs` (`shared/005`) and does not count as its schedule's run: the next look
  of a timer runs it again. It is never a push-back, so no cooldown follows, and one look
  a tick is all it gets: no loop.
  `watch once --automation <id>` runs one now, which `watch start`,
  `snob_automation_run` and the app's "Run now" start through one use case
  (`api::automations::AutomationStart`), **refusing one that cannot run before anything
  is asked or started**, and refusing every run with no `snob` to start (`no_helper`).
- **A manual trigger** (`Step::Manual`) is never due: a scheduled run reads only what a
  schedule leads to, a run by hand what every trigger does (`Automation::reads_when`),
  and one with no schedule is `Next::ByHand`, which neither the scheduled mode nor a
  timer waits for.
- **An app automation's webhook** gets its own headers, and its own token and signing
  key from the keyring (`delivery::delivery_of_step`), **never `watch.toml`'s**; its
  report is event `automation.found` (`automation::automations::payload::found_payload`).
- **"Notify me"** (`Step::Notify`) shows a notification on this computer with the run's
  summary, narrowed by its way's filters, only when the run found something
  (`automation::automations::notify`). The process that runs the automation sends it,
  with what the system has and no dependency: `notify-send` on Linux, `osascript` on
  macOS, each with its words as arguments, never a shell, and on Windows a
  notification-area icon's balloon (`Shell_NotifyIconW`), shown as a toast, the icon
  removed after 8 seconds, which a run waits. Where none can be shown (no `notify-send`,
  a task run with nobody signed in to Windows) the app's panel says so, or a run says it
  in its log.
- **Each automation keeps a library** (`automation::automations::results`): files under
  `automations/<id>/library/` in the data directory, and those a step saved in a folder
  the person chose, pointed at, indexed in `shared.db` (`automation_library`, migration
  `shared/004`). **A profile picture is always kept there**, and is new when its digest
  differs from the last one kept for the step (with or without a folder); an account
  read leaves a JSON result with no `pfp_url`; post media with no folder is saved there.
  **At most 500 MiB of its own files per automation**, the oldest removed first; a file
  of the person's is never removed, and one gone is listed as unavailable. It goes with
  its automation (`remove_with`) and with the data directory (`purge`), and Storage
  counts it as the `automations` kind. `api::automations::AutomationLibrary` lists it
  (`snob watch library`, the app's automation page); **no agent is offered it**, since
  every result is a path on this computer.
- **Whether anything runs the schedules**: every scheduler writes down when it last
  asked (`Shared::scheduler_asked`: `watch once --when-due`, the loops of `snob watch`,
  `run_due`), and a listing's `scheduler_alive` says one asked within 30 minutes
  (`automations::scheduler_alive`). The app, while open, starts `watch once --when-due`
  every 15 minutes (`exe::Work::WhenDue`, `automations::run_when_due`) unless its setting
  is off.

### The system timer

`snob watch unit --install` (`platform::system::service`) puts in place, for the user
running it, the unit `watch unit` prints: a systemd user timer (`OnCalendar=*:0/15`,
`Persistent=true`) on Linux, a launch agent (`StartInterval` 900, loaded with `launchctl
bootstrap gui/<uid>`) on macOS, a scheduled task registered from its XML with `schtasks`
on Windows. Cron is printed only.

- **Only what snob wrote is replaced or removed**: each file and the task's description
  carries `service::MARK`; a unit of the same name without it (one pasted from `watch
  unit`) is refused on install and left on removal. Installing again rewrites what
  changed and starts it again; `--remove` with nothing installed does nothing.
- **It runs as the user who installs it**, with that user's data directory and session;
  refused as root. **Nobody signed in** needs, on Linux, lingering (`loginctl
  enable-linger`, which install checks and says) and a session the file holds (`snob
  login --no-keyring`), since no Secret Service is unlocked then; on macOS automatic
  login, without which the agent loads at the next login; on Windows `--signed-out`,
  where `schtasks /RP *` asks for the Windows password itself and Task Scheduler keeps
  it (logon type `Password`). **Never S4U** (`/NP`): such a task has no access to the
  user's DPAPI keys, so neither to the Credential Manager nor to the sealed file.
  Unverified: a headless browser in session 0 with nobody signed in.
- **Every program goes through `service::Commands`** and every path is under a
  `service::Place`, so the tests start nothing and write only to a temporary directory.
- `--status` says whether it is installed, what the scheduler says of it, and when a
  scheduler last asked (`automations::scheduler_last_asked`).

## Telemetry

snob records what it does on this computer, for the person to read and, when they choose,
hand over as a file. **Nothing is ever sent**: there is no network client in any of it.

- **What a record can say is a closed vocabulary** (`snob_core::telemetry`): events
  (`Event`, stamped as a `Record` with the time, a random number of the process's run and
  its place in it), the machine (`Machine`: system and version, architecture, cores and
  memory in buckets, the two letters of its language and region), and the structure of
  an answer (`Skeleton`). Every field is an integer, a flag, a moment, a closed set of
  tokens or a container of those: no name, address, path or free text, no account, not
  even a hash of one, and no value or length of an argument.
- **The compiler proves it.** Every type is declared through `anonymous!` or `closed!`,
  which refuse a field whose type is not `Anonymous`; `anon.rs` alone says what is.
  `crates/snob-core/tests/telemetry.rs` reads the sources for the rest (what `anon.rs`
  lists, nothing declared past the two macros, no type that carries text, the engine's
  statements into the file).
- **An answer's structure keeps no value**: `Skeleton::of` reads the JSON with a visitor
  that drops every scalar, writes a key only when it is in the dictionary compiled into
  snob (`telemetry::keys::KEYS`, appended only) and `unknown` otherwise, since an answer
  may key a map by a pk or a name, and collapses an object with more than 64 unknown keys
  or deeper than 32 levels. A skeleton's identity is the first 8 bytes of the SHA-256 of
  its JSON (`ShapeId`).
- **The names mirrored from elsewhere** (`Case`, `Op`, `ErrorClass`, `CliCommand`,
  `McpTool`, `McpArg`, `Screen`, `FlowEvent`, `AppAction`) are written in full from their
  sources. Once a part records, a test beside its source holds the mirror to it
  (`every_use_case_has_its_telemetry_name`, ...), so a new use case, call, tool or command
  needs its token. `Op` names the feed's two calls `reels_home` and `reels_page`.
- **Tokens are a contract**: appended, never renamed or removed, pinned by the
  vocabulary's snapshot (`snob_core__telemetry__tests__vocabulary.snap`, which also pins
  `KEYS`); `VOCABULARY` lists every closed set.
- **What is offered for export** is `worth_offering`: an error with no reason, or a class
  that says snob misread Instagram or its browser; never no session, a cooldown, an
  interruption, a decline, or a run without a browser refusing what only the browser
  reads (`browser_only`). A panic is kept by where it happened (`SourceId`, a hash of
  the file's path inside the repository, and the line), never its message.
- **Summaries** (`telemetry::summary`) count records per kind, use case, call, command,
  tool and screen, with latencies in powers of two from 1 ms; `merge` is associative, for
  reading many exports together.

### The recorder and its file

- **One recorder a process** (`snob_engine::telemetry`, the static `RECORDER`): begun by
  the first of a host's `telemetry::begin(paths, process)` and `Engine::open`, which
  begins it with `EngineConfig::process` (`other`/`embedded` unless the host says). It
  stamps each event with the time, a random `u64` made at its start (the run; nothing
  links two runs, there is no install id) and its place in the run, and records
  `Started` with snob's version and the machine (`platform::system::machine`).
  `record` is a push under a short lock: it never blocks, never fails, and does nothing
  when off. `finish(outcome)` records `Ended` and waits at most 500 ms for the write.
- **What the engine records itself**: every use case `Engine::run` runs (`UseCase`: its
  name, for whom, its outcome and reason, the class of an Instagram error, how long),
  how a yes was settled (`Asked`), and every failure `platform::log::failed` logs
  (`Failed`, its class, outcome and reason, never its words).
- **Every request to Instagram** (`telemetry::requests`, the observer `snob_ig::observe`
  defines, handed to the one place a pacer is assembled, `session::app`, and to the CDN
  clients built by hand, `reels::fetch` and `actions::fetch`): `Request` with its call
  (`Op`), how it left, its status, how long its answer took, its size, the page of a
  walk, the class of a refusal, how the client reacts to it and whether it was a
  push-back; `Undecoded` for an answer that did not read as its call's; `Cooldown` when
  a push-back starts one, in whole hours rounded up; `Waited` for each wait the budget
  imposed. The observer only watches: it adds no request, retry, wait or charge.
- **The structure of an answer, never its values.** A JSON body of at most
  `SKELETON_AT_MOST` (2 MiB; the largest answers snob reads are list pages of some
  200 KB) is read by `Skeleton::of` on the request's task, and its `ShapeId` goes in the
  event; the structure itself is written once into `shapes` however often it is met
  (counted in `times`), at most `SHAPES_QUEUED_AT_MOST` (256) different ones between
  two writes. A larger body is `too_large`, HTML is `html`, and neither has a
  structure. **A key not in the dictionary** (`KEYS`: the keys of `snob-ig`'s readers,
  those the fake Instagram answers with, held by
  `every_key_the_fake_answers_is_in_the_dictionary`, and the error bodies'; appended
  only) **is written `unknown`.**
- **Files off the CDN are summed**, by the tab or by the CDN client: one `Fetches` a
  write and a purpose (`reel` for the Reels viewer's files, `other` for the rest), with
  how many, how many failed, their bytes and their time, never one event a file and
  never an address.
- **What runs unattended records as it runs**, for the person to be offered what failed
  when nobody was watching: the monitor (`Monitor`: a run's start and its end with its
  outcome, a run that began late, each account's tick with its outcome, each delivery
  attempt by its number), a job (`Job`, by its supervisor: its walk started, finished
  with its outcome, canceled, killed past its grace; the walk records its own failure),
  the updater (`Update`: a newer version named or none, staged, applied, failed), the
  browser (`Browser`: the owner listening, none found, one launched with its kind, major
  version and time, one that would not start, a tab lost, a push-back heard, cookies
  written back) and ffmpeg (`Ffmpeg`: found, with the version its `-version` says within
  a second, read once a process; missing; one that failed). A tick that fails and an
  update that cannot be staged or applied go through `telemetry::failed`, which raises
  the offer (`unattended`) that the next command a person types, or the app, makes.
  **The same error told again as it goes up** (a tick's, then the process's) is one
  failure. Never a version string, a message, a path, an address or a profile.
- **Batches, one thread.** The queue holds at most 4,096 events, the oldest normal ones
  dropped first and counted (`Dropped`); the thread `snob-telemetry` writes it in one
  transaction every 2 s while something is queued, at 256 queued, at once on a failure,
  and on `finish`. The file is opened at the first write and never before.
- **Its file**, `data/telemetry/telemetry.db` (`store::telemetry`), has a migration chain
  of its own (`store/db/sql/telemetry/`): `events` (the event's JSON, its kind and grade
  copied out), `shapes` (an answer's structure once, however often met) and `meta`. Not
  `shared.db`: one that does not open is removed and made again, and nothing a rule
  reads is in it. Kept thirty days and at most 128 MiB (an event's row is about 250
  bytes, which a test holds); past the size, the oldest tenth goes until it is under
  nine tenths, at most once an hour.
- **On or off.** `<config>/telemetry.json` (`{schema, enabled, noticed}`) is read again
  at every write, so turning it off stops a running app or server within seconds, and
  at once in the process that turned it (`telemetry::reread`, which also turns on a
  process that started off); a file that does not read is off. `SNOB_TELEMETRY=0` or
  `DO_NOT_TRACK=1` turn it off whatever the file says. Off, nothing is recorded and no
  file is made.
  `telemetry::notice::TEXT` is the one sentence each front says once (`notice::due`,
  `notice::shown`).
- **The offer to export** (`telemetry::offer`): a write holding a crash, or a failure
  worth one (`worth_offering`), keeps the offer in the file (`unattended` when nobody was
  watching the process) with when what raised it was recorded, for whichever front
  starts next; `offer::changes` tells a front with a screen at once. A crash's offer is
  never replaced by a lesser one, and the same offer raised again is the one kept.
  **Each front shows an offer once** (`offer::due`, `offer::shown`, kept per front as
  `offer_shown_<front>`): a line on a terminal is a mention, and leaves the offer for
  the app. **It is cleared** when the person exports from any front or says "Not now"
  in the app (`offer::answered`), or by the sweep once every event as old as what
  raised it has left the file. **An answer is kept** (`answered_ms`, past the offer):
  **a failure recorded within a day of it raises no offer** (`SUGGEST_EVERY`), so a
  task that fails again and again asks once; a crash is always offered. A front that suggests an export after a failure it saw
  does so at most once a day (`offer::suggest_after`, kept as `suggested_ms`), and that
  counts as showing it. On the command line, docs/cli.md, "What snob records"; in the
  app, a strip on every screen (docs/app.md, "The frame") and the settings (docs/app.md,
  "Settings"). MCP shows none: no person reads its standard error.
- **A panic** leaves its record and the 64 events before it in
  `telemetry/crash-<ms>-<pid>.json`, written at once; the next process to write moves it
  into the file and raises the offer. **A native crash** leaves
  `telemetry/native-<run>.crash` (Rust section, "Crash reports"), which the next process
  to write turns into `Crashed`, the last event of the run that crashed, and offers the
  same way. What was queued and not written yet, at most the last 2 s, is lost with the
  process. The native handler is not even installed when the environment turns
  recording off.
- **Forgetting** (`telemetry::forget`) is done on the writer's thread: what is queued
  is dropped and the file let go of before the directory goes, which Windows needs.
  Recording goes on into a file made again at the next write; the choice stays.
- **Purge and sign-out.** A whole `purge` stops the recorder for good
  (`telemetry::stop`) and lets go of the file before the data directory goes, and a
  write never makes the data directory again. `purge --account`, `logout` and
  forgetting an account's history leave it: no row names an account.

### Seeing, switching and exporting it

- **Use cases for a person alone** (`api::telemetry`): `Settings` (`telemetry`:
  shown, turned on or off, forgotten; the document `doc::telemetry::Telemetry`, with
  why it is off, how much is kept, the caps and the export waiting to be offered),
  `Recorded` (`telemetry_recorded`: the newest events, oldest first, and how many of
  each kind are kept) and `Export` (`telemetry_export`: the file a person hands over,
  written into a file that must not be there, or into a folder under the first name
  free of `snob-telemetry-<yyyy-mm-dd>-<depth>.json`, readable by them alone, answered
  with `doc::telemetry::Exported`, whose `file` no agent is handed). Each sends nothing, acts as nobody (`Who::Nobody`) and is
  answered in a cooldown. **MCP offers none of them**: what was recorded of a person's
  use is theirs to read and hand over, and an agent never names a file on this
  computer. The app offers all three in its settings (docs/app.md, "Settings").
- **The export** (`snob_core::telemetry::export::build`, pure; its shape `Export` is
  the contract `telemetry_export`, pinned at each depth) holds the schema, the depth,
  snob's version, the days it covers, the machine (system, its major version,
  architecture, cores rounded down to a power of two, memory in buckets) and the
  summary. `stats` stops there, with days for its times. `failures` adds each failure
  (an event of grade failure or crash, the newest 100) with the 50 events before it and
  the 10 after it in its run, the Reels player's and the frames' records (the newest
  2,000 of each), and the structures of the answers those records name. `full` adds
  every record (`timeline`), every structure, the whole machine and the displays, GPU,
  browser and ffmpeg last recorded. What a depth leaves out is `null`, never absent;
  times are UTC milliseconds at `failures` and `full`. Exporting answers the offer
  waiting (`offer::answered`) and records `Exported`.
- **The run number never leaves the file**: what is shown or exported numbers each
  process's run from 1 in the order it comes (`renumber_runs`).
- **Each front says what it is** when it begins the recorder: the command line maps its
  command to its role (`snob-cli/src/telemetry.rs`: a command typed, the server, the
  browsers' owner, the updater, a job, a job's walk, the monitor, an automation's run),
  records `Cli` (the command, the flags typed, never a value, which streams were
  terminals, how it ended) and calls `finish`, which records `Ended` once a process.
  The MCP server begins as `mcp` or `mcp_http` itself, whatever its host said, and
  records each call (docs/mcp.md, "What is recorded"). The app begins as `app`/`app`
  and records its screens, its flow, its controls, its window, its displays and its
  GPU, its Reels viewer (each reel shown, how it played as one `ReelPlayed` of the
  player's sums, the player's troubles), its frames as one `Frames` a run and its
  scrolling as one `Scrolled` a gesture; nothing of it names a reel (docs/app.md, "How
  it is put together", "Reels").

### Reading what people handed over

`cargo xtask telemetry <export>...` runs snob-engine's example `telemetry-summary` on
the files (`--json` after `--` prints the summary alone). No byte of it ships.

- **Several exports are one summary** (`merge`), with each file's depth, snob, system
  and days listed first. Runs are numbered per file, so they add up.
- **Failures by class and call**: what failed by class, the requests that failed by call
  and class, the use cases that did not end `ok` with their reasons, and, from
  `failures` and `full` exports, each failure handed over grouped by kind, call and
  class, with the last events before the newest one.
- **A panic's place** is turned back by hashing this checkout's `.rs` files with
  `SourceId::of`, then, for what is left, the standard library's sources (`rust-src`)
  and the dependencies cargo unpacked; the lines are this checkout's, so read the
  panicking version's with `git show v<version>:<file>`. The version is that of the run
  that panicked when its `Started` was handed over.
- **A native crash** is listed by system, version, program (snob or the app, from its
  run's `Started`), code and offset, with the release asset holding the symbols and the
  command that reads the offset (docs/release.md, "Debug symbols").
- **Answers' structures** that hold an `unknown` key are listed with the paths where it
  sits (learn the name with `tools/capture`, then append it to `KEYS`), and a call
  answered in more than one structure across the exports shows what not every one of
  them holds.
- **An export from a newer snob** may hold tokens this checkout does not know: it is
  refused saying so, and read from a newer checkout.

## Costs worth knowing

A walk is not compute: about 0.69 s of CPU for a 12,000-follower walk against some
fifteen minutes of pacing. Optimize for requests sent and binary size.

| Setting | Measured | Where |
|---|---|---|
| `opt-level = "s"` | 23.7% off the Windows ARM64 binary; at most +7.7% on CPU-bound exports | `[profile.release]` |
| Static CRT on Windows | +126,976 bytes; imported DLLs 20 down to 11 | `.cargo/config.toml` |
| Feature `xlsx` | about 498 KiB and six crates | `crates/snob-cli/Cargo.toml` |
| Windows keyring without `search` | 863,744 bytes, 11.4% | `Cargo.toml` |
| Feature `mcp-http` | 486,912 bytes, 4.8% of the Windows x86-64 binary | `crates/snob-cli/Cargo.toml`, `crates/snob-mcp/Cargo.toml` |
| Feature `preview` | 102,400 bytes, 0.9% | `crates/snob-cli/Cargo.toml` |
| What snob records of its own use | 739,072 bytes, 5.0% of the Linux ARM64 binary; `whoami --offline` from 2.5 to 3.7 ms on a Raspberry Pi 5, its events written as it leaves, 2.8 ms with `SNOB_TELEMETRY=0` | `snob_core::telemetry`, `snob_engine::telemetry` |

All four features are on by default; `--no-default-features` drops them.
