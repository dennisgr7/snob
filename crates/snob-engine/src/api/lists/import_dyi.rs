//! `import dyi`: Instagram's "Download your information" archive read for
//! the relationships the live lists give (`actions::import`), told as one
//! document (`doc::import::Imported`). **It sends nothing, stores nothing
//! and reads no account's files.**

use std::path::PathBuf;

use serde::Serialize;
use snob_core::doc::import::{Counts, Imported};

use crate::actions::import;
use crate::api::{Cx, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld, Who};

pub struct ImportDyi;

/// The archive Instagram sent, or the folder it was extracted into.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Request {
    pub path: PathBuf,
}

impl UseCase for ImportDyi {
    const SPEC: Spec = Spec {
        name: "import_dyi",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::No("its argument is a path, and an agent never names a file"),
            app: Offer::No("no screen of the app takes an archive to read yet"),
        },
    };
    type Request = Request;
    type Out = Imported;

    /// It reads no account's files.
    fn who(_: &Request, _: Who) -> Who {
        Who::Nobody
    }

    fn run(_: Cx, request: Request) -> Run<Imported> {
        Box::pin(async move {
            let (form, analysis) = tokio::task::spawn_blocking(move || import::read(&request.path))
                .await
                .map_err(anyhow::Error::from)??;
            Ok(Imported {
                source: "dyi",
                counts: Counts {
                    followers: analysis.followers,
                    following: analysis.following,
                    friends: analysis.friends.len(),
                    fans: analysis.fans.len(),
                    unfollowers: analysis.unfollowers.len(),
                },
                unfollowers: analysis.unfollowers,
                fans: analysis.fans,
                friends: analysis.friends,
                form: form.as_str(),
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;
    use crate::api::{Call, Engine};
    use crate::engine::{EngineConfig, Transport};
    use crate::store::paths::AppPaths;
    use crate::store::secrets::SecretStore;

    /// An extracted export in, its crossings out, with no account signed in.
    #[tokio::test]
    async fn an_export_is_read_as_nobody() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path().join("snob"));
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-import-{}", std::process::id()));
        let engine = Engine::open(EngineConfig {
            transport: Transport::Nothing,
            ..EngineConfig::new(paths, secrets)
        })
        .await
        .unwrap()
        .engine;

        let export = tmp.path().join("export");
        let lists = export.join("connections/followers_and_following");
        std::fs::create_dir_all(&lists).unwrap();
        let entry = |name: &str| {
            format!(
                r#"{{"string_list_data":[{{"href":"https://www.instagram.com/{name}","value":"{name}"}}]}}"#
            )
        };
        let mut followers = std::fs::File::create(lists.join("followers_1.json")).unwrap();
        write!(followers, "[{},{}]", entry("ann"), entry("bob")).unwrap();
        let mut following = std::fs::File::create(lists.join("following.json")).unwrap();
        write!(
            following,
            r#"{{"relationships_following":[{},{}]}}"#,
            entry("bob"),
            entry("dan")
        )
        .unwrap();

        let imported = engine
            .run::<ImportDyi>(Call::quiet(Who::Active), Request { path: export })
            .await
            .unwrap();
        assert_eq!(imported.form, "JSON");
        assert_eq!(imported.counts.followers, 2);
        assert_eq!(imported.unfollowers, ["dan"]);
        assert_eq!(imported.fans, ["ann"]);
        assert_eq!(imported.friends, ["bob"]);
    }
}
