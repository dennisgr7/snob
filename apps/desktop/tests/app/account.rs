#![cfg(feature = "testing")]

use std::time::{Duration, UNIX_EPOCH};

use crate::common::{App, disabled, focused, open, open_on, open_with};
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
    AppContext as _, Role, ScrollDelta, TestAppContext, VisualTestContext, point, px, size,
};
use snob_core::Pk;
use snob_core::flags::{self, Build, Env, Flag, Flags, Stored};
use snob_desktop::backend::scripted::{Asked, Scripted, account};
use snob_desktop::state::flow::{Screen, Update};
use snob_desktop::state::prefs::{Appearance, ThemeChoice};
use snob_desktop::state::rest::QUIET_FOR;
use snob_desktop::state::status::Status;
use snob_desktop::system::simulated::Simulated;
use snob_desktop::system::{Event, Notice, Settings};
use snob_desktop::theme::motion::PICTURE_ARRIVES;
use snob_desktop::theme::tokens::Scheme;
use snob_desktop::theme::tokens::shape::FOCUS_ROOM;
use snob_desktop::ui::look::Look;
use snob_engine::local::storage::Kind;

async fn at_home(cx: &mut TestAppContext, backend: Scripted) -> App {
    let app = open(cx, backend);
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app
}

fn two_accounts() -> Scripted {
    Scripted::with(vec![
        account(42, "me", true),
        account(9001, "someone", false),
    ])
}

fn shown(app: &App, cx: &mut TestAppContext, id: &'static str) -> bool {
    app.in_window(cx, |window, _| {
        window.try_find(id).is_some_and(|found| found.visible())
    })
}

#[gpui_kit::test]
async fn the_picture_opens_a_menu_that_says_who_is_signed_in(cx: &mut TestAppContext) {
    let app = at_home(cx, Scripted::with(vec![account(42, "me", true)])).await;
    app.in_window(cx, |window, _| {
        let button = window.find("account");
        assert_eq!(button.role(), Some(Role::Button));
        assert_eq!(button.label(), Some("Account menu"));
        assert_eq!(button.expanded(), Some(false));
        assert_eq!(
            window.find("account-photo").label(),
            Some("Profile picture of @me")
        );
    });
    assert!(!shown(&app, cx, "account-menu"));

    app.click(cx, "account");
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("account").expanded(), Some(true));
        let menu = window.find("account-menu");
        assert_eq!(menu.role(), Some(Role::Menu));
        assert_eq!(menu.label(), Some("Account menu"));
        assert_eq!(
            window.find("menu-photo").label(),
            Some("Profile picture of @me")
        );
        assert_eq!(window.find("menu-add").label(), Some("Add account"));
        assert!(window.try_find("menu-switch").is_none());
        for (id, label) in [("menu-settings", "Settings"), ("menu-sign-out", "Sign out")] {
            let item = window.find(id);
            assert_eq!(item.role(), Some(Role::MenuItem));
            assert_eq!(item.label(), Some(label));
        }
    });
}

#[gpui_kit::test]
async fn the_menu_names_the_account_above_its_username_beside_a_centered_picture(
    cx: &mut TestAppContext,
) {
    let mut me = account(42, "me", true);
    me.biography = Some(
        "a bio long enough to wrap onto a second line and then a third one, \
         which makes the column of words taller than the picture beside it"
            .to_string(),
    );
    let app = at_home(cx, Scripted::with(vec![me])).await;
    app.click(cx, "account");
    app.in_window(cx, |window, _| {
        let name = window.find("menu-name-line").bounds();
        let username = window.find("menu-username-line").bounds();
        let bio = window.find("menu-bio-line").bounds();
        assert!(
            name.bottom() <= username.top(),
            "{name:?} over {username:?}"
        );
        assert!(username.bottom() <= bio.top(), "{username:?} over {bio:?}");
        let photo = window.find("menu-photo").bounds();
        let words = (name.top() + bio.bottom()) / 2.0;
        let middle = (photo.top() + photo.bottom()) / 2.0;
        assert!(
            (middle - words).abs() <= px(2.),
            "the picture's middle {middle:?} beside the words' {words:?}"
        );
    });
}

#[gpui_kit::test]
async fn escape_closes_the_menu_and_focus_goes_back_to_what_opened_it(cx: &mut TestAppContext) {
    let app = at_home(cx, two_accounts()).await;
    app.click(cx, "account");
    assert!(shown(&app, cx, "account-menu"));

    let inside = [
        "menu-profile",
        "menu-switch",
        "menu-palette",
        "menu-settings",
        "menu-sign-out",
    ];
    for _ in 0..8 {
        app.press(cx, "tab");
        let on_an_item = inside.iter().any(|id| focused(&app, cx, id));
        assert!(on_an_item, "focus left the menu");
    }

    app.press(cx, "escape");
    assert!(!shown(&app, cx, "account-menu"));
    assert!(focused(&app, cx, "account"));
}

#[gpui_kit::test]
async fn the_other_accounts_are_listed_and_one_is_switched_to(cx: &mut TestAppContext) {
    let backend = two_accounts();
    let app = at_home(cx, backend.clone()).await;
    app.click(cx, "account");
    app.in_window(cx, |window, _| {
        let switch = window.find("menu-switch");
        assert_eq!(switch.label(), Some("Switch account"));
        assert_eq!(switch.expanded(), Some(false));
        assert!(window.try_find(("menu-account", 0usize)).is_none());
    });

    app.click(cx, "menu-switch");
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("menu-switch").expanded(), Some(true));
        let other = window.find(("menu-account", 0usize));
        assert_eq!(other.label(), Some("@someone"));
        assert_eq!(window.find("menu-add").label(), Some("Add another account"));
    });

    app.in_window(cx, |window, cx| window.click(("menu-account", 0usize), cx));
    let shell = app.shell.clone();
    app.until(cx, move |_, cx| {
        shell
            .read(cx)
            .active()
            .is_some_and(|active| active.named.pk == 9001.into())
    })
    .await;
    assert!(backend.asked().contains(&Asked::SwitchTo(9001.into())));
    assert!(!shown(&app, cx, "account-menu"));
    assert_eq!(app.label_of(cx, "announcements"), "Now using @someone");
    assert_eq!(
        app.label_of(cx, "account-photo"),
        "Profile picture of @someone"
    );
}

#[gpui_kit::test]
async fn adding_an_account_goes_to_the_start_screen_and_can_be_backed_out_of(
    cx: &mut TestAppContext,
) {
    let app = at_home(cx, Scripted::with(vec![account(42, "me", true)])).await;
    app.click(cx, "account");
    app.click(cx, "menu-add");
    app.until_screen(cx, |screen| {
        matches!(screen, Screen::Start { back: true, .. })
    })
    .await;
    assert!(!shown(&app, cx, "account"));

    app.click(cx, "back");
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    assert!(shown(&app, cx, "account"));
}

#[gpui_kit::test]
async fn signing_out_asks_first_and_no_is_the_answer_focus_starts_on(cx: &mut TestAppContext) {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    let app = at_home(cx, backend.clone()).await;
    let greeted = app.title(cx).0;
    app.click(cx, "account");
    app.click(cx, "menu-sign-out");

    app.in_window(cx, |window, _| {
        let question = window.find("sign-out");
        assert_eq!(question.role(), Some(Role::AlertDialog));
        assert_eq!(question.label(), Some("Sign out of @me?"));
        assert!(
            question
                .description()
                .is_some_and(|said| said.contains("this computer"))
        );
        assert!(window.try_find("account-menu").is_none());
    });
    assert!(focused(&app, cx, "sign-out-cancel"));

    app.press(cx, "escape");
    assert!(!shown(&app, cx, "sign-out"));
    assert!(!backend.asked().contains(&Asked::SignOut(42.into())));
    assert_eq!(app.title(cx).0, greeted);

    app.click(cx, "account");
    app.click(cx, "menu-sign-out");
    app.click(cx, "sign-out-dismiss");
    assert!(!shown(&app, cx, "sign-out"));
    assert!(!backend.asked().contains(&Asked::SignOut(42.into())));

    app.click(cx, "account");
    app.click(cx, "menu-sign-out");
    app.click(cx, "sign-out-confirm");
    app.until_screen(cx, |screen| {
        matches!(screen, Screen::Start { back: false, .. })
    })
    .await;
    assert!(backend.asked().contains(&Asked::SignOut(42.into())));
    assert!(!shown(&app, cx, "account"));
}

#[gpui_kit::test]
async fn a_sign_out_that_did_not_happen_is_said_and_the_account_stays(cx: &mut TestAppContext) {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    backend.script(|script| {
        script.sign_out_fails("E7Q2");
    });
    let app = at_home(cx, backend.clone()).await;
    let greeted = app.title(cx).0;
    app.click(cx, "account");
    app.click(cx, "menu-sign-out");
    app.click(cx, "sign-out-confirm");
    cx.run_until_parked();

    assert!(backend.asked().contains(&Asked::SignOut(42.into())));
    assert!(shown(&app, cx, "sign-out"), "the question stays");
    app.in_window(cx, |window, _| {
        let said = window
            .find("sign-out-failed")
            .label()
            .unwrap_or_default()
            .to_string();
        assert!(
            said.starts_with("Couldn't sign out") && said.contains("E7Q2"),
            "{said}"
        );
    });
    assert!(focused(&app, cx, "sign-out-cancel"));
    app.press(cx, "escape");
    assert_eq!(app.title(cx).0, greeted);
    assert!(shown(&app, cx, "account"), "still signed in");
}

#[gpui_kit::test]
async fn signing_out_of_one_account_leaves_the_other_in_use(cx: &mut TestAppContext) {
    let app = at_home(cx, two_accounts()).await;
    app.click(cx, "account");
    app.click(cx, "menu-sign-out");
    app.click(cx, "sign-out-confirm");

    let shell = app.shell.clone();
    app.until(cx, move |_, cx| {
        shell
            .read(cx)
            .active()
            .is_some_and(|active| active.named.pk == 9001.into())
    })
    .await;
    assert_eq!(app.title(cx).0, "Shall we run a scan, Invented?");
    assert_eq!(
        app.label_of(cx, "account-photo"),
        "Profile picture of @someone"
    );
}

#[gpui_kit::test]
async fn the_settings_hold_the_log_s_switch_its_folder_and_the_report(cx: &mut TestAppContext) {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    let app = at_home(cx, backend.clone()).await;

    app.press(cx, snob_desktop::ui::keys::SETTINGS.binding);
    app.until_settings(cx).await;
    app.in_window(cx, |window, _| {
        let title = window.find("settings-app");
        assert_eq!(title.role(), Some(Role::Heading));
        assert_eq!(title.focused(), Some(true));
    });
    app.click(cx, "settings-search");
    app.in_window(cx, |window, cx| window.input("diagnostic data", cx));
    app.until(cx, |window, _| {
        window.try_find("settings-detailed").is_some()
    })
    .await;
    app.in_window(cx, |window, _| {
        let switch = window.find("settings-detailed");
        assert_eq!(switch.role(), Some(Role::Switch));
        assert_eq!(switch.label(), Some("Detailed logging"));
        assert_eq!(switch.checked(), Some(false));
    });

    app.click(cx, "settings-detailed");
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("settings-detailed").checked(), Some(true));
    });
    assert!(backend.asked().contains(&Asked::SetDetailed(true)));
    app.click(cx, "settings-detailed");
    assert!(backend.asked().contains(&Asked::SetDetailed(false)));

    app.click(cx, "settings-diagnostics-folder");
    assert_eq!(app.system.opened(), [std::path::PathBuf::from("logs")]);

    app.click(cx, "settings-copy-report");
    let system = app.system.clone();
    app.until(cx, move |_, _| system.clipboard().is_some())
        .await;
    assert!(
        app.system
            .clipboard()
            .unwrap()
            .starts_with("snob desktop: diagnostic report")
    );
    assert_eq!(
        app.label_of(cx, "announcements"),
        "Diagnostic report copied"
    );

    app.press(cx, "escape");
    assert!(!cx.read(|cx| app.shell.read(cx).settings_open()));
}

#[gpui_kit::test]
async fn the_accounts_to_expose_are_ticked_until_unticked(cx: &mut TestAppContext) {
    let backend = two_accounts();
    let app = at_the_settings(cx, backend.clone()).await;
    search(&app, cx, "permissions");
    app.until(cx, |window, _| {
        window.try_find("settings-mcp-permissions").is_some()
    })
    .await;
    app.click(cx, "settings-mcp-permissions");
    app.until(cx, |window, _| {
        window.try_find("settings-mcp-expose").is_some()
    })
    .await;
    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find("settings-mcp-expose-label-note").label(),
            Some("2 of 2 available to agents.")
        );
        assert!(
            window.try_find("settings-mcp-account-0").is_none(),
            "folded"
        );
    });
    bring(&app, cx, "settings-mcp-expose");
    app.click(cx, "settings-mcp-expose");
    app.until(cx, |window, _| {
        window.try_find("settings-mcp-account-1").is_some()
    })
    .await;
    bring(&app, cx, "settings-mcp-account-1");
    app.in_window(cx, |window, _| {
        for account in ["settings-mcp-account-0", "settings-mcp-account-1"] {
            let account = window.find(account);
            assert_eq!(account.role(), Some(Role::CheckBox));
            assert_eq!(account.checked(), Some(true), "exposed by default");
        }
        assert_eq!(
            window.find("settings-mcp-account-1").label(),
            Some("@someone")
        );
    });
    app.click(cx, "settings-mcp-account-1");
    app.until(cx, |window, _| {
        window.find("settings-mcp-account-1").checked() == Some(false)
    })
    .await;
    assert!(backend.asked().iter().any(|asked| matches!(
        asked,
        Asked::ChangeMcp(change) if change.hide == ["9001"] && change.expose.is_empty()
    )));
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("settings-mcp-account-0").checked(), Some(true));
        assert_eq!(
            window.find("settings-mcp-expose-label-note").label(),
            Some("1 of 2 available to agents.")
        );
    });
    app.click(cx, "settings-mcp-account-0");
    app.until(cx, |window, _| {
        window.find("settings-mcp-expose-label-note").label()
            == Some("No accounts available. Select at least one.")
    })
    .await;
    app.click(cx, "settings-mcp-account-1");
    app.until(cx, |window, _| {
        window.find("settings-mcp-account-1").checked() == Some(true)
    })
    .await;
    assert!(backend.asked().iter().any(|asked| matches!(
        asked,
        Asked::ChangeMcp(change) if change.expose == ["9001"] && change.hide.is_empty()
    )));
}

#[gpui_kit::test]
async fn the_agents_section_changes_the_mcp_settings_and_copies_what_a_client_needs(
    cx: &mut TestAppContext,
) {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    backend.script(|script| {
        script.mcp_key();
    });
    let app = at_the_settings(cx, backend.clone()).await;
    let system = app.system.clone();
    search(&app, cx, "mcp");
    app.until(cx, move |window, _| {
        window.try_find("settings-mcp-permissions").is_some()
    })
    .await;
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("settings-mcp").role(), Some(Role::Heading));
        assert!(window.try_find("settings-mcp-server-label-note").is_none());
        assert_eq!(
            window.find("settings-mcp-server-label").label(),
            Some("Server")
        );
        assert_eq!(
            window.find("settings-mcp-http-label-note").label(),
            Some("Not configured. Set an address under Advanced.")
        );
        for tile in [
            "settings-mcp-tile-claude",
            "settings-mcp-tile-chatgpt",
            "settings-mcp-tile-antigravity",
            "settings-mcp-tile-cursor",
            "settings-mcp-tile-grok-bot",
            "settings-mcp-tile-muse",
            "settings-mcp-tile-other",
        ] {
            assert!(window.try_find(tile).is_some(), "{tile}");
        }
        for gone in ["settings-mcp-tile-claude-code", "settings-mcp-tile-vscode"] {
            assert!(window.try_find(gone).is_none(), "{gone} is no tile");
        }
        let permissions = window.find("settings-mcp-permissions");
        assert_eq!(permissions.expanded(), Some(false));
        assert!(window.try_find("settings-mcp-follows").is_none(), "folded");
    });

    to_the_end(&app, cx);
    app.click(cx, "settings-mcp-permissions");
    app.until(cx, |window, _| {
        window.try_find("settings-mcp-follows").is_some()
    })
    .await;
    app.in_window(cx, |window, _| {
        for kind in ["settings-mcp-follows", "settings-mcp-likes"] {
            let switch = window.find(kind);
            assert_eq!(switch.role(), Some(Role::Switch));
            assert_eq!(switch.checked(), Some(false));
        }
        for gone in ["settings-mcp-card", "settings-mcp-accounts"] {
            assert!(window.try_find(gone).is_none(), "{gone} is no switch");
        }
        assert_eq!(window.find("settings-mcp-expose").expanded(), Some(false));
        assert_eq!(
            window.find("settings-mcp-chat").role(),
            Some(Role::RadioGroup)
        );
        assert!(
            window.try_find("settings-mcp-fewer").is_none(),
            "how many a day only while there are writes"
        );
    });
    bring(&app, cx, "settings-mcp-chat-lists");
    app.click(cx, "settings-mcp-chat-lists");
    assert!(backend.asked().iter().any(|asked| matches!(
        asked,
        Asked::ChangeMcp(change)
            if change.confirm_in_chat == Some(Some(snob_core::doc::mcp::ChatYes::Lists))
    )));
    bring(&app, cx, "settings-mcp-likes");
    app.click(cx, "settings-mcp-likes");
    app.until(cx, |window, _| {
        window.find("settings-mcp-likes").checked() == Some(true)
    })
    .await;
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("settings-mcp-follows").checked(), Some(false));
        assert_eq!(
            window.find("settings-mcp-permissions-label-note").label(),
            Some("Read and like reels.")
        );
    });
    assert!(backend.asked().iter().any(|asked| matches!(
        asked,
        Asked::ChangeMcp(change) if change.allow_likes == Some(true) && change.allow_follows.is_none()
    )));

    bring(&app, cx, "settings-mcp-may-follow-ask");
    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find("settings-mcp-may-follow-states").role(),
            Some(Role::RadioGroup)
        );
        assert_eq!(
            window.find("settings-mcp-may-follow-block").checked(),
            Some(true)
        );
        assert!(
            window
                .try_find("settings-mcp-may-like_reel-allow")
                .is_some()
        );
        for later in ["settings-mcp-may-like_post", "settings-mcp-may-save"] {
            assert!(
                window.try_find(later).is_none(),
                "{later}: what agents cannot do yet is left out"
            );
        }
    });
    app.click(cx, "settings-mcp-may-follow-ask");
    app.until(cx, |window, _| {
        window.find("settings-mcp-may-follow-ask").checked() == Some(true)
    })
    .await;
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("settings-mcp-follows").checked(), Some(true));
        for blocked in [
            "settings-mcp-may-unfollow-block",
            "settings-mcp-may-withdraw-block",
        ] {
            assert_eq!(window.find(blocked).checked(), Some(true), "{blocked}");
        }
    });
    assert!(backend.asked().iter().any(|asked| matches!(
        asked,
        Asked::ChangeMcp(change) if change.permissions
            == [(snob_core::doc::mcp::AgentAction::Follow, snob_core::doc::mcp::Permission::Ask)]
    )));

    again_at_the_settings(&app, cx).await;
    search(&app, cx, "writes a day");
    app.until(cx, |window, _| {
        window.try_find("settings-mcp-permissions").is_some()
    })
    .await;
    if app.in_window(cx, |window, _| {
        window.try_find("settings-mcp-fewer").is_none()
    }) {
        app.click(cx, "settings-mcp-permissions");
    }
    app.until(cx, |window, _| {
        window.try_find("settings-mcp-fewer").is_some()
    })
    .await;
    app.click(cx, "settings-mcp-fewer");
    app.until(cx, |window, _| {
        window
            .find("settings-mcp-writes-a-day-label-note")
            .label()
            .is_some_and(|said| said.starts_with("9 "))
    })
    .await;

    again_at_the_settings(&app, cx).await;
    search(&app, cx, "chatgpt");
    app.until(cx, |window, _| {
        window.try_find("settings-mcp-tile-chatgpt").is_some()
    })
    .await;
    app.click(cx, "settings-mcp-tile-chatgpt");
    app.until(cx, |window, _| {
        window.try_find("settings-mcp-connect-code").is_some()
    })
    .await;
    assert!(system.clipboard().is_none(), "nothing copied yet");
    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find("settings-mcp-connect").role(),
            Some(Role::Dialog)
        );
        assert_eq!(
            window.find("settings-mcp-connect-title").label(),
            Some("Connect ChatGPT")
        );
        let steps = window
            .find("settings-mcp-connect-steps")
            .label()
            .unwrap_or_default()
            .to_string();
        assert!(steps.contains("same configuration as Codex"), "{steps}");
        assert!(steps.contains("~/.codex/config.toml"), "{steps}");
    });
    app.click(cx, "settings-mcp-connect-copy");
    let copied = system.clone();
    app.until(cx, move |_, _| copied.clipboard().is_some())
        .await;
    assert!(system.clipboard().unwrap().contains("codex"));
    assert_eq!(app.label_of(cx, "announcements"), "Copied for ChatGPT.");
    app.press(cx, "escape");
    app.until(cx, |window, _| {
        window.try_find("settings-mcp-connect").is_none()
    })
    .await;

    app.click(cx, "settings-mcp-tile-claude");
    app.until(cx, |window, _| {
        window.try_find("settings-mcp-connect-code").is_some()
    })
    .await;
    app.click(cx, "settings-mcp-connect-claude-code");
    app.until(cx, |window, _| {
        window
            .try_find("settings-mcp-connect-code")
            .and_then(|code| code.label().map(|said| said.contains("claude mcp add")))
            == Some(true)
    })
    .await;
    app.click(cx, "settings-mcp-connect-copy");
    let copied = system.clone();
    app.until(cx, move |_, _| {
        copied.clipboard().is_some_and(|text| {
            text.starts_with("claude mcp add --transport stdio --scope user snob -- ")
        })
    })
    .await;
    assert!(backend.asked().contains(&Asked::McpClientConfig(
        snob_core::doc::mcp::McpClient::ClaudeCode
    )));
    app.click(cx, "settings-mcp-connect-close");
    app.until(cx, |window, _| {
        window.try_find("settings-mcp-connect").is_none()
    })
    .await;

    let (configs, clipboard) = (configs_asked(&backend), system.clipboard());
    app.click(cx, "settings-mcp-tile-grok-bot");
    app.until(cx, |window, _| {
        window.try_find("settings-mcp-connect").is_some()
    })
    .await;
    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find("settings-mcp-connect-title").label(),
            Some("Connect Grok Bot")
        );
        let steps = window
            .find("settings-mcp-connect-steps")
            .label()
            .unwrap_or_default()
            .to_string();
        assert!(steps.starts_with("Grok Bot requires"), "{steps}");
        assert!(steps.ends_with("and open this again."), "{steps}");
        assert_eq!(
            window.find("settings-mcp-connect-close").label(),
            Some("Close Connect Grok Bot"),
            "named apart from the window's own Close"
        );
        assert!(window.try_find("settings-mcp-connect-code").is_none());
        assert_eq!(
            window.find("settings-mcp-connect-copy").disabled(),
            Some(true)
        );
    });
    assert_eq!(configs_asked(&backend), configs, "none made for Grok Bot");
    assert_eq!(system.clipboard(), clipboard, "nothing copied");
    app.press(cx, "escape");
    app.until(cx, |window, _| {
        window.try_find("settings-mcp-connect").is_none()
    })
    .await;

    again_at_the_settings(&app, cx).await;
    search(&app, cx, "copy key");
    app.until(cx, |window, _| {
        window.try_find("settings-mcp-advanced").is_some()
    })
    .await;
    app.click(cx, "settings-mcp-advanced");
    app.until(cx, |window, _| {
        window.try_find("settings-mcp-copy-key").is_some()
    })
    .await;
    to_the_end(&app, cx);
    app.click(cx, "settings-mcp-copy-key");
    let copied = system.clone();
    app.until(cx, move |_, _| {
        copied
            .clipboard()
            .is_some_and(|text| text.starts_with("snob_mcp_"))
    })
    .await;
    app.in_window(cx, |window, _| {
        let note = window.find("settings-mcp-key-label-note");
        assert_eq!(note.label(), Some("Key copied."));
    });
    assert!(backend.asked().contains(&Asked::McpKey));

    to_the_end(&app, cx);
    app.click(cx, "settings-mcp-change-key");
    app.until(cx, |window, _| {
        window.try_find("mcp-key-question").is_some()
    })
    .await;
    app.click(cx, "mcp-key-confirm");
    let copied = system.clone();
    app.until(cx, move |_, _| {
        copied
            .clipboard()
            .is_some_and(|text| text.starts_with("snob_mcp_M1"))
    })
    .await;
    assert!(
        backend
            .asked()
            .contains(&Asked::NewMcpKey { replace: true })
    );
    app.in_window(cx, |window, _| {
        assert!(window.try_find("mcp-key-question").is_none());
        let note = window
            .find("settings-mcp-key-label-note")
            .label()
            .map(str::to_string);
        assert!(
            note.as_deref()
                .is_some_and(|said| said.starts_with("Key created and copied.")),
            "{note:?}"
        );
    });

    app.click(cx, "settings-mcp-revoke-key");
    app.until(cx, |window, _| {
        window.try_find("mcp-key-question").is_some()
    })
    .await;
    app.click(cx, "mcp-key-confirm");
    app.until(cx, |window, _| {
        window.try_find("settings-mcp-new-key").is_some()
    })
    .await;
    assert!(backend.asked().contains(&Asked::RevokeMcpKey));
}

#[gpui_kit::test]
async fn the_agents_section_keeps_an_address_to_serve_at(cx: &mut TestAppContext) {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    let app = at_the_settings(cx, backend.clone()).await;
    search(&app, cx, "listen address");
    app.until(cx, |window, _| {
        window.try_find("settings-mcp-advanced").is_some()
    })
    .await;
    app.click(cx, "settings-mcp-advanced");
    app.until(cx, |window, _| {
        window.try_find("settings-mcp-listen-input").is_some()
    })
    .await;

    bring(&app, cx, "settings-mcp-public-save");
    app.click(cx, "settings-mcp-public-input");
    app.in_window(cx, |window, cx| {
        window.input("http://snob.example.com/mcp", cx)
    });
    app.click(cx, "settings-mcp-public-save");
    app.until(cx, |window, _| {
        window.find("settings-mcp-public-label-note").label() == Some("Enter a valid HTTPS URL.")
    })
    .await;

    bring(&app, cx, "settings-mcp-listen-save");
    app.click(cx, "settings-mcp-listen-input");
    app.in_window(cx, |window, cx| window.input("127.0.0.1:8750", cx));
    app.click(cx, "settings-mcp-listen-save");
    app.until(cx, |window, _| {
        window.find("settings-mcp-listen-label-note").label()
            == Some("Serves at 127.0.0.1:8750 with \"snob mcp --listen\".")
    })
    .await;
    assert!(backend.asked().iter().any(|asked| matches!(
        asked,
        Asked::ChangeMcp(change) if change.listen == Some(Some("127.0.0.1:8750".into()))
    )));

    to_the_end(&app, cx);
    app.click(cx, "settings-mcp-new-key");
    let system = app.system.clone();
    app.until(cx, move |_, _| {
        system
            .clipboard()
            .is_some_and(|text| text.starts_with("snob_mcp_"))
    })
    .await;
    assert!(
        backend
            .asked()
            .contains(&Asked::NewMcpKey { replace: false })
    );
}

fn configs_asked(backend: &Scripted) -> usize {
    backend
        .asked()
        .iter()
        .filter(|asked| matches!(asked, Asked::McpClientConfig(_)))
        .count()
}

#[gpui_kit::test]
async fn a_remote_clients_dialog_shows_the_public_address_kept(cx: &mut TestAppContext) {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    let app = at_the_settings(cx, backend.clone()).await;
    let system = app.system.clone();
    search(&app, cx, "listen address");
    app.until(cx, |window, _| {
        window.try_find("settings-mcp-advanced").is_some()
    })
    .await;
    app.click(cx, "settings-mcp-advanced");
    app.until(cx, |window, _| {
        window.try_find("settings-mcp-public-input").is_some()
    })
    .await;
    bring(&app, cx, "settings-mcp-public-save");
    app.click(cx, "settings-mcp-public-input");
    app.in_window(cx, |window, cx| {
        window.input("https://snob.example.com/mcp", cx)
    });
    app.click(cx, "settings-mcp-public-save");
    app.until(cx, |_, _| {
        backend
            .asked()
            .iter()
            .any(|asked| matches!(asked, Asked::ChangeMcp(change) if change.public_url.is_some()))
    })
    .await;

    again_at_the_settings(&app, cx).await;
    search(&app, cx, "grok");
    app.until(cx, |window, _| {
        window.try_find("settings-mcp-tile-muse").is_some()
            && window.try_find("settings-mcp-copy-address").is_some()
    })
    .await;
    let configs = configs_asked(&backend);
    app.click(cx, "settings-mcp-tile-muse");
    app.until(cx, |window, _| {
        window.try_find("settings-mcp-connect-code").is_some()
    })
    .await;
    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find("settings-mcp-connect-title").label(),
            Some("Connect Muse")
        );
        let steps = window
            .find("settings-mcp-connect-steps")
            .label()
            .unwrap_or_default()
            .to_string();
        assert!(
            steps.starts_with("In Muse, add a custom connector"),
            "{steps}"
        );
        let code = window
            .find("settings-mcp-connect-code")
            .label()
            .map(str::to_string);
        assert!(
            code.as_deref()
                .is_some_and(|said| said.contains("https://snob.example.com")),
            "{code:?}"
        );
        assert_ne!(
            window.find("settings-mcp-connect-copy").disabled(),
            Some(true)
        );
    });
    assert!(system.clipboard().is_none(), "nothing copied yet");
    app.click(cx, "settings-mcp-connect-copy");
    let copied = system.clone();
    app.until(cx, move |_, _| copied.clipboard().is_some())
        .await;
    assert!(
        system
            .clipboard()
            .unwrap()
            .starts_with("https://snob.example.com"),
    );
    assert_eq!(configs_asked(&backend), configs);
    app.until(cx, |window, _| {
        window.find("settings-mcp-connect-copy").label() == Some("Copied")
    })
    .await;
    app.press(cx, "escape");
    app.until(cx, |window, _| {
        window.try_find("settings-mcp-connect").is_none()
    })
    .await;
}

#[gpui_kit::test]
async fn claude_code_with_no_command_is_told_to_add_the_configuration(cx: &mut TestAppContext) {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    backend.script(|script| {
        script.mcp_no_command();
    });
    let app = at_the_settings(cx, backend.clone()).await;
    search(&app, cx, "claude");
    app.until(cx, |window, _| {
        window.try_find("settings-mcp-tile-claude").is_some()
    })
    .await;
    app.click(cx, "settings-mcp-tile-claude");
    app.until(cx, |window, _| {
        window.try_find("settings-mcp-connect-code").is_some()
    })
    .await;
    app.click(cx, "settings-mcp-connect-claude-code");
    app.until(cx, |window, _| {
        window
            .find("settings-mcp-connect-steps")
            .label()
            .is_some_and(|said| said.starts_with("Add this to .mcp.json"))
    })
    .await;
    app.in_window(cx, |window, _| {
        let code = window
            .find("settings-mcp-connect-code")
            .label()
            .map(str::to_string);
        assert!(
            code.as_deref()
                .is_some_and(|said| !said.contains("claude mcp add")),
            "{code:?}"
        );
    });
}

async fn again_at_the_settings(app: &App, cx: &mut TestAppContext) {
    app.click(cx, "settings-close");
    assert!(!cx.read(|cx| app.shell.read(cx).settings_open()));
    app.press(cx, snob_desktop::ui::keys::SETTINGS.binding);
    app.until_settings(cx).await;
}

fn to_the_end(app: &App, cx: &mut TestAppContext) {
    app.in_window(cx, |window, cx| {
        window.scroll(
            "settings-list",
            ScrollDelta::Pixels(point(px(0.), px(-4000.))),
            cx,
        );
    });
}

fn bring(app: &App, cx: &mut TestAppContext, id: &'static str) {
    app.in_window(cx, |window, cx| {
        let list = window.find("settings-list").bounds();
        let found = window.find(id).bounds();
        let under = found.bottom() - list.bottom() + px(24.);
        let over = list.top() - found.top() + px(24.);
        let by = if under > px(0.) {
            -under
        } else if over > px(0.) {
            over
        } else {
            return;
        };
        window.scroll("settings-list", ScrollDelta::Pixels(point(px(0.), by)), cx);
    });
}

fn search(app: &App, cx: &mut TestAppContext, typed: &str) {
    app.click(cx, "settings-search");
    app.in_window(cx, |window, cx| window.input(typed, cx));
}

async fn at_the_settings(cx: &mut TestAppContext, backend: Scripted) -> App {
    let app = at_home(cx, backend).await;
    app.press(cx, snob_desktop::ui::keys::SETTINGS.binding);
    app.until_settings(cx).await;
    app
}

fn worn(app: &App, cx: &mut TestAppContext) -> (bool, &'static str) {
    app.in_window(cx, |_, cx| {
        let look = Look::now(cx);
        (look.scheme == Scheme::Dark, look.texts.language())
    })
}

#[gpui_kit::test]
async fn a_theme_chosen_is_worn_kept_and_not_moved_by_the_system_s(cx: &mut TestAppContext) {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    let app = at_the_settings(cx, backend.clone()).await;
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("settings-theme").role(), Some(Role::RadioGroup));
        let system = window.find("theme-system");
        assert_eq!(system.role(), Some(Role::RadioButton));
        assert_eq!(system.checked(), Some(true));
        assert_eq!(window.find("theme-dark").checked(), Some(false));
    });
    assert_eq!(worn(&app, cx), (false, "en"));

    app.click(cx, "theme-dark");
    assert_eq!(worn(&app, cx), (true, "en"));
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("theme-dark").checked(), Some(true));
        assert_eq!(window.find("theme-system").checked(), Some(false));
    });
    let chose_dark = Appearance {
        theme: ThemeChoice::Dark,
        language: None,
    };
    assert!(
        backend
            .asked()
            .contains(&Asked::RememberAppearance(chose_dark))
    );

    for dark in [false, true, false] {
        app.system.say(Event::Settings(Settings {
            dark,
            ..Settings::default()
        }));
        cx.run_until_parked();
        assert_eq!(worn(&app, cx), (true, "en"), "the system said dark: {dark}");
    }

    app.click(cx, "theme-system");
    assert_eq!(worn(&app, cx), (false, "en"), "the system's again");
}

#[gpui_kit::test]
async fn a_language_is_chosen_from_its_list_and_every_word_follows(cx: &mut TestAppContext) {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    let app = at_the_settings(cx, backend.clone()).await;
    app.in_window(cx, |window, _| {
        let field = window.find("settings-language");
        assert_eq!(field.role(), Some(Role::ComboBox));
        assert_eq!(field.label(), Some("Language: System language"));
        assert_eq!(field.expanded(), Some(false));
        assert!(window.try_find("settings-languages").is_none());
    });

    app.click(cx, "settings-language");
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("settings-language").expanded(), Some(true));
        assert_eq!(
            window.find("settings-languages").role(),
            Some(Role::ListBox)
        );
        assert_eq!(
            window.find(("settings-language-option", 0usize)).focused(),
            Some(true),
            "the one chosen is focused"
        );
        let field = window.find("settings-language").bounds();
        let list = window.find("settings-languages").bounds();
        assert!(list.top() >= field.bottom(), "{list:?} under {field:?}");
        let next = window.find("settings-start-with-system-label").bounds();
        assert!(list.bottom() > next.top(), "over the next line");
        let names: Vec<_> = (0..3usize)
            .map(|at| {
                let option = window.find(("settings-language-option", at));
                assert_eq!(option.role(), Some(Role::ListBoxOption));
                option.label().unwrap_or_default().to_string()
            })
            .collect();
        assert_eq!(names, ["System language", "English", "Espa\u{f1}ol"]);
    });
    app.press(cx, "escape");
    assert!(!shown(&app, cx, "settings-languages"));
    assert!(focused(&app, cx, "settings-language"));

    app.click(cx, "settings-language");
    assert!(shown(&app, cx, "settings-languages"));
    app.click(cx, "settings-app");
    assert!(!shown(&app, cx, "settings-languages"));
    assert_eq!(worn(&app, cx), (false, "en"));

    app.click(cx, "settings-language");
    app.in_window(cx, |window, cx| {
        window.click(("settings-language-option", 2usize), cx);
    });
    assert_eq!(worn(&app, cx), (false, "es"));
    assert_eq!(app.label_of(cx, "settings"), "Configuraci\u{f3}n");
    assert!(!shown(&app, cx, "settings-languages"));
    assert!(focused(&app, cx, "settings-language"));
    assert!(
        backend
            .asked()
            .contains(&Asked::RememberAppearance(Appearance {
                theme: ThemeChoice::System,
                language: Some("es".to_string()),
            }))
    );
}

#[gpui_kit::test]
async fn the_search_shows_the_settings_whose_words_hold_what_is_typed(cx: &mut TestAppContext) {
    let app = at_the_settings(cx, Scripted::with(vec![account(42, "me", true)])).await;
    app.click(cx, "settings-search");
    app.in_window(cx, |window, cx| window.input("DARK", cx));
    app.in_window(cx, |window, _| {
        assert!(window.try_find("settings-theme").is_some());
        assert!(window.try_find("settings-language").is_none());
        assert!(
            window.try_find("settings-storage").is_none(),
            "no row of it matches"
        );
    });

    app.in_window(cx, |window, cx| window.input(" printer", cx));
    assert_eq!(
        app.label_of(cx, "settings-none"),
        "No setting matches \u{201c}DARK printer\u{201d}"
    );
}

#[gpui_kit::test]
async fn what_is_kept_is_measured_and_clearing_the_cache_measures_again(cx: &mut TestAppContext) {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    backend.script(|script| {
        script.storage(
            &[
                (Kind::Databases, 2 * 1024 * 1024),
                (Kind::Cache, 3_250_586),
                (Kind::Update, 0),
            ],
            5 * 1024 * 1024,
        );
    });
    let app = at_the_settings(cx, backend.clone()).await;
    cx.run_until_parked();
    assert!(backend.asked().contains(&Asked::Storage));
    app.click(cx, "settings-category-storage");
    assert_eq!(
        app.label_of(cx, "settings-storage-total"),
        "snob keeps 5.1 MB on this computer"
    );
    app.in_window(cx, |window, _| {
        assert!(
            window.try_find("storage-update").is_none(),
            "nothing is kept there"
        );
        let disk = window.find("storage-disk");
        assert_eq!(disk.role(), Some(Role::Meter));
        assert_eq!(
            disk.label(),
            Some("Storage of 5 GB: 2.5 GB everything else, 5.1 MB snob, 2.5 GB free")
        );
        assert_eq!(
            window.find("storage-disk-snob").label(),
            Some("snob 5.1 MB")
        );
        assert_eq!(
            window.find("storage-account-0-sizes").label(),
            Some("History 5 MB \u{b7} Cache 5 MB")
        );
        assert_eq!(
            window.find("storage-account-0-clear").label(),
            Some("Clear the cache of @me")
        );
    });
    assert!(!disabled(&app, cx, "settings-clear-cache"));

    search(&app, cx, "cache");
    app.click(cx, "settings-clear-cache");
    app.until(cx, |window, _| {
        window
            .try_find("settings-accounts-note")
            .is_some_and(|note| note.label() == Some("3.1 MB freed"))
    })
    .await;
    cx.run_until_parked();
    let asked = backend.asked();
    let cleared_at = asked
        .iter()
        .position(|a| *a == Asked::ClearCache(None))
        .unwrap();
    assert!(
        asked[cleared_at..].contains(&Asked::Storage),
        "measured again: {asked:?}"
    );
    assert!(
        asked[cleared_at..].contains(&Asked::Load),
        "the accounts read again: {asked:?}"
    );
    assert_eq!(app.label_of(cx, "announcements"), "3.1 MB freed");
    assert!(
        disabled(&app, cx, "settings-clear-cache"),
        "nothing left to clear"
    );
    assert!(disabled(&app, cx, "storage-account-0-clear"));
}

#[gpui_kit::test]
async fn a_clearing_left_behind_runs_on_and_is_said_when_the_settings_are_back(
    cx: &mut TestAppContext,
) {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    backend.script(|script| {
        script.storage(&[(Kind::Cache, 3_250_586)], 1024 * 1024);
    });
    let app = at_the_settings(cx, backend.clone()).await;
    cx.run_until_parked();
    search(&app, cx, "cache");
    backend.hold_the_work();
    app.click(cx, "settings-clear-cache");
    assert!(shown(&app, cx, "settings-accounts-working"));

    again_at_the_settings(&app, cx).await;
    cx.run_until_parked();
    search(&app, cx, "cache");
    assert!(
        shown(&app, cx, "settings-accounts-working"),
        "still under way"
    );
    assert!(disabled(&app, cx, "settings-clear-cache"));

    backend.release();
    app.until(cx, |window, _| {
        window
            .try_find("settings-accounts-note")
            .is_some_and(|note| note.label() == Some("3.1 MB freed"))
    })
    .await;
    cx.run_until_parked();
    assert!(!shown(&app, cx, "settings-accounts-working"));
    assert_eq!(app.label_of(cx, "announcements"), "3.1 MB freed");
    let asked = backend.asked();
    let cleared_at = asked
        .iter()
        .position(|a| *a == Asked::ClearCache(None))
        .unwrap();
    assert_eq!(
        asked[cleared_at..]
            .iter()
            .filter(|a| **a == Asked::Storage)
            .count(),
        2,
        "measured when the settings came back and once it was done: {asked:?}"
    );
}

#[gpui_kit::test]
async fn deleting_history_asks_first_and_a_no_deletes_nothing(cx: &mut TestAppContext) {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    backend.script(|script| {
        script
            .storage(&[(Kind::Databases, 2 * 1024 * 1024)], 1024 * 1024)
            .left_behind(7, "gone", 2 * 1024 * 1024);
    });
    let app = at_the_settings(cx, backend.clone()).await;
    cx.run_until_parked();
    app.click(cx, "settings-category-storage");
    assert_eq!(
        app.label_of(cx, "storage-account-1-note"),
        "Not signed in: its data is still here"
    );
    search(&app, cx, "gone");

    app.click(cx, "storage-account-1-forget");
    assert_eq!(
        app.label_of(cx, "forget-title"),
        "Delete the history of @gone?"
    );
    assert!(app.label_of(cx, "forget-body").contains("can't be undone"));
    assert!(
        focused(&app, cx, "forget-cancel"),
        "on what changes nothing"
    );
    app.press(cx, "escape");
    assert!(!shown(&app, cx, "forget"));
    assert!(focused(&app, cx, "storage-account-1-forget"));
    app.click(cx, "storage-account-1-forget");
    app.click(cx, "forget-cancel");
    assert!(!shown(&app, cx, "forget"));
    cx.run_until_parked();
    assert!(
        !backend
            .asked()
            .iter()
            .any(|a| matches!(a, Asked::ForgetHistory(_))),
        "nothing deleted"
    );

    app.click(cx, "storage-account-1-forget");
    app.click(cx, "forget-confirm");
    app.until(cx, |window, _| {
        window
            .try_find("storage-account-1-note")
            .is_some_and(|note| note.label() == Some("2 MB freed"))
    })
    .await;
    cx.run_until_parked();
    let asked = backend.asked();
    let forgot_at = asked
        .iter()
        .position(|a| *a == Asked::ForgetHistory(Some(Pk::new(7))))
        .unwrap();
    assert!(
        asked[forgot_at..].contains(&Asked::Storage),
        "measured again"
    );
    assert!(
        asked[forgot_at..].contains(&Asked::Load),
        "accounts read again"
    );
    assert_eq!(app.label_of(cx, "announcements"), "2 MB freed");
}

#[gpui_kit::test]
async fn deleting_every_account_s_history_says_which_were_left_alone(cx: &mut TestAppContext) {
    let backend = Scripted::with(vec![account(42, "me", true), account(43, "other", false)]);
    backend.script(|script| {
        script
            .storage(&[(Kind::Databases, 2 * 1024 * 1024)], 1024 * 1024)
            .busy();
    });
    let app = at_the_settings(cx, backend.clone()).await;
    cx.run_until_parked();
    search(&app, cx, "delete all");
    app.click(cx, "settings-forget-all");
    assert_eq!(
        app.label_of(cx, "forget-title"),
        "Delete the history of every account?"
    );
    app.click(cx, "forget-confirm");
    app.until(cx, |window, _| {
        window
            .try_find("settings-accounts-note")
            .is_some_and(|note| note.label().is_some_and(|said| said.contains(": 2.")))
    })
    .await;
    assert!(backend.asked().contains(&Asked::ForgetHistory(None)));
}

#[gpui_kit::test]
async fn the_report_of_a_crash_is_offered_until_it_is_dismissed(cx: &mut TestAppContext) {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    backend.script(|script| {
        script.crash("panicked at src/main.rs:12\nsomething went wrong");
    });
    let app = at_home(cx, backend.clone()).await;

    assert_eq!(
        app.label_of(cx, "crash-title"),
        "snob closed unexpectedly last time"
    );
    assert!(!shown(&app, cx, "crash-report"));
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("crash-view").expanded(), Some(false));
    });

    app.click(cx, "crash-view");
    assert!(shown(&app, cx, "crash-report"));

    app.click(cx, "crash-copy");
    assert_eq!(
        app.system.clipboard().as_deref(),
        Some("panicked at src/main.rs:12\nsomething went wrong")
    );
    assert_eq!(app.label_of(cx, "announcements"), "Report copied");
    assert!(
        !backend.asked().contains(&Asked::CrashShown),
        "still offered"
    );

    app.click(cx, "crash-dismiss");
    assert!(!shown(&app, cx, "crash-title"));
    assert!(backend.asked().contains(&Asked::CrashShown));
    assert!(focused(&app, cx, "title"));
}

#[gpui_kit::test]
async fn the_crash_card_holds_the_export_offer_and_dismissing_it_answers_both(
    cx: &mut TestAppContext,
) {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    backend.script(|script| {
        script.crash("panicked at src/main.rs:12\nsomething went wrong");
        script.offer_waiting(snob_core::telemetry::OfferAfter::Crash);
    });
    let app = at_home(cx, backend.clone()).await;
    app.until(cx, |window, _| window.try_find("crash-export").is_some())
        .await;
    assert!(!shown(&app, cx, "offer"), "no dialog of its own");
    assert_eq!(app.label_of(cx, "crash-export"), "Export…");

    app.click(cx, "crash-dismiss");
    assert!(!shown(&app, cx, "crash-title"));
    assert!(!shown(&app, cx, "offer"), "the offer went with the card");
    let asked = backend.asked();
    assert!(asked.contains(&Asked::CrashShown));
    assert!(asked.contains(&Asked::OfferDismissed));
}

#[gpui_kit::test]
async fn no_two_controls_of_a_screen_share_a_name(cx: &mut TestAppContext) {
    let app = at_home(cx, two_accounts()).await;
    let unique = |app: &App, cx: &mut TestAppContext, what: &str| {
        app.in_window(cx, |window, _| {
            let mut names: Vec<String> = window
                .elements()
                .iter()
                .filter(|element| {
                    element.visible()
                        && matches!(
                            element.role(),
                            Some(Role::Button | Role::MenuItem | Role::Switch)
                        )
                })
                .map(|element| element.label().unwrap_or_default().to_string())
                .collect();
            assert!(
                names.iter().all(|name| !name.is_empty()),
                "{what}: {names:?}"
            );
            names.sort();
            let all = names.len();
            names.dedup();
            assert_eq!(names.len(), all, "{what}: a name is used twice");
        });
    };
    unique(&app, cx, "home");
    app.click(cx, "account");
    app.click(cx, "menu-switch");
    unique(&app, cx, "the menu");
    app.click(cx, "menu-settings");
    app.until_settings(cx).await;
    unique(&app, cx, "settings");
    for section in [
        "settings-category-mcp",
        "settings-category-diagnostics",
        "settings-category-storage",
        "settings-category-about",
        "settings-thanks-open",
    ] {
        app.click(cx, section);
        cx.run_until_parked();
        unique(&app, cx, section);
    }
}

fn woke() -> Event {
    Event::Woke {
        slept: Duration::from_secs(3600),
    }
}

#[gpui_kit::test]
async fn a_session_found_dead_while_the_app_is_open_asks_its_account_back(cx: &mut TestAppContext) {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    let app = open(cx, backend.clone());
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    assert_eq!(backend.session_checks(), 1, "asked about once it is home");

    backend.script(|script| {
        script.session_dies(account(42, "me", true).named);
    });
    app.system.say(woke());
    app.until_screen(cx, |screen| matches!(screen, Screen::Start { .. }))
        .await;

    assert_eq!(app.label_of(cx, "expired-photo"), "Profile picture of @me");
    assert!(
        app.system.notified().is_empty(),
        "somebody looking at the window needs no notification"
    );
}

#[gpui_kit::test]
async fn somebody_not_looking_is_told_by_the_system_that_the_session_expired(
    cx: &mut TestAppContext,
) {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    let app = open(cx, backend.clone());
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    VisualTestContext::from_window(app.window, cx).deactivate_window();

    backend.script(|script| {
        script.session_dies(account(42, "me", true).named);
    });
    app.system.say(woke());
    app.until_screen(cx, |screen| matches!(screen, Screen::Start { .. }))
        .await;

    let notified = app.system.notified();
    assert_eq!(notified.len(), 1, "{notified:?}");
    assert_eq!(notified[0].about, Notice::SessionExpired);
    assert_eq!(notified[0].title, "Your session has expired");
    assert_eq!(notified[0].body, "Sign in again as @me to keep using snob.");
}

#[gpui_kit::test]
async fn a_window_opened_starts_the_accounts_browser_once(cx: &mut TestAppContext) {
    let nobody = Scripted::with(Vec::new());
    let app = open(cx, nobody.clone());
    app.until_screen(cx, |screen| matches!(screen, Screen::Start { .. }))
        .await;
    assert_eq!(nobody.browser_starts(), 0, "nobody's browser to start");

    let backend = Scripted::with(vec![account(42, "me", true)]);
    let app = open(cx, backend.clone());
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    cx.run_until_parked();
    assert_eq!(backend.browser_starts(), 1, "started as the window opens");
    assert!(engine_is_up(&app, cx), "its browser answered");

    app.system.say(woke());
    cx.run_until_parked();
    assert_eq!(backend.session_checks(), 2);
    assert_eq!(backend.browser_starts(), 1, "a later check starts nothing");
}

async fn opened_offline(cx: &mut TestAppContext, backend: Scripted) -> App {
    let system = Simulated::new(Settings::default());
    system.say(Event::Online(false));
    let app = open_on(cx, backend, system);
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    cx.run_until_parked();
    assert_eq!(app.backend.session_checks(), 0, "nothing is sent offline");
    app
}

async fn switch_to(app: &App, cx: &mut TestAppContext, pk: u64) {
    app.click(cx, "account");
    app.click(cx, "menu-switch");
    app.in_window(cx, |window, cx| window.click(("menu-account", 0usize), cx));
    let shell = app.shell.clone();
    app.until(cx, move |_, cx| {
        shell
            .read(cx)
            .active()
            .is_some_and(|active| active.named.pk == pk.into())
    })
    .await;
}

#[gpui_kit::test]
async fn an_account_switched_to_before_the_network_starts_no_browser(cx: &mut TestAppContext) {
    let app = opened_offline(cx, two_accounts()).await;
    switch_to(&app, cx, 9001).await;
    switch_to(&app, cx, 42).await;

    app.system.say(Event::Online(true));
    cx.run_until_parked();
    assert_eq!(app.backend.session_checks(), 1, "asked once it is back");
    assert_eq!(app.backend.browser_starts(), 0, "and as a later check");
}

#[gpui_kit::test]
async fn an_account_signed_out_before_the_network_starts_no_browser(cx: &mut TestAppContext) {
    let app = opened_offline(cx, Scripted::with(vec![account(42, "me", true)])).await;
    app.click(cx, "account");
    app.click(cx, "menu-sign-out");
    app.click(cx, "sign-out-confirm");
    app.until_screen(cx, |screen| {
        matches!(screen, Screen::Start { back: false, .. })
    })
    .await;

    app.backend.script(|script| {
        script.accounts(vec![account(42, "me", true)]);
    });
    VisualTestContext::from_window(app.window, cx).deactivate_window();
    app.in_window(cx, |window, _| window.activate_window());
    app.until_screen(cx, |screen| *screen == Screen::Home).await;

    app.system.say(Event::Online(true));
    cx.run_until_parked();
    assert_eq!(app.backend.session_checks(), 1, "asked once it is back");
    assert_eq!(app.backend.browser_starts(), 0, "and as a later check");
}

fn engine_is_up(app: &App, cx: &mut TestAppContext) -> bool {
    app.shell.read_with(cx, |shell, _| shell.engine_is_up())
}

#[gpui_kit::test]
async fn a_browser_that_did_not_answer_the_opening_is_not_up(cx: &mut TestAppContext) {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    backend.script(|script| {
        script.browser_answers(false);
    });
    let app = open(cx, backend.clone());
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    cx.run_until_parked();
    assert_eq!(backend.browser_starts(), 1, "asked as the window opens");
    assert!(!engine_is_up(&app, cx), "nothing answered from a browser");
}

#[gpui_kit::test]
async fn the_session_is_not_asked_about_without_a_network_or_before_anybody_signed_in(
    cx: &mut TestAppContext,
) {
    let nobody = Scripted::with(Vec::new());
    let app = open(cx, nobody.clone());
    app.until_screen(cx, |screen| matches!(screen, Screen::Start { .. }))
        .await;
    app.system.say(woke());
    cx.run_until_parked();
    assert_eq!(
        nobody.session_checks(),
        0,
        "there is no session to ask about"
    );

    let backend = Scripted::with(vec![account(42, "me", true)]);
    let app = open(cx, backend.clone());
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    let before = backend.session_checks();
    app.system.say(Event::Online(false));
    app.system.say(woke());
    cx.run_until_parked();
    assert_eq!(backend.session_checks(), before, "nothing is sent offline");

    app.system.say(Event::Online(true));
    cx.run_until_parked();
    assert_eq!(
        backend.session_checks(),
        before + 1,
        "asked once it is back"
    );
}

#[gpui_kit::test]
async fn a_version_to_update_by_hand_is_said_by_the_system_to_somebody_not_looking(
    cx: &mut TestAppContext,
) {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    backend.script(|script| {
        script.update(Update::ByItsManager);
    });
    backend.hold();
    let app = open(cx, backend.clone());
    VisualTestContext::from_window(app.window, cx).deactivate_window();
    backend.release();
    app.until_screen(cx, |screen| *screen == Screen::Home).await;

    assert_eq!(
        app.shell.read_with(cx, |shell, _| shell.status().cloned()),
        Some(Status::UpdateAvailable)
    );
    let notified = app.system.notified();
    assert_eq!(notified.len(), 1, "{notified:?}");
    assert_eq!(notified[0].about, Notice::UpdateReady);
    assert_eq!(notified[0].title, "A new version of snob is available");
}

#[gpui_kit::test]
async fn the_app_rests_while_nobody_looks_and_nothing_moves_and_wakes_when_looked_at(
    cx: &mut TestAppContext,
) {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    let app = open(cx, backend.clone());
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    cx.executor().advance_clock(Duration::from_secs(60));
    cx.run_until_parked();
    assert!(!app.system.is_resting(), "looked at, it never rests");

    VisualTestContext::from_window(app.window, cx).deactivate_window();
    cx.executor().advance_clock(QUIET_FOR / 2);
    cx.run_until_parked();
    assert!(!app.system.is_resting(), "not before the quiet");
    cx.executor().advance_clock(QUIET_FOR);
    cx.run_until_parked();
    assert!(app.system.is_resting());

    cx.update_window(app.window, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
    assert!(!app.system.is_resting(), "awake as soon as it is looked at");
}

#[gpui_kit::test]
async fn a_frame_drawn_wakes_the_app_before_it_is_looked_at(cx: &mut TestAppContext) {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    let app = open(cx, backend.clone());
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    VisualTestContext::from_window(app.window, cx).deactivate_window();
    cx.executor().advance_clock(QUIET_FOR * 2);
    cx.run_until_parked();
    assert!(app.system.is_resting());

    app.in_window(cx, |_, _| ());
    assert!(!app.system.is_resting(), "the pointer over it, an answer");
    cx.executor().advance_clock(QUIET_FOR);
    cx.run_until_parked();
    assert!(app.system.is_resting(), "and it rests again once still");
}

fn picture_in(app: &App, cx: &mut TestAppContext, pk: u64) -> Option<f32> {
    app.in_window(cx, |_, _| ());
    app.shell.read_with(cx, |shell, _| {
        shell.pictures_shown().get(&Pk::new(pk)).copied()
    })
}

#[gpui_kit::test]
async fn a_picture_kept_is_drawn_at_once_and_a_new_one_comes_in(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("42.png");
    image::RgbaImage::from_pixel(8, 8, image::Rgba([200, 40, 120, 255]))
        .save(&file)
        .unwrap();
    let mut me = account(42, "me", true);
    me.picture = Some(file.clone());
    me.picture_kept_at = Some(UNIX_EPOCH + Duration::from_secs(1));
    let backend = Scripted::with(vec![me.clone()]);
    let app = open(cx, backend.clone());
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    cx.run_until_parked();
    assert_eq!(
        picture_in(&app, cx, 42),
        Some(1.0),
        "from the cache, at once"
    );

    image::RgbaImage::from_pixel(8, 8, image::Rgba([20, 140, 220, 255]))
        .save(&file)
        .unwrap();
    me.picture_kept_at = Some(UNIX_EPOCH + Duration::from_secs(2));
    backend.script(|script| {
        script.accounts(vec![me.clone()]);
    });
    app.system.say(woke());
    cx.run_until_parked();
    let coming = picture_in(&app, cx, 42).unwrap();
    assert!(coming < 1.0, "it comes in: {coming}");

    cx.executor().advance_clock(PICTURE_ARRIVES);
    cx.run_until_parked();
    assert_eq!(picture_in(&app, cx, 42), Some(1.0));
}

fn listed(app: &App, cx: &mut TestAppContext) -> (Vec<String>, Option<usize>) {
    app.in_window(cx, |window, _| {
        let mut names = Vec::new();
        let mut chosen = None;
        while let Some(row) = window.try_find(("palette-command", names.len())) {
            assert_eq!(row.role(), Some(Role::ListBoxOption));
            if row.selected() == Some(true) {
                chosen = Some(names.len());
            }
            names.push(row.label().unwrap_or_default().to_string());
        }
        (names, chosen)
    })
}

#[gpui_kit::test]
async fn the_palette_lists_what_the_screen_can_do_and_finds_it_by_typing(cx: &mut TestAppContext) {
    let app = at_home(cx, two_accounts()).await;
    assert!(!shown(&app, cx, "palette"));

    app.press(cx, snob_desktop::ui::keys::PALETTE.binding);
    app.in_window(cx, |window, _| {
        let palette = window.find("palette");
        assert_eq!(palette.role(), Some(Role::Dialog));
        assert_eq!(palette.label(), Some("Command palette"));
        assert!(
            palette
                .description()
                .is_some_and(|keys| keys.contains("Enter"))
        );
        assert_eq!(window.find("palette-commands").role(), Some(Role::ListBox));
    });
    assert_eq!(
        listed(&app, cx),
        (
            [
                "Search",
                "Reels",
                "Automations",
                "Settings",
                "Add account",
                "Switch to @someone",
                "Your profile",
                "Sign out",
                "Open the logs folder",
                "Copy the diagnostic report",
            ]
            .map(str::to_string)
            .to_vec(),
            Some(0)
        )
    );
    app.in_window(cx, |window, _| {
        for row in 0..10usize {
            let described = window
                .find(("palette-command", row))
                .description()
                .map(str::to_string);
            assert!(
                described.is_none_or(|said| !said.is_empty()),
                "row {row}: a note is left out, never said empty"
            );
        }
        let groups: Vec<_> = (0..4usize)
            .filter_map(|group| window.try_find(("palette-group", group)))
            .map(|group| {
                assert_eq!(group.role(), Some(Role::Group));
                group.label().unwrap_or_default().to_string()
            })
            .collect();
        assert_eq!(groups, ["Go to", "Account", "Diagnostics"]);
    });

    app.in_window(cx, |window, cx| window.input("aut", cx));
    assert_eq!(
        listed(&app, cx).0.first().map(String::as_str),
        Some("Automations")
    );
    assert!(
        app.in_window(cx, |window, _| window
            .try_find(("palette-group", 1usize))
            .is_none()),
        "no headings over a ranked list"
    );
    app.press(cx, "escape");
    app.press(cx, snob_desktop::ui::keys::PALETTE.binding);
    app.in_window(cx, |window, cx| window.input("file manager", cx));
    assert_eq!(
        listed(&app, cx),
        (vec!["Open the logs folder".to_string()], Some(0))
    );
    app.press(cx, "escape");
    app.press(cx, snob_desktop::ui::keys::PALETTE.binding);

    app.in_window(cx, |window, cx| window.input("LOGS open", cx));
    assert_eq!(
        listed(&app, cx),
        (vec!["Open the logs folder".to_string()], Some(0))
    );
    app.press(cx, "enter");
    assert!(!shown(&app, cx, "palette"), "doing a command closes it");
    assert_eq!(app.system.opened().len(), 1, "the logs folder was opened");

    app.press(cx, snob_desktop::ui::keys::PALETTE.binding);
    app.in_window(cx, |window, cx| window.input("nothing like this", cx));
    assert_eq!(listed(&app, cx), (Vec::new(), None));
    assert!(shown(&app, cx, "palette-empty"));
    app.press(cx, "enter");
    assert!(shown(&app, cx, "palette"), "there is nothing to do");
}

#[gpui_kit::test]
async fn the_palette_shows_six_rows_and_a_half_where_the_window_has_room_and_stays_inside_it(
    cx: &mut TestAppContext,
) {
    for text_scale in [1.0, 2.0] {
        let settings = Settings {
            text_scale,
            ..Settings::default()
        };
        let app = open_with(cx, two_accounts(), settings);
        app.until_screen(cx, |screen| *screen == Screen::Home).await;
        app.press(cx, snob_desktop::ui::keys::PALETTE.binding);
        app.in_window(cx, |window, _| {
            let list = window.find("palette-commands").bounds();
            let palette = window.find("palette").bounds();
            let first = window.find(("palette-command", 0usize)).bounds();
            let room = px(FOCUS_ROOM);
            let rows = px(48. * 6.5 * text_scale);
            let bottom = window.viewport_size().height;
            if palette.bottom() < bottom - px(40.) {
                assert_eq!(list.size.height - room * 2., rows, "at {text_scale}");
            } else {
                assert!(
                    list.size.height - room * 2. < rows,
                    "at {text_scale}: fewer rows where the window is too low"
                );
            }
            assert!(
                palette.bottom() <= bottom,
                "at {text_scale}: {palette:?} inside a window {bottom:?} tall"
            );
            assert_eq!(first.size.height * 6.5, rows, "at {text_scale}");
            assert_eq!(first.left() - list.left(), room, "at {text_scale}");
            assert_eq!(list.right() - first.right(), room, "at {text_scale}");
            let heading = px(28. * text_scale);
            assert_eq!(first.top() - list.top(), room + heading, "at {text_scale}");
        });
    }
}

#[gpui_kit::test]
async fn the_palette_keeps_the_chosen_row_in_sight(cx: &mut TestAppContext) {
    let app = at_home(cx, two_accounts()).await;
    cx.simulate_window_resize(app.window, size(px(800.), px(600.)));
    cx.run_until_parked();
    app.press(cx, snob_desktop::ui::keys::PALETTE.binding);
    let in_sight = |app: &App, cx: &mut TestAppContext, row: usize| {
        app.in_window(cx, |window, _| {
            let list = window.find("palette-commands").bounds();
            let chosen = window.find(("palette-command", row)).bounds();
            chosen.top() >= list.top() && chosen.bottom() <= list.bottom()
        })
    };
    assert!(!in_sight(&app, cx, 9), "the last row starts out of sight");
    for row in 1..=9 {
        app.press(cx, "down");
        assert_eq!(listed(&app, cx).1, Some(row));
        assert!(in_sight(&app, cx, row), "row {row}");
    }
    app.press(cx, "down");
    assert_eq!(listed(&app, cx).1, Some(0));
    assert!(in_sight(&app, cx, 0), "around the end, back to the top");
    app.press(cx, "up");
    assert!(in_sight(&app, cx, 9), "and around again");
}

#[gpui_kit::test]
async fn the_arrows_choose_in_the_palette_and_escape_hands_focus_back(cx: &mut TestAppContext) {
    let app = at_home(cx, Scripted::with(vec![account(42, "me", true)])).await;
    app.press(cx, snob_desktop::ui::keys::PALETTE.binding);
    let (names, chosen) = listed(&app, cx);
    assert_eq!(chosen, Some(0));

    app.press(cx, "down");
    assert_eq!(listed(&app, cx).1, Some(1));
    app.press(cx, "up");
    app.press(cx, "up");
    assert_eq!(listed(&app, cx).1, Some(names.len() - 1), "around the end");
    app.press(cx, "down");
    assert_eq!(listed(&app, cx).1, Some(0));

    app.press(cx, "escape");
    assert!(!shown(&app, cx, "palette"));
    assert!(focused(&app, cx, "title"), "back where it was");

    app.press(cx, snob_desktop::ui::keys::PALETTE.binding);
    app.press(cx, "down");
    app.press(cx, "down");
    app.press(cx, "enter");
    app.until_screen(cx, |screen| *screen == Screen::Automations)
        .await;
    assert!(!shown(&app, cx, "palette"));
}

#[gpui_kit::test]
async fn the_palette_offers_the_two_ways_in_the_settings_and_nothing_on_the_way(
    cx: &mut TestAppContext,
) {
    let backend = Scripted::with(Vec::new());
    backend.hold();
    let app = open(cx, backend.clone());
    app.press(cx, snob_desktop::ui::keys::PALETTE.binding);
    assert!(
        !shown(&app, cx, "palette"),
        "nothing to do under the splash"
    );
    backend.release();
    app.until_screen(cx, |screen| matches!(screen, Screen::Start { .. }))
        .await;

    app.press(cx, snob_desktop::ui::keys::PALETTE.binding);
    assert_eq!(
        listed(&app, cx).0,
        [
            "Sign in to Instagram",
            "Use your session ID (advanced)",
            "Settings",
            "Open the logs folder",
            "Copy the diagnostic report"
        ]
    );
    app.press(cx, "down");
    app.press(cx, "enter");
    app.until_screen(cx, |screen| *screen == Screen::Paste)
        .await;
    app.press(cx, snob_desktop::ui::keys::PALETTE.binding);
    assert!(!shown(&app, cx, "palette"));
}

#[gpui_kit::test]
async fn the_arrows_walk_the_menu_around_its_ends(cx: &mut TestAppContext) {
    let app = at_home(cx, Scripted::with(vec![account(42, "me", true)])).await;
    app.click(cx, "account");
    let items = [
        "menu-profile",
        "menu-add",
        "menu-palette",
        "menu-settings",
        "menu-sign-out",
    ];
    let on = |app: &App, cx: &mut TestAppContext| {
        items
            .iter()
            .position(|id| focused(app, cx, id))
            .map(|at| items[at])
    };

    app.press(cx, "down");
    assert_eq!(on(&app, cx), Some("menu-profile"));
    app.press(cx, "down");
    assert_eq!(on(&app, cx), Some("menu-add"));
    app.press(cx, "down");
    app.press(cx, "down");
    app.press(cx, "down");
    app.press(cx, "down");
    assert_eq!(on(&app, cx), Some("menu-profile"), "around the end");
    app.press(cx, "up");
    assert_eq!(on(&app, cx), Some("menu-sign-out"), "and back around it");
}

#[gpui_kit::test]
async fn the_rail_goes_to_each_section_and_says_which_one_the_app_is_in(cx: &mut TestAppContext) {
    let app = at_home(cx, Scripted::with(vec![account(42, "me", true)])).await;
    let chosen = |app: &App, cx: &mut TestAppContext| {
        app.in_window(cx, |window, _| {
            ["rail-home", "rail-reels", "rail-automations"]
                .into_iter()
                .filter(|id| window.find(*id).selected() == Some(true))
                .collect::<Vec<_>>()
        })
    };
    app.in_window(cx, |window, _| {
        for (id, name) in [
            ("rail-home", "Home"),
            ("rail-reels", "Reels"),
            ("rail-automations", "Automations"),
        ] {
            let button = window.find(id);
            assert_eq!(button.role(), Some(Role::Button));
            assert_eq!(button.label(), Some(name));
            let size = button.bounds().size;
            assert!(size.width >= px(24.) && size.height >= px(24.));
        }
    });
    assert_eq!(chosen(&app, cx), ["rail-home"]);

    app.click(cx, "rail-reels");
    app.until_screen(cx, |screen| *screen == Screen::Reels)
        .await;
    assert_eq!(app.title(cx), ("Reels".to_string(), true));
    assert_eq!(chosen(&app, cx), ["rail-reels"]);

    let mut presses = 0;
    while !focused(&app, cx, "rail-automations") {
        app.press(cx, "tab");
        presses += 1;
        assert!(presses < 10, "Tab never comes to the rail");
    }
    app.press(cx, "enter");
    app.until_screen(cx, |screen| *screen == Screen::Automations)
        .await;

    app.press(cx, snob_desktop::ui::keys::SETTINGS.binding);
    app.until_settings(cx).await;
    assert_eq!(chosen(&app, cx), ["rail-automations"]);
    app.press(cx, "escape");
    assert_eq!(
        cx.read(|cx| app.shell.read(cx).shown().clone()),
        Screen::Automations
    );
}

fn look_away_and_back(app: &App, cx: &mut TestAppContext) {
    VisualTestContext::from_window(app.window, cx).deactivate_window();
    app.in_window(cx, |window, _| window.activate_window());
    cx.run_until_parked();
}

fn search_kept(on: bool) -> Flags {
    let mut stored = Stored::default();
    stored.turn(Flag::Search, on);
    flags::resolve(Build::Development, &stored, &Env::default())
}

fn search_offered(app: &App, cx: &mut TestAppContext) -> (bool, bool) {
    let rail = shown(app, cx, "rail-search");
    app.press(cx, snob_desktop::ui::keys::PALETTE.binding);
    let palette = listed(app, cx).0.iter().any(|name| name == "Search");
    app.press(cx, "escape");
    assert!(!shown(app, cx, "palette"));
    (rail, palette)
}

#[gpui_kit::test]
async fn search_is_offered_with_the_flags_as_they_ship(cx: &mut TestAppContext) {
    let app = at_home(cx, Scripted::with(vec![account(42, "me", true)])).await;
    assert_eq!(search_offered(&app, cx), (true, true));
}

#[gpui_kit::test]
async fn with_its_flag_on_search_is_on_the_rail_in_the_palette_and_reached(
    cx: &mut TestAppContext,
) {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    backend.script(|script| {
        script.flags(search_kept(true));
    });
    let app = at_home(cx, backend).await;
    assert_eq!(search_offered(&app, cx), (true, true));
    app.in_window(cx, |window, _| {
        let tops: Vec<_> = ["rail-home", "rail-search", "rail-reels"]
            .map(|id| window.find(id).bounds().top())
            .to_vec();
        assert!(tops.is_sorted(), "in the rail's order: {tops:?}");
    });
    app.click(cx, "rail-search");
    app.until_screen(cx, |screen| *screen == Screen::Search)
        .await;
    assert_eq!(app.title(cx), ("Search".to_string(), true));
}

#[gpui_kit::test]
async fn a_flag_changed_meanwhile_is_followed_when_the_window_is_looked_at_again(
    cx: &mut TestAppContext,
) {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    backend.script(|script| {
        script.flags(search_kept(false));
    });
    let app = at_home(cx, backend.clone()).await;
    assert_eq!(search_offered(&app, cx), (false, false));

    backend.script(|script| {
        script.flags(search_kept(true));
    });
    look_away_and_back(&app, cx);
    assert_eq!(search_offered(&app, cx), (true, true));
    app.click(cx, "rail-search");
    app.until_screen(cx, |screen| *screen == Screen::Search)
        .await;

    backend.script(|script| {
        script.flags(search_kept(false));
    });
    look_away_and_back(&app, cx);
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    assert_eq!(search_offered(&app, cx), (false, false));
}

#[gpui_kit::test]
async fn what_the_command_line_did_meanwhile_is_found_when_the_window_is_looked_at_again(
    cx: &mut TestAppContext,
) {
    let backend = Scripted::with(Vec::new());
    let app = open(cx, backend.clone());
    app.until_screen(cx, |screen| matches!(screen, Screen::Start { .. }))
        .await;

    backend.script(|script| {
        script.accounts(vec![account(42, "me", true)]);
    });
    look_away_and_back(&app, cx);
    app.until_screen(cx, |screen| matches!(screen, Screen::Welcome(_)))
        .await;
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    assert_eq!(app.label_of(cx, "account-photo"), "Profile picture of @me");

    backend.script(|script| {
        script.accounts(vec![
            account(9001, "someone", true),
            account(42, "me", false),
        ]);
    });
    look_away_and_back(&app, cx);
    assert_eq!(
        app.label_of(cx, "account-photo"),
        "Profile picture of @someone"
    );
    assert_eq!(app.label_of(cx, "announcements"), "Now using @someone");
    assert_eq!(
        app.shell.read_with(cx, |shell, _| shell.shown().clone()),
        Screen::Home
    );

    backend.script(|script| {
        script.accounts(Vec::new());
    });
    look_away_and_back(&app, cx);
    app.until_screen(cx, |screen| matches!(screen, Screen::Start { .. }))
        .await;
    assert!(!shown(&app, cx, "account"));
}

#[gpui_kit::test]
async fn looking_again_changes_nothing_while_an_account_is_being_added(cx: &mut TestAppContext) {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    let app = at_home(cx, backend.clone()).await;
    app.click(cx, "account");
    app.click(cx, "menu-add");
    app.until_screen(cx, |screen| matches!(screen, Screen::Start { .. }))
        .await;
    let before = backend.asked().len();

    look_away_and_back(&app, cx);
    assert_eq!(backend.asked().len(), before, "nothing is read again");
    assert!(matches!(
        app.shell.read_with(cx, |shell, _| shell.shown().clone()),
        Screen::Start { back: true, .. }
    ));
}

#[gpui_kit::test]
async fn the_app_section_turns_incognito_off_and_on(cx: &mut TestAppContext) {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    let app = at_the_settings(cx, backend.clone()).await;
    cx.run_until_parked();
    let checked = |app: &App, cx: &mut TestAppContext| {
        app.in_window(cx, |window, _| {
            let switch = window.find("settings-incognito");
            assert_eq!(switch.role(), Some(Role::Switch));
            assert_eq!(switch.label(), Some("Incognito"));
            switch.checked()
        })
    };
    assert_eq!(checked(&app, cx), Some(true));

    app.click(cx, "settings-incognito");
    cx.run_until_parked();
    assert!(backend.asked().contains(&Asked::RememberIncognito(false)));
    assert_eq!(checked(&app, cx), Some(false));

    app.click(cx, "settings-incognito");
    cx.run_until_parked();
    assert!(backend.asked().contains(&Asked::RememberIncognito(true)));
    assert_eq!(checked(&app, cx), Some(true));
}

#[gpui_kit::test]
async fn the_app_section_turns_starting_with_the_system_and_the_tray_on_and_off(
    cx: &mut TestAppContext,
) {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    let app = at_the_settings(cx, backend.clone()).await;
    cx.run_until_parked();
    app.in_window(cx, |window, _| {
        assert!(window.try_find("settings-schedules").is_none(), "gone");
        let start = window.find("settings-start-with-system");
        assert_eq!(start.role(), Some(Role::Switch));
        assert_eq!(start.label(), Some("Start with the system"));
        let tray = window.find("settings-keep-in-tray");
        assert_eq!(tray.role(), Some(Role::Switch));
        let label = if cfg!(target_os = "macos") {
            "Show only in the menu bar when the window closes"
        } else {
            "Keep running when the window closes"
        };
        assert_eq!(tray.label(), Some(label));
    });
    let toggled = |app: &App, cx: &mut TestAppContext, id: &'static str| {
        app.in_window(cx, |window, _| window.find(id).checked())
    };
    assert_eq!(toggled(&app, cx, "settings-start-with-system"), Some(false));
    assert_eq!(toggled(&app, cx, "settings-keep-in-tray"), Some(true));

    app.click(cx, "settings-start-with-system");
    cx.run_until_parked();
    app.click(cx, "settings-keep-in-tray");
    cx.run_until_parked();
    assert!(backend.asked().contains(&Asked::StartWithSystem(true)));
    assert!(backend.asked().contains(&Asked::RememberKeepsInTray(false)));
    assert_eq!(toggled(&app, cx, "settings-start-with-system"), Some(true));
    assert_eq!(toggled(&app, cx, "settings-keep-in-tray"), Some(false));

    search(&app, cx, "bandeja");
    cx.run_until_parked();
    app.in_window(cx, |window, _| {
        assert!(
            window.try_find("settings-keep-in-tray").is_none(),
            "English words only"
        );
    });
}

#[gpui_kit::test]
async fn a_session_found_dead_offers_the_other_accounts_kept(cx: &mut TestAppContext) {
    let backend = Scripted::with(vec![
        account(42, "me", true),
        account(9001, "someone", false),
    ]);
    let app = open(cx, backend.clone());
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    backend.script(|script| {
        script.session_dies(account(42, "me", true).named);
    });
    app.system.say(woke());
    app.until_screen(cx, |screen| matches!(screen, Screen::Start { .. }))
        .await;
    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find(("start-use-account", 0usize)).label(),
            Some("Use @someone")
        );
    });
    app.in_window(cx, |window, cx| {
        window.click(("start-use-account", 0usize), cx)
    });
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    let shell = app.shell.clone();
    app.until(cx, move |_, cx| {
        shell
            .read(cx)
            .active()
            .is_some_and(|active| active.named.pk == 9001.into())
    })
    .await;
}
