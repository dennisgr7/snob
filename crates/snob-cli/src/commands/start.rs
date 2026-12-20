use anyhow::Result;
use snob_core::outcome::Outcome;
use snob_engine::actions::history;
use snob_engine::foundations::sentences;
use snob_engine::local::paths::AppPaths;
use snob_engine::session::account::{self, Registry};

pub fn run(paths: &AppPaths, flag: Option<&str>, env: Option<&str>) -> Result<Outcome> {
    crate::ui::say!("{}", screen(paths, flag, env));
    Ok(Outcome::Ok)
}

fn screen(paths: &AppPaths, flag: Option<&str>, env: Option<&str>) -> String {
    let mut out = String::from("snob's command line: Instagram from the terminal.\n\n");
    let registry = Registry::load(paths).unwrap_or_default();
    let account = account::resolve(flag, env, &registry).ok();
    match &account {
        Some(viewer) => {
            out.push_str(&format!("Signed in here as {}.\n", viewer.label()));
            out.push_str(&stored_lists(paths, viewer.pk));
        }
        None if registry.accounts.is_empty() => {
            out.push_str("Nobody is signed in on this computer yet.\n");
        }
        None => {
            out.push_str("Several accounts are signed in here; \"snob account list\" names them.\n")
        }
    }

    out.push_str("\nStart here:\n");
    let mut lines: Vec<(&str, &str)> = Vec::new();
    if account.is_none() {
        lines.push(("snob login", "sign in, in a browser window snob opens"));
    }
    lines.extend([
        (
            "snob scan",
            "read your followers and following once, and cross them",
        ),
        (
            "snob unfollowers",
            "the accounts you follow that do not follow you back",
        ),
        (
            "snob fans",
            "the accounts that follow you that you do not follow back",
        ),
        (
            "snob profile NAME",
            "an account's card: stories, highlights, posts",
        ),
        ("snob status", "where your account stands; sends nothing"),
        ("snob --help", "every command"),
    ]);
    let width = lines
        .iter()
        .map(|(command, _)| command.len())
        .max()
        .unwrap_or(0);
    for (command, what) in lines {
        out.push_str(&format!("  {command:width$}  {what}\n"));
    }
    out.pop();
    out
}

fn stored_lists(paths: &AppPaths, pk: snob_core::Pk) -> String {
    let account = paths.account(pk);
    let Ok(lists) = history::latest_complete_lists(&account, pk) else {
        return "No list is stored yet.\n".to_string();
    };
    let mut lines = String::new();
    for (kind, count, taken_at) in lists {
        lines.push_str(&format!(
            "Stored: your {}, {} accounts, read {}.\n",
            kind.as_str(),
            count,
            sentences::stored_on(taken_at),
        ));
    }
    if lines.is_empty() {
        "No list is stored yet.\n".to_string()
    } else {
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_nobody_signed_in_the_screen_starts_with_login_and_lists_no_hidden_command() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(dir.path());
        let text = screen(&paths, None, None);
        assert!(text.contains("Nobody is signed in"), "{text}");
        assert!(text.contains("snob login"), "{text}");
        assert!(text.contains("snob scan"), "{text}");
        assert!(!text.contains("__"), "{text}");
    }

    #[test]
    fn the_screen_writes_nothing_where_nothing_was() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("data");
        let paths = AppPaths::rooted_at(&root);
        let _ = screen(&paths, None, None);
        assert!(!root.exists());
    }
}
