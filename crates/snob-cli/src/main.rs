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

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> std::process::ExitCode {
    use clap::{CommandFactory, FromArgMatches};
    let began = std::time::Instant::now();
    snob_cli::front::install();
    let matches = match Cli::command().try_get_matches() {
        Ok(matches) => matches,
        Err(e) if e.kind() == clap::error::ErrorKind::MissingSubcommand => {
            return no_command(began);
        }
        Err(e) => usage_refused(e),
    };
    let cli = Cli::from_arg_matches(&matches)
        .map_err(|e| e.format(&mut Cli::command()))
        .unwrap_or_else(|e| usage_refused(e));
    let used = snob_cli::telemetry::Used::of(&matches);
    drop(matches);
    if let Err(refused) = cli.validate() {
        usage_refused(refused);
    }
    init_tracing(cli.verbose, matches!(cli.command, Command::BrowserOwner));
    restore_terminal_on_panic();

    let wording = wording_for(&cli);
    let process = snob_cli::telemetry::process(&cli);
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
            return std::process::ExitCode::from(snob_engine::foundations::exit::exit_number(&e));
        }
    };
    std::process::ExitCode::from(snob_engine::foundations::exit::code(code))
}

fn usage_refused(error: clap::Error) -> ! {
    if !error.use_stderr() || !snob_cli::report::asks_for_json(std::env::args_os()) {
        error.exit();
    }
    eprintln!(
        "{}",
        snob_cli::report::usage_json(&error.render().to_string())
    );
    std::process::exit(i32::from(snob_core::doc::error::USAGE));
}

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

#[inline(never)]
fn boxed<F: Future>(make: impl FnOnce() -> F) -> std::pin::Pin<Box<F>> {
    Box::pin(make())
}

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
        Command::Account(AccountCommand::Use(args)) => {
            args.output.json || cli.stop_when_stdin_closes
        }
        Command::Purge(args) => args.output.json || cli.stop_when_stdin_closes,
        Command::Follow(args) | Command::Unfollow(args) => args.output.json,
        Command::Like(args) | Command::Unlike(args) => args.output.json,
        Command::Watch(args) => match &args.command {
            None => args.run.output.json,
            Some(WatchCommand::Once(once)) => once.output.json,
            Some(WatchCommand::Check(check)) => check.output.json,
            Some(WatchCommand::Status(status)) => status.output.json,
            Some(WatchCommand::Deliver(deliver)) => deliver.output.json,
            Some(WatchCommand::Unit(unit)) => unit.output.json,
            Some(WatchCommand::Diff(diff)) => diff.output.json,
            Some(WatchCommand::Setup(_)) => false,
            Some(WatchCommand::Automations(listed)) => listed.output.json,
            Some(WatchCommand::Start(start)) => start.output.json,
            Some(WatchCommand::Library(library)) => library.output.json,
        },
        Command::Login(args) => args.output.json,
        Command::BrowserOwner => false,
        Command::Pfp(args) => args.json,
        Command::Fetch(args) => args.json,
        Command::Logout(args) => args.output.json || (args.all && cli.stop_when_stdin_closes),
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
        Command::Updater(_) => false,
        Command::Job(snob_cli::cli::JobCommand::Run(_)) => false,
        Command::Job(_) => true,
        Command::Jobs(args) => match &args.command {
            None => args.list.output.json,
            Some(JobsCommand::List(list)) => list.output.json,
            Some(JobsCommand::Show(show)) => show.output.json,
            Some(JobsCommand::Cancel(cancel)) => cancel.output.json,
        },
        #[cfg(feature = "mcp")]
        Command::Mcp(args) => match &args.command {
            Some(snob_cli::cli::McpCommand::Settings(settings)) => settings.json,
            #[cfg(feature = "mcp-http")]
            Some(snob_cli::cli::McpCommand::Grants(grants)) => grants.json,
            #[cfg(feature = "mcp-http")]
            Some(snob_cli::cli::McpCommand::Key(key)) => match key {
                snob_cli::cli::McpKeyCommand::New(new) => new.json,
                snob_cli::cli::McpKeyCommand::Show(show) => show.json,
                snob_cli::cli::McpKeyCommand::Revoke(revoke) => revoke.json,
            },
            _ => false,
        },
    };
    if json { Wording::Json } else { Wording::Prose }
}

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
        let pem =
            std::fs::read(path).with_context(|| format!("could not read {}", path.display()))?;
        holds_a_certificate(&pem)
            .with_context(|| format!("{} is not usable as an extra root", path.display()))?;
        extra.push(pem);
    }
    Ok(snob_engine::foundations::tls::Trust::Narrow { extra })
}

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
    if cli.no_input {
        snob_cli::ui::ask_nothing();
    }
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
    snob_engine::session::app::stop_when_parent_exits(matches!(
        cli.command,
        Command::BrowserOwner
            | Command::Job(snob_cli::cli::JobCommand::Run(_))
            | Command::Updater(_)
    ));
    if cli.progress_json {
        snob_cli::progress::progress_json();
    }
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

    let jobs = matches!(cli.command, Command::Job(_) | Command::Jobs(_));
    #[cfg(feature = "mcp")]
    let mcp_settings = matches!(cli.command, Command::Mcp(_));
    #[cfg(not(feature = "mcp"))]
    let mcp_settings = false;
    let telemetry = matches!(
        cli.command,
        Command::Telemetry(_) | Command::Flags(_) | Command::App(_)
    );
    let helper = Helper::this_binary(Vec::new(), detached_globals(&cli)?)?;
    let stop = snob_engine::platform::system::interrupt::install();
    let Opened { engine, settled } = boxed(|| {
        Engine::open(EngineConfig {
            trust,
            helper: Some(helper),
            transport: if jobs || mcp_settings || telemetry {
                Transport::Nothing
            } else {
                Transport::from_env()
            },
            layout: if mcp_settings
                || telemetry
                || matches!(cli.command, Command::Purge(_) | Command::Fetch(_))
            {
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
            ..EngineConfig::new(paths, store)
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
    boxed(|| engine.close()).await;
    outcome
}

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

fn somebody_waits(cli: &Cli) -> bool {
    use std::io::IsTerminal;
    let monitor = matches!(&cli.command, Command::Watch(args) if args.command.is_none());
    !monitor && std::io::stderr().is_terminal()
}

async fn dispatch(cli: Cli, store: SecretStore, paths: &AppPaths) -> anyhow::Result<Outcome> {
    let env = std::env::var("SNOB_ACCOUNT").ok();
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
    let required = || -> anyhow::Result<AccountPaths> {
        resolved()?.ok_or_else(snob_engine::foundations::sentences::no_session)
    };

    let named =
        snob_engine::session::account::given(cli.account.as_deref(), env.as_deref()).is_some();

    if let Some((command, args)) = in_the_background(&cli.command) {
        let account = required()?;
        return boxed(|| commands::background::run(&cli, command, args, &store, &account)).await;
    }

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
            resolved()?;
            boxed(|| commands::whoami::run(args)).await
        }
        Command::Status(args) => {
            resolved()?;
            boxed(|| commands::status::run(args)).await
        }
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
        Command::Fetch(args) => boxed(|| commands::fetch::run(args)).await,
        Command::Telemetry(args) => boxed(|| commands::telemetry::run(args)).await,
        Command::Flags(args) => boxed(|| commands::flags::run(args)).await,
        Command::App(args) => boxed(|| commands::app::run(args)).await,
        Command::BrowserOwner
        | Command::Job(_)
        | Command::Jobs(_)
        | Command::Update(_)
        | Command::Updater(_) => Ok(Outcome::Ok),
        #[cfg(feature = "mcp")]
        Command::Mcp(ref args) => {
            let globals = mcp_globals(&cli, cli.max_wait)?;
            boxed(|| snob_cli::commands::mcp::run(args, globals, cli.max_wait)).await
        }
    }
}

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

#[cfg(feature = "mcp")]
async fn serve_mcp(
    cli: &Cli,
    args: &snob_cli::cli::McpArgs,
    paths: AppPaths,
    store: SecretStore,
    trust: snob_engine::foundations::tls::Trust,
) -> anyhow::Result<Outcome> {
    use snob_engine::agents::mcp_server;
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
    let program = snob_engine::platform::system::exe::program()?;
    let launch = snob_mcp::child::Launch::new(program.clone(), mcp_globals(cli, None)?);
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
    if let Some(max_wait) = max_wait {
        args.push("--max-wait".into());
        args.push(format!("{}s", max_wait.as_secs()).into());
    }
    Ok(args)
}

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

fn about(role: &str) -> String {
    format!(
        "snob {} ({role}) on {} {}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    )
}

fn restore_terminal_on_panic() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        snob_cli::ui::restore_terminal();
        previous(info);
    }));
}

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
        let globals = mcp_globals(&cli, cli.max_wait).expect("no path to resolve");
        let at = globals
            .iter()
            .position(|arg| arg == "--max-wait")
            .expect("the limit is passed on");
        assert_eq!(globals[at + 1], "0s");
        let waits = snob_mcp::Waits::given(cli.max_wait);
        assert_eq!(waits.call, std::time::Duration::ZERO);
        assert_eq!(waits.job, std::time::Duration::ZERO);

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

    #[test]
    fn an_ordinary_run_is_left_on_the_real_service() {
        let cli = Cli::try_parse_from(["snob", "whoami"]).expect("it parses");
        let (_, _, namespace) = wiring(&cli).expect("discovery works on a test machine");
        assert_eq!(namespace, None);
    }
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

        assert!(
            snob_engine::foundations::tls::is_der_certificate(
                &webpki_root_certs::TLS_SERVER_ROOT_CERTS[0]
            ),
            "the bundled roots are certificates"
        );
    }
}
