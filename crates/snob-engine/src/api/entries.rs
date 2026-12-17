//! Every use case's spec and the path a front names it by, for the guard
//! that holds each front to the use cases it offers (`tests/parity.rs`).

use super::{Spec, UseCase};
use super::{
    accounts, app, automations, content, flags, history, jobs, lists, mcp, media, telemetry, writes,
};

/// One use case, as the parity guard reads it.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    pub spec: &'static Spec,
    type_name: &'static str,
}

impl Entry {
    pub fn of<U: UseCase>() -> Self {
        Self {
            spec: &const { U::SPEC },
            type_name: std::any::type_name::<U>(),
        }
    }

    /// `api::<area>::<Type>`, as a front names the use case at its call
    /// site: the type's path without its crate and without its file.
    pub fn path(&self) -> String {
        let segments: Vec<&str> = self.type_name.split("::").collect();
        match segments.as_slice() {
            [_, "api", area, _, name] => format!("api::{area}::{name}"),
            _ => self.type_name.to_string(),
        }
    }
}

/// Every use case there is.
pub fn entries() -> Vec<Entry> {
    [
        Entry::of::<accounts::Accounts>(),
        Entry::of::<accounts::Purge>(),
        Entry::of::<accounts::SignIn>(),
        Entry::of::<accounts::SignOut>(),
        Entry::of::<accounts::Status>(),
        Entry::of::<accounts::Storage>(),
        Entry::of::<accounts::UseAccount>(),
        Entry::of::<accounts::Whoami>(),
        Entry::of::<app::Settings>(),
        Entry::of::<automations::AutomationEdit>(),
        Entry::of::<automations::AutomationInspect>(),
        Entry::of::<automations::AutomationLibrary>(),
        Entry::of::<automations::AutomationsDue>(),
        Entry::of::<automations::AutomationsList>(),
        Entry::of::<automations::AutomationStart>(),
        Entry::of::<automations::WatchDiff>(),
        Entry::of::<automations::WatchStatus>(),
        Entry::of::<content::HomeFeed>(),
        Entry::of::<content::Likers>(),
        Entry::of::<content::Post>(),
        Entry::of::<content::PostViewer>(),
        Entry::of::<content::Posts>(),
        Entry::of::<content::Profile>(),
        Entry::of::<content::ProfilePage>(),
        Entry::of::<flags::FlagChange>(),
        Entry::of::<flags::Flags>(),
        Entry::of::<history::Changes>(),
        Entry::of::<history::Scans>(),
        Entry::of::<history::Snapshots>(),
        Entry::of::<jobs::JobCancel>(),
        Entry::of::<jobs::JobList>(),
        Entry::of::<jobs::JobShow>(),
        Entry::of::<jobs::JobStart>(),
        Entry::of::<lists::DryRun>(),
        Entry::of::<lists::ImportDyi>(),
        Entry::of::<lists::List>(),
        Entry::of::<lists::Scan>(),
        Entry::of::<lists::StoredList>(),
        Entry::of::<lists::StoredScan>(),
        Entry::of::<mcp::ClientConfig>(),
        Entry::of::<mcp::GrantChange>(),
        Entry::of::<mcp::Grants>(),
        Entry::of::<mcp::Key>(),
        Entry::of::<mcp::KeyChange>(),
        Entry::of::<mcp::Settings>(),
        Entry::of::<media::DownloadHighlightTray>(),
        Entry::of::<media::DownloadHighlights>(),
        Entry::of::<media::DownloadPost>(),
        Entry::of::<media::DownloadPosts>(),
        Entry::of::<media::DownloadStories>(),
        Entry::of::<media::Fetch>(),
        Entry::of::<media::Highlights>(),
        Entry::of::<media::KeepStory>(),
        Entry::of::<media::Pfp>(),
        Entry::of::<media::Stories>(),
        Entry::of::<media::StoriesTray>(),
        Entry::of::<media::StoryViewer>(),
        Entry::of::<telemetry::Export>(),
        Entry::of::<telemetry::Preview>(),
        Entry::of::<telemetry::Recorded>(),
        Entry::of::<telemetry::Settings>(),
        Entry::of::<writes::Card>(),
        Entry::of::<writes::Follow>(),
        Entry::of::<writes::Like>(),
        Entry::of::<writes::LikePost>(),
        Entry::of::<writes::LikeStory>(),
        Entry::of::<writes::SavePost>(),
        Entry::of::<writes::Repost>(),
    ]
    .to_vec()
}

#[cfg(test)]
mod tests {
    use super::super::{Cx, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};
    use super::Entry;

    #[derive(Debug)]
    pub struct Nothing;

    impl snob_core::doc::Document for Nothing {
        const NAME: &'static str = "nothing";
        fn to_json(&self) -> serde_json::Value {
            serde_json::Value::Null
        }
    }

    mod area {
        pub struct Probe;
    }

    impl UseCase for area::Probe {
        const SPEC: Spec = Spec {
            name: "probe",
            sends: Sends::Nothing,
            held: WhenHeld::Answer,
            fronts: Fronts {
                app: Offer::No("a probe"),
                ..Fronts::ALL
            },
        };
        type Request = ();
        type Out = Nothing;
        fn run(_: Cx, _: ()) -> Run<Nothing> {
            Box::pin(async { Ok(Nothing) })
        }
    }

    /// The markers AGENTS.md keeps the list between.
    const OPENS: &str = "  <!-- api::entries() -->\n";
    const CLOSES: &str = "  <!-- end of api::entries() -->\n";

    /// Every use case, as AGENTS.md lists them: by area, each area's types
    /// in order, wrapped as the file is.
    fn as_agents_lists_them() -> String {
        let mut areas = std::collections::BTreeMap::<String, Vec<String>>::new();
        for entry in super::entries() {
            let path = entry.path();
            let mut segments = path.split("::").skip(1);
            let (Some(area), Some(name)) = (segments.next(), segments.next()) else {
                panic!("{path} is not api::<area>::<Type>");
            };
            areas
                .entry(area.to_string())
                .or_default()
                .push(name.to_string());
        }
        let groups: Vec<String> = areas
            .into_iter()
            .map(|(area, mut names)| {
                names.sort();
                format!("`{area}::{{{}}}`", names.join(", "))
            })
            .collect();
        let mut lines = vec![String::from("  ")];
        for (i, group) in groups.iter().enumerate() {
            let word = if i + 1 == groups.len() {
                format!("{group}.")
            } else {
                format!("{group},")
            };
            let line = lines.last_mut().expect("one line at least");
            if line.len() > 2 && line.len() + 1 + word.len() > 90 {
                lines.push(format!("  {word}"));
            } else {
                if line.len() > 2 {
                    line.push(' ');
                }
                line.push_str(&word);
            }
        }
        lines.iter().map(|line| format!("{line}\n")).collect()
    }

    /// AGENTS.md lists the use cases there are, as `entries()` does, so the
    /// index an agent reads first never says an action has moved when it has
    /// not. `UPDATE_AGENTS_MD=1` writes the list in.
    #[test]
    fn agents_md_lists_every_use_case_there_is() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../AGENTS.md");
        let agents = std::fs::read_to_string(&path).expect("AGENTS.md reads");
        let start = agents
            .find(OPENS)
            .expect("AGENTS.md has the opening marker")
            + OPENS.len();
        let end = start
            + agents[start..]
                .find(CLOSES)
                .expect("AGENTS.md has the closing marker");
        let listed = as_agents_lists_them();
        if agents[start..end] == listed {
            return;
        }
        if std::env::var_os("UPDATE_AGENTS_MD").is_some() {
            let written = format!("{}{listed}{}", &agents[..start], &agents[end..]);
            std::fs::write(&path, written).expect("AGENTS.md is written");
            return;
        }
        panic!(
            "AGENTS.md lists other use cases than api::entries(); run this test again with \
             UPDATE_AGENTS_MD=1, or put this between its markers:\n{listed}"
        );
    }

    /// Each use case is recorded under its own name, and the vocabulary has
    /// no name of one that is not there: a new use case needs its token in
    /// `snob_core::telemetry::Case`.
    #[test]
    fn every_use_case_has_its_telemetry_name() {
        let mut named: Vec<&str> = super::entries()
            .iter()
            .map(|entry| {
                let case = snob_core::telemetry::Case::parse(entry.spec.name);
                assert!(case.is_some(), "{} has no telemetry name", entry.spec.name);
                entry.spec.name
            })
            .collect();
        named.sort_unstable();
        let mut tokens = snob_core::telemetry::Case::TOKENS.to_vec();
        tokens.sort_unstable();
        assert_eq!(named, tokens, "Case names a use case that is not there");
    }

    #[test]
    fn a_use_case_is_named_by_its_area_and_its_type() {
        let entry = Entry::of::<area::Probe>();
        assert_eq!(entry.spec, &<area::Probe as UseCase>::SPEC);
        assert_eq!(
            std::any::type_name::<area::Probe>(),
            "snob_engine::api::entries::tests::area::Probe"
        );
        assert_eq!(
            entry.path(),
            "snob_engine::api::entries::tests::area::Probe"
        );
        let in_a_file = Entry {
            type_name: "snob_engine::api::content::profile::Profile",
            ..entry
        };
        assert_eq!(in_a_file.path(), "api::content::Profile");
    }
}
