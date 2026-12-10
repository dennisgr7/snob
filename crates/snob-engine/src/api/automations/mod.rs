//! The automations kept here: listed, edited, checked, a run started now or
//! the due ones, what each kept of its runs, and the monitor's status.

pub mod due;
pub mod edit;
pub mod inspect;
pub mod library;
pub mod list;
pub mod start;
pub mod watch_diff;
pub mod watch_status;

pub use due::AutomationsDue;
pub use edit::AutomationEdit;
pub use inspect::AutomationInspect;
pub use library::AutomationLibrary;
pub use list::AutomationsList;
pub use start::AutomationStart;
pub use watch_diff::WatchDiff;
pub use watch_status::WatchStatus;

use serde::ser::SerializeStruct as _;
use snob_core::automation::Automation;

/// An automation as the editor holds it, handed in a request. **Nothing of
/// its steps is printed or serialized**: a webhook's address may be a
/// credential (`monitor::webhook::shown`), and a request never holds a
/// secret, so `Debug` and `Serialize` tell its id and how many steps it has.
#[derive(Clone)]
pub struct Draft(pub Automation);

impl From<Automation> for Draft {
    fn from(automation: Automation) -> Self {
        Self(automation)
    }
}

impl std::ops::Deref for Draft {
    type Target = Automation;

    fn deref(&self) -> &Automation {
        &self.0
    }
}

impl std::fmt::Debug for Draft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Draft")
            .field("id", &self.0.id)
            .field("steps", &self.0.nodes.len())
            .finish()
    }
}

impl serde::Serialize for Draft {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut told = serializer.serialize_struct("Draft", 2)?;
        told.serialize_field("id", &self.0.id)?;
        told.serialize_field("steps", &self.0.nodes.len())?;
        told.end()
    }
}

#[cfg(test)]
mod tests {
    use snob_core::automation::{Step, Webhook};

    use super::*;

    /// A webhook's address is nowhere in what a request prints or binds.
    #[test]
    fn a_draft_tells_nothing_of_its_steps() {
        let mut automation = Automation::new("a1b2c3d4", "To n8n");
        automation.insert(
            Step::Webhook(Webhook {
                url: "https://user:hunter2@n8n.local/hook/s3cret?token=abc".into(),
                ..Webhook::default()
            }),
            (0, 0),
        );
        let save = edit::Request::Save {
            automation: automation.clone().into(),
        };
        let check = inspect::Request::Problems {
            automation: automation.into(),
        };
        for told in [
            format!("{save:?}"),
            format!("{check:?}"),
            serde_json::to_string(&save).unwrap(),
            serde_json::to_string(&check).unwrap(),
        ] {
            assert!(told.contains("a1b2c3d4"), "{told}");
            for hidden in ["hunter2", "s3cret", "abc", "n8n.local", "To n8n"] {
                assert!(!told.contains(hidden), "{hidden} in {told}");
            }
        }
    }
}
