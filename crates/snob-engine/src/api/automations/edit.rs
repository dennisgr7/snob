//! Creating an id for, saving, or removing an automation kept here.
//! Offered by the app alone: the command line edits `watch.toml` through
//! `snob watch setup`, and an agent never changes an automation.

use serde::Serialize;
use snob_core::doc::automations::AutomationEdited;

use crate::api::automations::Draft;
use crate::api::{Cx, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld, Who};
use crate::automation::automations;

pub struct AutomationEdit;

/// What the editor asks of the stored automations.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Request {
    /// An eight-hex-digit id no automation has.
    NewId,
    /// Keeps `automation` in its file, or back in `watch.toml` when it can
    /// hold it.
    Save { automation: Draft },
    /// Removes the automation `id`, its history, its library and its webhooks'
    /// secrets; `watch.toml` is refused.
    Remove { id: String },
}

impl UseCase for AutomationEdit {
    const SPEC: Spec = Spec {
        name: "automation_edit",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::No(
                "the command line edits watch.toml through \"snob watch setup\" and leaves other \
                 automation files to the person",
            ),
            mcp: Offer::No("an agent never sets up or changes an automation"),
            app: Offer::Yes,
        },
    };
    type Request = Request;
    type Out = AutomationEdited;

    /// Nobody needs to be chosen: automations are kept per user.
    fn who(_: &Request, given: Who) -> Who {
        match given {
            Who::Active => Who::ActiveIfChosen,
            named => named,
        }
    }

    fn run(cx: Cx, request: Request) -> Run<AutomationEdited> {
        let engine = cx.engine().clone();
        Box::pin(async move {
            match request {
                Request::NewId => Ok(AutomationEdited::Id {
                    id: automations::new_id(engine.paths()),
                }),
                Request::Save { automation } => {
                    automations::save(engine.paths(), engine.secrets(), &automation)?;
                    Ok(AutomationEdited::Saved {
                        id: automation.0.id,
                    })
                }
                Request::Remove { id } => {
                    let removed =
                        automations::remove_with(engine.paths(), Some(engine.secrets()), &id)?;
                    Ok(AutomationEdited::Removed { id, removed })
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use snob_core::automation::{Automation, Read, Step, WATCH_TOML};

    use super::*;
    use crate::api::{Call, Engine, Who};
    use crate::engine::{EngineConfig, Transport};
    use crate::store::paths::AppPaths;
    use crate::store::secrets::SecretStore;

    /// Creating an id, saving, removing, and refusing to remove `watch.toml`
    /// all go through the door.
    #[tokio::test]
    async fn an_automation_is_given_an_id_saved_and_removed() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true).with_service(&format!(
            "snob-ig-test-automation-edit-{}",
            std::process::id()
        ));
        let engine: Engine = Engine::open(EngineConfig {
            transport: Transport::Nothing,
            ..EngineConfig::new(paths.clone(), secrets)
        })
        .await
        .unwrap()
        .engine;

        let AutomationEdited::Id { id } = engine
            .run::<AutomationEdit>(Call::quiet(Who::Nobody), Request::NewId)
            .await
            .unwrap()
        else {
            panic!("expected an id");
        };
        assert_eq!(id.len(), 8);

        let mut automation = Automation::new(id.clone(), "Draft");
        automation.insert(
            Step::Read {
                account: None,
                what: Read::Fans,
                changes: None,
            },
            (0, 0),
        );
        let saved = engine
            .run::<AutomationEdit>(
                Call::quiet(Who::Nobody),
                Request::Save {
                    automation: automation.clone().into(),
                },
            )
            .await
            .unwrap();
        assert_eq!(saved, AutomationEdited::Saved { id: id.clone() });
        assert_eq!(automations::find(&paths, &id).unwrap(), Some(automation));

        let removed = engine
            .run::<AutomationEdit>(Call::quiet(Who::Nobody), Request::Remove { id: id.clone() })
            .await
            .unwrap();
        assert_eq!(
            removed,
            AutomationEdited::Removed {
                id: id.clone(),
                removed: true,
            }
        );
        assert_eq!(automations::find(&paths, &id).unwrap(), None);

        let refused = engine
            .run::<AutomationEdit>(
                Call::quiet(Who::Nobody),
                Request::Remove {
                    id: WATCH_TOML.into(),
                },
            )
            .await;
        assert!(refused.is_err());
    }
}
