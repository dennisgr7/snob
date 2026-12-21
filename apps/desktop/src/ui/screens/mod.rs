use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, Div, Window, div, px};
use snob_core::Epoch;
use snob_engine::accounts::login::Failure;

use super::frame::clock;
use super::look::{Look, sp};
use super::shell::{Phase, Shell};
use crate::state::flow::{Method, Named, Place, Screen};

mod automation_dialogs;
mod automation_editor;
mod automation_menu;
mod automation_page;
mod automations;
pub(crate) mod changes;
mod comments;
mod failed;
pub(crate) mod feed;
mod home;
mod paste;
pub mod people;
pub mod post;
pub mod profile;
mod progress;
mod reels;
mod reels_comments;
pub mod scanning;
mod search;
pub mod settings;
mod splash;
mod start;
pub mod stories;
mod waiting;
mod welcome;
pub mod words;

pub fn handle(account: &Named) -> String {
    match &account.username {
        Some(username) => format!("@{username}"),
        None => account.pk.to_string(),
    }
}

pub fn section_title(place: Place, look: &Look) -> String {
    match place {
        Place::Home => look.tr("home-title"),
        Place::Search => look.tr("search-title"),
        Place::Reels => look.tr("reels-title"),
        Place::Automations => look.tr("automations-title"),
    }
}

pub fn failure(why: Failure, retry: Method, until: Option<Epoch>, look: &Look) -> String {
    match why {
        Failure::Network => look.tr("error-offline"),
        Failure::Rejected if retry == Method::Paste => look.tr("error-rejected"),
        Failure::Rejected => look.tr("error-rejected-browser"),
        Failure::Challenge => look.tr("error-challenge"),
        Failure::PushedBack => match until {
            Some(until) => look.tr_with("error-paused-until", &[("time", &clock(until))]),
            None => look.tr("error-paused"),
        },
        Failure::NoBrowser => look.tr("error-no-browser"),
        Failure::TimedOut => look.tr("error-timed-out"),
        Failure::Malformed => look.tr("error-malformed"),
        Failure::WindowClosed | Failure::Other => look.tr("error-unexpected"),
    }
}

fn column(phase: Phase) -> Div {
    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(sp(18.))
        .px(sp(32.))
        .py(sp(40.))
        .relative()
        .top(px(phase.rise))
        .opacity(phase.presence)
}

pub fn automation_dialogs(
    shell: &mut Shell,
    look: &crate::ui::look::Look,
    window: &Window,
    cx: &mut Context<Shell>,
) -> Vec<AnyElement> {
    let mut over = automation_dialogs::render(shell, look, window, cx);
    over.extend(automation_menu::render(shell, look, window, cx));
    over
}

pub fn render(
    shell: &mut Shell,
    phase: Phase,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let way_in = matches!(
        shell.shown(),
        Screen::Start { .. }
            | Screen::Updating { .. }
            | Screen::Browser
            | Screen::Paste
            | Screen::Failed { .. }
            | Screen::Welcome(_)
    );
    let progress = shell.onboarding().filter(|_| way_in);
    let screen = shown(shell, phase, window, cx);
    match progress {
        Some(progress) => {
            let look = Look::now(cx);
            div()
                .flex_1()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .justify_center()
                        .px(sp(32.))
                        .pt(sp(24.))
                        .child(progress::bar(progress, look)),
                )
                .child(screen)
                .into_any_element()
        }
        None => screen,
    }
}

fn shown(
    shell: &mut Shell,
    phase: Phase,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    match shell.shown().clone() {
        Screen::Splash => splash::render(phase, cx),
        Screen::Start { expired, back } => start::render(shell, expired, back, phase, cx),
        Screen::Updating { at, .. } => waiting::updating(shell, at, phase, window, cx),
        Screen::Browser => waiting::browser(shell, phase, window, cx),
        Screen::Paste => paste::render(shell, phase, window, cx),
        Screen::Failed { why, id, retry } => failed::render(shell, why, id, retry, phase, cx),
        Screen::Welcome(account) => welcome::render(shell, account, phase, cx),
        Screen::Home => home::home(shell, phase, window, cx),
        Screen::Search => search::render(shell, phase, window, cx),
        Screen::Reels => reels::render(shell, phase, window, cx),
        Screen::Automations => automations::render(shell, phase, window, cx),
        Screen::Profile(_) => profile::render(shell, phase, window, cx),
        Screen::People { .. } | Screen::Scan { .. } => people::render(shell, phase, window, cx),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::Settings;

    #[test]
    fn every_failure_says_what_happened_and_what_to_do() {
        let look = Look::of(Settings::default(), false);
        let all = [
            Failure::NoBrowser,
            Failure::WindowClosed,
            Failure::TimedOut,
            Failure::Malformed,
            Failure::Rejected,
            Failure::Challenge,
            Failure::PushedBack,
            Failure::Network,
            Failure::Other,
        ];
        for why in all {
            for retry in [Method::Browser, Method::Paste] {
                let said = failure(why, retry, None, &look);
                assert!(said.ends_with('.'), "{why:?}: {said}");
                assert!(!said.starts_with("error-"), "{why:?} has no words");
            }
        }
        assert_ne!(
            failure(Failure::Rejected, Method::Paste, None, &look),
            failure(Failure::Rejected, Method::Browser, None, &look)
        );
        let until = Epoch::new(1_800_000_000);
        assert!(
            failure(Failure::PushedBack, Method::Paste, Some(until), &look).contains(&clock(until))
        );
    }

    #[test]
    fn an_account_is_named_by_its_username_or_its_number() {
        let named = |username: Option<&str>| Named {
            pk: 42.into(),
            username: username.map(str::to_string),
        };
        assert_eq!(handle(&named(Some("me"))), "@me");
        assert_eq!(handle(&named(None)), "42");
    }
}
