//! `snob likers LINK`: the accounts that liked a post, as many as Instagram
//! shows the web app (`snob_engine::actions::posts::likers`, which says how many that
//! is); snob says it is a sample, beside the count when the owner did not
//! hide it.
//!
//! **They are other people's accounts**, so this keeps the rule a list walk
//! keeps (AGENTS.md, "Consent"): asked first, before any request, since the
//! question cannot name the owner before the post is read; `-y` answers in
//! advance, and no terminal without `-y` is exit 130 with nothing sent.

use anyhow::Result;
use snob_core::model::post::Likers;
use snob_engine::actions::posts::{self, refuse_short_day};
use snob_engine::runtime::app::App;
use snob_engine::runtime::exit::{ExitCode, ExitError};
use snob_engine::runtime::mcp_acts;
use snob_engine::runtime::paths::AccountPaths;
use snob_engine::runtime::secrets::SecretStore;
use snob_engine::runtime::sentences;
use snob_engine::runtime::shortcode::Shortcode;

use crate::cli::{Format, LikersArgs};
use crate::commands::common;
use crate::output::Rendered;
use crate::ui;

pub async fn run(args: LikersArgs, store: SecretStore, paths: &AccountPaths) -> Result<ExitCode> {
    if args.check_ahead {
        Shortcode::parse(&args.link).map_err(|e| {
            ExitError::new(
                ExitCode::Error,
                format!("{e}: give a post's or a reel's link"),
            )
        })?;
        return check_ahead(&store, paths);
    }
    // Before anything is opened: a link that names no post costs nothing,
    // and a destination that cannot hold the format must not cost a request.
    let link = Shortcode::parse(&args.link).map_err(|e| {
        ExitError::new(
            ExitCode::Error,
            format!("{e}: give a post's or a reel's link"),
        )
    })?;
    let destination = common::destination(&args.output)?;
    // Refuses in a cooldown, before anything is asked.
    let mut app = common::reader(&store, paths, false, false)?;

    // Costs nothing to know, so it is known before the question.
    refuse_short_day(u64::from(app.client().pacer().accounts_left()?))?;

    ask(&app, args.consent.yes, link.code()).await?;
    common::record_agent_act(&mut app, &args.agent, "likers", Some(link.code()), None)?;

    let post = posts::fetch_link(app.client(), &link).await?;
    if app.cancel().is_canceled() {
        return Ok(ExitCode::Interrupted);
    }
    let likers = posts::likers(app.client(), &post).await?;
    ui::info(&shown_line(&likers));

    let accounts: Vec<_> = likers
        .accounts
        .iter()
        .map(|liker| liker.account.clone())
        .collect();
    match destination.format() {
        Format::Json | Format::Ndjson => {
            let rows = likers
                .accounts
                .iter()
                .map(serde_json::to_value)
                .collect::<Result<Vec<_>, _>>()?;
            let mut text =
                crate::output::media::rows_or_envelope(rows, destination.format(), |_| {
                    serde_json::to_value(&likers).unwrap_or_default()
                })?;
            if !text.is_empty() {
                text.push('\n');
            }
            destination.write_rendered(&Rendered::Text(text))?;
        }
        _ => destination.write(&accounts)?,
    }
    Ok(ExitCode::Ok)
}

/// What `snob mcp` asks before it puts the question to the person
/// (`--check-ahead`): what would refuse the read now, **sending nothing and
/// writing nothing**.
fn check_ahead(store: &SecretStore, paths: &AccountPaths) -> Result<ExitCode> {
    let now = snob_core::clock::now_ms();
    let ahead = mcp_acts::check_ahead(
        &store.session_of(paths),
        paths,
        now,
        mcp_acts::AheadOptions {
            cooldown_doing: "nothing can be sent",
            write_cap: None,
            wait: mcp_acts::WaitKind::None,
            max_wait: None,
        },
        |_| Ok(()),
    )?;
    refuse_short_day(ahead.budget.accounts_left())?;
    ui::say!("{}", serde_json::json!({ "would": "send" }));
    Ok(ExitCode::Ok)
}

/// Asks before the likers of `code` are read, as a walk of somebody else's list
/// asks.
async fn ask(app: &App, yes: bool, code: &str) -> Result<()> {
    if yes {
        return Ok(());
    }
    if !app.can_ask() {
        return Err(sentences::refuse_unattended(
            format!("reading the likers of {code} needs confirmation"),
            "Pass -y to confirm in advance.".to_string(),
        ));
    }
    app.warn(crate::report::READING_A_POSTS_LIKERS);
    if !app
        .confirm(format!("Read the accounts that liked {code}?"))
        .await?
    {
        return Err(ExitError::new(
            ExitCode::Interrupted,
            format!("nothing was read: the likers of {code} were not confirmed"),
        )
        // As a list's question answered no (`sentences::refuse_declined`),
        // so a script tells it from a Ctrl+C, which shares the exit code.
        .with_reason("declined")
        .into());
    }
    Ok(())
}

/// What standard error says about how much of the list this is.
fn shown_line(likers: &Likers) -> String {
    let shown = posts::grouped(likers.shown as u64);
    let accounts = if likers.shown == 1 {
        "account"
    } else {
        "accounts"
    };
    match likers.likes {
        _ if likers.complete => format!("all {shown} {accounts} that liked it"),
        Some(likes) => format!(
            "{shown} of the {} accounts that liked it: Instagram shows a sample, the accounts \
             you know first",
            posts::grouped(likes)
        ),
        None => format!(
            "{shown} {accounts} that liked it; the owner hid how many there are, and Instagram \
             shows a sample"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn likers(likes: Option<u64>, shown: usize) -> Likers {
        Likers {
            code: "DYflVZABgAL".into(),
            url: "https://www.instagram.com/p/DYflVZABgAL/".into(),
            likes,
            shown,
            complete: likes == Some(shown as u64),
            accounts: Vec::new(),
        }
    }

    #[test]
    fn the_likers_say_they_are_a_sample() {
        assert_eq!(
            shown_line(&likers(Some(603_328), 105)),
            "105 of the 603,328 accounts that liked it: Instagram shows a sample, the \
             accounts you know first"
        );
        assert_eq!(
            shown_line(&likers(Some(2), 2)),
            "all 2 accounts that liked it"
        );
    }

    #[test]
    fn hidden_counts_withhold_the_total() {
        let line = shown_line(&likers(None, 40));
        assert!(
            line.starts_with("40 accounts that liked it; the owner hid"),
            "{line}"
        );
        assert!(!line.contains(" of "), "{line}");
    }

    #[tokio::test]
    async fn ask_uses_app_confirm_and_preserves_refusals() {
        use snob_core::Pk;
        use snob_core::session::{Session, SessionOrigin};
        use snob_engine::runtime::exit;
        use snob_engine::runtime::host::{Ask, Front};
        use snob_engine::runtime::paths::AppPaths;
        use std::sync::{Arc, Mutex};

        struct StubAsk {
            can: bool,
            answer: bool,
            seen: Mutex<Vec<String>>,
        }

        impl Ask for StubAsk {
            fn can_ask(&self) -> bool {
                self.can
            }
            fn confirm(&self, question: &str) -> anyhow::Result<bool> {
                self.seen.lock().unwrap().push(question.to_string());
                Ok(self.answer)
            }
        }

        let tmp = tempfile::tempdir().unwrap();
        let root = AppPaths::rooted_at(tmp.path());
        let secrets = SecretStore::new(root.clone(), true)
            .with_service(&format!("snob-ig-test-likers-ask-{}", std::process::id()));
        let account = root.account(Pk::new(42));
        let session =
            Session::from_sessionid("42%3Aabc%3A1", "Mozilla/5.0", SessionOrigin::Paste).unwrap();
        account.admit_session(session.created_at).unwrap();
        secrets.session_of(&account).save(&session).unwrap();

        let open_with = |can: bool, answer: bool| {
            let ask = Arc::new(StubAsk {
                can,
                answer,
                seen: Mutex::new(Vec::new()),
            });
            let ask_trait: Arc<dyn Ask> = ask.clone();
            let app = App::open(&secrets.session_of(&account), &account, || Front {
                ask: ask_trait,
                ..Front::quiet()
            })
            .unwrap()
            .unwrap();
            (app, ask)
        };

        let (unattended, _) = open_with(false, false);
        let err = ask(&unattended, false, "DYflVZABgAL").await.unwrap_err();
        assert_eq!(exit::from_chain(&err), Some(ExitCode::Interrupted));
        assert!(err.to_string().contains("no terminal"), "{err}");
        assert!(err.to_string().contains("-y"), "{err}");

        let (declining, seen_no) = open_with(true, false);
        let err = ask(&declining, false, "DYflVZABgAL").await.unwrap_err();
        assert_eq!(exit::from_chain(&err), Some(ExitCode::Interrupted));
        assert_eq!(
            err.downcast_ref::<ExitError>().and_then(ExitError::reason),
            Some("declined")
        );
        assert_eq!(
            *seen_no.seen.lock().unwrap(),
            vec!["Read the accounts that liked DYflVZABgAL?"]
        );

        let (accepting, seen_yes) = open_with(true, true);
        ask(&accepting, false, "DYflVZABgAL").await.unwrap();
        assert_eq!(
            *seen_yes.seen.lock().unwrap(),
            vec!["Read the accounts that liked DYflVZABgAL?"]
        );

        let (preset, seen_preset) = open_with(false, false);
        ask(&preset, true, "DYflVZABgAL").await.unwrap();
        assert!(seen_preset.seen.lock().unwrap().is_empty());

        secrets.session_of(&account).delete().unwrap();
    }
}
