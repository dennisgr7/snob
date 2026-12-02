//! "Notify me": a notification on this computer with what a run found, sent
//! by the process that runs the automation (`snob watch once`), and only
//! when it found something.
//!
//! **What the system already has, and no dependency**: `notify-send` on
//! Linux and the BSDs, `osascript` on macOS, each started with its words as
//! arguments, never through a shell. Windows shows a toast only through
//! WinRT, which nothing in the tree binds, so there the step is not
//! available ([`available`]) and a run says so in its log.

use std::process::{Command, Stdio};

use anyhow::{Result, bail};
use snob_core::model::printable;

/// The most characters of a summary a notification shows: what the
/// notification centers of macOS and GNOME show before they cut a body.
const MOST: usize = 300;

/// Whether this computer can show one.
pub fn available() -> bool {
    if cfg!(target_os = "macos") {
        return true;
    }
    if cfg!(windows) {
        return false;
    }
    std::env::var_os("PATH").is_some_and(|path| {
        std::env::split_paths(&path).any(|dir| dir.join("notify-send").is_file())
    })
}

/// The words a notification of `automation` shows: its name, and the
/// summary's lines cut to [`MOST`] characters.
pub fn words(automation: &str, lines: &[String]) -> (String, String) {
    let title = format!("snob: {}", printable(automation));
    let mut body: String = lines
        .iter()
        .map(|line| printable(line))
        .collect::<Vec<_>>()
        .join("\n");
    if body.chars().count() > MOST {
        body = body.chars().take(MOST - 1).collect::<String>() + "…";
    }
    (title, body)
}

/// Shows `title` and `body`, waiting for the command that shows it.
pub fn show(title: &str, body: &str) -> Result<()> {
    let mut command = if cfg!(target_os = "macos") {
        let mut command = Command::new("osascript");
        command.args([
            "-e",
            "on run argv",
            "-e",
            "display notification (item 2 of argv) with title (item 1 of argv)",
            "-e",
            "end run",
            title,
            body,
        ]);
        command
    } else if cfg!(windows) {
        bail!("this system shows no notification snob can send");
    } else {
        let mut command = Command::new("notify-send");
        command.args(["--app-name=snob", "--", title, body]);
        command
    };
    let status = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if !status.success() {
        bail!("the notification was not shown ({status})");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_summary_is_cut_and_another_person_s_words_are_made_printable() {
        let lines = vec!["x".repeat(400), "evil\u{202e}name".to_string()];
        let (title, body) = words("Mine\u{200b}", &lines);
        assert_eq!(title, "snob: Mine");
        assert_eq!(body.chars().count(), MOST);
        assert!(body.ends_with('…'));
        let (_, short) = words("Mine", &lines[1..]);
        assert_eq!(short, "evilname");
    }
}
