//! Every use case's spec and the path a front names it by, for the guard
//! that holds each front to the use cases it offers (`tests/parity.rs`).

use super::{Spec, UseCase};
use super::{accounts, automations, content, history, jobs, lists, mcp, media, writes};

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
        accounts::accounts::entry(),
        accounts::purge::entry(),
        accounts::sign_out::entry(),
        accounts::status::entry(),
        accounts::storage::entry(),
        accounts::use_account::entry(),
        accounts::whoami::entry(),
        automations::list::entry(),
        automations::start::entry(),
        content::likers::entry(),
        content::post::entry(),
        content::posts::entry(),
        content::profile::entry(),
        content::profile_page::entry(),
        history::changes::entry(),
        history::scans::entry(),
        history::snapshots::entry(),
        jobs::cancel::entry(),
        jobs::list::entry(),
        jobs::show::entry(),
        lists::dry_run::entry(),
        lists::list::entry(),
        lists::scan::entry(),
        lists::stored_list::entry(),
        lists::stored_scan::entry(),
        mcp::client_config::entry(),
        mcp::key::entry(),
        mcp::settings::entry(),
        media::download_highlights::entry(),
        media::download_post::entry(),
        media::download_stories::entry(),
        media::fetch::entry(),
        media::highlights::entry(),
        media::pfp::entry(),
        media::stories::entry(),
        writes::card::entry(),
        writes::follow::entry(),
        writes::like::entry(),
    ]
    .into_iter()
    .flatten()
    .collect()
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
