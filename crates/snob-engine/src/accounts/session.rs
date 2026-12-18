//! Whose session is stored here and whether Instagram still takes it: one
//! request, none offline, none in a cooldown and none for a session signed
//! out here, answering in each of those cases instead of refusing.

use std::sync::Arc;

use snob_core::doc::whoami::{NotChecked, SessionError, Whoami};
use snob_core::doc::writes::ViewerRef;
use snob_core::model::printable;
use snob_ig::client::IgClient;

pub use snob_core::doc::whoami::Checked;

use crate::browser::owner;
use crate::foundations::exit;
use crate::foundations::facts::Viewer;
use crate::foundations::host::Front;
use crate::foundations::sentences;
use crate::platform::system::interrupt;
use crate::session::app::{self, OpenConfig};
use crate::store::paths::AccountPaths;
use crate::store::secrets::SecretStore;
use snob_core::outcome::Outcome;

/// Whether Instagram is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Ask,
    /// What is stored, sending nothing.
    Offline,
}

/// What `error.message` says with no session stored.
const NONE_STORED: &str = "no session is stored on this computer";

/// The session of `account`, the account `viewer` resolved to, as stored
/// and, under [`Look::Ask`], as Instagram takes it: **one request**, under
/// `limits` (`max_wait`, `spend.lock`), stopped by `front`'s cancel (a stop
/// of the root's with none), a wait the budget imposes said on its notices.
/// A session Instagram took is marked validated and written back where it
/// was found, under the name it answered.
pub async fn check(
    secrets: &SecretStore,
    account: Option<&AccountPaths>,
    viewer: Option<&Viewer>,
    look: Look,
    limits: OpenConfig,
    front: &Front,
) -> anyhow::Result<Checked> {
    let viewer = viewer.map(|viewer| ViewerRef {
        pk: viewer.pk,
        username: viewer.safe_username(),
    });
    let store = account.map(|paths| secrets.session_of(paths));
    // Where the session was found, which is where it is written back and
    // what is said: on a machine with no keyring a login fell back to the
    // file, and the store would still say the keyring.
    let found = match &store {
        Some(store) => store.load_located()?,
        None => None,
    };
    let (Some((mut session, kept_in)), Some(store), Some(paths)) = (found, &store, account) else {
        return Ok(Checked {
            doc: Whoami {
                pk: None,
                username: None,
                origin: None,
                storage: secrets.backend().as_str().into(),
                storage_path: store.as_ref().and_then(|store| store.storage_path()),
                created_at: None,
                validated_at: None,
                alive: Some(false),
                not_checked: Some(NotChecked::NoSession),
                cooldown_until: None,
                error: Some(SessionError {
                    code: Outcome::NoSession,
                    url: None,
                    message: NONE_STORED.into(),
                }),
                viewer,
            },
            held: None,
            said: None,
        });
    };

    let mut alive = None;
    let mut cooldown_until = None;
    let mut error = None;
    let (mut held, mut said) = (None, None);
    // A session this computer no longer sends as is never asked about: it
    // is said as what it is, with the outcome of having none, which every
    // other action refuses it with.
    let signed_out = owner::signed_out(paths, &session);
    if signed_out {
        alive = Some(false);
        error = Some(SessionError {
            code: Outcome::NoSession,
            url: None,
            message: sentences::SIGNED_OUT_HERE.into(),
        });
    } else if look == Look::Ask {
        let cancel = front.cancel.clone().unwrap_or_else(interrupt::run_stop);
        let pacer =
            app::pacer_saying_a_line(paths, cancel, limits.max_wait, Arc::clone(&front.notices))?;
        // A cooldown means nothing is sent, and asking about a session is a
        // request like any other.
        if let Some(cooldown) = app::held(&pacer, Some(paths))? {
            cooldown_until = Some(cooldown.until_ms.to_epoch());
            held = Some(sentences::held_until(&cooldown));
        } else {
            let _alone = app::hold_alone(paths, limits.spend_alone)?;
            let client = IgClient::new(session.clone(), pacer)?;
            match client.whoami().await {
                Ok(identity) => {
                    alive = Some(true);
                    // The browser reads the account's name off every
                    // document it loads, so a rename is picked up here.
                    if identity.username.is_some() && identity.username != session.username {
                        session.username = identity.username;
                    }
                    session.mark_validated();
                    // The one place the name is written back: a failure
                    // said nowhere would cost every later run the lookup.
                    // Its error is logged, not said: it may name the
                    // session's file, and an agent is handed what is said.
                    if let Err(e) = store.save_in(kept_in, &session) {
                        tracing::warn!(error = %e, "the session could not be written back");
                        front.notices.warn(
                            "the session could not be updated, so the account name will be \
                             looked up again next time",
                        );
                    }
                }
                Err(e) => {
                    alive = Some(false);
                    let message = sentences::what_instagram_said(&e);
                    error = Some(SessionError {
                        code: exit::from_ig_error(&e),
                        // Held to instagram.com before it reached an
                        // `IgError`.
                        url: e.challenge_url().map(str::to_string),
                        message: message.clone(),
                    });
                    said = Some(message);
                }
            }
        }
    }

    // Offline is why above a cooldown, which was never read, and signed out
    // above all.
    let not_checked = if signed_out {
        Some(NotChecked::SignedOut)
    } else if look == Look::Offline {
        Some(NotChecked::Offline)
    } else if cooldown_until.is_some() {
        Some(NotChecked::Cooldown)
    } else {
        None
    };
    Ok(Checked {
        doc: Whoami {
            pk: Some(session.ds_user_id),
            username: session.username.as_deref().map(printable),
            origin: Some(session.origin),
            storage: kept_in.as_str().into(),
            storage_path: store.path_in(kept_in),
            created_at: Some(session.created_at),
            validated_at: session.validated_at,
            alive,
            not_checked,
            cooldown_until,
            error,
            viewer,
        },
        held,
        said,
    })
}
