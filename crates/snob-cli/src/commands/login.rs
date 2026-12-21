use anyhow::{Result, bail};
use snob_core::outcome::Outcome;
use snob_engine::accounts::login::{self, Agent, Stored};
use snob_engine::accounts::relay::Relay;
use snob_engine::api;
use snob_engine::api::accounts::sign_in::{Place, Request, Says, Told};
use snob_engine::browser;
use snob_engine::foundations::exit::{self, ExitError};
use snob_engine::local::paths::AppPaths;
use snob_engine::local::secrets::SecretStore;
use snob_engine::platform::system::{interrupt, seat};
use snob_engine::session::app::Viewer;

use crate::cli::LoginArgs;
use crate::ui::{self, LoginMethod};

pub async fn run(
    args: LoginArgs,
    store: SecretStore,
    paths: &AppPaths,
    renewing: Option<Viewer>,
    named: bool,
) -> Result<Outcome> {
    let ready = login::ready_store(store, paths)?;

    if ready.fell_back {
        ui::warn(
            "no system keyring is available here, so the session goes to a \
             protected file instead.\n\
             On a headless machine that is normal — Secret Service needs a \
             desktop session — and the file is readable only by you.",
        );
    }
    let store = ready.store;

    let Some(method) = choose_method(&args)? else {
        ui::info("Login canceled.");
        return Ok(Outcome::Interrupted);
    };

    match method {
        LoginMethod::Paste => by_paste(args, store, paths).await,
        method @ (LoginMethod::Browser | LoginMethod::Remote) => {
            let renewing = match renewing {
                Some(account) if !named && ui::can_show_a_menu() => match renew_or_add(&account)? {
                    Some(renew) => renew.then_some(account),
                    None => {
                        ui::info("Login canceled.");
                        return Ok(Outcome::Interrupted);
                    }
                },
                other => other,
            };
            by_browser(args, renewing, method).await
        }
    }
}

pub async fn add_by_browser(store: SecretStore, paths: &AppPaths) -> Result<Outcome> {
    let remote = seat::Seat::here().prefers_remote();
    let args = LoginArgs {
        paste: false,
        browser: !remote,
        remote,
        user_agent: None,
        csrftoken: None,
        add: true,
        keep_profile: false,
        output: Default::default(),
    };
    run(args, store, paths, None, false).await
}

fn renew_or_add(account: &Viewer) -> Result<Option<bool>> {
    let again = format!("Log in again as {}", account.label());
    let chosen = ui::menu::choose(
        "Which account is this login for?",
        &[again.as_str(), "Add another account"],
    )?;
    Ok(chosen.map(|i| i == 0))
}

fn choose_method(args: &LoginArgs) -> Result<Option<LoginMethod>> {
    choose_method_at(args, seat::Seat::here())
}

fn choose_method_at(args: &LoginArgs, seat: &seat::Seat) -> Result<Option<LoginMethod>> {
    if args.paste {
        return Ok(Some(LoginMethod::Paste));
    }
    if args.remote {
        return Ok(Some(LoginMethod::Remote));
    }
    if args.browser {
        if seat.window == seat::Window::Nowhere {
            bail!("{}", no_window_here(seat));
        }
        return Ok(Some(LoginMethod::Browser));
    }
    if !ui::can_show_a_menu() {
        let example = if seat.prefers_remote() {
            "\"snob login --remote\" or \"snob login --paste\""
        } else {
            "\"snob login --paste\""
        };
        bail!(
            "there is no interactive terminal to show the menu in.\n\
             Give the method explicitly, for example {example}."
        );
    }
    ui::choose_login_method(seat)
}

fn no_window_here(seat: &seat::Seat) -> String {
    let why = if seat.ssh.is_some() {
        "this is an SSH session to a machine with no display"
    } else {
        "there is no display here (neither DISPLAY nor WAYLAND_DISPLAY is set)"
    };
    format!(
        "a browser window cannot open: {why}.\n\
         \"snob login --remote\" logs in from the browser of the computer you are at, \
         through an SSH tunnel; \"snob login --paste\" takes a sessionid copied from a \
         browser where you are logged in."
    )
}

fn choose_browser(
    purpose: &str,
    installed: &[browser::Browser],
) -> Result<Option<browser::Browser>> {
    if installed.len() < 2 || !ui::can_show_a_menu() {
        return Ok(installed.first().cloned());
    }

    let labels: Vec<String> = installed
        .iter()
        .map(|b| format!("{} {}", b.name, b.major_version))
        .collect();
    let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
    match ui::menu::choose(purpose, &refs) {
        Ok(Some(i)) => Ok(installed.get(i).cloned()),
        Ok(None) => {
            Err(ExitError::new(Outcome::Interrupted, "no browser was chosen".to_string()).into())
        }
        Err(e) if exit::from_chain(&e) == Some(Outcome::Interrupted) => Err(e),
        Err(_) => Ok(installed.first().cloned()),
    }
}

struct Terminal;

impl Told for Terminal {
    fn opening(&self, browser: &browser::Browser, place: Place, kept_at: &std::path::Path) {
        match place {
            Place::Link => ui::info(&format!(
                "Starting {} here, without a window, on Instagram's login page.\n\
                 It uses a profile of its own, under {}, so it is not your everyday browser \
                 and logging in there changes nothing about it.",
                browser.name,
                kept_at.display(),
            )),
            Place::Window => ui::info(&format!(
                "Opening {} on Instagram's login page.\n\
                 It uses a profile of its own, under {}, so it is not your everyday browser \
                 and logging in there changes nothing about it.\n\
                 Log in as usual; snob will notice when you are done, and gives up after \
                 {} minutes. Ctrl+C to cancel.",
                browser.name,
                kept_at.display(),
                login::LOGIN_TIMEOUT.as_secs() / 60
            )),
        }
    }

    fn relayed(&self, relay: &Relay) {
        ui::info(&remote_instructions(relay, seat::Seat::here().ssh.as_ref()));
    }
}

async fn by_browser(
    args: LoginArgs,
    renewing: Option<Viewer>,
    method: LoginMethod,
) -> Result<Outcome> {
    let remote = method == LoginMethod::Remote;
    let seat = seat::Seat::here();
    if !remote && seat.window == seat::Window::Elsewhere {
        ui::info(
            "This is an SSH session: the browser window opens on this machine's own screen, \
             not on the computer you are at. \"snob login --remote\" shows it there instead.",
        );
    }
    let installed = browser::detect_all();
    let purpose = if remote {
        "Which browser should snob log in with?"
    } else {
        "Which browser should snob open?"
    };
    let found = choose_browser(purpose, &installed)?;
    let json = args.output.json;
    let request = Request {
        renewing: renewing.map(|account| account.pk.to_string()),
        place: if remote { Place::Link } else { Place::Window },
        browser: found.map(|found| found.name.to_string()),
        user_agent: args.user_agent,
        says: Says(std::sync::Arc::new(Terminal)),
    };
    let ran = crate::case::try_run_with::<api::accounts::SignIn>(
        crate::front::who(),
        true,
        None,
        request,
    )
    .await;
    match ran {
        Ok(done) => say(&done.0, json),
        Err(failure) if failure.error().downcast_ref::<login::Canceled>().is_some() => {
            ui::info("Login canceled.");
            Ok(Outcome::Interrupted)
        }
        Err(failure) => Err(failure.into_error()),
    }
}

fn remote_instructions(relay: &Relay, ssh: Option<&seat::Ssh>) -> String {
    let named = ssh.and_then(|s| s.server.as_ref()).is_some();
    let host_note = if named {
        "(or with the name you usually give ssh for this machine)"
    } else {
        "(with the name you usually give ssh for this machine in place of \"this-machine\")"
    };
    format!(
        "\nOn the computer you are at, open a tunnel to this machine, in a terminal of its \
         own:\n\n\
        \x20   {}\n\n\
         {host_note}, and then open this link in a browser there:\n\n\
        \x20   {}\n\n\
         The link opens once, in one tab, and only through that tunnel. Log in on the page \
         it shows, which is snob's browser on this machine; snob notices when you are \
         done, and gives up after {} minutes. Ctrl+C to cancel.\n\
         If the tunnel drops, open it again and reload that tab. If ssh stops at once \
         because that port is taken on the computer you are at, press Ctrl+C here and \
         run \"snob login --remote\" again for another; if it refuses to forward at all, \
         use \"snob login --paste\" instead.\n",
        relay.tunnel(ssh),
        relay.link(),
        login::LOGIN_TIMEOUT.as_secs() / 60
    )
}

async fn by_paste(args: LoginArgs, store: SecretStore, paths: &AppPaths) -> Result<Outcome> {
    let chosen = match args.user_agent {
        Some(ua) => Agent::pinned(ua),
        None => resolve_user_agent()?,
    };

    ui::paste_instructions();

    let sessionid = ui::prompt_secret("sessionid: ")?;
    if sessionid.trim().is_empty() {
        bail!("no sessionid was entered");
    }

    let json = args.output.json;
    let cancel = interrupt::install();
    let stored = login::by_paste(
        &sessionid,
        chosen,
        args.csrftoken.as_deref(),
        store,
        paths,
        &cancel,
        crate::front::open_config(),
    )
    .await?;
    say(&stored, json)
}

fn say(stored: &Stored, json: bool) -> Result<Outcome> {
    if json {
        crate::case::print_json(&stored.document())?;
        return Ok(Outcome::Ok);
    }
    let said = stored.said();
    crate::ui::say!("{}", said.stored);
    if let Some(why) = &said.unconfirmed {
        ui::warn(why);
    }
    if let Some(active) = &said.active {
        crate::ui::say!("{active}");
    }
    if let Some(stays) = &said.stays_signed_in {
        ui::info(stays);
    }

    ui::info("Try \"snob scan\" for the whole picture, or \"snob unfollowers\".");

    Ok(Outcome::Ok)
}

fn resolve_user_agent() -> Result<Agent> {
    let installed = browser::detect_all();

    if let Some(b) = choose_browser("Which browser is your Instagram session in?", &installed)? {
        ui::info(&format!(
            "Using the User-Agent of {} {}.",
            b.name, b.major_version
        ));

        if installed.len() == 1 && !ui::confirm("Is that the browser your session is in?", true)? {
            return prompt_user_agent();
        }
        return Ok(Agent::of(&b));
    }

    ui::warn("no Chromium-based browser was found installed");
    prompt_user_agent()
}

fn prompt_user_agent() -> Result<Agent> {
    if !ui::can_be_asked() {
        bail!(
            "there is no browser installed to take a User-Agent from, and no terminal \
             to ask for one at.\n\
             Give it explicitly, for example:\n\
            \x20   snob login --paste --user-agent \"Mozilla/5.0 (X11; Linux x86_64) \
             AppleWebKit/537.36 (KHTML, like Gecko) Chrome/151.0.0.0 Safari/537.36\"\n\
             Copy the whole \"User Agent\" line from about:version in the browser your \
             Instagram session is in. The sessionid can still be piped in on standard \
             input."
        );
    }

    eprintln!(
        "\n\
         In the address bar of the browser your session is in, go to:\n\
        \n\
             about:version\n\
        \n\
         and copy the whole \"User Agent\" line. Your browser may show that\n\
         label translated.\n"
    );

    let text = ui::prompt_line("User-Agent: ")?;

    if ui::looks_like_console_dump(&text) {
        bail!(
            "that looks like a dump of the browser console, not a User-Agent.\n\
             Copying from the \"Console\" tab easily picks up dozens of lines, and \
             pasting them makes the terminal try to run each one.\n\
             Use \"about:version\", which shows the value on its own."
        );
    }

    Ok(Agent::pinned(text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use seat::{Seat, Ssh, Window};

    fn args(paste: bool, browser: bool, remote: bool) -> LoginArgs {
        LoginArgs {
            paste,
            browser,
            remote,
            user_agent: None,
            csrftoken: None,
            add: false,
            keep_profile: false,
            output: Default::default(),
        }
    }

    fn over_ssh(window: Window) -> Seat {
        Seat {
            ssh: Some(Ssh {
                server: Some(("192.168.1.50".to_string(), 22)),
                user: None,
            }),
            window,
        }
    }

    #[test]
    fn the_method_said_is_the_method_taken() {
        let seat = over_ssh(Window::Elsewhere);
        let chosen = |a| choose_method_at(&a, &seat).unwrap();
        assert_eq!(chosen(args(true, false, false)), Some(LoginMethod::Paste));
        assert_eq!(chosen(args(false, true, false)), Some(LoginMethod::Browser));
        assert_eq!(chosen(args(false, false, true)), Some(LoginMethod::Remote));

        let nowhere = over_ssh(Window::Nowhere);
        let refused = choose_method_at(&args(false, true, false), &nowhere).unwrap_err();
        let said = format!("{refused:#}");
        assert!(
            said.contains("--remote") && said.contains("--paste"),
            "{said}"
        );
        assert_eq!(
            choose_method_at(&args(false, false, true), &nowhere).unwrap(),
            Some(LoginMethod::Remote)
        );
    }

    #[tokio::test]
    async fn the_remote_instructions_give_the_tunnel_and_the_link() {
        let temporary = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(temporary.path());
        paths.ensure_dirs().unwrap();
        let relay = Relay::bind(&paths).unwrap();
        let ssh = over_ssh(Window::Nowhere).ssh;
        let said = remote_instructions(&relay, ssh.as_ref());
        let tunnel = format!("    {}", relay.tunnel(ssh.as_ref()));
        let link = format!("    {}", relay.link());
        let lines: Vec<&str> = said.lines().collect();
        let at = |wanted: &str| lines.iter().position(|line| *line == wanted);
        assert!(at(&tunnel).is_some(), "{said}");
        assert!(at(&tunnel) < at(&link), "{said}");
        assert!(said.contains("10 minutes"), "{said}");
        assert!(!said.contains("this-machine"), "{said}");
        assert!(remote_instructions(&relay, None).contains("in place of \"this-machine\""));
    }
}
