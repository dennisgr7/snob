//! The command line as clap reads it: every command, flag and value, and the
//! parsers that refuse a value before anything is asked or spent (exit 2).
//!
//! **The `///` on an argument is its help**, shown to people; what a reader
//! of the code needs is in `//` beside it.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};
use snob_core::doc::mcp::AgentKind;
#[cfg(feature = "mcp")]
pub use snob_mcp::args::{
    ConfirmInChat, McpArgs, McpClient, McpCommand, McpConfigArgs, McpSettingsArgs,
};
#[cfg(feature = "mcp-http")]
pub use snob_mcp::args::{
    McpGrantsArgs, McpGrantsCommand, McpKeyCommand, McpKeyNewArgs, McpKeyShowArgs,
};

#[derive(Parser, Debug)]
#[command(
    name = "snob",
    // Without this, the help on Windows announces "snob.exe", which is not how
    // the command is typed.
    bin_name = "snob",
    version,
    about = "snob's command line: Instagram from the terminal",
    long_about = "snob's command line: Instagram from the terminal.\n\n\
                  Walks your followers and your following, crosses them, and answers who \
                  does not follow you back, who you never followed back, and who you and \
                  somebody else both know. It also shows and downloads the stories an \
                  account has up and the highlights it keeps.\n\n\
                  It changes exactly three things and asks first about each: \"follow\" and \
                  \"unfollow\", one account at a time, and \"like\" (or \"unlike\") on a \
                  reel, one at a time. It never blocks, never removes a follower, never \
                  comments, and never marks anything as seen.",
    after_help = EXAMPLES
)]
pub struct Cli {
    /// The account to act as, by username or id
    ///
    /// Without it, SNOB_ACCOUNT names one; then the active account, which the
    /// last "snob login" leaves; then the only one signed in.
    // Not `env = "SNOB_ACCOUNT"`: `main` reads the variable for every command
    // but one, so a purge is narrowed to one account only by a flag typed for
    // it.
    #[arg(long, global = true, display_order = 899, value_name = "USER")]
    pub account: Option<String>,

    /// Stop rather than wait longer than this for the request budget
    ///
    /// A list stopped this way is kept and continues where it left off, a
    /// follow is not sent, and the run exits 130 with the wait in the message.
    /// The pace's own steps and the rest after a long stretch of pages are
    /// never cut short.
    // For callers that cannot sit for hours: a script with a deadline, an
    // agent's tool call (`snob mcp` passes it to every command it runs).
    #[arg(
        long,
        global = true,
        display_order = 898,
        value_name = "DURATION",
        value_parser = duration
    )]
    pub max_wait: Option<std::time::Duration>,

    /// Stop, as Ctrl+C stops, when standard input reaches its end
    // Hidden: plumbing for a parent that runs snob and cannot send it a signal,
    // which on Windows is every parent (`snob mcp`, a script's timeout).
    #[arg(long, global = true, hide = true)]
    pub stop_when_stdin_closes: bool,

    /// Refuse to send anything for the account while another run given this
    /// flag does
    // Hidden: plumbing for `snob mcp`, which gives it to every child that may
    // reach Instagram, so an agent's parallel calls cannot walk one account
    // from two processes at once.
    #[arg(long, global = true, hide = true)]
    pub spend_alone: bool,

    /// Say how a walk goes as one JSON line on standard error per page and
    /// per wait, instead of drawing a bar
    // Hidden: plumbing for a job's supervisor (`jobs/supervise.rs`), which
    // reads the walk's progress back from its log (`snob_engine::jobs::show`).
    #[arg(long, global = true, hide = true)]
    pub progress_json: bool,

    /// Store the session in a protected file instead of the system keyring.
    /// For environments without a desktop session.
    // Ordered last, with `verbose`.
    //
    // **Left out of `-h`** (`hide_short_help`), as `verbose` and the two TLS
    // flags are: they are in every command's help, and in `-h` they were a
    // third of each one's options, none of them about the command.
    #[arg(long, global = true, display_order = 900, hide_short_help = true)]
    pub no_keyring: bool,

    /// Show diagnostic traces
    ///
    /// The browsers' own go to browser-owner.log in the data directory, at the
    /// level of the command that started the process that runs them.
    #[arg(long, global = true, display_order = 901, hide_short_help = true)]
    pub verbose: bool,

    /// Check Instagram's certificate against Mozilla's roots only
    ///
    /// Off by default: the roots installed on this computer are trusted,
    /// which is what makes snob work on a managed machine, and also what lets
    /// a TLS-inspecting root installed there read the session in transit.
    /// This trusts Mozilla's roots alone instead. Refused on Windows for
    /// ARM64, where it cannot be done, and never applied to the webhook.
    // Why each of those, in full: reqwest 0.13 made the platform verifier the
    // default, and the trade between a managed machine and a middlebox is only
    // the person running it can make.
    #[arg(long, global = true, display_order = 904, hide_short_help = true)]
    pub strict_roots: bool,

    /// Also trust the certificates in this PEM file
    ///
    /// The way back out of --strict-roots, and it requires it: on the
    /// platform store there is nothing to add to, because whatever an
    /// administrator installed is already trusted. Repeatable.
    #[arg(
        long,
        global = true,
        display_order = 905,
        requires = "strict_roots",
        value_name = "PEM",
        hide_short_help = true
    )]
    pub tls_extra_root: Vec<PathBuf>,

    /// Keep every file this run reads or writes under this directory
    ///
    /// A testing build only. Replaces the discovered data and configuration
    /// directories, puts the session in a file inside it rather than in the
    /// system keyring, **and gives the run a keyring namespace of its own** —
    /// so a sandbox run cannot read, write or delete the real one. That is the
    /// property [`Cli::ig_base_url`] leans on.
    ///
    /// All three, and the third is not decoration. The store reaches the
    /// keyring whatever backend it is on, so with the real service name a
    /// sandbox `login` deleted the developer's session and a sandbox that had
    /// not logged in yet loaded the real cookie — which is the exact thing the
    /// pairing below exists to prevent. `main::wiring` is where the namespace
    /// is assigned and says the rest.
    #[cfg(feature = "testing")]
    #[arg(long, global = true, hide = true, display_order = 902)]
    pub sandbox_root: Option<std::path::PathBuf>,

    /// Ask this server instead of Instagram
    ///
    /// A testing build only, and it **requires `--sandbox-root`**. That is the
    /// whole safety argument, and it is enforced by clap rather than described:
    /// a redirected client can only ever carry a session out of a store inside
    /// the sandbox root, so the session belonging to the person running this is
    /// not reachable from a redirected run. Without that pairing the flag would
    /// be a way to send a real session cookie to somebody else's server.
    ///
    /// Nothing about it is loopback-only, deliberately. `IgClient::is_live`
    /// decides whether the pace is real by address, so a proxy on `127.0.0.1`
    /// forwarding to Instagram would be a test server by address and Instagram
    /// by content — a real account walked with no waits between pages. A
    /// loopback restriction would look like the safe option and be the
    /// dangerous one; an empty sandbox store is the thing that actually helps.
    #[cfg(feature = "testing")]
    #[arg(
        long,
        global = true,
        hide = true,
        display_order = 903,
        requires = "sandbox_root",
        value_name = "URL"
    )]
    pub ig_base_url: Option<url::Url>,

    /// Send the requests to `--ig-base-url` from the browser, as they are sent
    /// to Instagram. A testing build only.
    #[cfg(feature = "testing")]
    #[arg(
        long,
        global = true,
        hide = true,
        display_order = 904,
        requires = "ig_base_url"
    )]
    pub through_the_browser: bool,

    #[command(subcommand)]
    pub command: Command,
}

impl Cli {
    /// Refuses command-line flag combinations clap cannot check on its own:
    /// `--account` beside a multi-account command, and `--remote` on a client
    /// that cannot hold a remote key safely.
    pub fn validate(&self) -> Result<(), clap::Error> {
        self.refuse_a_named_account()?;
        #[cfg(feature = "mcp")]
        if let Command::Mcp(McpArgs {
            command: Some(McpCommand::Config(config)),
            ..
        }) = &self.command
            && let Some(why) = snob_mcp::config::remote_unsupported(config)
        {
            return Err(clap::Error::raw(
                clap::error::ErrorKind::ArgumentConflict,
                format!("--remote: {why}\n"),
            ));
        }
        Ok(())
    }

    /// Refuses `--account` beside `login --add` or `logout --all`, which are
    /// about no one account. Checked here rather than by clap, which does not
    /// see a global flag written before the command.
    pub fn refuse_a_named_account(&self) -> Result<(), clap::Error> {
        let flag = match &self.command {
            Command::Login(args) if args.add => "--add",
            Command::Logout(args) if args.all => "--all",
            // A server for one account and one for any are two servers.
            #[cfg(feature = "mcp")]
            Command::Mcp(args) if args.any_account => "--any-account",
            #[cfg(feature = "mcp")]
            Command::Mcp(McpArgs {
                command: Some(McpCommand::Config(config)),
                ..
            }) if config.any_account => "--any-account",
            _ => return Ok(()),
        };
        if self.account.is_none() {
            return Ok(());
        }
        use clap::CommandFactory;
        Err(Self::command().error(
            clap::error::ErrorKind::ArgumentConflict,
            format!("the argument '{flag}' cannot be used with '--account <USER>'"),
        ))
    }
}

/// A shared secret long enough to be worth having.
///
/// Without a floor, `--sign-with a` would produce a well-formed signature that
/// anybody could reproduce. The reason that matters is already written down at
/// `delivery.rs`: handing a third party a body and its MAC gives them
/// everything they need to guess a human-chosen secret offline, at whatever
/// rate their hardware allows. HMAC-SHA256 accepts a key of any length, so
/// nothing below this would have complained.
///
/// Thirty-two characters is the shortest that is not a guessing target. It is
/// counted in characters rather than bytes because the person typing it is
/// counting characters.
///
/// **The one floor, wherever a key arrives.** `--sign-with` applies it as a
/// value parser and `watch setup` applies it to what was typed at the prompt,
/// so a key cannot pass one door and be refused at the other. Trimming is part
/// of the rule: the prompt's non-terminal path reads a whole line, newline
/// included, and a key that differs from itself by invisible whitespace is a
/// support case.
pub(crate) fn signing_secret(value: &str) -> Result<String, String> {
    const FLOOR: usize = 32;
    let value = value.trim();
    let length = value.chars().count();
    if length < FLOOR {
        // Named rather than captured: a `format!` cannot reach an identifier
        // through a `concat!`, and `concat!` is what keeps `cargo fmt` from
        // rejoining these lines and leaving the indentation inside the string.
        return Err(format!(
            concat!(
                "a signing secret has to be at least {FLOOR} characters and this one is ",
                "{length}. A short one can be guessed offline by anybody who has been ",
                "sent one signed report. Generate one instead -- ",
                "\"openssl rand -hex 32\", or ",
                "\"python -c \\\"import secrets; print(secrets.token_hex(32))\\\"\"."
            ),
            FLOOR = FLOOR,
            length = length
        ));
    }
    Ok(value.to_string())
}

/// What `--sign-with` or `SNOB_SIGNING_KEY` gave: a key, or none for a value
/// left empty, which is how a container or a unit says "no key" when the
/// variable is written into its file whatever it holds. The reports then go
/// out unsigned, as with neither.
#[derive(Debug, Clone)]
pub struct SigningKey(Option<String>);

impl SigningKey {
    pub fn secret(&self) -> Option<String> {
        self.0.clone()
    }
}

/// `--sign-with`'s parser: [`signing_secret`]'s floor for any key given, and
/// none for an empty one.
pub(crate) fn signing_key(value: &str) -> Result<SigningKey, String> {
    if value.trim().is_empty() {
        return Ok(SigningKey(None));
    }
    signing_secret(value).map(|key| SigningKey(Some(key)))
}

/// An account named on the command line, refused by clap (exit 2) when it
/// cannot be a username (`snob_core::model::possible_username`), so the
/// mistake is told before the consent question and before anything is spent.
/// The value is kept as typed; the commands take the at sign off themselves.
pub(crate) fn username(value: &str) -> Result<String, String> {
    if snob_core::model::possible_username(value) {
        Ok(value.to_string())
    } else {
        Err(format!(
            "\"{}\" cannot be an Instagram username: letters, digits, '.' and '_', at most {}",
            snob_core::model::printable(value),
            snob_core::model::USERNAME_MAX
        ))
    }
}

/// The line of [`EXAMPLES`] that announces `SNOB_MCP_KEY`, in a build that
/// reads it (`snob_engine::agents::mcp_server::key`, feature `mcp-http`) and in no other: a
/// build without the HTTP half has no key to read.
#[cfg(feature = "mcp-http")]
macro_rules! mcp_key_variable {
    () => {
        "
  SNOB_MCP_KEY      the key of snob mcp served over the network, instead of
                    the keyring's; see \"snob mcp key --help\""
    };
}
#[cfg(not(feature = "mcp-http"))]
macro_rules! mcp_key_variable {
    () => {
        ""
    };
}

/// Shown under the option list.
///
/// The note about quoting is not decoration. On PowerShell `@` is the splatting
/// operator, so an unquoted `@name` is consumed by the shell and never reaches
/// this program, which then answers about the user's own account instead. It
/// cannot be detected from here, so the only place to say it is the help, and
/// none of the examples above it are written that way.
const EXAMPLES: &str = concat!(
    "\
Examples:
  snob login                          store your session, once
  snob status --budget                what you can still send today, for no request
  snob unfollowers                    who does not follow you back
  snob profile someone                their page: counts, bio, who you both know
  snob scan someone                   the full picture of another account
  snob pfp someone -o picture.jpg     their profile picture, at full size
  snob stories someone                browse what they have up; a listing in a pipe
  snob highlights someone             browse the highlights its profile keeps
  snob highlights someone 2 -d all    save everything in the second one
  snob posts someone                  browse the posts on their grid
  snob posts someone 3 -d all         save every photo and video of the third
  snob reel https://www.instagram.com/reel/AbCdEfGhIjK/ -d all
  snob unfollow someone               one of the three writes snob offers, after asking
  snob unfollowers --format csv -o unfollowers.csv

A username may be written with or without a leading @. If you write the @, quote
it (\"@someone\"): on PowerShell an unquoted one is eaten by the shell.

Exit codes:
  0   it worked; a list cut short by --limit or --max-pages is still a 0
  1   it failed, or a result was refused because a list came back incomplete
  2   the command line could not be parsed; nothing was done, and running it
      again unchanged will not help
  3   no session, or the stored one no longer works -- run \"snob login\"
  4   Instagram wants the account verified -- open the address it prints
  5   Instagram is throttling, or the account is in cooldown and nothing was
      sent -- wait; \"snob status\" says until when
  130 stopped by you: Ctrl+C, or a confirmation not given -- including with
      no terminal to ask at, where -y confirms in advance

Environment:
  NO_COLOR          no styling, whatever the terminal supports
  CLICOLOR_FORCE    styled messages on standard error even where it is not a
                    terminal; a result is styled only on a terminal
  FORCE_HYPERLINK   OSC 8 hyperlinks even where they were not detected
  SNOB_ACCOUNT      the account to act as when --account is not given
  SNOB_LOG          what --verbose shows, as target=level pairs
  SNOB_NO_BROWSER   send the requests directly instead of from a browser, for
                    a machine with none; Instagram can tell the difference
  SNOB_NO_OWNER     run this command's browser itself instead of sharing the
                    one background process, e.g. from a systemd timer
  SNOB_FFMPEG       the ffmpeg that joins a video saved at its best, an
                    absolute path, in place of the one on PATH
  SNOB_THEME        \"brand\" draws the accent in snob's own pink rather than
                    your terminal's magenta, where it shows 24-bit color
  SNOB_IMAGES       how a picture is drawn, when the guess from your terminal
                    is wrong: kitty, iterm, sixel, or blocks
  SNOB_CSRFTOKEN, SNOB_SIGNING_KEY
                    the two secrets a command line would otherwise carry;
                    see \"snob login --help\" and \"snob watch --help\"
  SNOB_TELEMETRY    0 records nothing of how snob runs, whatever \"snob
                    telemetry\" was told; DO_NOT_TRACK=1 does the same, and
                    so does CI unless SNOB_TELEMETRY=1",
    mcp_key_variable!()
);

/// What `snob mcp --help` says under its options, in every build that has
/// the server; `mcp_listen_help` follows it where the HTTP half is built.
#[cfg(feature = "mcp")]
macro_rules! mcp_after_help {
    () => {
        "Started by the agent's client, not typed: \"snob mcp config <client>\" \
                      prints what to add to its configuration. Each tool call runs one snob \
                      command, so the budget, the cooldown and consent hold exactly as they do \
                      in a terminal. It offers the status, the lists, what changed \
                      between two stored captures of one, profiles, posts, stories and \
                      highlights, with a small picture of each for an agent that asks to \
                      look; \
                      with --allow-writes, follow, unfollow and a reel's like too; with \
                      --downloads-dir, \
                      saving a post's photos and videos into that directory, under names \
                      snob gives them. Each write, and walking \
                      another account's lists, runs only after a yes for that one call, \
                      asked in the client when it can show a form, or else put to you by the \
                      agent in the chat (--confirm-in-chat narrows what that may cover). \
                      snob cannot tell who gave the yes, so keep the writes on \"ask\" in the \
                      client's permissions. Never login, an update or an import, and never \
                      a file anywhere but in --downloads-dir. It lists the automations and, \
                      after a yes, starts a run of one; setting one up stays yours. It acts \
                      as the active account, or the one --account names; --any-account lets \
                      the agent see the accounts signed in here, say which one a call acts \
                      as, and, after a yes, change the active one, sign them all out or \
                      delete what snob keeps. It can sign an account out of snob, after a \
                      yes that names it; signing in stays yours.\n\n\
                      A call waits at most --max-wait for the request budget (five minutes \
                      when it is not given) and is refused past it; a list stopped that way \
                      continues next time. Calls that may reach Instagram run one at a time; \
                      another is refused as busy, never queued. A long list is handed back \
                      a page at a time, up to 200 accounts; the later pages come from what \
                      was already read and send nothing.\n\n\
                      A list that has to be walked runs as a job (\"snob jobs\"): the call \
                      answers with the result when the walk ends within its wait_seconds, \
                      and otherwise with the job, which the agent asks about, lists and \
                      stops with snob_job, snob_jobs and snob_job_cancel, and which goes on \
                      after the call, the client and the server. A client that supports MCP \
                      Tasks gets the job as a task instead, which it polls and cancels on \
                      its own. A job's walk waits at most an hour for the request budget, or \
                      --max-wait when it is given.\n\n\
                      What runs on a yes is recorded in the account's database before its \
                      first request, and \"snob status --agents\" lists the last 24 hours. \
                      Agents may make --max-writes-per-day writes (follows, unfollows and \
                      likes) on the account in any 24 hours (ten when not given, at most \
                      99), attempts \
                      counted; past that the call is refused and nothing is sent. What you \
                      type in a terminal is neither recorded nor counted.\n\n\
                      After upgrading snob, restart the server (reconnect it in the client): \
                      one whose binary changed under it refuses every call and runs nothing."
    };
}

/// The paragraph of `snob mcp --help` about `--listen`, which exists only
/// with the `mcp-http` feature.
#[cfg(feature = "mcp-http")]
macro_rules! mcp_listen_help {
    () => {
        "--listen 127.0.0.1:8750 serves the same over HTTP at /mcp on this \
                      machine's loopback, for a tunnel of your own (ssh -L, cloudflared, a VPN) \
                      to reach from elsewhere; any other address is refused. On Linux and \
                      macOS, --listen socket serves on a socket in snob's data directory that \
                      only you can reach, which no other user can take while snob is not \
                      running (ssh -N -o ExitOnForwardFailure=yes -L 127.0.0.1:8750:<its path>, \
                      or cloudflared's unix:<its path>); on a \
                      port, whoever listens there while snob does not is handed the key. Every \
                      request \
                      carries the key \"snob mcp key new\" makes, as Authorization: Bearer, \
                      and the server does not start without one. A yes in the chat covers \
                      reading lists there and not the writes, unless --confirm-in-chat all; \
                      whoever holds the key can still confirm both in a form it answers. \
                      --public-url names the https address the tunnel serves it at. Where the \
                      tunnel's provider ends TLS (cloudflared, ngrok), it sees the key and every \
                      answer; Tailscale Funnel ends it on this computer. A sign-in an agent \
                      starts through it opens snob's window here; a link through the tunnel \
                      only when the person chooses one in their client. Put an access layer in \
                      front where the tunnel offers one. \"snob mcp config <client> \
                      --remote <URL>\" prints what a client needs to reach it there; the \
                      client reads the key from SNOB_MCP_TOKEN."
    };
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Store your Instagram session: in the system keyring, or in a file
    /// where there is none
    Login(LoginArgs),

    /// Show which account you are authenticated as
    Whoami(WhoamiArgs),

    /// Where the account stands: session, budget, answers, cooldown, lists, monitor, agents, jobs
    #[command(
        after_help = "Read from what is stored here; nothing is sent to Instagram and nothing stored is \
                      changed, not even a database an older snob left, which is read as the \
                      current one without being migrated. With no section named, all of \
                      them; --budget, --cooldown, --session, --lists, --watch, --agents and \
                      --jobs narrow it to those. --agents is what agents were told yes to \
                      through \"snob mcp\" in the last 24 hours: each follow, unfollow, like \
                      and walk \
                      of another account's lists, how the yes was given and through which \
                      client. --jobs is the walks an agent left running as jobs (\"snob \
                      jobs\").\n\n\
                      It exits 5 while the account is in cooldown, whatever sections were \
                      asked for, so \"snob status --budget && snob scan\" runs the scan only \
                      when it may send; 3 with no session; 0 otherwise.\n\n\
                      The budget counts what goes out now without a wait, which is the \
                      smaller of two buckets every request pays: the pace allows twenty-one \
                      requests in a row, the day about two thousand. Follows and unfollows go \
                      three in a row and then one every fifteen minutes. Lists read at most \
                      2,000 \
                      accounts in any 24 hours, 1,000 for a week after a push-back. In \
                      --json a moment something may happen again is rounded up to its \
                      second."
    )]
    Status(StatusArgs),

    /// List the accounts signed in here, and pick the one commands act as
    #[command(
        subcommand,
        after_help = "A command acts as the account --account names, then the one SNOB_ACCOUNT \
                      names, then the active one, then the only one signed in. \"snob login\" \
                      makes the account it signs in the active one."
    )]
    Account(AccountCommand),

    /// Delete the stored session and browser profile of the account in use
    #[command(
        after_help = "This removes the account's stored session and its browser profile, \
                      which holds a live session; --all does it for every account. The \
                      account's data stays, and so does its place in \"snob account list\". \
                      \"snob purge\" clears everything else snob has stored on this computer: \
                      the databases, watch.toml."
    )]
    Logout(LogoutArgs),

    /// Delete everything snob has stored on this computer, before uninstalling
    #[command(
        after_help = "The sessions, the databases and the browser profiles. The binary itself \
                      is left alone: uninstall it with whatever installed it.\n\n\
                      With --account, only that account's session, data and browser profile, \
                      and its place in \"snob account list\". SNOB_ACCOUNT never narrows a \
                      purge: the account has to be typed."
    )]
    Purge(PurgeArgs),

    /// An account as its page shows it: counts, bio, who you both know, highlights
    #[command(
        after_help = "What you would see opening the profile: the counters, the bio, whether \
                      you follow each other, the accounts you follow that follow them, the \
                      highlights and whether anything is up right now. A few requests for the \
                      page, and up to ten pages of the accounts you follow that follow them, \
                      which count toward the account's sitting as a list's pages do, so it may \
                      wait out one rest between sittings, up to 15 minutes, before or between \
                      those pages (one an earlier walk left owed, or one its own pages draw). \
                      It walks neither of its lists and stores nothing.\n\n\
                      From the browser, finding another account's id costs one more until snob \
                      has walked its lists or a list that names it; your own is the session's. A \
                      name that cannot be an Instagram username is refused before any request. \
                      With SNOB_NO_BROWSER the name is asked about as typed, for no extra \
                      request.\n\n\
                      \"snob scan\" is the crossing, and costs both lists."
    )]
    Profile(ProfileArgs),

    /// Summary of the whole account: followers, following, and how they cross
    Scan(ScanArgs),

    /// Who joined, left or was renamed between two stored captures of a list
    #[command(
        after_help = "Reads what earlier walks stored and sends nothing to Instagram, \
                      so it answers in a cooldown too. Without --since, --from or --to, it \
                      compares the two newest whole captures of each list. A walk that \
                      stopped short is never one of the two: the accounts it missed would \
                      read as departures. \"snob snapshots\" lists the captures and their \
                      ids. A whole capture is kept thirty days, and longer only while it is \
                      the newest of its list or the one the monitor last reported against, \
                      so a list walked by hand once a month has no earlier capture to compare \
                      with.\n\n\
                      Examples:\n  snob changes\n  snob changes --list followers --since 7d\n  \
                      snob changes --since 2026-11-01\n  snob changes --from 12 --to 31 \
                      --format csv -o changes.csv"
    )]
    Changes(ChangesArgs),

    /// The captures of an account's lists stored here, and how each walk ended
    #[command(
        after_help = "Reads only what is stored, and sends nothing to Instagram. One \
                      row per capture: its id (what \"snob changes --from\" takes), the \
                      list, when the walk ended (or began, for one still open), where it came \
                      from (a walk, or Instagram's own export through \"snob import dyi\"), \
                      how many accounts it holds and how many Instagram said the list had, \
                      and why it stopped. A whole capture is kept thirty days, once a day \
                      swept by any command; the newest of each list, and the one the monitor \
                      last reported against, are kept whatever their age."
    )]
    Snapshots(SnapshotsArgs),

    /// Every account whose lists are stored here, crossed as a scan
    #[command(
        after_help = "Reads only what is stored, and sends nothing to Instagram, so it \
                      answers in a cooldown too. One row per account with a list read \
                      whole here, yours first, then the newest: when its lists were read, \
                      and when the two were read at one moment (a scan), how many \
                      followers, following, friends, fans and accounts not following back \
                      it had, with your own follows and unfollows since standing. What \
                      moved is between that scan and the one before it, never a list read \
                      alone, and a later walk of a list that stopped short is said beside \
                      it. \"snob scan\" makes a scan of your account, or of another one."
    )]
    Scans(ScansArgs),

    /// Accounts you follow that do not follow you back, or another account's
    Unfollowers(ListArgs),

    /// Accounts that follow you that you do not follow back, or another account's
    Fans(ListArgs),

    /// Accounts that you follow and that follow you back, or another account's
    // `mutuals` is the earlier name, kept as a hidden alias so anything written
    // against it still runs rather than failing at the shell.
    #[command(alias = "mutuals")]
    Friends(ListArgs),

    /// Your followers, or another account's
    Followers(ListArgs),

    /// The accounts you follow, or another account's
    Following(ListArgs),

    /// Download a profile picture in high resolution
    Pfp(PfpArgs),

    /// Show the stories an account has up, and download them
    #[command(
        after_help = "A video is saved at its best when ffmpeg is installed, as \"post\" says. \
                      Listing and downloading a story does not tell the account you looked. \
                      snob has no way of doing that and a test keeps it that way."
    )]
    Stories(StoriesArgs),

    /// Show the highlights an account keeps on its profile, and download them
    #[command(
        after_help = "\"snob highlights someone\" numbers the tray; \"snob highlights someone 2\" \
                      lists what the second one holds, and takes -d, -o and -i exactly as \
                      \"stories\" does. Without the number, -d takes whole highlights: \
                      \"-d 2\" saves everything in the second, \"-d all\" the whole profile. \
                      Listing and downloading a highlight does not tell the account you \
                      looked. snob has no way of doing that and a test keeps it that way."
    )]
    Highlights(HighlightsArgs),

    /// Show the posts on an account's grid, and download them
    #[command(
        after_help = "\"snob posts someone\" numbers the grid, twelve posts a page; \"snob posts \
                      someone 3\" lists what the third holds, a photo or a video each, and takes \
                      -d, -o and -i as \"highlights\" does. Without the number, -d takes whole \
                      posts: \"-d 3\" saves everything in the third, \"-d all\" every post the \
                      listing read. --pages reads more than the first page; the view reads the \
                      next one as you scroll to it. --until <link> stops the listing at the \
                      first page that holds that post, for a reader that already has the posts \
                      from there on; give the newest few it has, since a pinned post never \
                      stops it. --tab reels, tagged or reposts reads that tab of the profile \
                      instead, page by page as the grid; the grid already lists the reels \
                      shared to it, and a profile that says it has no posts can still have \
                      reels, reposts and tagged posts. Each page is one request, and opening a post \
                      in the view is two more: its comments and the post, as the app asks them. \
                      Videos are saved at their best when ffmpeg is installed, as \"post\" says. \
                      Listing and downloading a post does not tell the account you looked."
    )]
    Posts(PostsArgs),

    /// Show one post or reel by its link, and download it
    #[command(
        visible_alias = "reel",
        after_help = "The link is any post's or reel's address, as the app's \"Copy link\" gives \
                      it, or the code in it; only the code is read, and nothing else in the \
                      address is sent. Two requests read the post and its first page of \
                      comments, as the app opens one, from the page it opens on, which is never \
                      loaded; each further page of comments is one more. --replies N reads the \
                      replies under the first N comments that have more than the page shows, \
                      and --replies-of <id> those under a comment named by its id, one request \
                      a thread, ten threads at most; Instagram often counts more replies than \
                      it hands out, and snob says what it handed out. A video is saved at \
                      its best, usually 1080 wide, when ffmpeg is installed, which joins its \
                      picture and its sound into one MP4 without re-encoding (VP9, which \
                      QuickTime does not play); without it, or with --quality compat, as the \
                      app's 720-wide MP4. Listing and downloading a post does not tell the \
                      account you looked."
    )]
    Post(PostArgs),

    /// List the accounts that liked a post, as many as Instagram shows
    #[command(
        after_help = "The link is read as \"post\" reads it: only the code. Two requests: the \
                      post, then its likers, as the app asks for them when the \"others\" under \
                      the likes is clicked; the page of comments the app reads with the post is \
                      left out, since nothing here reads it. Where Instagram no longer serves \
                      that query, its older read is asked once more: three requests in all. \
                      Instagram shows about a hundred of them, the accounts you know first, \
                      and never the whole list; the count says how many there are, unless the \
                      owner hid it. Read through the browser, the default, an account does not \
                      say whether it is private, and that column stays empty. They are other \
                      people's accounts, so snob asks first, as it asks before reading somebody \
                      else's followers; -y answers in advance. They count toward the accounts \
                      a day may read."
    )]
    Likers(LikersArgs),

    /// Show the accounts you follow that have stories up, as your home page's tray orders them
    #[command(
        after_help = "Read off your home page as the browser opens it: nothing is sent when it \
                      was opened in the last minute, one request otherwise. Those with a story \
                      you have not seen come first, as Instagram orders them. Reading the tray \
                      does not mark any story as seen. snob has no way of doing that and a test \
                      keeps it that way."
    )]
    Tray(HomeArgs),

    /// Show your home feed, its first page or more
    #[command(
        after_help = "The first page is read off your home page as the browser opens it: \
                      nothing is sent when it was opened in the last minute, one request \
                      otherwise. Each page after it is one request more, asked from that home \
                      page as it asks them while you scroll, paced as a person scrolls. Ads \
                      are left out and counted; a post Instagram suggests from an account you \
                      do not follow is marked \"suggested\". --json hands out the cursor to \
                      read on from (next), which --after takes while the browser is still on \
                      that home page."
    )]
    #[command(name = "feed")]
    HomeFeed(FeedArgs),

    /// Download a picture or a video from Instagram's CDN by its address
    #[command(
        after_help = "For an address already known, such as one a listing's JSON gives: \
                      the file is fetched from the CDN with no session, no request to \
                      Instagram and nothing charged to any account's budget, and works with \
                      nobody signed in. Only addresses on cdninstagram.com and fbcdn.net are \
                      fetched. They are signed and expire after a while; a refused one has to \
                      be asked for again, with \"snob post\" or the listing it came from.\n\n\
                      The User-Agent sent is --user-agent, then the signed-in account's, then \
                      the installed browser's. With no -o the file goes to standard output \
                      down a pipe, and into the working directory under the address's own \
                      file name at a terminal."
    )]
    Fetch(FetchArgs),

    /// Follow an account
    #[command(
        after_help = "One account per run, on purpose: what Instagram acts on is a burst of \
                      follows rather than the day's total. The CSRF token is the browser's \
                      own, so any session can write; with SNOB_NO_BROWSER the session needs \
                      one, which \"snob login --browser\" captures or \"snob login --paste \
                      --csrftoken\" adds."
    )]
    Follow(FollowArgs),

    /// Unfollow an account
    #[command(
        after_help = "One account per run, on purpose: what Instagram acts on is a burst of \
                      unfollows rather than the day's total. The CSRF token is the browser's \
                      own, so any session can write; with SNOB_NO_BROWSER the session needs \
                      one, which \"snob login --browser\" captures or \"snob login --paste \
                      --csrftoken\" adds."
    )]
    Unfollow(FollowArgs),

    /// Like a reel
    #[command(
        after_help = "One reel per run, named by its link (instagram.com/reel/<code>/) or its \
                      code. A post's link is refused, and so is an item whose page says it \
                      is not a reel: snob likes reels alone. The reel's own page is read \
                      first, one request, then the like goes out from snob's browser, never \
                      without one, and waits for no write budget, as a like pressed in the \
                      app does; a cooldown refuses it. Its author is notified, as by any \
                      like."
    )]
    Like(LikeArgs),

    /// Take back your like of a reel
    #[command(
        after_help = "One reel per run, named by its link (instagram.com/reel/<code>/) or its \
                      code. A post's link is refused, and so is an item whose page says it \
                      is not a reel. The reel's own page is read first, one request, then \
                      the undo goes out from snob's browser, never without one; a cooldown \
                      refuses it."
    )]
    Unlike(LikeArgs),

    /// Track an account over time and report what changed
    #[command(
        after_help = "It reports who followed and unfollowed an account, and who was renamed; \
                      an [[account]] in watch.toml with an [account.posts] table also reports \
                      its new posts, and with save_to = '<directory>' under it keeps their \
                      photos and videos there. \"lists = false\" watches the posts alone, \
                      which asks no consent.\n\n\
                      With no subcommand it stays up and runs on a schedule; the subcommands \
                      are the things a person does by hand. \"--json\" here emits one JSON \
                      object per run, one per line -- what the list commands would call \
                      ndjson, spelled --json because each object is the state of one run.\n\n\
                      An account named like a subcommand -- \"status\", \"once\", \"diff\", \
                      \"check\", \"setup\", \"deliver\", \"unit\" -- is read as the \
                      subcommand; write it \"@status\" to watch the account."
    )]
    Watch(WatchArgs),

    /// The walks running as jobs for an agent: list them, see one, stop one
    #[command(
        args_conflicts_with_subcommands = true,
        after_help = "A walk an agent starts through \"snob mcp\" may run as a job, which goes \
                      on after the agent's call has answered and is asked about by its id. One \
                      runs at a time per account. Each is kept with its result for a day, \
                      and its record for a week.\n\n\
                      With no subcommand, the jobs not finished yet; --all, every one kept. \
                      \"snob jobs cancel <id>\" stops a walk as Ctrl+C stops it: what it read is \
                      kept, and the next walk of the list continues from there. Nothing here \
                      sends anything; \"snob logout\" and \"snob purge\" stop the account's jobs \
                      first."
    )]
    Jobs(JobsArgs),

    /// Read Instagram's own data export, with no session and no request
    #[command(
        subcommand,
        after_help = "The one way to answer who does not follow you back without anything \
                      talking to Instagram on your behalf: request \"Followers and following\" \
                      as HTML or JSON from Accounts Center, \"Download your information\", and \
                      point this at the zip, or the folder it was extracted into. It reads the \
                      export and prints the answer; nothing is stored and nothing is sent to \
                      Instagram. What \
                      it shows describes the moment Instagram built the export."
    )]
    Import(crate::commands::import::ImportCommand),

    /// Offer snob to an AI agent as an MCP server, on standard input and output
    /// or over HTTP on loopback
    #[cfg(feature = "mcp")]
    #[cfg_attr(
        feature = "mcp-http",
        command(after_help = concat!(mcp_after_help!(), "\n\n", mcp_listen_help!()))
    )]
    // A build without the HTTP half (`mcp-http`) has no --listen, no key and
    // no remote server of its own to tell of.
    #[cfg_attr(
        not(feature = "mcp-http"),
        command(
            about = "Offer snob to an AI agent as an MCP server, on standard input and output",
            after_help = mcp_after_help!()
        )
    )]
    Mcp(McpArgs),

    /// Update snob to its latest release, the way it was installed
    #[command(
        after_help = "Without an option, asks GitHub for the latest release and, when it is newer, \
                      updates this copy of snob after asking: with the package manager that \
                      installed it (Homebrew, Scoop, WinGet, Cargo), by replacing itself where \
                      the install script put it, or, for the .deb, with the apt command it \
                      prints. Every download is checked against the release's SHA256SUMS.\n\n\
                      snob also checks once a day on its own, downloads a newer release, and \
                      applies it the next time it starts with no other snob running (or after \
                      a restart); \"--auto\" says how much of that it does, and \
                      SNOB_NO_UPDATE_CHECK=1 turns it off. Nothing here talks to Instagram."
    )]
    Update(UpdateArgs),

    /// What snob records of how it runs, on this computer only: see it, turn
    /// it off, forget it
    #[command(
        args_conflicts_with_subcommands = true,
        after_help = "snob keeps a record of how it runs: which commands and actions ran and \
                      how they ended, how each request to Instagram went and the structure of \
                      its answer, never a value in it. It is kept on this computer, thirty days \
                      and at most 128 MiB, and is never sent anywhere. Nothing in it names an \
                      account, a person, an address or a file.\n\n\
                      With no subcommand, the same as \"status\". \"off\" records nothing more \
                      and keeps what is there until it ages out or is forgotten; \"forget\" \
                      removes it all and leaves the choice as it is. SNOB_TELEMETRY=0 or \
                      DO_NOT_TRACK=1 record nothing, whatever was chosen here, and so does \
                      CI or GITHUB_ACTIONS unless SNOB_TELEMETRY=1. \"export\" \
                      writes it to a file you choose, for you to hand over if you want to."
    )]
    Telemetry(TelemetryArgs),

    /// The development flags: whether this build offers what is still being
    /// made
    #[command(
        args_conflicts_with_subcommands = true,
        after_help = "A flag decides what snob offers of something still being made, and how \
                      it is shown; never what it sends or how fast. A released snob is what \
                      it ships: its flags are fixed, and a change is refused. A build for \
                      development takes them from SNOB_FLAGS first (\"search,-other\": a name \
                      turns its flag on, a leading - turns it off), then from what \"on\", \
                      \"off\" and \"reset\" kept, then from what the build ships."
    )]
    Flags(FlagsArgs),

    /// The desktop app's settings: how it looks, its language, the
    /// notification area, starting with the system, diagnostic data
    #[command(
        after_help = "With no flag, shows them; each flag given changes that setting. They are \
                      the app's own, kept by snob, so the app follows them, from its next start \
                      for the theme and the language. On a computer where the app is not \
                      installed they are shown as kept and none can be changed. \
                      --start-with-system writes, or removes, the entry the system starts the \
                      app with at your sign-in, and never one snob did not write."
    )]
    App(AppArgs),

    /// The process that runs the browsers for every command (`owner`).
    /// Started by the commands themselves; nobody types it.
    #[command(name = snob_engine::browser::owner::COMMAND, hide = true)]
    BrowserOwner,

    /// The updater's own processes (`update`): started by the commands;
    /// nobody types them.
    #[command(name = snob_engine::platform::update::COMMAND, hide = true, subcommand)]
    Updater(UpdaterCommand),

    /// A job's own processes (`jobs`): started by the commands and by
    /// `snob mcp`; nobody types them.
    #[command(name = snob_engine::jobs::COMMAND, hide = true, subcommand)]
    Job(JobCommand),
}

/// `snob flags`.
#[derive(Args, Debug)]
pub struct FlagsArgs {
    #[command(subcommand)]
    pub command: Option<FlagsCommand>,

    #[command(flatten)]
    pub output: StatusOutputArgs,
}

#[derive(Subcommand, Debug)]
pub enum FlagsCommand {
    /// Turn flags on
    On(FlagsNamed),
    /// Turn flags off
    Off(FlagsNamed),
    /// Back to what the build ships: these flags, or every one
    Reset(FlagsReset),
}

#[derive(Args, Debug)]
pub struct FlagsNamed {
    /// The flags, by id
    #[arg(required = true, value_name = "ID", value_parser = flag_id)]
    pub ids: Vec<snob_core::flags::Flag>,

    #[command(flatten)]
    pub output: StatusOutputArgs,
}

#[derive(Args, Debug)]
pub struct FlagsReset {
    /// The flags, by id; every one when none is named
    #[arg(value_name = "ID", value_parser = flag_id)]
    pub ids: Vec<snob_core::flags::Flag>,

    #[command(flatten)]
    pub output: StatusOutputArgs,
}

/// A flag this build knows, by its id.
fn flag_id(id: &str) -> Result<snob_core::flags::Flag, String> {
    snob_core::flags::Flag::parse(id).ok_or_else(|| {
        let known: Vec<&str> = snob_core::flags::Flag::ALL
            .iter()
            .map(|flag| flag.id())
            .collect();
        format!(
            "this build has no flag of that id; it has: {}",
            known.join(", ")
        )
    })
}

/// `snob app`: each flag given changes that setting.
#[derive(Args, Debug)]
pub struct AppArgs {
    /// How the app looks: the system's theme, or one of the two whatever the
    /// system says
    #[arg(long, value_enum, value_name = "THEME")]
    pub theme: Option<AppTheme>,

    /// The language the app speaks, or "system" for the system's
    #[arg(long, value_name = "TAG|system", value_parser = app_language)]
    pub language: Option<AppLanguage>,

    /// Whether closing the window leaves the app running in the notification
    /// area, where the automations go on
    #[arg(long, value_enum, value_name = "ON|OFF")]
    pub keep_in_tray: Option<OnOff>,

    /// Whether the app starts, hidden, at your sign-in
    #[arg(long, value_enum, value_name = "ON|OFF")]
    pub start_with_system: Option<OnOff>,

    /// How much the diagnostic data you hand over from the app holds
    #[arg(long, value_enum, value_name = "DEPTH")]
    pub diagnostics: Option<ExportDepth>,

    /// Whether the desktop app keeps what you look at to itself. On, as it
    /// ships, nobody is told you saw their story; off, the app marks each
    /// story of Home's tray it shows you as seen, as Instagram's app does.
    /// It changes only what the desktop app sends: the command line and the
    /// MCP server never mark anything as seen, whatever it says
    #[arg(long, value_enum, value_name = "ON|OFF")]
    pub incognito: Option<OnOff>,

    #[command(flatten)]
    pub output: StatusOutputArgs,
}

/// `snob app --theme`'s value.
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppTheme {
    System,
    Light,
    Dark,
}

impl From<AppTheme> for snob_core::doc::app::Theme {
    fn from(theme: AppTheme) -> Self {
        match theme {
            AppTheme::System => Self::System,
            AppTheme::Light => Self::Light,
            AppTheme::Dark => Self::Dark,
        }
    }
}

/// `snob app --language`'s value: a tag the app speaks, or none for the
/// system's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppLanguage(pub Option<String>);

fn app_language(value: &str) -> Result<AppLanguage, String> {
    if value == "system" {
        return Ok(AppLanguage(None));
    }
    let tag = value.to_ascii_lowercase();
    if snob_core::doc::app::LANGUAGES.contains(&tag.as_str()) {
        return Ok(AppLanguage(Some(tag)));
    }
    Err(format!(
        "the app speaks {}, or \"system\" for the system's language",
        snob_core::doc::app::LANGUAGES.join(", ")
    ))
}

/// On or off.
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnOff {
    On,
    Off,
}

impl OnOff {
    pub fn on(self) -> bool {
        self == Self::On
    }
}

/// `snob telemetry`.
#[derive(Args, Debug)]
pub struct TelemetryArgs {
    #[command(subcommand)]
    pub command: Option<TelemetryCommand>,

    #[command(flatten)]
    pub output: StatusOutputArgs,
}

#[derive(Subcommand, Debug)]
pub enum TelemetryCommand {
    /// Whether snob records, how much it keeps, and an export waiting to be
    /// offered
    Status(StatusOutputArgs),
    /// The newest events recorded, oldest first
    Show(TelemetryShowArgs),
    /// Record again
    On(StatusOutputArgs),
    /// Record nothing more; what is kept stays until it ages out or is
    /// forgotten
    Off(StatusOutputArgs),
    /// Remove everything recorded; whether snob records stays as it is
    Forget(StatusOutputArgs),
    /// Write what was recorded to a file you can hand over
    #[command(
        after_help = "Without -o, writes snob-telemetry-<date>-<depth>.json in the current \
                      directory, never over a file that is there. \"stats\" holds counts \
                      alone, with days for times; \"failures\" adds what led to each \
                      failure, the Reels player's records and the structure of the answers \
                      they name; \"full\" adds every event. None holds a name, an address, \
                      a value of an answer or a file; read it before you hand it over. \
                      --preview (or -o -) prints what it would write to standard output \
                      instead, writing nothing."
    )]
    Export(TelemetryExportArgs),
}

#[derive(Args, Debug)]
pub struct TelemetryExportArgs {
    /// How much it holds
    #[arg(long, value_enum, default_value_t = ExportDepth::Failures)]
    pub depth: ExportDepth,

    /// The file to write, which must not be there yet; "-" prints it to
    /// standard output, as --preview does
    #[arg(short = 'o', long, value_name = "FILE")]
    pub output: Option<PathBuf>,

    /// Print what the file would hold, byte for byte, and write nothing
    #[arg(long, conflicts_with = "output")]
    pub preview: bool,

    #[command(flatten)]
    pub json: StatusOutputArgs,
}

/// How much an export holds.
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportDepth {
    /// Counts alone
    Stats,
    /// And what led to each failure
    Failures,
    /// And every event
    Full,
}

impl From<ExportDepth> for snob_core::telemetry::Depth {
    fn from(depth: ExportDepth) -> Self {
        match depth {
            ExportDepth::Stats => Self::Stats,
            ExportDepth::Failures => Self::Failures,
            ExportDepth::Full => Self::Full,
        }
    }
}

#[derive(Args, Debug)]
pub struct TelemetryShowArgs {
    /// How many of the newest events
    #[arg(long, value_name = "N", default_value_t = 20)]
    pub last: u32,

    #[command(flatten)]
    pub output: StatusOutputArgs,
}

/// `snob update`.
#[derive(Args, Debug)]
pub struct UpdateArgs {
    /// Only say whether a newer release is out; download nothing
    #[arg(long, conflicts_with_all = ["status", "auto"])]
    pub check: bool,

    /// Say what the updater knows and has done, asking nobody
    #[arg(long, conflicts_with = "auto")]
    pub status: bool,

    /// How much snob does on its own: off, notify (say a release is out),
    /// download (and fetch it), or apply (and apply it when snob next starts
    /// alone; the default)
    #[arg(long, value_enum, value_name = "MODE")]
    pub auto: Option<AutoUpdate>,

    /// Print the updater's state as JSON once done
    #[arg(long)]
    pub json: bool,

    #[command(flatten)]
    pub consent: ConsentArgs,
}

/// `snob update --auto`.
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoUpdate {
    Off,
    Notify,
    Download,
    Apply,
}

/// `snob __update`: the updater's background processes (`update`).
#[derive(Subcommand, Debug)]
pub enum UpdaterCommand {
    /// Ask GitHub for the latest release, and fetch it when it is newer
    Fetch,
    /// Run the package manager's upgrade, once no snob runs
    Apply(UpdaterApplyArgs),
}

#[derive(Args, Debug)]
pub struct UpdaterApplyArgs {
    /// The binary the upgrade is for, which says how snob was installed
    #[arg(long = "for", value_name = "PATH")]
    pub exe: std::path::PathBuf,
}

/// `snob __job`: what starts and runs a job (`jobs`).
#[derive(Subcommand, Debug)]
pub enum JobCommand {
    /// Start a list walk as a job, and answer with one JSON document
    Start(JobStartArgs),
    /// Run a job: the supervisor, started detached by `start`
    Run(JobRunArgs),
}

#[derive(Args, Debug)]
pub struct JobStartArgs {
    /// Answer with the result if the walk ends within this long
    #[arg(long, value_name = "DURATION", default_value = "0s", value_parser = duration)]
    pub wait: std::time::Duration,

    /// The tool call the job is for, recorded with it
    #[arg(long, value_name = "NAME")]
    pub tool: Option<String>,

    /// The call's arguments, as a JSON object, recorded with it
    #[arg(long, value_name = "JSON")]
    pub arguments: Option<String>,

    /// The client that started it, by name and version
    #[arg(long, value_name = "CLIENT")]
    pub started_by: Option<String>,

    /// Make nothing: say whether the walk would start now, or be the job
    /// already running it, or what would refuse it
    #[arg(long)]
    pub check: bool,

    /// The walk, after `--`: one of the list commands and its flags
    #[arg(last = true, required = true, value_name = "COMMAND")]
    pub command: Vec<String>,
}

#[derive(Args, Debug)]
pub struct JobRunArgs {
    pub id: String,
}

#[derive(Args, Debug)]
pub struct JobsArgs {
    #[command(subcommand)]
    pub command: Option<JobsCommand>,

    #[command(flatten)]
    pub list: JobListArgs,
}

/// `snob jobs`: reading and stopping only. A job is started by an agent's
/// call, never typed.
#[derive(Subcommand, Debug)]
pub enum JobsCommand {
    /// The jobs not finished yet, or every one kept
    List(JobListArgs),
    /// One job: what it walks, how far it is, and how it ended
    Show(JobShowArgs),
    /// Stop a job as Ctrl+C stops a walk, keeping what it read
    Cancel(JobCancelArgs),
}

#[derive(Args, Debug)]
pub struct JobShowArgs {
    /// The job's id, as "snob jobs" lists it
    pub id: String,

    /// Wait up to this long for it to finish
    #[arg(long, value_name = "DURATION", default_value = "0s", value_parser = duration)]
    pub wait: std::time::Duration,

    #[command(flatten)]
    pub output: StatusOutputArgs,
}

#[derive(Args, Debug)]
pub struct JobListArgs {
    /// Every job kept, the finished ones too
    #[arg(long)]
    pub all: bool,

    #[command(flatten)]
    pub output: StatusOutputArgs,
}

#[derive(Args, Debug)]
pub struct JobCancelArgs {
    /// The job's id, as "snob jobs" lists it
    pub id: String,

    /// Wait up to this long for it to have stopped
    #[arg(long, value_name = "DURATION", default_value = "0s", value_parser = duration)]
    pub wait: std::time::Duration,

    #[command(flatten)]
    pub output: StatusOutputArgs,
}

#[derive(Args, Debug)]
#[command(group = clap::ArgGroup::new("method").multiple(false))]
pub struct LoginArgs {
    /// Paste the sessionid copied from the developer tools
    #[arg(long, group = "method")]
    pub paste: bool,

    /// Open a browser, wait for you to log in, and capture the session
    #[arg(long, group = "method")]
    pub browser: bool,

    /// Log in from the browser of the computer you are at, through an SSH tunnel
    ///
    /// For a machine reached over SSH, where a browser window would open
    /// nowhere you can see: snob's browser runs here without one, and prints
    /// an ssh command that opens a tunnel from your computer and a link to
    /// open there. You log in on the page that link shows, which is snob's
    /// browser seen from afar, and the session stays on this machine as with
    /// --browser. The link works once; the tunnel carries pictures and input,
    /// never the session.
    #[arg(long, group = "method")]
    pub remote: bool,

    /// User-Agent of the session, for requests sent without the browser
    ///
    /// Only the requests sent directly (SNOB_NO_BROWSER) and the media
    /// downloads carry it: from the browser, every request carries the
    /// browser's own User-Agent, whatever is given here. If omitted, it is
    /// worked out from the installed browser. It has to match the browser the
    /// session came from, or Instagram will reject the session.
    #[arg(long, value_name = "STRING")]
    pub user_agent: Option<String>,

    /// The csrftoken cookie, alongside the pasted sessionid
    ///
    /// Only "follow" and "unfollow" need it, and only when requests are sent
    /// directly (SNOB_NO_BROWSER): from the browser, the token is the
    /// browser's own. "--browser" picks it up on its own either way.
    ///
    /// A value typed here lands in the shell history and in "ps"; the
    /// SNOB_CSRFTOKEN environment variable is read instead when it is set.
    #[arg(
        long,
        value_name = "TOKEN",
        requires = "paste",
        env = "SNOB_CSRFTOKEN",
        hide_env_values = true
    )]
    pub csrftoken: Option<String>,

    /// Sign in as another account, besides those signed in here
    ///
    /// Without it, and with an account signed in already, login asks whether
    /// to log in again as the account in use or add another; with nobody to
    /// ask, it logs in again. --account names the account to log in again as.
    #[arg(long)]
    pub add: bool,

    /// Does nothing any more: the profile a login creates is always kept,
    /// because snob sends its requests from it. Hidden and accepted, so a
    /// script written for it still runs.
    #[arg(long, requires = "browser", hide = true)]
    pub keep_profile: bool,
}

#[derive(Args, Debug)]
pub struct WhoamiArgs {
    /// Do not check with Instagram whether the session is still alive
    #[arg(long)]
    pub offline: bool,

    #[command(flatten)]
    pub output: StatusOutputArgs,
}

#[derive(Args, Debug)]
pub struct FetchArgs {
    /// The file's address on Instagram's CDN
    pub url: String,

    /// Destination file; "-" for standard output
    #[arg(short = 'o', long, value_name = "FILE", conflicts_with = "into")]
    pub output: Option<PathBuf>,

    /// Save into this directory under the address's own name, never over a file there
    #[arg(long, value_name = "DIR")]
    pub into: Option<PathBuf>,

    /// Say the file saved as JSON on standard output (with --into)
    #[arg(long, requires = "into")]
    pub json: bool,

    /// The User-Agent to send, instead of the account's or the browser's
    #[arg(long, value_name = "STRING")]
    pub user_agent: Option<String>,
}

#[derive(Args, Debug)]
pub struct StatusArgs {
    /// The session: which account, where it is stored, when it was last checked
    #[arg(long)]
    pub session: bool,

    /// The request budget: what goes out now without a wait, and accounts read today
    #[arg(long)]
    pub budget: bool,

    /// How long Instagram's answers took in the last 24 hours, and whether the pace is slowing for them
    #[arg(long)]
    pub answers: bool,

    /// The cooldown: whether one stands, until when and why, and the last one
    #[arg(long)]
    pub cooldown: bool,

    /// Your lists as stored: when each was last walked, and a walk left to resume
    #[arg(long)]
    pub lists: bool,

    /// The monitor's last run on each account it watches from this one
    #[arg(long)]
    pub watch: bool,

    /// What agents were told yes to through snob mcp in the last 24 hours
    #[arg(long)]
    pub agents: bool,

    /// The walks running as jobs, what they walk, since when and for whom
    #[arg(long)]
    pub jobs: bool,

    #[command(flatten)]
    pub output: StatusOutputArgs,
}

pub use snob_engine::accounts::status::Sections as StatusSections;

impl StatusArgs {
    /// The sections named, or every one when none was.
    /// Whether a section was named, which narrows the report to those
    /// named; otherwise it is the whole report, the updater's state included.
    pub fn names_a_section(&self) -> bool {
        let s = self.sections_named();
        s.session || s.budget || s.answers || s.cooldown || s.lists || s.watch || s.agents || s.jobs
    }

    fn sections_named(&self) -> StatusSections {
        StatusSections {
            session: self.session,
            budget: self.budget,
            answers: self.answers,
            cooldown: self.cooldown,
            lists: self.lists,
            watch: self.watch,
            agents: self.agents,
            jobs: self.jobs,
        }
    }

    pub fn sections(&self) -> StatusSections {
        if self.names_a_section() {
            self.sections_named()
        } else {
            StatusSections {
                session: true,
                budget: true,
                answers: true,
                cooldown: true,
                lists: true,
                watch: true,
                agents: true,
                jobs: true,
            }
        }
    }
}

#[derive(Subcommand, Debug)]
pub enum AccountCommand {
    /// The accounts signed in here; * marks the active one
    List(AccountListArgs),

    /// Make an account the one commands act as when none is named
    Use(AccountUseArgs),
}

#[derive(Args, Debug)]
pub struct AccountListArgs {
    #[command(flatten)]
    pub output: StatusOutputArgs,
}

#[derive(Args, Debug)]
pub struct AccountUseArgs {
    /// The account, by username or id
    // Not `account`: that is the global flag's name.
    #[arg(value_name = "USER")]
    pub name: String,
}

#[derive(Args, Debug)]
pub struct LogoutArgs {
    /// Log every account out, not only the one in use
    #[arg(long)]
    pub all: bool,

    /// Does nothing any more: logout always deletes the browser profile, which
    /// holds the session snob sends its requests with. Hidden and accepted, so
    /// a script written for it still runs.
    #[arg(long, hide = true)]
    pub purge_profile: bool,
}

#[derive(Args, Debug)]
pub struct PurgeArgs {
    #[command(flatten)]
    pub consent: ConsentArgs,

    /// List what would be deleted and delete nothing
    #[arg(long, conflicts_with = "yes")]
    pub dry_run: bool,
}

/// The options every command that prints a list of accounts takes.
///
/// Composed from three groups rather than written as one struct, and the
/// reason is `scan`: it walks the same two lists with the same filter and
/// writes to the same destinations, but it prints counts, so `--limit` has
/// nothing to trim. A command takes the groups it acts on — [`ScanArgs`] is
/// this without the cap — and a flag it would ignore is one clap refuses.
///
/// The order of the fields is the order of the help, so a reader meets the
/// target, then what to show, then where, then how the walk is made.
#[derive(Args, Debug)]
pub struct ListArgs {
    /// Account to analyze. Defaults to your own.
    #[arg(value_parser = username)]
    pub target: Option<String>,

    #[command(flatten)]
    pub filter: FilterArgs,

    #[command(flatten)]
    pub output: OutputArgs,

    /// Trim the output to the first N accounts. Saves no requests: --max-pages
    /// is what does that.
    #[arg(long, value_name = "N", conflicts_with = "dry_run")]
    pub limit: Option<usize>,

    #[command(flatten)]
    pub browse: BrowseArgs,

    #[command(flatten)]
    pub walk: WalkArgs,

    #[command(flatten)]
    pub agent: AgentArgs,

    /// Walk as a job that outlives this command, and say its id at once:
    /// "snob jobs show <id>" says how far it is and, once it ends, what it
    /// found. One job runs at a time per account. Asks first, as the walk
    /// would, for another account's lists
    // Refused beside every flag a job's command does not take
    // (`snob_engine::jobs::line::ALLOWED`), rather than leaving one out
    // quietly: the job would walk with the default where somebody typed
    // something else.
    #[arg(
        long,
        conflicts_with_all = [
            "dry_run", "format", "path", "interactive", "no_verified",
            "exclude_list", "no_resume", "confirmed_via",
        ]
    )]
    pub background: bool,
}

/// `snob scan`: [`ListArgs`] without `--limit`, because a summary of five
/// counts has no rows to cut.
#[derive(Args, Debug)]
pub struct ScanArgs {
    /// Account to summarize. Defaults to your own.
    #[arg(value_parser = username)]
    pub target: Option<String>,

    #[command(flatten)]
    pub filter: FilterArgs,

    #[command(flatten)]
    pub output: OutputArgs,

    #[command(flatten)]
    pub browse: BrowseArgs,

    #[command(flatten)]
    pub walk: WalkArgs,

    #[command(flatten)]
    pub agent: AgentArgs,
}

/// The list commands' way into the account browser. One definition, like
/// [`ConsentArgs`], so the flags and their conflicts cannot drift between the
/// six commands that take them.
///
/// **The browser is the default at a human terminal**, the same rule the
/// media browsers keep and for the same reason, the owner's: the browsers are
/// what a person at a terminal wants first. The printed listing is still the
/// answer everywhere else, by the same detection the media commands use: a
/// pipe, a redirect and a script are exactly the runs `attending` refuses, so
/// scrollback, the terminal's own search and `snob unfollowers | wc -l` all
/// read the printed form. [`BrowseArgs::browses`] is
/// [`MediaActionArgs::browses`] minus the verbs lists do not have, and the
/// matrix is a test the same way.
///
/// One conflict is stricter than the media group's: `-i` is refused beside
/// `--format` and `-o` rather than out-ranking them, because a list browser
/// downloads nothing — there is no later step for a format or a destination
/// to apply to, so accepting either would be accepting-and-ignoring it.
/// `--no-interactive` conflicts with `-i` alone: beside `--format` or `-o`
/// it is redundant rather than ignored — each of those already prints — and
/// a script that says it defensively should not break.
#[derive(Args, Debug, Clone, Copy, Default)]
pub struct BrowseArgs {
    /// Move through the result with the arrow keys: Enter opens the
    /// account's profile, "/" filters as you type. The default on a
    /// terminal; this forces it, and fails where no terminal can be drawn
    #[arg(short = 'i', long, conflicts_with_all = ["format", "path"])]
    pub interactive: bool,

    /// Print the result and exit, even on a terminal
    #[arg(long, conflicts_with = "interactive")]
    pub no_interactive: bool,
}

impl BrowseArgs {
    /// Whether this run takes the terminal over. The order is
    /// `browse_decision`'s. `attending` is
    /// [`crate::ui::a_human_would_watch_the_listing_scroll_by`]: all three
    /// streams a terminal, because the browser reads keys, draws on standard
    /// error and *withholds* the result from standard output.
    ///
    /// A pure function of its inputs so the whole matrix is testable without
    /// a terminal; the caller supplies the one detected bit.
    pub fn browses(&self, printed_form_asked: bool, attending: bool) -> bool {
        browse_decision(
            self.interactive,
            self.no_interactive,
            printed_form_asked,
            attending,
        )
    }
}

/// The one rule every browse group applies: what was *said* wins over what
/// is detected — `-i` first, then anything that already asked for the
/// printed or written form — and only a run that asked for nothing at all
/// falls to detection.
///
/// One function rather than four copies of the ordering, because the
/// ordering is the contract and four copies of a contract drift. The groups
/// stay separate structs — their conflicts differ, and clap conflicts are
/// declared per command — but the decision they feed is this one.
fn browse_decision(
    interactive: bool,
    no_interactive: bool,
    printed_form_asked: bool,
    attending: bool,
) -> bool {
    if interactive {
        return true;
    }
    if no_interactive || printed_form_asked {
        return false;
    }
    attending
}

/// Which accounts a list keeps.
#[derive(Args, Debug, Clone, Default)]
pub struct FilterArgs {
    /// Hide accounts with any of these attributes
    #[arg(long, value_delimiter = ',', value_name = "ATTR")]
    pub hide: Vec<Attr>,

    /// Show only accounts with all of these attributes
    // Written out because the two combine in opposite ways: `--only
    // verified,private` reads as "the verified ones and the private ones" and
    // returns neither — it means verified AND private.
    #[arg(long, value_delimiter = ',', value_name = "ATTR")]
    pub only: Vec<Attr>,

    /// Shorthand for --hide verified
    // Hidden rather than removed: it is the spelling the first release
    // documented, so a script written against it still runs.
    #[arg(long, hide = true)]
    pub no_verified: bool,

    /// File of usernames to exclude from the result, one per line
    #[arg(long, value_name = "FILE")]
    pub exclude_list: Option<PathBuf>,
}

/// Where a list goes and in what shape.
#[derive(Args, Debug, Clone, Default)]
pub struct OutputArgs {
    /// Output format. Defaults to a table on a terminal and JSON in a pipe.
    #[arg(long, value_enum)]
    pub format: Option<Format>,

    /// Write the result to a file instead of standard output ("-" is
    /// standard output)
    #[arg(short = 'o', long = "output", value_name = "FILE")]
    pub path: Option<PathBuf>,
}

/// Which of the two lists a command is about, when it may be either.
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListChoice {
    Followers,
    Following,
}

impl From<ListChoice> for snob_core::model::ListKind {
    fn from(choice: ListChoice) -> Self {
        match choice {
            ListChoice::Followers => Self::Followers,
            ListChoice::Following => Self::Following,
        }
    }
}

#[derive(Args, Debug)]
pub struct SnapshotsArgs {
    /// Account whose captures to list. Defaults to your own.
    #[arg(value_parser = username)]
    pub target: Option<String>,

    /// Only the captures of this list
    #[arg(long, value_enum)]
    pub list: Option<ListChoice>,

    #[command(flatten)]
    pub output: OutputArgs,
}

#[derive(Args, Debug)]
pub struct ScansArgs {
    #[command(flatten)]
    pub output: OutputArgs,
}

#[derive(Args, Debug)]
pub struct ChangesArgs {
    /// Account whose lists to compare. Defaults to your own.
    #[arg(value_parser = username)]
    pub target: Option<String>,

    /// Only this list
    #[arg(long, value_enum)]
    pub list: Option<ListChoice>,

    /// Compare against the newest capture from before this moment: a date
    /// (2026-11-01) or how long ago (7d, 12h)
    #[arg(long, value_name = "WHEN", value_parser = since, conflicts_with_all = ["from", "to"])]
    pub since: Option<Since>,

    /// The earlier capture, by its id in "snob snapshots"
    #[arg(long, value_name = "ID")]
    pub from: Option<i64>,

    /// The later capture, by its id; the newest of the same list when left out
    #[arg(long, value_name = "ID")]
    pub to: Option<i64>,

    #[command(flatten)]
    pub output: OutputArgs,
}

/// The moment `--since` names, kept as typed until the run reads the clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Since {
    /// How long before now.
    Ago(std::time::Duration),
    /// The start of a day, in the local zone.
    Day(jiff::civil::Date),
}

impl Since {
    /// The moment, against `now`.
    pub fn at(self, now: snob_core::Epoch) -> snob_core::Epoch {
        match self {
            Self::Ago(ago) => now - ago,
            Self::Day(day) => {
                let midnight = day.to_datetime(jiff::civil::Time::midnight());
                let local = jiff::tz::TimeZone::system().to_ambiguous_timestamp(midnight);
                let first = match local.offset() {
                    jiff::tz::AmbiguousOffset::Gap { .. } => None,
                    _ => local.earlier().ok(),
                };
                // A midnight the clocks jump over is UTC's.
                let at = first.map_or_else(
                    || day.duration_since(jiff::civil::date(1970, 1, 1)).as_secs(),
                    |t| t.as_second(),
                );
                snob_core::Epoch::new(at)
            }
        }
    }
}

fn since(text: &str) -> Result<Since, String> {
    if let Ok(day) = jiff::civil::Date::strptime("%Y-%m-%d", text) {
        return Ok(Since::Day(day));
    }
    snob_core::duration::parse(text)
        .map(Since::Ago)
        .map_err(|_| format!("\"{text}\" is neither a date (2026-11-01) nor a duration (7d, 12h)"))
}

/// The one question a command asks, answered in advance.
///
/// One definition for the one convention: each command asks at most one thing
/// — consent to enumerate somebody else's lists, confirmation of a write,
/// confirmation of a purge — and `-y` is always the answer to that one thing.
/// What the question *is* stays with the command that asks it, in its
/// `after_help` and in the question itself.
#[derive(Args, Debug, Clone, Copy, Default)]
pub struct ConsentArgs {
    /// Answer yes in advance to the one question this command asks.
    /// Needed when there is no terminal to ask at.
    #[arg(short = 'y', long)]
    pub yes: bool,
}

/// Whether the progress bar draws. One definition, like [`ConsentArgs`]:
/// the bar already hides itself when standard error is not a terminal, so
/// this flag is only for the terminal that has one and does not want it.
#[derive(Args, Debug, Clone, Copy, Default)]
pub struct ProgressArgs {
    /// Do not draw the progress bar
    #[arg(long)]
    pub no_progress: bool,
}

/// The status-object switch, for commands that report the state of things.
///
/// `--json` is for a status object; `--format` is for a document. One
/// definition holds the first half of that convention the way the narrowed
/// format enums hold the second.
#[derive(Args, Debug, Clone, Copy, Default)]
pub struct StatusOutputArgs {
    /// Return the data as JSON
    #[arg(long)]
    pub json: bool,
}

/// How a walk is made: whether to make one at all, how far, and whether
/// anybody has to be asked first.
///
/// `--offline` answers out of storage and spends nothing, so the two flags
/// that shape a walk conflict with it rather than being accepted and ignored.
#[derive(Args, Debug, Clone)]
pub struct WalkArgs {
    /// Walk the list again even if there is a recent snapshot
    #[arg(long, conflicts_with = "offline")]
    pub refresh: bool,

    /// Answer from the last stored snapshot without touching the network
    // `--cache` is the earlier name, kept as a hidden alias so a script written
    // against it still runs, the same way `mutuals` and `--no-verified` are
    // kept.
    #[arg(long, alias = "cache", conflicts_with = "refresh")]
    pub offline: bool,

    /// Maximum age of a reusable snapshot whose counter has not moved (30m,
    /// 6h, 2d)
    // `actions::lists::DEFAULT_MAX_AGE`, which a test below holds this string to.
    #[arg(long, value_name = "DURATION", default_value = "24h", value_parser = duration)]
    pub max_age: std::time::Duration,

    /// Start from scratch instead of continuing an interrupted walk
    #[arg(long, conflicts_with = "offline")]
    pub no_resume: bool,

    /// Stop the walk after N pages, saving requests
    #[arg(long, value_name = "N", conflicts_with = "offline")]
    pub max_pages: Option<u32>,

    /// If the list does not fit in today's account budget, finish it today
    /// anyway instead of pausing until the day makes room (riskier for the
    /// account: past the day's account budget, only the budget of about 2,000
    /// requests a day stops the walk)
    #[arg(long, conflicts_with = "offline")]
    pub same_day: bool,

    /// Say what the walks would cost, against what today has left, and send
    /// nothing
    // Refused beside every flag it would ignore: it asks nothing (`-y`), draws
    // no bar, opens no view, and lists nobody to filter.
    #[arg(
        long,
        conflicts_with_all = [
            "offline", "yes", "no_progress", "interactive", "no_interactive",
            "hide", "only", "no_verified", "exclude_list",
        ]
    )]
    pub dry_run: bool,

    #[command(flatten)]
    pub progress: ProgressArgs,

    #[command(flatten)]
    pub consent: ConsentArgs,
}

/// What no flags mean. Written by hand because a derived `Default` would put
/// `--max-age` at zero seconds, and a test building arguments with
/// `..Default::default()` would then find every snapshot stale.
impl Default for WalkArgs {
    fn default() -> Self {
        Self {
            refresh: false,
            offline: false,
            max_age: snob_engine::actions::lists::DEFAULT_MAX_AGE,
            no_resume: false,
            max_pages: None,
            same_day: false,
            dry_run: false,
            progress: ProgressArgs::default(),
            consent: ConsentArgs::default(),
        }
    }
}

/// Parses durations written like `30m`, `6h`, `2d`, `2w`.
///
/// A thin wrapper because clap wants this exact signature. The parser itself
/// lives in `snob-core`: the monitor's schedule and its configuration file read
/// the same durations, and a second copy that understood `w` while this one did
/// not is how `--max-age 2w` comes to mean two seconds.
fn duration(text: &str) -> Result<std::time::Duration, String> {
    snob_core::duration::parse(text)
}

// The schedule's flags are judged here, each by the domain rule that would
// refuse it later, so a mistake in one is a mistake on the command line: exit 2
// and clap's message, before the file is read or anything is settled, as every
// other value typed wrong is.

/// `--every`: a duration, and one the monitor may run at
/// (`Schedule::every`: not twice inside its minimum gap, nor rarer than it
/// can count).
fn interval(text: &str) -> Result<std::time::Duration, String> {
    let interval = duration(text)?;
    snob_core::watch::schedule::Schedule::every(interval)
        .map(|_| interval)
        .map_err(|e| e.to_string())
}

/// `--at`: a time of day, kept as typed for the file and the banner.
fn clock_time(text: &str) -> Result<String, String> {
    snob_core::watch::schedule::parse_time(text)
        .map(|_| text.trim().to_string())
        .map_err(|e| e.to_string())
}

/// `--on`: a day of the week, kept as typed.
fn weekday(text: &str) -> Result<String, String> {
    snob_core::watch::schedule::Weekday::parse(text)
        .map(|_| text.to_string())
        .ok_or_else(|| format!("\"{text}\" is not a day (try mon, thu)"))
}

/// `--days`: a date or a weekday of the month, kept as typed.
fn month_day(text: &str) -> Result<String, String> {
    snob_core::watch::schedule::MonthDay::parse(text)
        .map(|_| text.trim().to_string())
        .ok_or_else(|| format!("\"{text}\" is not a day of the month (try 1, 15 or first mon)"))
}

/// `--months`: a month, kept as typed.
fn month(text: &str) -> Result<String, String> {
    snob_core::watch::schedule::parse_month(text)
        .map(|_| text.trim().to_string())
        .ok_or_else(|| format!("\"{text}\" is not a month (try jan, jul)"))
}

/// `--cron`: five fields that name at least one moment.
fn cron_expression(text: &str) -> Result<String, String> {
    snob_core::watch::schedule::Schedule::cron(text)
        .map(|_| text.to_string())
        .map_err(|e| e.to_string())
}

#[derive(Args, Debug)]
#[command(args_conflicts_with_subcommands = true)]
pub struct WatchArgs {
    /// Absent means "run on a schedule".
    #[command(subcommand)]
    pub command: Option<WatchCommand>,

    #[command(flatten)]
    pub run: WatchRunArgs,
}

/// `snob watch` with no subcommand: stay up and run on a schedule.
#[derive(Args, Debug, Default)]
pub struct WatchRunArgs {
    /// Account to watch. Defaults to your own.
    #[arg(value_parser = username)]
    pub target: Option<String>,

    /// How often to run: 6h, 2d, 2w
    #[arg(long, value_name = "DURATION", value_parser = interval)]
    pub every: Option<std::time::Duration>,

    /// Times of day to run at: 09:00,21:00
    #[arg(long, value_delimiter = ',', value_name = "HH:MM", value_parser = clock_time)]
    pub at: Vec<String>,

    /// Days to run on: mon,thu. Defaults to every day.
    #[arg(
        long,
        value_delimiter = ',',
        value_name = "DAYS",
        conflicts_with = "cron",
        value_parser = weekday
    )]
    pub on: Vec<String>,

    /// Days of the month to run on: 1,15 or "first mon". Not with --on.
    #[arg(
        long,
        value_delimiter = ',',
        value_name = "DAYS",
        conflicts_with_all = ["on", "cron"],
        value_parser = month_day
    )]
    pub days: Vec<String>,

    /// Months to run in: jan,jul. Defaults to every month.
    #[arg(
        long,
        value_delimiter = ',',
        value_name = "MONTHS",
        conflicts_with = "cron",
        value_parser = month
    )]
    pub months: Vec<String>,

    /// A five-field cron expression, for a schedule you already have written
    #[arg(long, value_name = "EXPR", conflicts_with = "at", value_parser = cron_expression)]
    pub cron: Option<String>,

    /// How far a run may be pushed later, so it does not land on the same
    /// second every day. Worked out from the interval if not given; 0 turns it
    /// off.
    #[arg(long, value_name = "DURATION", value_parser = duration)]
    pub jitter: Option<std::time::Duration>,

    /// Run once at start, then follow the schedule
    #[arg(long)]
    pub now: bool,

    #[command(flatten)]
    pub delivery: WebhookArgs,

    // A doc comment here would not reach the help -- clap renders the
    // flattened group's own docs -- so the "one object per run, one per line"
    // sentence lives in the Watch command's after_help, where it shows.
    #[command(flatten)]
    pub output: StatusOutputArgs,

    #[command(flatten)]
    pub progress: ProgressArgs,
}

/// Where a report goes, shared by the scheduled run and `once`.
#[derive(Args, Debug, Clone, Default)]
pub struct WebhookArgs {
    /// POST each report to this address, as JSON
    #[arg(long, value_name = "URL")]
    pub webhook: Option<String>,

    /// Header to send with it, repeatable: --header "Authorization: Bearer x"
    // A literal token here ends up in the shell history and in `ps`.
    #[arg(long, value_name = "NAME: VALUE")]
    pub header: Vec<String>,

    /// Sign the body with this secret, so the receiver can check it came from
    /// here. Sent as an X-Snob-Signature header. At least 32 characters.
    ///
    /// The floor is checked here rather than at the point of sending, and that
    /// is deliberate: a report is queued before it is delivered, so refusing a
    /// weak key at send time would strand one that had already been made.
    /// Here, nothing has been queued yet.
    ///
    /// A value typed here lands in the shell history and in "ps", where on
    /// Linux every local user can read it for as long as the run lasts; the
    /// SNOB_SIGNING_KEY environment variable is read instead when it is set,
    /// which is also the shape a systemd unit wants. "snob watch setup" puts
    /// the key in the keyring, and then neither is needed. Set empty, it is
    /// no key: the reports go out unsigned.
    #[arg(
        long,
        value_name = "SECRET",
        value_parser = signing_key,
        env = "SNOB_SIGNING_KEY",
        hide_env_values = true
    )]
    pub sign_with: Option<SigningKey>,

    /// Send a report even when nothing changed, so something watching for
    /// silence can tell "nothing happened" from "it stopped running"
    #[arg(long)]
    pub heartbeat: bool,

    /// What the body is: json (the report, for a program), or the summary as
    /// slack, discord, ntfy or text want it posted. The address in watch.toml
    /// takes its "format" from there.
    #[arg(long, value_name = "FORMAT", value_parser = webhook_format)]
    pub webhook_format: Option<snob_engine::local::watch_config::WebhookFormat>,
}

/// One of the five words `format` under `[webhook]` takes, read as the file
/// reads it so the two cannot disagree.
fn webhook_format(text: &str) -> Result<snob_engine::local::watch_config::WebhookFormat, String> {
    #[derive(serde::Deserialize)]
    struct One {
        format: snob_engine::local::watch_config::WebhookFormat,
    }
    serde_json::from_value::<One>(serde_json::json!({ "format": text }))
        .map(|one| one.format)
        .map_err(|_| format!("\"{text}\" is not json, slack, discord, ntfy or text"))
}

/// The monitor.
///
/// Optional: `snob watch` with no subcommand is the scheduled run, taking its
/// interval from the command line or from `watch.toml`. The subcommands are the
/// things a person does by hand — look once, read the last diff, configure it,
/// ask what it has been doing.
#[derive(Subcommand, Debug)]
pub enum WatchCommand {
    /// What has changed since the last time the monitor reported
    #[command(
        after_help = "Reads what is already stored and spends no requests, so it costs nothing \
                      to run as often as you like and it never moves the monitor on: ask twice \
                      and you get the same answer.\n\n\
                      With nothing walked yet there is nothing to compare against. Run \
                      \"snob followers\" or \"snob following\" once first.\n\n\
                      It is about the lists alone: new posts are only found by reading the \
                      grid, which a diff never does."
    )]
    Diff(WatchDiffArgs),

    /// Look now, report what changed, and remember having reported it
    #[command(
        after_help = "One run of the monitor. Meant for cron, a systemd timer or Windows Task \
                      Scheduler; \"snob watch\" with no subcommand schedules \
                      itself instead.\n\n\
                      It reads the account's counters and only walks a list if its counter moved, \
                      so a run with nothing to report costs, from the browser, one request for \
                      your own account and, for somebody else's, the four reads a profile is \
                      opened with, five the first time its name is seen (one each with \
                      SNOB_NO_BROWSER). An account whose posts are watched costs its profile \
                      and one page of its grid on top, at most once an hour. Unlike \"diff\", \
                      this moves the monitor on: whatever it reports is not reported again.\n\n\
                      The first run on an account has nothing to compare against, so it reports \
                      nothing and says so."
    )]
    Once(WatchOnceArgs),

    /// Write the configuration file, step by step
    #[command(
        after_help = "Asks how often to run, where to send the reports, and which accounts to \
                      watch: for each, its lists, its new posts or both, and where to save the \
                      posts' photos and videos. Then it writes a file you can edit afterwards.\n\n\
                      A token or a signing key goes into the system keyring, never into the \
                      file: it sits at a guessable path and would end up in every backup of \
                      your home directory. \"snob purge\" removes both."
    )]
    Setup(WatchSetupArgs),

    /// Check the configuration would work, before it runs unattended
    #[command(
        after_help = "Everything a scheduled run needs, checked while somebody is still here to \
                      fix it: the schedule through the evaluator that actually decides it, the \
                      session, that each configured account resolves and may be read, and the \
                      webhook — by posting one \"watch.preflight\" message to it.\n\n\
                      It writes nothing and walks no list, and it exits non-zero when something \
                      would stop a run, which is what makes it usable as a monitoring probe. \
                      Poll it hourly rather than by the minute: every invocation is charged to \
                      the same daily budget the walks draw on, and a probe that drains it \
                      causes the condition it is watching for.\n\n\
                      Cost: from the browser, the four reads a profile is opened with per \
                      configured account, and one more for another account until a list snob \
                      walked has named it; one each with SNOB_NO_BROWSER. An account whose \
                      posts are watched costs nothing more. The \
                      session is checked from the page the browser already loaded, which \
                      costs none; with \
                      SNOB_NO_BROWSER it costs one request, and one more while the session has \
                      not learned its own account's name — which it does the first time \
                      \"snob whoami\" runs."
    )]
    Check(WatchCheckArgs),

    /// What is configured, when it last ran and runs next, and what is still
    /// owed
    Status(WatchStatusArgs),

    /// Send the reports still owed to the webhook, and nothing else
    #[command(
        after_help = "For a receiver that was down and is back: what the monitor queued for it \
                      goes now, whatever wait the queue had set before the next try, without \
                      waiting for the next run. Up to ten reports per account at a time; run it \
                      again for more.\n\n\
                      It walks nothing and sends no request to Instagram, so it needs no \
                      session and costs nothing in the budget. Only the reports queued for \
                      this webhook's address go, in the shape they were queued in.\n\n\
                      Exits 1 (reason not_delivered) when a report it tried did not arrive."
    )]
    Deliver(WatchDeliverArgs),

    /// Print, install or remove what runs the automations on a schedule:
    /// systemd, cron, launchd or schtasks
    #[command(
        after_help = "Every unit runs \"snob watch once --when-due\" every 15 minutes, and the \
                      run decides which automations are due, watch.toml's and the app's, so the \
                      schedules are kept in one place and a run that is not due sends nothing. \
                      An automation runs once at a time, so the app open beside a unit runs \
                      nothing twice.\n\n\
                      With no argument, it prints the unit for this system: systemd on Linux, \
                      launchd on macOS, schtasks on Windows, which prints the PowerShell \
                      commands that register a scheduled task, allowed to run on battery. The \
                      path printed is one that survives an upgrade where the installer keeps \
                      one.\n\n\
                      --install puts that unit in place for you, as you, and starts it: a \
                      systemd user timer, a launch agent, or a scheduled task. Installing again \
                      updates it. --remove takes out what --install put there, and nothing it \
                      did not. --status says whether it is installed and when a scheduler last \
                      asked.\n\n\
                      On a Linux server, a user timer runs with nobody logged in once lingering \
                      is on (sudo loginctl enable-linger <user>), and there the keyring is \
                      locked: sign in with \"snob login --no-keyring\". On a Mac nobody logs \
                      in to, turn on automatic login for the user. On Windows the task runs \
                      while you are signed in; with --signed-out it runs whether or not you \
                      are, and Task Scheduler, not snob, asks for your Windows password."
    )]
    Unit(WatchUnitArgs),

    /// Every automation: when it runs, what keeps it from running, when it
    /// runs next, how its newest runs went, and whether one is still going
    #[command(
        after_help = "watch.toml's, named \"watch\", and each one made in the app. Reads what is \
                      kept on this computer and sends nothing to Instagram."
    )]
    Automations(WatchAutomationsArgs),

    /// Start a run of one automation now, apart from this command
    #[command(
        after_help = "The run is \"snob watch once --automation <ID>\", started in the \
                      background as the account this command acts as, and it keeps every rule \
                      a run by hand keeps: it reads only what the automation's steps lead to, \
                      and nothing in a cooldown. What it found and how it went are in \"snob \
                      watch automations\" once it ends, its errors in the automations' log.\n\n\
                      An automation that cannot run is refused here, with nothing started."
    )]
    Start(WatchStartArgs),

    /// What one automation kept of its runs: pictures, post media and the
    /// accounts its steps found, the newest first
    #[command(
        after_help = "Each result is a file on this computer: the automation's own, under snob's \
                      data directory, or one saved in a folder a step names. The library keeps \
                      at most 500 MB of its own files, removing the oldest first, and never \
                      removes a file of yours; one no longer there is listed as unavailable. \
                      Reads what is kept on this computer and sends nothing to Instagram."
    )]
    Library(WatchLibraryArgs),
}

#[derive(Args, Debug)]
pub struct WatchLibraryArgs {
    /// The automation's id, as "snob watch automations" lists it
    #[arg(value_parser = automation_id)]
    pub id: String,

    #[command(flatten)]
    pub output: StatusOutputArgs,
}

#[derive(Args, Debug)]
pub struct WatchAutomationsArgs {
    #[command(flatten)]
    pub output: StatusOutputArgs,
}

#[derive(Args, Debug)]
pub struct WatchStartArgs {
    /// The automation's id, as "snob watch automations" lists it ("watch" is
    /// watch.toml)
    #[arg(value_parser = automation_id)]
    pub id: String,

    #[command(flatten)]
    pub output: StatusOutputArgs,
}

/// An automation's id, refused by clap (exit 2) when no automation could have
/// it (1 to 40 of `[a-z0-9-]`, or `watch.toml`'s).
pub(crate) fn automation_id(value: &str) -> Result<String, String> {
    let valid = value == snob_core::automation::WATCH_TOML
        || ((1..=40).contains(&value.len())
            && value
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'));
    if valid {
        Ok(value.to_string())
    } else {
        Err(format!(
            "\"{}\" cannot be an automation's id: lowercase letters, digits and '-', at most 40",
            snob_core::model::printable(value)
        ))
    }
}

#[derive(Args, Debug, Default)]
pub struct WatchUnitArgs {
    /// Which scheduler. Defaults to this system's own
    pub kind: Option<UnitKind>,

    /// Install the unit for this system's scheduler, as you, and start it
    #[arg(long, conflicts_with_all = ["remove", "status"])]
    pub install: bool,

    /// Remove the unit --install put in place, and nothing else
    #[arg(long, conflicts_with = "status")]
    pub remove: bool,

    /// Whether the unit is installed, and when a scheduler last asked
    #[arg(long)]
    pub status: bool,

    /// Windows: run whether or not you are signed in; Task Scheduler asks for
    /// your Windows password and keeps it
    #[arg(long, requires = "install")]
    pub signed_out: bool,
}

/// The schedulers `snob watch unit` prints for.
#[derive(clap::ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnitKind {
    Systemd,
    Cron,
    Launchd,
    Schtasks,
}

#[derive(Args, Debug, Default)]
pub struct WatchDeliverArgs {
    #[command(flatten)]
    pub delivery: WebhookArgs,

    #[command(flatten)]
    pub output: StatusOutputArgs,
}

#[derive(Args, Debug, Default)]
pub struct WatchCheckArgs {
    #[command(flatten)]
    pub output: StatusOutputArgs,

    /// Do not post anything to the webhook
    #[arg(long)]
    pub no_webhook: bool,

    /// Sign the check's message with this secret, as a run given it signs
    /// its reports. SNOB_SIGNING_KEY is read when it is set; empty, it is no key.
    // The same flag and variable as a run's (`WebhookArgs::sign_with`): a
    // check that ignored the variable a scheduled run signs with posted an
    // unsigned message and said "ok", so the one path a headless machine
    // signs by was the one it could not probe.
    #[arg(
        long,
        value_name = "SECRET",
        value_parser = signing_key,
        env = "SNOB_SIGNING_KEY",
        hide_env_values = true
    )]
    pub sign_with: Option<SigningKey>,
}

#[derive(Args, Debug)]
pub struct WatchSetupArgs {
    /// Print what would be written and write nothing
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Args, Debug)]
pub struct WatchStatusArgs {
    #[command(flatten)]
    pub output: StatusOutputArgs,
}

#[derive(Args, Debug)]
pub struct WatchDiffArgs {
    /// Account to report on. Defaults to your own.
    #[arg(value_parser = username)]
    pub target: Option<String>,

    #[command(flatten)]
    pub output: StatusOutputArgs,
}

#[derive(Args, Debug)]
pub struct WatchOnceArgs {
    #[command(flatten)]
    pub delivery: WebhookArgs,

    /// Account to watch. Defaults to your own.
    // No -y here, and deliberately.
    #[arg(value_parser = username)]
    pub target: Option<String>,

    /// Run only what is due: watch.toml when its schedule says so, and each
    /// automation made in the app whose schedule says so; otherwise exit 0
    /// having sent nothing. For a timer that asks often: "snob watch unit"
    /// prints one
    #[arg(long)]
    pub when_due: bool,

    /// Run the automation with this id, made in the app, instead of
    /// watch.toml: its accounts, its filters and its own webhook. Every
    /// trigger of it counts, a manual one too; with --when-due, only its
    /// schedules do
    #[arg(long, value_name = "ID", conflicts_with = "target")]
    pub automation: Option<String>,

    #[command(flatten)]
    pub output: StatusOutputArgs,

    #[command(flatten)]
    pub progress: ProgressArgs,
}

#[derive(Args, Debug)]
pub struct ProfileArgs {
    /// Account to show. Defaults to your own.
    #[arg(value_parser = username)]
    pub target: Option<String>,

    /// Output format. Defaults to a table on a terminal and JSON in a pipe.
    #[arg(long, value_enum)]
    pub format: Option<ProfileFormat>,

    /// Write the result to a file instead of standard output ("-" is
    /// standard output)
    #[arg(short = 'o', long, value_name = "FILE")]
    pub output: Option<PathBuf>,

    // Not [`BrowseArgs`], deliberately: that group's conflicts name the ids
    // `format` and `path`, and this command's `-o` field is `output` — clap
    // refuses unknown ids, and `Cli::command().debug_assert()` holds it.
    /// Browse the profile with the arrow keys: Enter opens what is under the
    /// cursor. The default on a terminal; this forces it, and fails where no
    /// terminal can be drawn
    #[arg(short = 'i', long, conflicts_with_all = ["format", "output"])]
    pub interactive: bool,

    /// Print the profile and exit, even on a terminal
    #[arg(long, conflicts_with = "interactive")]
    pub no_interactive: bool,
}

impl ProfileArgs {
    /// Whether this run takes the terminal over. See [`browse_decision`].
    pub fn browses(&self, attending: bool) -> bool {
        browse_decision(
            self.interactive,
            self.no_interactive,
            self.format.is_some() || self.output.is_some(),
            attending,
        )
    }
}

#[derive(Args, Debug)]
pub struct PfpArgs {
    /// Account whose profile picture to download
    #[arg(value_parser = username)]
    pub target: String,

    /// Destination file; "-" for standard output
    #[arg(short = 'o', long, value_name = "FILE")]
    pub output: Option<PathBuf>,

    /// Look at the picture before deciding: Enter opens it in the system
    /// viewer, D saves it here. The default on a terminal; this forces it,
    /// and fails where no terminal can be drawn
    #[arg(short = 'i', long, conflicts_with = "output")]
    pub interactive: bool,

    /// Download the picture and exit, even on a terminal
    #[arg(long, conflicts_with = "interactive")]
    pub no_interactive: bool,

    /// Print what was fetched as one JSON document on standard output instead
    /// of the picture: the account, whether it is the full-size picture, its
    /// size in bytes and, with -o, the file's name. -o is then a directory,
    /// made when it is not there, and the file is named after the account and
    /// a digest of the picture (someone-<digest>), so a changed picture is a
    /// new file and one already saved is not written again
    #[arg(long, conflicts_with = "interactive")]
    pub json: bool,
}

impl PfpArgs {
    /// Whether this run takes the terminal over. See [`browse_decision`].
    pub fn browses(&self, attending: bool) -> bool {
        browse_decision(
            self.interactive,
            self.no_interactive,
            // The document is the printed form, as a destination is the
            // downloaded one.
            self.output.is_some() || self.json,
            attending,
        )
    }
}

/// What `-d/--download` selects, decided at the parser so a typo is exit 2
/// and nothing was fetched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadSelection {
    /// Every story in the tray.
    All,
    /// The numbered ones, in the order they were asked for: `3`, `1,3`, `2-4`.
    These(Vec<usize>),
}

/// Parses `all`, one number, or a comma-separated run of numbers and ranges.
///
/// The listing is one-based, so zero is refused by name rather than
/// underflowing later. The count is capped well past any real tray, so
/// `-d 1-999999999` is a parse error instead of an allocation.
fn download_selection(text: &str) -> Result<DownloadSelection, String> {
    const MOST: usize = 200;
    if text.eq_ignore_ascii_case("all") {
        return Ok(DownloadSelection::All);
    }
    let mut numbers: Vec<usize> = Vec::new();
    for part in text.split(',') {
        let part = part.trim();
        let (from, to) = match part.split_once('-') {
            Some((a, b)) => (a.trim(), b.trim()),
            None => (part, part),
        };
        let complaint =
            || format!("\"{part}\" is not a number from the listing, a range like 2-4, or \"all\"");
        let from: usize = from.parse().map_err(|_| complaint())?;
        let to: usize = to.parse().map_err(|_| complaint())?;
        if from == 0 {
            return Err("the listing starts at 1".to_string());
        }
        if from > to {
            return Err(format!("\"{part}\" runs backwards"));
        }
        for n in from..=to {
            if numbers.len() >= MOST {
                return Err(format!(
                    "that is more than {MOST}; \"all\" is the way to ask for everything listed"
                ));
            }
            if !numbers.contains(&n) {
                numbers.push(n);
            }
        }
    }
    Ok(DownloadSelection::These(numbers))
}

/// What a media command does with its tray: download some of it, or take the
/// terminal over and browse it.
///
/// One definition, written for `stories` and for `highlights`, which docs/cli.md
/// makes a command of its own with "a tray level and an items level" — so the
/// second command takes this group instead of copying four flags and their
/// conflicts.
#[derive(Args, Debug)]
pub struct MediaActionArgs {
    /// Download from the listing: a number, a set (1,3 or 2-4), or "all"
    #[arg(
        short = 'd',
        long,
        value_name = "N|all",
        value_parser = download_selection,
        conflicts_with = "interactive"
    )]
    pub download: Option<DownloadSelection>,

    /// What "-d all" was spelled before -d took it; hidden, kept so a script
    /// written against the first release still runs
    #[arg(long, hide = true, conflicts_with_all = ["download", "interactive"])]
    pub all: bool,

    /// Move through the listing with the arrow keys. The default on a
    /// terminal; this forces it, and fails where no terminal can be taken
    #[arg(short = 'i', long)]
    pub interactive: bool,

    /// Print the listing and exit, even on a terminal
    // Long-only, like every flag since the short space was closed.
    #[arg(long, conflicts_with = "interactive")]
    pub no_interactive: bool,

    /// Where a download goes. A directory when several are saved, a file when
    /// one is; "-" writes one file to standard output, for a pipe. Without
    /// -d, the listing's file, "-" being standard output
    // Refused beside `-i` rather than accepted and ignored: the browser's own
    // D saves into the working directory, one item at a time, and has nowhere
    // to take a path from. `pfp` draws the same line.
    #[arg(short = 'o', long, value_name = "PATH", conflicts_with = "interactive")]
    pub output: Option<PathBuf>,
}

impl MediaActionArgs {
    /// `--all` folded into the selection, so a command reads one field.
    pub fn selection(&self) -> Option<DownloadSelection> {
        if self.all {
            return Some(DownloadSelection::All);
        }
        self.download.clone()
    }

    /// Where the listing is written, when this run lists rather than
    /// downloads: `-o` means the listing's file only then.
    pub fn listing_to(&self) -> Option<&std::path::Path> {
        self.selection()
            .is_none()
            .then_some(self.output.as_deref())
            .flatten()
            // `-o -` is standard output, where a listing goes anyway.
            .filter(|path| !snob_engine::platform::files::is_stdout(path))
    }

    /// How many files `-d` names, at least, before the listing is read: the
    /// count of the numbers given, or `None` for `all` or no `-d`. What
    /// `snob_engine::platform::files::stdout_download_ahead` refuses `-o -` on before a request.
    pub fn files_named(&self) -> Option<usize> {
        match self.selection()? {
            DownloadSelection::These(numbers) => Some(numbers.len()),
            DownloadSelection::All => None,
        }
    }

    /// Refuses, before anything is asked of Instagram, a download to `-o -`
    /// that the command line already says cannot go there: standard output
    /// is a terminal, or the numbers given name several files. Only with a
    /// download asked for; a listing goes to standard output as it is.
    pub fn refuse_stdout_download_early(&self) -> anyhow::Result<()> {
        if self.selection().is_none() {
            return Ok(());
        }
        snob_engine::platform::files::stdout_download_ahead(
            self.output.as_deref(),
            self.files_named(),
        )
    }

    /// Whether this run takes the terminal over. The order is
    /// `browse_decision`'s; here the printed or downloaded form is asked for
    /// by `--no-interactive`, a selection, a destination or a format.
    /// `attending` is [`crate::ui::a_human_would_watch_the_listing_scroll_by`]:
    /// all three streams a terminal, because the browser reads keys, draws on
    /// standard error and *withholds* the listing from standard output.
    ///
    /// A pure function of its inputs so the whole matrix is testable without
    /// a terminal; the caller supplies the one detected bit.
    pub fn browses(&self, format_given: bool, attending: bool) -> bool {
        browse_decision(
            self.interactive,
            self.no_interactive,
            // A selection or a destination asks for the downloaded form the
            // way a format asks for the printed one.
            self.selection().is_some() || self.output.is_some() || format_given,
            attending,
        )
    }
}

/// The listing's format, apart from the actions so the conflicts can say it:
/// a download writes a file and the browser draws a screen, so `--format json
/// -d 3` is refused rather than accepted and ignored, which would read as a
/// format that did not work.
#[derive(Args, Debug)]
pub struct MediaListArgs {
    /// Output format. Defaults to a table on a terminal and JSON in a pipe.
    #[arg(long, value_enum, conflicts_with_all = ["download", "all", "interactive"])]
    pub format: Option<StoryFormat>,
}

/// How a download of a tray's items is told, for a reader of the answer
/// rather than of the directory: a script, and `snob mcp`, which runs a
/// download for an agent this way.
#[derive(Args, Debug)]
pub struct SaveTellingArgs {
    /// With -d, print what was saved as one JSON document on standard
    /// output: each file's name, size and the item's id, what failed, and
    /// where they are. -o is then a directory, made when it is not there, and
    /// each file is named after its item's id (someone-story-<id>), which
    /// keeps its name when the tray changes
    #[arg(long, requires = "download")]
    pub json: bool,

    /// With --json, start no further file once this many bytes were fetched;
    /// the answer lists what was left, and asking again saves it
    #[arg(long, requires = "json", value_name = "BYTES")]
    pub save_at_most: Option<u64>,

    /// With --json, start no further file once the downloads have taken this
    /// long (30s, 2m); a file already started is finished
    #[arg(long, requires = "json", value_name = "DURATION", value_parser = duration)]
    pub save_within: Option<std::time::Duration>,
}

impl SaveTellingArgs {
    /// What the download stops at ([`snob_engine::actions::media::Bounds`]).
    pub fn bounds(&self) -> snob_engine::actions::media::Bounds {
        snob_engine::actions::media::Bounds {
            bytes: self.save_at_most,
            within: self.save_within,
        }
    }
}

#[derive(Args, Debug)]
pub struct StoriesArgs {
    /// Account whose stories to show. Defaults to your own.
    #[arg(value_parser = username)]
    pub target: Option<String>,

    #[command(flatten)]
    pub action: MediaActionArgs,

    #[command(flatten)]
    pub list: MediaListArgs,

    #[command(flatten)]
    pub tell: SaveTellingArgs,

    #[command(flatten)]
    pub video: VideoArgs,
}

#[derive(Args, Debug)]
pub struct HighlightsArgs {
    /// Account whose highlights to show. Defaults to your own — but the first
    /// bare word is always read as an account, so picking a highlight of your
    /// own takes your username in front of the number.
    #[arg(value_parser = username)]
    pub target: Option<String>,

    /// A highlight's number from the tray listing: what -d and -i then act on
    /// is what that highlight holds
    #[arg(value_name = "HIGHLIGHT", value_parser = clap::value_parser!(u64).range(1..))]
    pub highlight: Option<u64>,

    #[command(flatten)]
    pub action: MediaActionArgs,

    #[command(flatten)]
    pub list: MediaListArgs,

    // `--json` needs a highlight's number: it tells what is saved of the
    // items of one (`commands::highlights::run` refuses it otherwise).
    #[command(flatten)]
    pub tell: SaveTellingArgs,
}

#[derive(Args, Debug)]
pub struct PostsArgs {
    /// Account whose posts to show. Defaults to your own, but the first bare
    /// word is always read as an account, so picking a post of your own takes
    /// your username in front of the number.
    #[arg(value_parser = username)]
    pub target: Option<String>,

    /// A post's number from the grid listing: what -d and -i then act on is
    /// what that post holds
    #[arg(value_name = "POST", value_parser = clap::value_parser!(u64).range(1..))]
    pub post: Option<u64>,

    /// How many pages of twelve posts the listing reads, up to 40, one
    /// sitting. The view reads the next page as you reach it instead
    // A count of pages rather than of posts: a page is what is asked for, one
    // request each, and a person scrolling a grid decides how far in pages.
    #[arg(
        long,
        value_name = "N",
        value_parser = clap::value_parser!(u32).range(1..=40),
        conflicts_with = "interactive"
    )]
    pub pages: Option<u32>,

    /// Stop reading pages once one holds this post, by its link or the code
    /// in it: for a reader that already has the posts from there on.
    /// Repeatable; --pages is then the most that is read, three when not
    /// given
    // A pinned post never stops the read (`posts::reached`), which is why
    // it is repeatable: the newest few posts a reader has, of which one
    // pinned or deleted since does not make the read go to its end.
    #[arg(
        long,
        value_name = "LINK",
        value_parser = post_link,
        conflicts_with = "interactive"
    )]
    pub until: Vec<snob_engine::foundations::shortcode::Shortcode>,

    /// Which of the profile's tabs to read: its grid of posts, its reels,
    /// the posts it is tagged in, or what it reposted. A tagged post or a
    /// repost is its author's. A tab's posts carry no date, and looking
    /// into one or saving it reads it again first, one request a post
    // The three tabs are seeded queries by pk (`allowlist::Operation`'s
    // `ProfileReels` and the rest), the first page from the profile and the
    // next ones from the tab, after the app's navigation to it.
    #[arg(long, value_enum, value_name = "TAB", default_value_t = PostsTab::Posts)]
    pub tab: PostsTab,

    #[command(flatten)]
    pub action: MediaActionArgs,

    #[command(flatten)]
    pub list: MediaListArgs,

    #[command(flatten)]
    pub video: VideoArgs,
}

/// A tab of a profile, as `posts --tab` names it.
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PostsTab {
    Posts,
    Reels,
    Tagged,
    Reposts,
}

impl PostsTab {
    /// The tab the client reads, `None` for the grid itself.
    pub fn read(self) -> Option<snob_engine::foundations::ig::ProfileTab> {
        use snob_engine::foundations::ig::ProfileTab;
        match self {
            Self::Posts => None,
            Self::Reels => Some(ProfileTab::Reels),
            Self::Tagged => Some(ProfileTab::Tagged),
            Self::Reposts => Some(ProfileTab::Reposts),
        }
    }

    /// How the JSON names it.
    pub fn word(self) -> &'static str {
        match self {
            Self::Posts => "posts",
            Self::Reels => "reels",
            Self::Tagged => "tagged",
            Self::Reposts => "reposts",
        }
    }
}

/// A post named on the command line by its link or its code, refused by
/// clap (exit 2) when it is neither, before anything is asked of Instagram.
/// **The value is not repeated in the refusal**: a link can carry the share
/// token of whoever sent it.
fn post_link(value: &str) -> Result<snob_engine::foundations::shortcode::Shortcode, String> {
    snob_engine::foundations::shortcode::Shortcode::parse(value)
        .map_err(|e| format!("{e}: give a post's or a reel's link, or the code in one"))
}

/// A comment named by its id, refused by clap (exit 2) when it is not one
/// to twenty digits, before anything is asked of Instagram.
fn comment_pk(value: &str) -> Result<snob_engine::foundations::shortcode::CommentPk, String> {
    snob_engine::foundations::shortcode::CommentPk::parse(value).ok_or_else(|| {
        format!(
            "a comment's id is its digits, one to {}: the pk of a comment in the JSON",
            snob_engine::foundations::shortcode::MOST_COMMENT_PK_DIGITS
        )
    })
}

#[derive(Args, Debug)]
pub struct PostArgs {
    /// A post's or a reel's link, or the code in it
    #[arg(value_name = "LINK")]
    pub link: String,

    /// How many pages of comments the listing reads, up to 20, about
    /// fifteen comments each, the first page included. The view reads the
    /// next page as you reach it instead
    // A count of pages, as `posts --pages`: a page is what is asked for, one
    // request each.
    #[arg(
        long,
        value_name = "PAGES",
        value_parser = clap::value_parser!(u32).range(1..=20),
        conflicts_with_all = ["interactive", "download"]
    )]
    pub comments: Option<u32>,

    /// Read the replies under the first N comments read that have replies
    /// the page did not show, up to 10, one request each
    // The first page of each thread alone (`posts::read_threads`): no capture
    // shows a second.
    #[arg(
        long,
        value_name = "N",
        value_parser = clap::value_parser!(u32).range(1..=10),
        conflicts_with_all = ["interactive", "download"]
    )]
    pub replies: Option<u32>,

    /// Read the replies under this comment, by its id (the `pk` of a
    /// comment in the JSON), whether or not it is among the comments read.
    /// Repeatable; with --replies, ten threads in all
    #[arg(
        long,
        value_name = "COMMENT_PK",
        value_parser = comment_pk,
        conflicts_with_all = ["interactive", "download"]
    )]
    pub replies_of: Vec<snob_engine::foundations::shortcode::CommentPk>,

    #[command(flatten)]
    pub tell: SaveTellingArgs,

    #[command(flatten)]
    pub action: MediaActionArgs,

    #[command(flatten)]
    pub list: MediaListArgs,

    #[command(flatten)]
    pub video: VideoArgs,
}

/// `snob tray`: which of its rings to show; the tray is read whole.
#[derive(Args, Debug)]
pub struct HomeArgs {
    /// Only the accounts whose stories are in this state: unseen (something
    /// new since you last looked) or seen
    #[arg(long, value_enum, value_name = "STATE")]
    pub state: Option<TrayState>,

    /// Only the accounts whose username holds this text, any case
    #[arg(long, value_name = "TEXT")]
    pub name: Option<String>,

    /// At most N accounts, the first in the tray's order
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u64).range(1..))]
    pub limit: Option<u64>,

    #[command(flatten)]
    pub output: StatusOutputArgs,
}

/// A ring's state, as `tray --state` names it.
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayState {
    Unseen,
    Seen,
}

impl TrayState {
    pub fn read(self) -> snob_core::doc::home::SeenState {
        match self {
            Self::Unseen => snob_core::doc::home::SeenState::Unseen,
            Self::Seen => snob_core::doc::home::SeenState::Seen,
        }
    }
}

/// `snob feed`: where the feed is read from, and how far.
#[derive(Args, Debug)]
pub struct FeedArgs {
    /// How many pages the feed reads, up to 10: the first, or the one after
    /// --after, and those after it. One when not given
    // A count of pages, as `snob posts --pages`: each is one request, as far
    // as a person scrolls the feed in one go (`actions::home`).
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..=10))]
    pub pages: Option<u32>,

    /// Read on from the page after this cursor, the `next` a read before
    /// handed out
    #[arg(long, value_name = "CURSOR")]
    pub after: Option<String>,

    /// Leave out the posts Instagram suggests from accounts you do not
    /// follow
    #[arg(long)]
    pub no_suggested: bool,

    #[command(flatten)]
    pub output: StatusOutputArgs,
}

#[derive(Args, Debug)]
pub struct LikersArgs {
    /// A post's or a reel's link, or the code in it
    #[arg(value_name = "LINK")]
    pub link: String,

    #[command(flatten)]
    pub output: OutputArgs,

    #[command(flatten)]
    pub consent: ConsentArgs,

    #[command(flatten)]
    pub agent: AgentArgs,
}

/// How a post's or a story's videos are saved.
#[derive(Args, Debug, Default)]
pub struct VideoArgs {
    /// best: the widest video Instagram has, usually 1080, joined with its
    /// sound by ffmpeg, which must be installed. compat: the app's 720-wide
    /// MP4, which plays anywhere. Unset: best when ffmpeg is found, compat
    /// otherwise
    #[arg(long, value_enum, value_name = "QUALITY")]
    pub quality: Option<Quality>,

    /// The ffmpeg to join a video's tracks with, an absolute path, in place
    /// of SNOB_FFMPEG and the one on PATH
    #[arg(long, value_name = "PATH")]
    pub ffmpeg: Option<std::path::PathBuf>,
}

/// What a video is saved as ([`VideoArgs::quality`]).
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    Best,
    Compat,
}

impl From<Quality> for snob_engine::local::watch_config::VideoQuality {
    fn from(quality: Quality) -> Self {
        match quality {
            Quality::Best => Self::Best,
            Quality::Compat => Self::Compat,
        }
    }
}

#[derive(Args, Debug)]
pub struct FollowArgs {
    /// The one account to follow or unfollow
    #[arg(value_parser = username)]
    pub target: String,

    #[command(flatten)]
    pub consent: ConsentArgs,

    #[command(flatten)]
    pub output: StatusOutputArgs,
}

#[derive(Args, Debug)]
pub struct LikeArgs {
    /// The one reel: its link (instagram.com/reel/<code>/) or its code
    #[arg(value_parser = reel, value_name = "REEL")]
    pub target: String,

    #[command(flatten)]
    pub consent: ConsentArgs,

    #[command(flatten)]
    pub output: StatusOutputArgs,
}

/// A reel's link or code, as its code: a post's link, a story's, or a code
/// that is none is refused before anything is asked or sent
/// (`snob_engine::actions::writes::like::reel_code`).
fn reel(typed: &str) -> Result<String, String> {
    snob_engine::actions::writes::like::reel_code(typed)
}

/// What a run of a command an agent was told yes to through `snob mcp`
/// records about that yes (`snob_engine::agents::mcp_acts`), so that the person
/// can see in `snob status` what was done in their name, and an agent's
/// writes stay a few a day.
///
/// **Hidden: plumbing for `snob mcp`**, which adds them to a job's command
/// line after the yes it obtained, and after what the yes is bound to was
/// taken (`snob_mcp::tools::Plan::start_line`). A command a person
/// types records nothing and counts toward no cap.
#[derive(Args, Debug, Clone, Default)]
pub struct AgentArgs {
    /// How the yes this run is made on was given, through snob mcp
    // Only with `-y`: the yes the server obtained is the one `-y` gives in
    // advance, and a run that would still ask has nothing to record yet.
    #[arg(long, value_parser = confirmed_via, hide = true, requires = "yes", value_name = "HOW")]
    pub confirmed_via: Option<ConfirmedVia>,

    /// The client the yes came through, by its name and version
    #[arg(long, hide = true, requires = "confirmed_via", value_name = "CLIENT")]
    pub confirmed_for: Option<String>,

    /// Which agent the yes came from, as the OAuth grant its call came in
    /// under says
    #[arg(long, value_parser = confirmed_agent, hide = true, requires = "confirmed_via", value_name = "AGENT")]
    pub confirmed_agent: Option<AgentKind>,
}

fn confirmed_agent(word: &str) -> Result<AgentKind, String> {
    AgentKind::parse(word).ok_or_else(|| {
        let words: Vec<&str> = AgentKind::ALL.into_iter().map(AgentKind::as_str).collect();
        format!("one of {}", words.join(", "))
    })
}

pub use snob_engine::agents::mcp_acts::Via as ConfirmedVia;

fn confirmed_via(word: &str) -> Result<ConfirmedVia, String> {
    ConfirmedVia::parse(word).ok_or_else(|| {
        let words: Vec<&str> = ConfirmedVia::ALL
            .into_iter()
            .map(ConfirmedVia::as_str)
            .collect();
        format!("one of {}", words.join(", "))
    })
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attr {
    Verified,
    Private,
    NoPfp,
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Table,
    Json,
    Ndjson,
    Csv,
    Xlsx,
    Md,
}

/// The formats a story listing actually has.
///
/// A narrower enum rather than [`Format`] with three values quietly ignored.
/// `--format xlsx` on a list of five stories would have been accepted, printed
/// a table, and left the user believing they had a spreadsheet somewhere. The
/// three that are missing are the ones that exist to hand a **list of accounts**
/// to something else — a column of usernames — and a story has no username in
/// it. Adding them would mean deciding what a spreadsheet of five expiring
/// links is for, and nobody has asked.
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoryFormat {
    Table,
    Json,
    Ndjson,
}

/// The formats a profile has: a card to read, an object to parse, a
/// document to keep. The row formats are for a list of accounts, and a
/// profile is not one — the same reasoning as [`StoryFormat`].
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileFormat {
    Table,
    Json,
    Md,
}

impl From<StoryFormat> for Format {
    fn from(story: StoryFormat) -> Self {
        match story {
            StoryFormat::Table => Self::Table,
            StoryFormat::Json => Self::Json,
            StoryFormat::Ndjson => Self::Ndjson,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    /// What `snob <sub> --help` prints.
    fn long_help(sub: &str) -> String {
        let mut command = Cli::command();
        let sub = command.find_subcommand_mut(sub).expect("a subcommand");
        sub.render_long_help().to_string()
    }

    /// The help says where a User-Agent given at login goes, and that the
    /// browser's requests are not among them.
    #[test]
    fn a_pinned_user_agent_is_said_to_leave_the_browser_alone() {
        let help = long_help("login");
        for said in [
            "for requests sent without the browser",
            "(SNOB_NO_BROWSER) and the media downloads carry it",
            "the browser's own User-Agent, whatever is given here",
        ] {
            assert!(help.contains(said), "{said}: {help}");
        }
    }

    /// Catches `conflicts_with` pointing at a name that does not exist, and
    /// other definition slips that would otherwise only show at runtime.
    #[test]
    fn the_cli_definition_is_coherent() {
        Cli::command().debug_assert();
    }

    /// The sandbox flag cannot be given without the sandbox.
    ///
    /// This is the whole safety argument for `--ig-base-url` existing at all,
    /// and it is enforced by clap rather than described in a comment: a
    /// redirected client can only ever carry a session out of a store inside
    /// the sandbox root, so the session belonging to the person running this is
    /// not reachable from a redirected run. Alone, the flag would be a way to
    /// send a live session cookie to somebody else's server.
    ///
    /// A testing build only. In a released one neither flag exists, which
    /// `crates/snob-core/tests/sandbox.rs` reads the source to hold down.
    #[cfg(feature = "testing")]
    #[test]
    fn a_redirected_run_cannot_reach_the_real_session() {
        let refused =
            Cli::try_parse_from(["snob", "--ig-base-url", "http://127.0.0.1:9/", "whoami"]);
        assert!(
            refused.is_err(),
            "a base URL with no sandbox root would carry the stored session there"
        );

        let tmp = std::env::temp_dir();
        let paired = Cli::try_parse_from([
            "snob",
            "--sandbox-root",
            tmp.to_str().expect("the temporary directory has a name"),
            "--ig-base-url",
            "http://127.0.0.1:9/",
            "whoami",
        ])
        .expect("the pair is what a sandbox run is");
        assert_eq!(
            paired.ig_base_url.map(|u| u.to_string()).as_deref(),
            Some("http://127.0.0.1:9/")
        );
        assert_eq!(paired.sandbox_root.as_deref(), Some(tmp.as_path()));

        // And a sandbox root on its own is fine: it is what drives everything
        // that does not need Instagram at all.
        assert!(
            Cli::try_parse_from([
                "snob",
                "--sandbox-root",
                tmp.to_str().expect("the temporary directory has a name"),
                "watch",
                "status",
            ])
            .is_ok()
        );
    }

    /// The one claim in the help that was not true, kept out.
    ///
    /// `snob watch check` charges 1 + N against the same GCRA budget the walks
    /// draw on -- and `clear_to_send` charges at **reservation, before** the
    /// owed sleep, so a probe that times out and is killed has already spent a
    /// slot for a request that never went out. A one-minute blackbox probe on
    /// two accounts is 4320 requests a day against a sustained ceiling of 2000;
    /// once that is drained the budget owes about 43 seconds a request, which
    /// is past every probe timeout. So the probe reports the monitor broken
    /// while it is fine, and the budget it drained is the one the walk needed:
    /// a probe that causes the condition it detects.
    ///
    /// The per-invocation cost is stated; this keeps the safety claim from
    /// coming back the next time somebody tidies the paragraph.
    #[test]
    fn check_does_not_advertise_itself_as_free_to_poll() {
        let watch = Cli::command()
            .find_subcommand("watch")
            .expect("watch is a subcommand")
            .clone();
        let help = watch
            .find_subcommand("check")
            .expect("check is a subcommand of watch")
            .get_after_help()
            .expect("check has an after_help")
            .to_string();

        assert!(
            !help.contains("as often as you like"),
            "every invocation is charged to the budget the walks need: {help}"
        );
        assert!(
            help.contains("hourly"),
            "and the help has to name an interval instead of taking it back: {help}"
        );
    }

    /// What this wrapper actually adds: the error carries the text somebody
    /// typed, so clap can say which value it was complaining about. The parsing
    /// itself is `snob_core::duration`'s, and tested there.
    #[test]
    fn a_duration_that_will_not_parse_is_refused_by_name() {
        assert_eq!(
            duration("6h").unwrap(),
            std::time::Duration::from_secs(21_600)
        );
        assert!(duration("six hours").is_err());
    }

    #[test]
    fn offline_and_refresh_are_mutually_exclusive() {
        let result = Cli::try_parse_from(["snob", "followers", "--offline", "--refresh"]);
        assert!(result.is_err());
    }

    /// `-i` on a list command withholds the printed listing, so it is refused
    /// beside anything that names the printed or written form — accepted and
    /// ignored is the shape the format enums exist to refuse. It composes
    /// with everything that narrows the *result*: the browser shows what the
    /// listing would have shown.
    #[test]
    fn the_list_browser_conflicts_with_the_printed_forms_and_composes_with_the_rest() {
        for command in ["unfollowers", "fans", "friends", "followers", "following"] {
            assert!(
                Cli::try_parse_from(["snob", command, "-i"]).is_ok(),
                "{command} takes -i"
            );
            for said_a_form in [vec!["--format", "json"], vec!["-o", "list.csv"]] {
                let mut line = vec!["snob", command, "-i"];
                line.extend(said_a_form.iter());
                assert!(
                    Cli::try_parse_from(&line).is_err(),
                    "{command} -i beside {said_a_form:?} would be accepted and ignored"
                );
            }
        }
        assert!(
            Cli::try_parse_from(["snob", "unfollowers", "-i", "--limit", "5", "--offline"]).is_ok()
        );
        assert!(
            Cli::try_parse_from(["snob", "scan", "-i"]).is_ok(),
            "scan browses its five lists as a tray"
        );
        assert!(Cli::try_parse_from(["snob", "scan", "-i", "--format", "json"]).is_err());

        // The two spellings contradict each other and clap says so; beside
        // the flags that already print, --no-interactive is redundant and
        // allowed, so a defensive script survives.
        assert!(Cli::try_parse_from(["snob", "unfollowers", "--no-interactive", "-i"]).is_err());
        assert!(
            Cli::try_parse_from([
                "snob",
                "unfollowers",
                "--no-interactive",
                "--format",
                "json"
            ])
            .is_ok()
        );
        assert!(Cli::try_parse_from(["snob", "scan", "--no-interactive"]).is_ok());
    }

    /// The list commands' half of the take-over matrix, the same shape as
    /// the media one below: what was said beats what was detected, and only
    /// a run that asked for nothing at all listens to the detection bit.
    #[test]
    fn the_list_browser_is_the_default_only_when_nothing_else_was_asked_for() {
        let browse = |line: &[&str]| {
            let Command::Unfollowers(args) = Cli::try_parse_from(line).unwrap().command else {
                panic!("unfollowers");
            };
            let printed = args.output.format.is_some() || args.output.path.is_some();
            (args.browse, printed)
        };

        // Nothing asked for: the detection bit decides.
        let (bare, printed) = browse(&["snob", "unfollowers"]);
        assert!(bare.browses(printed, true));
        assert!(!bare.browses(printed, false), "a pipe never gets a browser");

        // Forced on: a terminal that cannot browse is an error, not a print.
        let (forced, printed) = browse(&["snob", "unfollowers", "-i"]);
        assert!(forced.browses(printed, false));

        // Every explicit route to the printed form wins over an attending
        // terminal. (`-i` beside these is a clap conflict, tested above.)
        for line in [
            &["snob", "unfollowers", "--no-interactive"][..],
            &["snob", "unfollowers", "--format", "json"][..],
            &["snob", "unfollowers", "-o", "list.csv"][..],
        ] {
            let (static_asked, printed) = browse(line);
            assert!(
                !static_asked.browses(printed, true),
                "{line:?} must not open the browser"
            );
        }
    }

    /// `profile` and `pfp` carry their own browse pair — their `-o`/`--format`
    /// ids differ from the lists', so [`BrowseArgs`] cannot be flattened in —
    /// but the decision they feed is the shared one, and this is its matrix.
    #[test]
    fn profile_and_pfp_follow_the_same_browse_rule() {
        // Said beats detected, and only a bare run listens to detection.
        assert!(
            browse_decision(true, false, false, false),
            "-i wins outright"
        );
        assert!(!browse_decision(false, true, false, true));
        assert!(!browse_decision(false, false, true, true));
        assert!(browse_decision(false, false, false, true));
        assert!(!browse_decision(false, false, false, false));

        let profile = |line: &[&str]| {
            let Command::Profile(args) = Cli::try_parse_from(line).unwrap().command else {
                panic!("profile");
            };
            args
        };
        assert!(profile(&["snob", "profile"]).browses(true));
        assert!(!profile(&["snob", "profile"]).browses(false));
        assert!(profile(&["snob", "profile", "-i"]).browses(false));
        assert!(!profile(&["snob", "profile", "--no-interactive"]).browses(true));
        assert!(!profile(&["snob", "profile", "--format", "json"]).browses(true));
        assert!(!profile(&["snob", "profile", "-o", "out.md"]).browses(true));

        let pfp = |line: &[&str]| {
            let Command::Pfp(args) = Cli::try_parse_from(line).unwrap().command else {
                panic!("pfp");
            };
            args
        };
        assert!(pfp(&["snob", "pfp", "x"]).browses(true));
        assert!(!pfp(&["snob", "pfp", "x"]).browses(false));
        assert!(pfp(&["snob", "pfp", "x", "-i"]).browses(false));
        assert!(!pfp(&["snob", "pfp", "x", "--no-interactive"]).browses(true));
        assert!(!pfp(&["snob", "pfp", "x", "-o", "face.jpg"]).browses(true));

        // The conflicts: -i beside a printed or written form is refused, the
        // two spellings contradict each other, and --no-interactive beside a
        // form that already prints stays redundant-and-allowed.
        assert!(Cli::try_parse_from(["snob", "profile", "-i", "--format", "json"]).is_err());
        assert!(Cli::try_parse_from(["snob", "profile", "-i", "-o", "out.md"]).is_err());
        assert!(Cli::try_parse_from(["snob", "profile", "-i", "--no-interactive"]).is_err());
        assert!(
            Cli::try_parse_from(["snob", "profile", "--no-interactive", "--format", "json"])
                .is_ok()
        );
        assert!(Cli::try_parse_from(["snob", "pfp", "x", "-i", "-o", "f.jpg"]).is_err());
        assert!(Cli::try_parse_from(["snob", "pfp", "x", "-i", "--no-interactive"]).is_err());
        assert!(
            Cli::try_parse_from(["snob", "pfp", "x", "--no-interactive", "-o", "f.jpg"]).is_ok()
        );
        // The media browsers save where they were started, so a destination
        // beside -i would be accepted and ignored.
        for command in ["stories", "highlights"] {
            assert!(Cli::try_parse_from(["snob", command, "x", "-i", "-o", "dir"]).is_err());
            assert!(Cli::try_parse_from(["snob", command, "x", "-d", "1", "-o", "dir"]).is_ok());
        }
    }

    #[test]
    fn import_dyi_takes_a_path() {
        let cli = Cli::try_parse_from(["snob", "import", "dyi", "export.zip"]).unwrap();
        let Command::Import(crate::commands::import::ImportCommand::Dyi { path }) = cli.command
        else {
            panic!("import dyi");
        };
        assert_eq!(path, std::path::PathBuf::from("export.zip"));
    }

    /// No flags means the one default age, the same one the profile browser
    /// and the monitor use; the clap default is a string and can drift.
    #[test]
    fn the_default_max_age_is_the_engines() {
        let cli = Cli::try_parse_from(["snob", "followers"]).unwrap();
        let Command::Followers(args) = cli.command else {
            panic!("followers");
        };
        assert_eq!(
            args.walk.max_age,
            snob_engine::actions::lists::DEFAULT_MAX_AGE
        );
        assert_eq!(
            WalkArgs::default().max_age,
            snob_engine::actions::lists::DEFAULT_MAX_AGE
        );
    }

    /// `--cache` is the earlier spelling; a script written against it still
    /// runs, and the conflicts follow the alias to the same argument.
    #[test]
    fn the_old_cache_spelling_still_parses_and_is_not_advertised() {
        let cli = Cli::try_parse_from(["snob", "followers", "--cache"]).unwrap();
        let Command::Followers(args) = cli.command else {
            panic!("followers");
        };
        assert!(args.walk.offline);
        assert!(Cli::try_parse_from(["snob", "followers", "--cache", "--refresh"]).is_err());

        let help = long_help("followers");
        assert!(!help.contains("--cache"), "{help}");
        assert!(help.contains("--offline"), "{help}");
    }

    /// `--offline` makes no walk, so a flag that shapes one is refused rather
    /// than accepted and ignored.
    #[test]
    fn a_flag_that_shapes_a_walk_is_refused_with_offline() {
        for flag in [["--max-pages", "2"], ["--no-resume", ""]] {
            let mut line = vec!["snob", "followers", "--offline", flag[0]];
            if !flag[1].is_empty() {
                line.push(flag[1]);
            }
            assert!(
                Cli::try_parse_from(&line).is_err(),
                "{} was accepted alongside --offline",
                flag[0]
            );
        }
    }

    /// `scan` prints counts, so it has no rows for `--limit` to cut and does
    /// not take it.
    #[test]
    fn scan_takes_the_list_options_but_not_the_cap() {
        assert!(Cli::try_parse_from(["snob", "scan", "--limit", "5"]).is_err());
        let cli = Cli::try_parse_from([
            "snob",
            "scan",
            "someone",
            "--hide",
            "verified",
            "--format",
            "json",
            "--offline",
            "-y",
        ])
        .unwrap();
        let Command::Scan(args) = cli.command else {
            panic!("scan");
        };
        assert_eq!(args.target.as_deref(), Some("someone"));
        assert_eq!(args.filter.hide, vec![Attr::Verified]);
        assert_eq!(args.output.format, Some(Format::Json));
        assert!(args.walk.offline && args.walk.consent.yes);
    }

    /// `snob mcp --help` tells of `--listen` and the key only in a build that
    /// has them, and `snob profile --help` of the rest it may wait first.
    #[test]
    fn the_help_tells_only_of_what_the_build_has() {
        let mut cli = Cli::command();
        cli.build();
        #[cfg(feature = "mcp")]
        {
            let mcp = cli.find_subcommand_mut("mcp").unwrap();
            let help = mcp.render_long_help().to_string();
            assert_eq!(
                help.contains("--listen"),
                cfg!(feature = "mcp-http"),
                "{help}"
            );
            assert_eq!(
                help.contains("snob mcp key new"),
                cfg!(feature = "mcp-http"),
                "{help}"
            );
            assert!(help.contains("Started by the agent's client"), "{help}");
        }
        let profile = cli.find_subcommand_mut("profile").unwrap();
        let help = profile.render_long_help().to_string();
        assert!(help.contains("up to 15 minutes"), "{help}");
        assert!(!help.contains("three or four"), "{help}");
    }

    /// The environment variables the program answers to are announced in one
    /// place, under the examples, where exit codes already live.
    ///
    /// Four of them have no flag whose help would mention them: three belong to
    /// the crates behind the styling (`console`, `supports-hyperlinks`) and one
    /// to `main::init_tracing`. This pins
    /// the list. `SNOB_IGNORE_COOLDOWN` and `SNOB_NO_PARENT_WATCH` are
    /// deliberately absent -- the first's doc-comment in `rate_budget` and the
    /// second's in `platform::system::parent` say why they are not advertised
    /// -- and the assertions hold that down too, in every help there is.
    /// An empty key is none, a short one the floor's refusal.
    #[test]
    fn an_empty_signing_key_is_no_key() {
        assert!(signing_key("").unwrap().secret().is_none());
        assert!(signing_key("   ").unwrap().secret().is_none());
        assert!(signing_key("short").is_err());
        let key = "a-shared-secret-of-at-least-32-characters";
        assert_eq!(signing_key(key).unwrap().secret().as_deref(), Some(key));
    }

    #[test]
    fn the_environment_variables_are_announced_together() {
        for name in [
            "NO_COLOR",
            "CLICOLOR_FORCE",
            "FORCE_HYPERLINK",
            "SNOB_ACCOUNT",
            "SNOB_LOG",
            "SNOB_NO_BROWSER",
            "SNOB_NO_OWNER",
            "SNOB_CSRFTOKEN",
            "SNOB_SIGNING_KEY",
            #[cfg(feature = "mcp-http")]
            "SNOB_MCP_KEY",
        ] {
            assert!(EXAMPLES.contains(name), "{name} is read but not announced");
        }
        // And the other way: a build that does not read the MCP key does not
        // announce it.
        assert_eq!(
            EXAMPLES.contains("SNOB_MCP_KEY"),
            cfg!(feature = "mcp-http"),
            "SNOB_MCP_KEY is announced only where it is read"
        );
        for hidden in HIDDEN_VARIABLES {
            assert!(
                !EXAMPLES.contains(hidden),
                "{hidden} is deliberately not advertised"
            );
            for (command, help) in every_help() {
                assert!(
                    !help.contains(hidden),
                    "{hidden} is deliberately not advertised, and `{command} --help` tells of it"
                );
            }
        }
    }

    /// The environment variables that stay out of every help: the escape hatch
    /// of the pace, and the switch of the watch over a driving program.
    const HIDDEN_VARIABLES: [&str; 2] = ["SNOB_IGNORE_COOLDOWN", "SNOB_NO_PARENT_WATCH"];

    /// The long help of the program and of every command that is not hidden, at
    /// any depth, as `(command line, help)`.
    fn every_help() -> Vec<(String, String)> {
        fn walk(command: &mut clap::Command, said: &str, into: &mut Vec<(String, String)>) {
            into.push((said.to_string(), command.render_long_help().to_string()));
            let names: Vec<String> = command
                .get_subcommands()
                .filter(|sub| !sub.is_hide_set())
                .map(|sub| sub.get_name().to_string())
                .collect();
            for name in names {
                if let Some(sub) = command.find_subcommand_mut(&name) {
                    walk(sub, &format!("{said} {name}"), into);
                }
            }
        }
        let mut cli = Cli::command();
        cli.build();
        let mut helps = Vec::new();
        walk(&mut cli, "snob", &mut helps);
        helps
    }

    /// Every command that starts with two underscores is a worker the program
    /// starts itself (`__job`, `__update`, the browsers' owner): hidden from every
    /// help, because nobody types one, and a help that listed one would invite it.
    #[test]
    fn the_hidden_workers_are_in_no_help() {
        fn workers(command: &clap::Command, into: &mut Vec<(String, bool)>) {
            for sub in command.get_subcommands() {
                if sub.get_name().starts_with("__") {
                    into.push((sub.get_name().to_string(), sub.is_hide_set()));
                }
                workers(sub, into);
            }
        }
        let mut cli = Cli::command();
        cli.build();
        let mut found = Vec::new();
        workers(&cli, &mut found);
        let known = [
            snob_engine::browser::owner::COMMAND,
            snob_engine::platform::update::COMMAND,
            snob_engine::jobs::COMMAND,
        ];
        for name in known {
            assert!(name.starts_with("__"), "{name}");
            assert!(
                found.iter().any(|(worker, _)| worker == name),
                "{name} is not a command"
            );
        }
        for (name, hidden) in &found {
            assert!(hidden, "{name} is a worker and is not hidden from the help");
        }
        for (command, help) in every_help() {
            for (name, _) in &found {
                assert!(
                    !help.contains(name.as_str()),
                    "`{command} --help` lists the worker {name}"
                );
            }
        }
    }

    /// The account `use` takes is its own argument, and the global flag
    /// still parses beside it.
    #[test]
    fn account_takes_list_and_use() {
        let cli = Cli::try_parse_from(["snob", "account", "list", "--json"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Account(AccountCommand::List(AccountListArgs { output })) if output.json
        ));

        let cli = Cli::try_parse_from(["snob", "--account", "a", "account", "use", "b"]).unwrap();
        assert_eq!(cli.account.as_deref(), Some("a"));
        let Command::Account(AccountCommand::Use(args)) = cli.command else {
            panic!("expected account use");
        };
        assert_eq!(args.name, "b");

        assert!(Cli::try_parse_from(["snob", "account", "use"]).is_err());
        assert!(Cli::try_parse_from(["snob", "account"]).is_err());
    }

    /// Adding an account and logging every account out name no account, so
    /// naming one beside them is refused, on either side of the command.
    #[test]
    fn add_and_all_refuse_a_named_account() {
        let checked = |args: &[&str]| {
            Cli::try_parse_from(args)
                .unwrap()
                .refuse_a_named_account()
                .map_err(|e| e.kind())
        };
        for args in [["login", "--add"], ["logout", "--all"]] {
            assert_eq!(checked(&["snob", args[0], args[1]]), Ok(()));
            for named in [
                ["snob", "--account", "a", args[0], args[1]],
                ["snob", args[0], args[1], "--account", "a"],
            ] {
                assert_eq!(
                    checked(&named),
                    Err(clap::error::ErrorKind::ArgumentConflict),
                    "{named:?}"
                );
            }
        }
        assert_eq!(checked(&["snob", "--account", "a", "login"]), Ok(()));
    }

    /// Hidden from the help, still accepted: the first release documented it.
    #[test]
    fn no_verified_still_parses_and_is_not_advertised() {
        // A positional target next to the shared flags, too.
        let cli =
            Cli::try_parse_from(["snob", "unfollowers", "@someone", "--no-verified"]).unwrap();
        let Command::Unfollowers(args) = cli.command else {
            panic!("unfollowers");
        };
        assert_eq!(args.target.as_deref(), Some("@someone"));
        assert!(args.filter.no_verified);
        let cli = Cli::try_parse_from(["snob", "unfollowers", "--no-verified"]).unwrap();
        let Command::Unfollowers(args) = cli.command else {
            panic!("unfollowers");
        };
        assert!(args.filter.no_verified);

        let help = long_help("unfollowers");
        assert!(!help.contains("--no-verified"), "{help}");
        assert!(help.contains("--hide"), "{help}");
    }

    /// A story listing's format has nothing to say about a download or the
    /// browser, so it is refused next to both rather than accepted and ignored.
    #[test]
    fn a_story_format_only_goes_with_the_listing() {
        for extra in [["-d", "1"], ["--all", ""], ["-i", ""]] {
            let mut line = vec!["snob", "stories", "someone", "--format", "json", extra[0]];
            if !extra[1].is_empty() {
                line.push(extra[1]);
            }
            assert!(
                Cli::try_parse_from(&line).is_err(),
                "--format was accepted alongside {}",
                extra[0]
            );
        }
        assert!(Cli::try_parse_from(["snob", "stories", "someone", "--format", "json"]).is_ok());
    }

    /// `-d` takes the listing's numbers in every shape the help promises, and
    /// refuses the shapes that would only fail later, at the parser -- exit 2,
    /// nothing fetched.
    #[test]
    fn a_download_selection_parses_numbers_ranges_and_all() {
        use DownloadSelection::{All, These};

        let selected = |line: &[&str]| {
            let cli = Cli::try_parse_from(line).unwrap();
            let Command::Stories(args) = cli.command else {
                panic!("stories");
            };
            args.action.selection()
        };

        assert_eq!(
            selected(&["snob", "stories", "x", "-d", "3"]),
            Some(These(vec![3]))
        );
        assert_eq!(
            selected(&["snob", "stories", "x", "-d", "1,3"]),
            Some(These(vec![1, 3]))
        );
        assert_eq!(
            selected(&["snob", "stories", "x", "-d", "2-4"]),
            Some(These(vec![2, 3, 4]))
        );
        // A duplicate is asked for once: 2-4 already brought 3.
        assert_eq!(
            selected(&["snob", "stories", "x", "-d", "2-4,3,1"]),
            Some(These(vec![2, 3, 4, 1]))
        );
        assert_eq!(selected(&["snob", "stories", "x", "-d", "all"]), Some(All));
        // The first release's spelling still works, hidden, and folds into
        // the same selection.
        assert_eq!(selected(&["snob", "stories", "x", "--all"]), Some(All));
        assert_eq!(selected(&["snob", "stories", "x"]), None);

        for bad in ["0", "3-1", "one", "1,,2", "1-999999999"] {
            assert!(
                Cli::try_parse_from(["snob", "stories", "x", "-d", bad]).is_err(),
                "{bad} should have been refused at the parser"
            );
        }
        // The two spellings of "everything" cannot be combined with each
        // other or with the browser.
        assert!(Cli::try_parse_from(["snob", "stories", "x", "-d", "all", "--all"]).is_err());
        assert!(Cli::try_parse_from(["snob", "stories", "x", "-d", "1", "-i"]).is_err());
        assert!(Cli::try_parse_from(["snob", "stories", "x", "--all", "-i"]).is_err());

        // Hidden means hidden: the help teaches -d, not --all.
        let help = long_help("stories");
        assert!(!help.contains("--all"), "{help}");
        assert!(help.contains("--download"), "{help}");
    }

    /// The whole matrix of "does this run take the terminal over".
    ///
    /// What was said beats what was detected, in every combination: `-i`
    /// wins outright, every static flag refuses, and only a run that asked
    /// for nothing at all listens to the detection bit.
    #[test]
    fn the_browser_is_the_default_only_when_nothing_else_was_asked_for() {
        let action = |line: &[&str]| {
            let Command::Stories(args) = Cli::try_parse_from(line).unwrap().command else {
                panic!("stories");
            };
            (args.action, args.list.format.is_some())
        };

        // Nothing asked for: the detection bit decides.
        let (bare, fmt) = action(&["snob", "stories", "x"]);
        assert!(bare.browses(fmt, true));
        assert!(!bare.browses(fmt, false), "a pipe never gets a browser");

        // Forced on: a terminal that cannot browse is an error, not a print,
        // so the answer stays true whatever was detected.
        let (forced, fmt) = action(&["snob", "stories", "x", "-i"]);
        assert!(forced.browses(fmt, false));

        // Every explicit route to the static forms wins over an attending
        // terminal.
        for line in [
            &["snob", "stories", "x", "--no-interactive"][..],
            &["snob", "stories", "x", "-d", "2"][..],
            &["snob", "stories", "x", "--all"][..],
            &["snob", "stories", "x", "--format", "json"][..],
            &["snob", "stories", "x", "-o", "somewhere"][..],
        ] {
            let (static_asked, fmt) = action(line);
            assert!(
                !static_asked.browses(fmt, true),
                "{line:?} must not open the browser"
            );
        }

        // The two spellings contradict each other and clap says so; beside
        // the flags that already print, --no-interactive is redundant and
        // allowed, so a defensive script survives growing a download.
        assert!(Cli::try_parse_from(["snob", "stories", "x", "--no-interactive", "-i"]).is_err());
        assert!(
            Cli::try_parse_from(["snob", "stories", "x", "--no-interactive", "-d", "1"]).is_ok()
        );
        assert!(Cli::try_parse_from(["snob", "highlights", "x", "2", "--no-interactive"]).is_ok());
    }

    /// The `highlights` positionals: an account, then a number naming one
    /// entry of its tray -- docs/cli.md's "a tray level and an items level".
    /// With the number, `-d`, `-o`, `-i` act on the items exactly as `stories`
    /// has them; without it `-d` takes whole entries.
    #[test]
    fn highlights_takes_an_account_and_then_a_number() {
        let cli = Cli::try_parse_from(["snob", "highlights", "someone"]).expect("tray listing");
        let Command::Highlights(args) = cli.command else {
            panic!("highlights");
        };
        assert_eq!(args.target.as_deref(), Some("someone"));
        assert_eq!(args.highlight, None);

        let cli =
            Cli::try_parse_from(["snob", "highlights", "someone", "2", "-d", "3"]).expect("item");
        let Command::Highlights(args) = cli.command else {
            panic!("highlights");
        };
        assert_eq!(args.highlight, Some(2));
        assert_eq!(
            args.action.selection(),
            Some(DownloadSelection::These(vec![3]))
        );

        // No account at all is the viewer's own tray.
        let cli = Cli::try_parse_from(["snob", "highlights"]).expect("own tray");
        let Command::Highlights(args) = cli.command else {
            panic!("highlights");
        };
        assert_eq!(args.target, None);

        // The listing starts at 1, and the parser is where zero stops.
        assert!(Cli::try_parse_from(["snob", "highlights", "someone", "0"]).is_err());

        // The same conflicts as stories: one action per run.
        assert!(Cli::try_parse_from(["snob", "highlights", "x", "2", "-d", "1", "-i"]).is_err());
        assert!(
            Cli::try_parse_from(["snob", "highlights", "x", "--format", "json", "-d", "1"])
                .is_err()
        );
    }

    /// `--tls-extra-root` only means something alongside `--strict-roots`.
    ///
    /// On the platform store there is nothing to add to: whatever an
    /// administrator installed is already trusted, so a lone `--tls-extra-root`
    /// would be a flag that reads a file and changes nothing. Enforced by clap
    /// rather than described, the same way `--ig-base-url` is paired with
    /// `--sandbox-root`.
    #[test]
    fn an_extra_root_needs_the_narrowing_it_widens() {
        let alone = Cli::try_parse_from(["snob", "--tls-extra-root", "ca.pem", "whoami"]);
        assert!(alone.is_err(), "it was accepted on its own");

        let paired = Cli::try_parse_from([
            "snob",
            "--strict-roots",
            "--tls-extra-root",
            "ca.pem",
            "whoami",
        ])
        .expect("together they are the way out of the narrowing");
        assert!(paired.strict_roots);
        assert_eq!(paired.tls_extra_root.len(), 1);

        // And narrowing on its own is the ordinary case.
        let narrow = Cli::try_parse_from(["snob", "--strict-roots", "whoami"]).unwrap();
        assert!(narrow.strict_roots);
        assert!(narrow.tls_extra_root.is_empty());

        // Off unless asked, which is the default the audit settled on.
        let plain = Cli::try_parse_from(["snob", "whoami"]).unwrap();
        assert!(!plain.strict_roots);
    }

    /// A date is read as it always was: one or two digits of month and day,
    /// nothing after it, and only a day the calendar has.
    #[test]
    fn a_since_date_is_read_with_or_without_its_zeros() {
        let day = jiff::civil::date(2026, 1, 5);
        assert_eq!(since("2026-01-05"), Ok(Since::Day(day)));
        assert_eq!(since("2026-1-5"), Ok(Since::Day(day)));
        for wrong in ["2026-01-05x", "2026-13-01", "2026-02-30", "02026-01-05"] {
            assert!(since(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn changes_takes_a_date_or_a_duration_and_not_both_ways_of_choosing() {
        let Command::Changes(by_day) =
            Cli::try_parse_from(["snob", "changes", "--since", "2026-11-01"])
                .unwrap()
                .command
        else {
            panic!("not changes");
        };
        assert!(matches!(by_day.since, Some(Since::Day(_))));
        let Command::Changes(ago) = Cli::try_parse_from(["snob", "changes", "--since", "7d"])
            .unwrap()
            .command
        else {
            panic!("not changes");
        };
        assert_eq!(
            ago.since
                .map(|since| since.at(snob_core::Epoch::new(700_000))),
            Some(snob_core::Epoch::new(700_000 - 7 * 86_400))
        );
        assert!(Cli::try_parse_from(["snob", "changes", "--since", "soon"]).is_err());
        assert!(
            Cli::try_parse_from(["snob", "changes", "--since", "7d", "--from", "3"]).is_err(),
            "a moment and an id are two answers to one question"
        );
    }

    #[test]
    fn a_schedule_flag_the_monitor_could_never_run_on_is_a_command_line_error() {
        for line in [
            ["snob", "watch", "--every", "1m"],
            ["snob", "watch", "--at", "25:00"],
            ["snob", "watch", "--on", "someday"],
            ["snob", "watch", "--cron", "* * *"],
        ] {
            let refused = Cli::try_parse_from(line).expect_err("refused at the parser");
            assert_eq!(refused.exit_code(), 2, "{line:?}");
        }
        assert!(Cli::try_parse_from(["snob", "watch", "--every", "6h", "--at", "09:00"]).is_ok());
        assert!(Cli::try_parse_from(["snob", "watch", "--on", "mon,thu", "--at", "9:00"]).is_ok());
        for line in [
            ["snob", "watch", "--days", "32"],
            ["snob", "watch", "--days", "fifth mon"],
            ["snob", "watch", "--months", "smarch"],
        ] {
            let refused = Cli::try_parse_from(line).expect_err("refused at the parser");
            assert_eq!(refused.exit_code(), 2, "{line:?}");
        }
    }

    #[test]
    fn days_conflict_with_on_and_cron_on_the_command_line() {
        for line in [
            ["snob", "watch", "--days", "1", "--on", "mon"],
            ["snob", "watch", "--days", "1", "--cron", "0 9 * * *"],
            ["snob", "watch", "--months", "jan", "--cron", "0 9 * * *"],
        ] {
            let refused = Cli::try_parse_from(line).expect_err("refused at the parser");
            assert_eq!(refused.exit_code(), 2, "{line:?}");
        }
        let parsed = Cli::try_parse_from([
            "snob",
            "watch",
            "--days",
            "1,first mon",
            "--months",
            "jan,jul",
            "--at",
            "09:00",
        ])
        .expect("days, months and times together");
        let Command::Watch(watch) = parsed.command else {
            panic!("not a watch");
        };
        assert_eq!(watch.run.days, ["1", "first mon"]);
        assert_eq!(watch.run.months, ["jan", "jul"]);
    }
}
