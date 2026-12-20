use crate::store::db::{Store, accounts, users};
use anyhow::Result;
use snob_core::Pk;
use snob_core::model::ListKind;

use crate::actions::lists::ListQuery;
use crate::session::app::{Acting, Viewer};

#[derive(Debug, Clone)]
pub struct Target {
    pub pk: Pk,
    pub username: Option<String>,
    pub is_self: bool,
    pub counters: Option<Counters>,
}

pub use snob_ig::model::Counters;

pub fn clean(typed: &str) -> &str {
    typed.trim_start_matches('@')
}

pub fn label(app: &Acting, typed: Option<&str>) -> String {
    label_for(app.viewer(), typed)
}

pub fn label_for(viewer: &Viewer, typed: Option<&str>) -> String {
    match typed {
        Some(raw) => format!("@{}", snob_core::model::printable(clean(raw))),
        None => viewer.label(),
    }
}

pub fn known_pk(app: &Acting, typed: &str) -> Result<Option<Pk>> {
    known_pk_in(app.viewer(), app.db(), typed)
}

pub(crate) fn known_pk_in(viewer: &Viewer, db: &Store, typed: &str) -> Result<Option<Pk>> {
    let name = clean(typed);
    if viewer
        .username
        .as_deref()
        .is_some_and(|own| own.eq_ignore_ascii_case(name))
    {
        return Ok(Some(viewer.pk));
    }
    Ok(users::pk_named(db.conn(), name)?)
}

pub fn known_pk_of(app: &Acting, target: Option<&str>, typed: &str) -> Result<Option<Pk>> {
    match target {
        None => Ok(Some(app.viewer().pk)),
        Some(_) => known_pk(app, typed),
    }
}

pub fn shown_to(profile: &snob_ig::model::WebProfileInfo, viewer: Pk) -> bool {
    profile.id == viewer
        || !profile.is_private.unwrap_or(false)
        || profile.followed_by_viewer.unwrap_or(false)
}

pub async fn resolve(app: &mut Acting, args: &ListQuery) -> Result<Target> {
    let Some(typed) = args.target.as_deref() else {
        let viewer = app.viewer().clone();
        let resolved = match viewer.username {
            Some(u) => Some(u),
            None => app.client().resolve_username(viewer.pk).await?,
        };

        return Ok(Target {
            pk: viewer.pk,
            username: resolved.clone(),
            is_self: true,
            counters: match resolved {
                Some(_) => None,
                None => Some(Counters {
                    followers: None,
                    following: None,
                }),
            },
        });
    };

    let known = known_pk(app, typed)?;
    let profile = app.profile_named(clean(typed), known).await?;
    let is_self = app.viewer().pk == profile.id;

    if !is_self && profile.is_private == Some(true) && profile.followed_by_viewer == Some(false) {
        return Err(crate::foundations::sentences::refuse_private(
            &profile.username,
            profile.requested_by_viewer == Some(true),
        ));
    }

    if !profile.counters_are_knowable() {
        app.progress()
            .warn(&crate::foundations::sentences::counters_unknowable(
                &profile.username,
            ));
    }

    Ok(Target {
        is_self,
        pk: profile.id,
        counters: Some(profile.counters()),
        username: Some(profile.username),
    })
}

pub fn from_store(app: &Acting, typed: Option<&str>, kind: ListKind) -> Result<Target> {
    let Some(typed) = typed else {
        let viewer = app.viewer();
        return Ok(Target {
            pk: viewer.pk,
            username: viewer.username.clone(),
            is_self: true,
            counters: None,
        });
    };

    let typed = clean(typed);
    let Some(pk) = accounts::find_pk_by_username(app.db().conn(), typed)? else {
        return Err(crate::foundations::sentences::refuse_nothing_stored(
            kind,
            Some(typed),
        ));
    };

    Ok(Target {
        pk,
        username: Some(users::name(app.db().conn(), pk)?.unwrap_or_else(|| typed.to_string())),
        is_self: app.viewer().pk == pk,
        counters: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_at_sign_is_optional() {
        assert_eq!(clean("@someone"), "someone");
        assert_eq!(clean("someone"), "someone");
        assert_eq!(clean("@@someone"), "someone");
    }

    #[test]
    fn a_private_account_shows_its_posts_to_its_followers_alone() {
        let viewer = Pk::new(1);
        let profile = |pk: u64, private: Option<bool>, followed: Option<bool>| {
            let mut profile: snob_ig::model::WebProfileInfo = serde_json::from_value(
                serde_json::json!({ "id": pk.to_string(), "username": "x" }),
            )
            .unwrap();
            profile.is_private = private;
            profile.followed_by_viewer = followed;
            profile
        };
        for (pk, private, followed, shown) in [
            (1, Some(true), Some(false), true),
            (2, Some(false), Some(false), true),
            (2, None, None, true),
            (2, Some(true), Some(true), true),
            (2, Some(true), Some(false), false),
            (2, Some(true), None, false),
        ] {
            assert_eq!(
                shown_to(&profile(pk, private, followed), viewer),
                shown,
                "account {pk}, private {private:?}, followed {followed:?}"
            );
        }
    }
}
