//! The `snob` binary: the command line parsed, the run wired (paths, the
//! keyring, the updater, Ctrl+C), the engine opened on it (`Engine::open`),
//! and the command dispatched as the account it resolves to.

use anyhow::Context;
use clap::Parser;
use snob_cli::cli::{Cli, Command};
use snob_cli::commands;
use snob_cli::commands::sets::SetOp;
use snob_core::model::ListKind;
use snob_core::outcome::Outcome;
use snob_engine::local::paths::{AccountPaths, AppPaths};
use snob_engine::local::secrets::SecretStore;
use snob_engine::session::account::Registry;
use snob_engine::session::account::Unresolved;
use snob_engine::{Engine, EngineConfig, Helper, Layout, Opened, Transport};

/// Two workers, always two, whatever the machine has.
///
/// Too few because on a one-vCPU server or container the default is **one**,
/// and that is the case that breaks something.
#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> std::process::ExitCode {
    use clap::{CommandFactory, FromArgMatches};
    let began = std::time::Instant::now();
    // First, so even `snob` typed with no command (`no_command`) has it.
    snob_cli::front::install();
    let matches = match Cli::command().try_get_matches() {
        Ok(matches) => matches,
        Err(e) if e.kind() == clap::error::ErrorKind::MissingSubcommand => {
            return no_command(began);
        }
        Err(e) => e.exit(),
    };
    let cli = Cli::from_arg_matches(&matches)
        .map_err(|e| e.format(&mut Cli::command()))
        .unwrap_or_else(|e| e.exit());
    // What was typed, for the recorder: the command and the flags, never a
    // value.
    let used = snob_cli::telemetry::Used::of(&matches);
    drop(matches);
    if let Err(refused) = cli.validate() {
        refused.exit();
    }
    init_tracing(cli.verbose, matches!(cli.command, Command::BrowserOwner));
    restore_terminal_on_panic();

    let wording = wording_for(&cli);
    let process = snob_cli::telemetry::process(&cli);
    // Awaited in place, the future of `run` would be part of this function's
    // own, which a debug build copies from frame to frame on its way into
    // the runtime (`boxed`, below, has the numbers).
    let code = match boxed(|| {
        snob_engine::foundations::host::with_notices(
            snob_cli::front::notices(),
            boxed(|| run(cli, wording, process.clone())),
        )
    })
    .await
    {
        Ok(code) => {
            snob_cli::telemetry::finish(used, code, began.elapsed());
            code
        }
        Err(e) => {
            snob_cli::report::print_error(&e, wording);
            let code = snob_engine::foundations::exit::exit_code_for(&e);
            snob_engine::telemetry::failed(&e);
            snob_cli::telemetry::finish(used, code, began.elapsed());
            snob_cli::telemetry::after_failure(&e, &process, wording);
            code
        }
    };
    std::process::ExitCode::from(snob_engine::foundations::exit::code(code))
}

/// `snob mcp key` and `snob mcp grants`, which the engine answers like
/// `config` and `settings`.
#[cfg(feature = "mcp")]
fn is_mcp_key(command: &Option<snob_cli::cli::McpCommand>) -> bool {
    #[cfg(feature = "mcp-http")]
    return matches!(
        command,
        Some(snob_cli::cli::McpCommand::Key(_) | snob_cli::cli::McpCommand::Grants(_))
    );
    #[cfg(not(feature = "mcp-http"))]
    {
        let _ = command;
        false
    }
}

/// Makes a future in a frame of its own and hands it back on the heap.
///
/// **Every future `main`, `run` and `dispatch` await is made through this,
/// and a new command's must be** (docs/engine.md, "Rust"): a debug
/// build gives every arm's future a place in `dispatch`'s frame at once, on a
/// main thread Windows gives 1 MiB. Measured on `snob status --jobs --json`
/// with a job running, a debug build with `testing` on Windows, November
/// 2026: 402 KiB down with only `run`'s future boxed, 60 KiB with every one;
/// to spare, 96 to 112 KiB with nothing boxed, 480 to 512 now.
///
/// **A closure and not the future**: an argument is made in the caller's
/// frame before the call, so `boxed(run(cli))` would leave its place where it
/// was. `#[inline(never)]` says the same to a build that does optimize.
#[inline(never)]
fn boxed<F: Future>(make: impl FnOnce() -> F) -> std::pin::Pin<Box<F>> {
    Box::pin(make())
}

/// The list command and its arguments, when it was given `--background`.
fn in_the_background(command: &Command) -> Option<(&'static str, &snob_cli::cli::ListArgs)> {
    let (name, args) = match command {
        Command::Followers(args) => ("followers", args),
        Command::Following(args) => ("following", args),
        Command::Unfollowers(args) => ("unfollowers", args),
        Command::Fans(args) => ("fans", args),
        Command::Friends(args) => ("friends", args),
        _ => return None,
    };
    args.background.then_some((name, args))
}

/// `snob` typed with no command.
fn no_command(began: std::time::Instant) -> std::process::ExitCode {
    use clap::CommandFactory;
    use std::io::IsTerminal;
    if !std::io::stdout().is_terminal() {
        Cli::command()
            .error(
                clap::error::ErrorKind::MissingSubcommand,
                "snob needs a command; \"snob --help\" lists them",
            )
            .exit();
    }
    let line = std::env::args_os().chain(std::iter::once("status".into()));
    let cli = Cli::try_parse_from(line).unwrap_or_else(|e| e.exit());
    let env = std::env::var("SNOB_ACCOUNT").ok();
    // The roots are checked as every command checks them, though nothing here
    // is sent.
    let shown = trust_from(&cli)
        .and_then(|_| wiring(&cli))
        .and_then(|(paths, _, _)| {
            snob_engine::telemetry::begin(&paths, snob_cli::telemetry::process(&cli));
            commands::start::run(&paths, cli.account.as_deref(), env.as_deref())
        });
    let code = shown.unwrap_or_else(|e| {
        snob_cli::report::print_error(&e, snob_cli::report::Wording::Prose);
        snob_engine::foundations::exit::exit_code_for(&e)
    });
    snob_cli::telemetry::finish(snob_cli::telemetry::Used::nothing(), code, began.elapsed());
    std::process::ExitCode::from(snob_engine::foundations::exit::code(code))
}

/// Whether a failure is told in JSON: when the answer was going to be.
fn wording_for(cli: &Cli) -> snob_cli::report::Wording {
    use snob_cli::cli::{
        AccountCommand, FlagsCommand, Format, JobsCommand, TelemetryCommand, WatchCommand,
    };
    use snob_cli::output::effective_format;
    use snob_cli::report::Wording;

    let document = |format: Option<Format>, to: Option<&std::path::Path>| {
        matches!(effective_format(format, to), Format::Json | Format::Ndjson)
    };
    let json = match &cli.command {
        Command::Followers(args)
        | Command::Following(args)
        | Command::Unfollowers(args)
        | Command::Fans(args)
        | Command::Friends(args) => document(args.output.format, args.output.path.as_deref()),
        Command::Scan(args) => document(args.output.format, args.output.path.as_deref()),
        Command::Snapshots(args) => document(args.output.format, args.output.path.as_deref()),
        Command::Scans(args) => document(args.output.format, args.output.path.as_deref()),
        Command::Changes(args) => document(args.output.format, args.output.path.as_deref()),
        // `-o` is where the listing goes only when listing; with `-d` it is
        // where the download goes, and names no format.
        Command::Stories(args) => {
            args.tell.json || document(args.list.format.map(Format::from), args.action.listing_to())
        }
        Command::Highlights(args) => {
            args.tell.json || document(args.list.format.map(Format::from), args.action.listing_to())
        }
        Command::Posts(args) => {
            document(args.list.format.map(Format::from), args.action.listing_to())
        }
        Command::Post(args) => {
            args.tell.json || document(args.list.format.map(Format::from), args.action.listing_to())
        }
        Command::Likers(args) => document(args.output.format, args.output.path.as_deref()),
        Command::Profile(args) => matches!(
            effective_format(args.format.map(Format::from), args.output.as_deref()),
            Format::Json
        ),
        Command::Whoami(args) => args.output.json,
        Command::Tray(args) => args.output.json,
        Command::HomeFeed(args) => args.output.json,
        Command::Status(args) => args.output.json,
        Command::Account(AccountCommand::List(args)) => args.output.json,
        Command::Account(AccountCommand::Use(_)) | Command::Purge(_) => cli.stop_when_stdin_closes,
        Command::Follow(args) | Command::Unfollow(args) => args.output.json,
        Command::Like(args) | Command::Unlike(args) => args.output.json,
        // It takes no format flag and answers in JSON down a pipe, the way
        // `commands::import::run` decides it.
        Command::Import(_) => document(None, None),
        Command::Watch(args) => match &args.command {
            None => args.run.output.json,
            Some(WatchCommand::Once(once)) => once.output.json,
            Some(WatchCommand::Check(check)) => check.output.json,
            Some(WatchCommand::Status(status)) => status.output.json,
            Some(WatchCommand::Deliver(deliver)) => deliver.output.json,
            Some(WatchCommand::Unit(_)) => false,
            Some(WatchCommand::Diff(diff)) => diff.output.json,
            Some(WatchCommand::Setup(_)) => false,
            Some(WatchCommand::Automations(listed)) => listed.output.json,
            Some(WatchCommand::Start(start)) => start.output.json,
            Some(WatchCommand::Library(library)) => library.output.json,
        },
        Command::Login(_) | Command::BrowserOwner => false,
        Command::Pfp(args) => args.json,
        Command::Fetch(args) => args.json,
        // Read by a program only as `snob mcp` runs it (`--all` with
        // `--stop-when-stdin-closes`), which tells its refusal apart by the
        // reason.
        Command::Logout(args) => args.all && cli.stop_when_stdin_closes,
        Command::Update(args) => args.json,
        Command::Telemetry(args) => match &args.command {
            None => args.output.json,
            Some(
                TelemetryCommand::Status(output)
                | TelemetryCommand::On(output)
                | TelemetryCommand::Off(output)
                | TelemetryCommand::Forget(output),
            ) => output.json,
            Some(TelemetryCommand::Show(show)) => show.output.json,
            Some(TelemetryCommand::Export(export)) => export.json.json,
        },
        Command::App(args) => args.output.json,
        Command::Flags(args) => match &args.command {
            None => args.output.json,
            Some(FlagsCommand::On(named) | FlagsCommand::Off(named)) => named.output.json,
            Some(FlagsCommand::Reset(reset)) => reset.output.json,
        },
        // Detached, with nobody reading: their errors go to the log.
        Command::Updater(_) => false,
        // A job's own processes answer in JSON, as the server reading them
        // does (`jobs::start`); the supervisor's errors go to its log.
        Command::Job(snob_cli::cli::JobCommand::Run(_)) => false,
        Command::Job(_) => true,
        Command::Jobs(args) => match &args.command {
            None => args.list.output.json,
            Some(JobsCommand::List(list)) => list.output.json,
            Some(JobsCommand::Show(show)) => show.output.json,
            Some(JobsCommand::Cancel(cancel)) => cancel.output.json,
        },
        // The protocol is on standard output; its failures are JSON-RPC.
        #[cfg(feature = "mcp")]
        Command::Mcp(args) => match &args.command {
            Some(snob_cli::cli::McpCommand::Settings(settings)) => settings.json,
            #[cfg(feature = "mcp-http")]
            Some(snob_cli::cli::McpCommand::Grants(grants)) => grants.json,
            _ => false,
        },
    };
    if json { Wording::Json } else { Wording::Prose }
}

/// Whether a file really holds PEM certificates.
///
/// **Emptiness is the case that matters**, and it is why this is not a bare
/// `is_err()`.
fn holds_a_certificate(pem: &[u8]) -> anyhow::Result<()> {
    snob_engine::foundations::tls::holds_pem_certificates(pem)
}

fn trust_from(cli: &Cli) -> anyhow::Result<snob_engine::foundations::tls::Trust> {
    if !cli.strict_roots {
        return Ok(snob_engine::foundations::tls::Trust::Platform);
    }
    if !snob_engine::foundations::tls::CAN_NARROW {
        anyhow::bail!(
            "--strict-roots does nothing on this build, so it is refused rather than \
             ignored.\n\
             This is the Windows on ARM64 binary, which uses the operating system's TLS \
             stack; that stack has no way to be told \"these roots and no others\"."
        );
    }

    let mut extra = Vec::new();
    for path in &cli.tls_extra_root {
        // Read and checked here rather than at the first request, so a typo in
        // a path is an error before anything has been walked -- and so the
        // failure names the file rather than arriving as a handshake error
        // hours later.
        let pem =
            std::fs::read(path).with_context(|| format!("could not read {}", path.display()))?;
        holds_a_certificate(&pem)
            .with_context(|| format!("{} is not usable as an extra root", path.display()))?;
        extra.push(pem);
    }
    Ok(snob_engine::foundations::tls::Trust::Narrow { extra })
}

/// Where this run keeps its files, whether the keyring is off, and — for a
/// sandbox — the keyring namespace it is confined to.
///
/// **Forcing the backend is not enough on its own.**
fn wiring(cli: &Cli) -> anyhow::Result<(AppPaths, bool, Option<String>)> {
    #[cfg(feature = "testing")]
    if let Some(root) = &cli.sandbox_root {
        let sandbox = snob_engine::sandbox::Sandbox::under(
            root,
            cli.ig_base_url.clone(),
            cli.through_the_browser,
        )?;
        return Ok((sandbox.paths, true, Some(sandbox.service)));
    }
    Ok((AppPaths::discover()?, cli.no_keyring, None))
}

async fn run(
    cli: Cli,
    wording: snob_cli::report::Wording,
    process: snob_core::telemetry::Process,
) -> anyhow::Result<Outcome> {
    // First, so a typo in a root's path is an error before anything is done.
    let trust = trust_from(&cli)?;
    let (paths, no_keyring, keyring_namespace) = wiring(&cli)?;
    snob_engine::telemetry::begin(&paths, process.clone());
    snob_cli::telemetry::at_start(&paths, &process, wording);
    if let Some(role) = unwatched(&cli.command) {
        snob_engine::platform::log::keep_crashes(
            &snob_engine::platform::log::dir(&paths),
            about(role),
        );
    }
    snob_cli::front::set_open_config(snob_engine::session::app::OpenConfig {
        max_wait: cli.max_wait,
        spend_alone: cli.spend_alone,
    });
    let sandboxed = keyring_namespace.is_some();

    // The updater: its own processes, `snob update`, and every other command
    // taking part (`update::at_start`), first, since applying a version may run
    // this command again from the new binary.
    match &cli.command {
        Command::Updater(snob_cli::cli::UpdaterCommand::Fetch) => {
            boxed(|| snob_engine::platform::update::fetch(&paths)).await?;
            return Ok(Outcome::Ok);
        }
        Command::Updater(snob_cli::cli::UpdaterCommand::Apply(apply)) => {
            snob_engine::platform::update::apply_detached(&paths, &apply.exe)?;
            return Ok(Outcome::Ok);
        }
        _ => {}
    }
    if let Command::Update(args) = cli.command {
        return boxed(|| commands::update::run(args, &paths, sandboxed)).await;
    }
    let role = match &cli.command {
        Command::BrowserOwner | Command::Updater(_) | Command::Update(_) => None,
        #[cfg(feature = "mcp")]
        Command::Mcp(_) => None,
        Command::Job(snob_cli::cli::JobCommand::Run(_)) => {
            Some(snob_engine::platform::update::Role::Counted)
        }
        Command::Job(_) => None,
        _ => Some(snob_engine::platform::update::Role::Command),
    };
    let _updating = match role {
        Some(role) => Some(snob_engine::platform::update::at_start(
            &paths,
            sandboxed,
            role,
            &detached_globals(&cli)?,
        )),
        None => None,
    };
    if cli.stop_when_stdin_closes {
        snob_engine::session::app::stop_when_stdin_closes();
    }
    // The owner of the browsers and a job's supervisor are started to
    // outlive the command that started them (`detach`); everything else stops
    // with a program that drove it and went (`parent`).
    snob_engine::session::app::stop_when_parent_exits(matches!(
        cli.command,
        Command::BrowserOwner
            | Command::Job(snob_cli::cli::JobCommand::Run(_))
            | Command::Updater(_)
    ));
    if cli.progress_json {
        snob_cli::progress::progress_json();
    }
    // Before the layout, the owner and the session: the server spends nothing
    // and stores nothing itself. A client's configuration and the settings
    // are the engine's, answered below once it is open.
    #[cfg(feature = "mcp")]
    if let Command::Mcp(args) = &cli.command
        && !matches!(
            args.command,
            Some(snob_cli::cli::McpCommand::Config(_) | snob_cli::cli::McpCommand::Settings(_))
        )
        && !is_mcp_key(&args.command)
    {
        let store = SecretStore::new(paths.clone(), no_keyring);
        let store = match &keyring_namespace {
            Some(service) => store.with_service(service),
            None => store,
        };
        return boxed(|| serve_mcp(&cli, args, paths, store, trust)).await;
    }
    if let Command::BrowserOwner = cli.command {
        let linger = if keyring_namespace.is_some() {
            snob_engine::browser::owner::Linger::for_a_sandbox()
        } else {
            snob_engine::browser::owner::Linger::for_people()
        };
        boxed(|| snob_engine::browser::owner::serve(&paths, linger)).await?;
        return Ok(Outcome::Ok);
    }
    let store = SecretStore::new(paths.clone(), no_keyring);
    let store = match &keyring_namespace {
        Some(service) => store.with_service(service),
        None => store,
    };

    // The jobs send nothing themselves and use no browser: a walk a job runs
    // is a process of its own, which comes through here again.
    let jobs = matches!(cli.command, Command::Job(_) | Command::Jobs(_));
    // A client's configuration and the server's settings send nothing and
    // read no account.
    #[cfg(feature = "mcp")]
    let mcp_settings = matches!(cli.command, Command::Mcp(_));
    #[cfg(not(feature = "mcp"))]
    let mcp_settings = false;
    // Neither does what snob recorded of itself, its flags, nor the app's
    // settings.
    let telemetry = matches!(
        cli.command,
        Command::Telemetry(_) | Command::Flags(_) | Command::App(_)
    );
    // Its own lines carry the command line's flags; the owner of the browsers
    // is given where its files are.
    let helper = Helper::this_binary(Vec::new(), detached_globals(&cli)?)?;
    // The command line owns Ctrl+C, after the watches above that it also
    // hears: every call's cancel is a child of this stop.
    let stop = snob_engine::platform::system::interrupt::install();
    let Opened { engine, settled } = boxed(|| {
        Engine::open(EngineConfig {
            paths,
            secrets: store,
            trust,
            helper: Some(helper),
            transport: if jobs || mcp_settings || telemetry {
                Transport::Nothing
            } else {
                Transport::from_env()
            },
            // `purge` removes the old layout with the rest, an import reads
            // its own file, and a fetch reads no account's files.
            layout: if mcp_settings
                || telemetry
                || matches!(
                    cli.command,
                    Command::Purge(_) | Command::Import(_) | Command::Fetch(_)
                ) {
                Layout::LeaveAsIs
            } else {
                Layout::Settle
            },
            attended: somebody_waits(&cli),
            limits: snob_engine::session::app::OpenConfig {
                max_wait: cli.max_wait,
                spend_alone: cli.spend_alone,
            },
            writes_a_day: snob_engine::agents::mcp_acts::WRITES_A_DAY,
            notices: snob_cli::front::notices(),
            stop,
            process,
        })
    })
    .await?;
    if let Some(settled) = settled {
        say_settled(settled);
    }
    snob_cli::front::set_engine(engine.clone());
    let env = std::env::var("SNOB_ACCOUNT").ok();
    snob_cli::front::set_caller(
        snob_engine::api::Who::given(cli.account.as_deref().or(env.as_deref())),
        by(&cli.command),
    );
    let outcome = if jobs {
        boxed(|| snob_cli::jobs::dispatch::dispatch(&cli, engine.secrets(), engine.paths())).await
    } else {
        let store = engine.secrets().clone();
        boxed(|| dispatch(cli, store, engine.paths())).await
    };
    // Whatever the command came to: the browser kept the session current
    // while it ran, and the stored copy learns what it kept.
    boxed(|| engine.close()).await;
    outcome
}

/// What settling the single-account layout set aside, said once.
fn say_settled(settled: snob_engine::local::layout::Settled) {
    if let Some(parked) = settled.parked {
        snob_cli::ui::warn(&format!(
            "a database from before several accounts could be signed in was set aside \
             at {}, because its account already had one; nothing reads it now",
            parked.display()
        ));
    }
    if let Some(why) = settled.unreadable {
        snob_cli::ui::warn(&format!(
            "the session stored before several accounts could be signed in does not \
             read ({why}), so it was set aside and nobody is signed in; log in again \
             with \"snob login\". It may still be active on Instagram."
        ));
    }
}

/// Who is on the other side of this run: an agent when the run carries a yes
/// given through `snob mcp` (`--confirmed-via`), else a person.
fn by(command: &Command) -> snob_engine::api::By {
    let agent = match command {
        Command::Followers(args)
        | Command::Following(args)
        | Command::Unfollowers(args)
        | Command::Fans(args)
        | Command::Friends(args) => &args.agent,
        Command::Scan(args) => &args.agent,
        Command::Likers(args) => &args.agent,
        _ => return snob_engine::api::By::Person,
    };
    if agent.confirmed_via.is_some() {
        snob_engine::api::By::Agent
    } else {
        snob_engine::api::By::Person
    }
}

/// Whether somebody is waiting on this command, for the pace its browsers
/// run at (`EngineConfig::attended`): a command typed in a terminal, and not the
/// scheduled monitor, which runs for days and is waited on by nobody.
fn somebody_waits(cli: &Cli) -> bool {
    use std::io::IsTerminal;
    let monitor = matches!(&cli.command, Command::Watch(args) if args.command.is_none());
    !monitor && std::io::stderr().is_terminal()
}

/// Runs the command, as the account it resolves to when it acts as one.
async fn dispatch(cli: Cli, store: SecretStore, paths: &AppPaths) -> anyhow::Result<Outcome> {
    // Read here rather than by clap: `purge` is narrowed to one account only
    // by a flag somebody typed, never by the environment.
    let env = std::env::var("SNOB_ACCOUNT").ok();
    // Read only by a command that acts as an account: a damaged registry must
    // not stop `purge` from removing it.
    let resolved = || {
        let registry = Registry::load(paths)?;
        let found = snob_engine::session::account::resolve_if_any(
            cli.account.as_deref(),
            env.as_deref(),
            &registry,
        )?;
        if let Some(found) = &found {
            snob_cli::front::act_as(found.clone());
        }
        Ok::<_, anyhow::Error>(found.map(|found| paths.account(found.pk)))
    };
    // A command that has nothing to do without an account refuses as every
    // command does with no session.
    let required = || -> anyhow::Result<AccountPaths> {
        resolved()?.ok_or_else(snob_engine::foundations::sentences::no_session)
    };

    // Whether this run was told which account, rather than left to the
    // registry.
    let named =
        snob_engine::session::account::given(cli.account.as_deref(), env.as_deref()).is_some();

    // A list walk asked for in the background is a job's to run, and needs
    // the whole command line (`jobs::argv::globals`), which the match below
    // takes apart.
    if let Some((command, args)) = in_the_background(&cli.command) {
        let account = required()?;
        return boxed(|| commands::background::run(&cli, command, args, &store, &account)).await;
    }

    // So does a run of an automation started now (`jobs::argv::settings`). It
    // acts as the account resolved, when any, as `watch once` does.
    if let Command::Watch(snob_cli::cli::WatchArgs {
        command: Some(snob_cli::cli::WatchCommand::Start(args)),
        ..
    }) = &cli.command
    {
        let account = if named {
            resolved()?
        } else {
            resolved().ok().flatten()
        };
        return commands::watch::start(&cli, args, paths, account.as_ref()).await;
    }

    match cli.command {
        Command::Login(args) => {
            // An account being added is none of those signed in here, and
            // with none active there is none to log in again as.
            let renewing = if args.add {
                None
            } else {
                let registry = Registry::load(paths)?;
                match snob_engine::session::account::resolve(
                    cli.account.as_deref(),
                    env.as_deref(),
                    &registry,
                ) {
                    Ok(found) => {
                        snob_cli::front::act_as(found.clone());
                        Some(found)
                    }
                    Err(Unresolved::NoAccount | Unresolved::NoneChosen) => None,
                    Err(refused) => return Err(refused.into_error()),
                }
            };
            boxed(|| commands::login::run(args, store, paths, renewing, named)).await
        }
        Command::Whoami(args) => {
            // As every command: a name nobody signed in as is refused here.
            resolved()?;
            boxed(|| commands::whoami::run(args)).await
        }
        Command::Status(args) => {
            // As every command: a name nobody signed in as is refused here.
            resolved()?;
            boxed(|| commands::status::run(args)).await
        }
        // Which accounts leave is the use case's: a name signs out the
        // account it names or nobody, whatever the registry holds.
        Command::Logout(args) => boxed(|| commands::logout::run(args)).await,
        Command::Purge(args) => boxed(|| commands::purge::run(args, cli.account.as_deref())).await,
        Command::Account(command) => boxed(|| commands::account::run(command)).await,
        Command::Followers(args) => {
            let account = required()?;
            boxed(|| commands::lists::run(args, store, &account, ListKind::Followers)).await
        }
        Command::Following(args) => {
            let account = required()?;
            boxed(|| commands::lists::run(args, store, &account, ListKind::Following)).await
        }
        Command::Profile(args) => {
            let account = required()?;
            boxed(|| commands::profile::run(args, store, &account)).await
        }
        Command::Scan(args) => {
            let account = required()?;
            boxed(|| commands::scan::run(args, store, &account)).await
        }
        Command::Snapshots(args) => {
            required()?;
            boxed(|| commands::snapshots::run(args)).await
        }
        Command::Scans(args) => {
            required()?;
            boxed(|| commands::scans::run(args)).await
        }
        Command::Changes(args) => {
            required()?;
            boxed(|| commands::changes::run(args)).await
        }
        Command::Unfollowers(args) => {
            let account = required()?;
            boxed(|| commands::sets::run(args, store, &account, SetOp::Unfollowers)).await
        }
        Command::Fans(args) => {
            let account = required()?;
            boxed(|| commands::sets::run(args, store, &account, SetOp::Fans)).await
        }
        Command::Friends(args) => {
            let account = required()?;
            boxed(|| commands::sets::run(args, store, &account, SetOp::Friends)).await
        }
        Command::Pfp(args) => {
            let account = required()?;
            boxed(|| commands::pfp::run(args, store, &account)).await
        }
        Command::Stories(args) => {
            let account = required()?;
            boxed(|| commands::stories::run(args, store, &account)).await
        }
        Command::Highlights(args) => {
            let account = required()?;
            boxed(|| commands::highlights::run(args, store, &account)).await
        }
        Command::Posts(args) => {
            let account = required()?;
            boxed(|| commands::posts::run(args, store, &account)).await
        }
        Command::Post(args) => {
            let account = required()?;
            boxed(|| commands::post::run(args, store, &account)).await
        }
        Command::Likers(args) => {
            let account = required()?;
            boxed(|| commands::likers::run(args, &account)).await
        }
        Command::Tray(args) => {
            required()?;
            boxed(|| commands::home::tray(args)).await
        }
        Command::HomeFeed(args) => {
            required()?;
            boxed(|| commands::home::feed(args)).await
        }
        Command::Follow(args) => {
            required()?;
            boxed(|| commands::follow::run(args, commands::follow::Verb::Follow)).await
        }
        Command::Unfollow(args) => {
            required()?;
            boxed(|| commands::follow::run(args, commands::follow::Verb::Unfollow)).await
        }
        Command::Like(args) => {
            required()?;
            boxed(|| commands::like::run(args, commands::like::Verb::Like)).await
        }
        Command::Unlike(args) => {
            required()?;
            boxed(|| commands::like::run(args, commands::like::Verb::Unlike)).await
        }
        Command::Watch(args) => {
            use snob_cli::cli::WatchCommand;
            // `status`, `deliver`, `unit`, `automations` and `library` act as
            // no account:
            // they read every account's database, or none.
            let needs_none = matches!(
                args.command,
                Some(
                    WatchCommand::Status(_)
                        | WatchCommand::Deliver(_)
                        | WatchCommand::Unit(_)
                        | WatchCommand::Automations(_)
                        | WatchCommand::Library(_)
                )
            );
            let account = if needs_none && !named {
                resolved().ok().flatten()
            } else {
                resolved()?
            };
            boxed(|| commands::watch::run(args, store, paths, account)).await
        }
        Command::Import(command) => boxed(|| commands::import::run(command)).await,
        Command::Fetch(args) => boxed(|| commands::fetch::run(args)).await,
        Command::Telemetry(args) => boxed(|| commands::telemetry::run(args)).await,
        Command::Flags(args) => boxed(|| commands::flags::run(args)).await,
        Command::App(args) => boxed(|| commands::app::run(args)).await,
        // Answered at the top, and in `run`.
        Command::BrowserOwner
        | Command::Job(_)
        | Command::Jobs(_)
        | Command::Update(_)
        | Command::Updater(_) => Ok(Outcome::Ok),
        // The server is answered above, its key and settings here.
        #[cfg(feature = "mcp")]
        Command::Mcp(ref args) => {
            let globals = mcp_globals(&cli, cli.max_wait)?;
            boxed(|| snob_cli::commands::mcp::run(args, globals, cli.max_wait)).await
        }
    }
}

/// The global flags a process started detached is given ahead of its hidden
/// command, the owner's and the updater's alike: where its files are, so it
/// lands on the same ones (a sandbox root made absolute, since it does not
/// run from here, `detach`), and `--verbose`.
fn detached_globals(cli: &Cli) -> anyhow::Result<Vec<std::ffi::OsString>> {
    let mut args: Vec<std::ffi::OsString> = Vec::new();
    #[cfg(feature = "testing")]
    if let Some(root) = &cli.sandbox_root {
        args.push("--sandbox-root".into());
        args.push(std::path::absolute(root)?.into());
    }
    if cli.verbose {
        args.push("--verbose".into());
    }
    Ok(args)
}

/// `snob mcp`: serves on standard input and output, or with `--listen` over
/// HTTP, on the engine this command line would open (`EngineConfig`), with
/// the settings kept here and the flags given added to them
/// (`mcp_server::resolve`).
#[cfg(feature = "mcp")]
async fn serve_mcp(
    cli: &Cli,
    args: &snob_cli::cli::McpArgs,
    paths: AppPaths,
    store: SecretStore,
    trust: snob_engine::foundations::tls::Trust,
) -> anyhow::Result<Outcome> {
    use snob_engine::agents::mcp_server;
    // The account the server is held to, by a flag or by the environment its
    // children inherit; a server for any account is held to none, so the two
    // are refused together.
    let env = std::env::var("SNOB_ACCOUNT").ok();
    let pinned = snob_engine::session::account::given(cli.account.as_deref(), env.as_deref());
    if args.any_account && pinned.is_some() {
        return Err(snob_engine::foundations::exit::ExitError::new(
            Outcome::Error,
            "--any-account lets a call say which account it acts as, and \
             SNOB_ACCOUNT holds this server to one",
        )
        .with_hint("unset SNOB_ACCOUNT for this server, or leave --any-account out")
        .into());
    }
    let kept = mcp_server::stored(&paths)?;
    let resolved = mcp_server::resolve(
        &kept,
        &mcp_server::Given {
            allow_writes: args.allow_writes,
            allow_follows: args.allow_follows,
            allow_likes: args.allow_likes,
            confirm_in_chat: args.confirm_in_chat.map(Into::into),
            max_writes_per_day: args.max_writes_per_day,
            any_account: args.any_account,
            downloads_dir: args.downloads_dir.clone(),
            no_ui: args.no_ui,
        },
        pinned.is_some(),
    );
    let settings = snob_mcp::Settings {
        writes: resolved.writes,
        any_account: resolved.any_account,
        naming: mcp_server::naming(
            resolved.any_account,
            pinned.is_some(),
            mcp_server::exposed_count(&paths, &kept),
        ),
        pinned: pinned.and_then(snob_mcp::tools::acting_name),
        downloads: resolved
            .downloads_dir
            .or_else(|| mcp_server::system_downloads(&paths)),
        in_chat: resolved.confirm_in_chat.map(Into::into),
        writes_a_day: resolved.max_writes_per_day,
        max_wait: cli.max_wait,
        card: resolved.card,
    };
    // `--max-wait` is the server's to hand each child, which waits as long as
    // what it runs allows (`mcp::Waits`).
    let program = snob_engine::platform::system::exe::program()?;
    let launch = snob_mcp::child::Launch::new(program.clone(), mcp_globals(cli, None)?);
    // What this command line would open the engine with: the server sets
    // its limits, its notices and its stop when it opens it, at its first
    // call.
    let config = EngineConfig {
        trust,
        helper: Some(Helper {
            program,
            globals: snob_cli::jobs::argv::settings(cli)?,
            owner_globals: detached_globals(cli)?,
        }),
        transport: Transport::from_env(),
        ..EngineConfig::new(paths.clone(), store)
    };
    #[cfg(feature = "mcp-http")]
    if let Some(given) = args.listen {
        let at = match given {
            Some(at) => at,
            None => match kept.listen.as_deref() {
                Some(kept) => snob_mcp::http::listen_at(kept).map_err(anyhow::Error::msg)?,
                None => {
                    return Err(snob_engine::foundations::exit::ExitError::new(
                        Outcome::Error,
                        "--listen was given no address, and none is kept",
                    )
                    .with_hint(
                        "give one, such as --listen 127.0.0.1:8750, or keep one with \
                         \"snob mcp settings --listen <ADDRESS>\"",
                    )
                    .into());
                }
            },
        };
        let public = match (&args.public_url, &kept.public_url) {
            (Some(given), _) => Some(given.clone()),
            (None, Some(kept)) if given.is_none() => {
                Some(snob_mcp::http::public_url(kept).map_err(anyhow::Error::msg)?)
            }
            _ => None,
        };
        let listen = snob_mcp::http::Listen {
            at,
            public,
            data_dir: paths.data_dir().to_path_buf(),
            oauth: args.oauth,
        };
        return snob_mcp::http::serve(config, launch, settings, listen).await;
    }
    snob_mcp::serve(config, launch, settings).await
}

/// What every command `snob mcp` runs for a tool call is started with, ahead of
/// its own arguments: the global flags the server was given, so the child lands
/// on the same files, account and trust, and `--max-wait` when `max_wait` is
/// given.
#[cfg(feature = "mcp")]
fn mcp_globals(
    cli: &Cli,
    max_wait: Option<std::time::Duration>,
) -> anyhow::Result<Vec<std::ffi::OsString>> {
    let mut args: Vec<std::ffi::OsString> = Vec::new();
    if let Some(account) = &cli.account {
        args.push("--account".into());
        args.push(account.into());
    }
    args.extend(snob_cli::jobs::argv::settings(cli)?);
    // Whole seconds, which is all `--max-wait` can be written in. **Zero
    // stays zero**: it means "never wait for the budget", and a floor of one
    // second here would hand every child a wait the person did not allow.
    if let Some(max_wait) = max_wait {
        args.push("--max-wait".into());
        args.push(format!("{}s", max_wait.as_secs()).into());
    }
    Ok(args)
}

/// What a process nobody watches is, for a crash report to say, or `None`
/// for a command a person typed, whose panic is on the terminal in front of
/// them: the server an agent's client started, and the processes the
/// commands, the app and a timer start. Their crash reports stay in the log's
/// directory (`log::keep_crashes`), sent nowhere.
fn unwatched(command: &Command) -> Option<&'static str> {
    match command {
        #[cfg(feature = "mcp")]
        Command::Mcp(args) if args.command.is_none() => Some("mcp"),
        Command::BrowserOwner => Some("browser owner"),
        Command::Updater(_) => Some("updater"),
        Command::Job(snob_cli::cli::JobCommand::Run(_)) => Some("job"),
        Command::Watch(args) => match &args.command {
            Some(snob_cli::cli::WatchCommand::Once(once))
                if once.automation.is_some() || once.when_due =>
            {
                Some("watch once")
            }
            _ => None,
        },
        _ => None,
    }
}

/// The program, its role, its version and the system, at the top of a crash
/// report.
fn about(role: &str) -> String {
    format!(
        "snob {} ({role}) on {} {}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    )
}

/// Gives the cursor back if the process dies with a menu on screen.
fn restore_terminal_on_panic() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        snob_cli::ui::restore_terminal();
        previous(info);
    }));
}

/// A command's lines are read as it runs; the owner's, in its log, later, so
/// they say when.
fn init_tracing(verbose: bool, owner: bool) {
    use tracing_subscriber::layer::SubscriberExt as _;
    use tracing_subscriber::util::SubscriberInitExt as _;

    let spec = std::env::var("SNOB_LOG").ok();
    let (filter, ignored) = snob_engine::platform::log::filter(verbose, spec.as_deref(), owner);
    if let Some(why) = ignored {
        eprintln!("warning: SNOB_LOG was ignored: {why}");
    }
    let lines = tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        // **The filter decides, and nothing before it.**
        .with_max_level(tracing::Level::TRACE);
    if owner || verbose {
        lines.finish().with(filter).init();
    } else {
        lines.without_time().finish().with(filter).init();
    }
}

#[cfg(all(test, feature = "mcp"))]
mod mcp_tests {
    use super::*;
    use clap::Parser;

    #[test]
    fn a_max_wait_of_zero_reaches_the_children_as_zero() {
        let cli = Cli::try_parse_from(["snob", "--max-wait", "0", "mcp"]).expect("it parses");
        // Printed by `snob mcp config` in front of `mcp`, as it was given.
        let globals = mcp_globals(&cli, cli.max_wait).expect("no path to resolve");
        let at = globals
            .iter()
            .position(|arg| arg == "--max-wait")
            .expect("the limit is passed on");
        assert_eq!(globals[at + 1], "0s");
        // And handed by the server to every child, a job's walk included.
        let waits = snob_mcp::Waits::given(cli.max_wait);
        assert_eq!(waits.call, std::time::Duration::ZERO);
        assert_eq!(waits.job, std::time::Duration::ZERO);

        // None given: none in the server's globals, and its own defaults.
        let cli = Cli::try_parse_from(["snob", "mcp"]).expect("it parses");
        let globals = mcp_globals(&cli, None).expect("no path to resolve");
        assert!(
            !globals.iter().any(|arg| arg == "--max-wait"),
            "{globals:?}"
        );
        let waits = snob_mcp::Waits::given(cli.max_wait);
        assert_eq!(waits.call, snob_mcp::MAX_WAIT);
        assert_eq!(waits.job, snob_mcp::JOB_MAX_WAIT);
    }

    /// The server an agent's client starts, the processes the commands, the
    /// app and a timer start, and nothing a person types, keep their crashes.
    #[test]
    fn only_a_process_nobody_watches_keeps_its_crashes() {
        let role =
            |args: &[&str]| unwatched(&Cli::try_parse_from(args).expect("it parses").command);
        assert_eq!(role(&["snob", "mcp"]), Some("mcp"));
        assert_eq!(
            role(&["snob", snob_engine::browser::owner::COMMAND]),
            Some("browser owner")
        );
        assert_eq!(
            role(&["snob", "watch", "once", "--automation", "a1"]),
            Some("watch once")
        );
        assert_eq!(
            role(&["snob", "watch", "once", "--when-due"]),
            Some("watch once")
        );
        assert_eq!(role(&["snob", "mcp", "config", "claude-code"]), None);
        assert_eq!(role(&["snob", "watch", "once"]), None);
        assert_eq!(role(&["snob", "followers"]), None);
        assert!(about("mcp").starts_with(&format!("snob {} (mcp) on ", env!("CARGO_PKG_VERSION"))));
    }
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use super::*;
    use clap::Parser;

    /// The one property the whole sandbox rests on.
    ///
    /// Not "it returns something": it returns something that is **not** the
    /// name the real entries are under. `SecretStore` reaches the keyring on
    /// every backend, so this string is the only thing standing between a
    /// sandbox `login` and the developer's own session.
    #[test]
    fn a_sandbox_never_shares_the_real_keyring_service() {
        let cli = Cli::try_parse_from(["snob", "--sandbox-root", "/tmp/one", "whoami"])
            .expect("the flag parses");
        let (_, prefer_file, namespace) = wiring(&cli).expect("a sandbox needs no discovery");

        assert!(prefer_file, "a sandbox stores its session in a file");
        let namespace = namespace.expect("a sandbox is given a keyring namespace of its own");
        assert_ne!(
            namespace, "snob-ig",
            "a sandbox on the real service deletes the real session"
        );
        assert!(namespace.starts_with("snob-ig-sandbox-"), "{namespace}");
    }

    /// Without the flag there is no namespace, so a real run is untouched by
    /// any of this.
    #[test]
    fn an_ordinary_run_is_left_on_the_real_service() {
        let cli = Cli::try_parse_from(["snob", "whoami"]).expect("it parses");
        let (_, _, namespace) = wiring(&cli).expect("discovery works on a test machine");
        assert_eq!(namespace, None);
    }
    /// A file that holds no certificate is refused, and that is the case a bare
    /// error check misses.
    ///
    /// `from_pem_bundle` looks for BEGIN/END blocks and answers `Ok` with an
    /// empty list when it finds none, so plain text, a DER file, or a path that
    /// happened to exist all passed. The narrowing would then hand
    /// `tls_certs_only` Mozilla's roots and none of the user's -- the one
    /// outcome the flag exists to prevent -- and it would fail at the handshake
    /// against Instagram, hours later, and nowhere else.
    ///
    /// Checked against a real certificate rather than only against rejections,
    /// because a predicate that refuses everything also passes the first half.
    #[test]
    fn an_extra_root_has_to_be_a_certificate() {
        assert!(
            holds_a_certificate(
                b"not a certificate
"
            )
            .is_err()
        );
        assert!(holds_a_certificate(b"").is_err());
        assert!(
            holds_a_certificate(
                b"-----BEGIN CERTIFICATE-----
not base64
-----END CERTIFICATE-----
"
            )
            .is_err(),
            "a block that is not a certificate is not one"
        );

        // One of Mozilla's own, so the accepting half is exercised too.
        assert!(
            snob_engine::foundations::tls::is_der_certificate(
                &webpki_root_certs::TLS_SERVER_ROOT_CERTS[0]
            ),
            "the bundled roots are certificates"
        );
    }
}
