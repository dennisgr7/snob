use std::path::PathBuf;

use crate::store::paths::AccountPaths;
pub use crate::store::viewer::Card;
use snob_core::model::printable;
use snob_ig::page_values::Face;

use crate::actions::media::{MAX_SMALL_PICTURE, picture_type};
use crate::session::app::Acting;
use crate::session::cache::Drawing;

pub async fn read_after_login(app: &Acting, account: &AccountPaths, username: &str) {
    let pk = app.viewer().pk;
    let info = match app.profile_named(username, Some(pk)).await {
        Ok(info) => info,
        Err(e) => {
            tracing::debug!(error = %e, "the account's own profile was not read");
            return;
        }
    };
    keep(
        account,
        Face {
            full_name: info.full_name.clone(),
            biography: info.biography.clone(),
            picture: info.profile_pic_url.clone(),
        },
    );
    picture(app, account).await;
    if info.anonymous_picture == Some(true) {
        return;
    }
    let largest = crate::actions::profile::full_size_of(&info).or(info.profile_pic_url_hd.clone());
    if let (Some(keeper), Some(address)) = (app.cache(), largest) {
        keeper
            .fetch_drawing(app, Drawing::Largest, &pk.to_string(), &address)
            .await;
    }
}

pub fn keep(account: &AccountPaths, face: Face) {
    let before = Card::load(account).unwrap_or_default();
    let said = |now: Option<String>, was: Option<String>| now.map(|text| printable(&text)).or(was);
    let card = Card {
        full_name: said(face.full_name, before.full_name),
        biography: said(face.biography, before.biography),
        picture: face.picture.or(before.picture),
        kept_picture: before.kept_picture,
        seen_at: Some(snob_core::clock::now()),
    };
    if let Err(e) = card.save(account) {
        tracing::debug!(error = %e, "the account's card could not be kept");
    }
}

pub async fn look_again(app: &Acting, account: &AccountPaths) -> bool {
    let client = app.client();
    if client.has_page() {
        match client.own_face().await {
            Ok(Some((_, face))) => keep(account, face),
            Ok(None) => {}
            Err(e) => tracing::debug!(error = %e, "the tab did not say who the account is"),
        }
    }
    let before = modified(&account.viewer_picture());
    picture(app, account).await;
    modified(&account.viewer_picture()) != before
}

fn modified(file: &std::path::Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(file).and_then(|m| m.modified()).ok()
}

pub async fn picture(app: &Acting, account: &AccountPaths) -> Option<PathBuf> {
    let file = account.viewer_picture();
    let kept = || file.is_file().then(|| file.clone());
    let Some(mut card) = Card::load(account) else {
        return kept();
    };
    let Some(address) = card.picture.clone() else {
        return kept();
    };
    if file.is_file()
        && card
            .kept_picture
            .as_deref()
            .is_some_and(|from| same_picture(from, &address))
    {
        return Some(file);
    }
    match app
        .client()
        .download_capped(&address, MAX_SMALL_PICTURE)
        .await
    {
        Ok(bytes) if picture_type(&bytes).is_some() => {
            if let Err(e) = card.keep_picture(account, &address, &bytes) {
                tracing::debug!(error = %e, "the account's picture could not be kept");
            }
        }
        Ok(_) => tracing::debug!("what came for the account's picture is not a picture"),
        Err(_) => tracing::debug!("the account's picture could not be fetched"),
    }
    kept()
}

fn same_picture(one: &str, other: &str) -> bool {
    let file = |address: &str| {
        url::Url::parse(address)
            .ok()
            .map(|url| url.path().to_string())
    };
    match (file(one), file(other)) {
        (Some(one), Some(other)) => one == other,
        _ => one == other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_the_same_under_another_signature() {
        let one = "https://cdn.example.invalid/v/t51/1_n.jpg?oh=aaa&oe=1";
        let again = "https://cdn.example.invalid/v/t51/1_n.jpg?oh=bbb&oe=2";
        let other = "https://cdn.example.invalid/v/t51/2_n.jpg?oh=aaa&oe=1";
        assert!(same_picture(one, again));
        assert!(!same_picture(one, other));
    }

    #[test]
    fn what_an_answer_leaves_out_stays_as_it_was_kept() {
        let root = tempfile::tempdir().unwrap();
        let account = crate::store::paths::AppPaths::rooted_at(root.path()).account(42.into());
        std::fs::create_dir_all(account.dir()).unwrap();

        keep(
            &account,
            Face {
                full_name: Some("Invented\u{202e} Name".into()),
                biography: Some("an invented bio".into()),
                picture: Some("https://cdn.example.invalid/1_n.jpg".into()),
            },
        );
        keep(
            &account,
            Face {
                full_name: Some("Another Name".into()),
                ..Face::default()
            },
        );

        let card = Card::load(&account).unwrap();
        assert_eq!(card.full_name.as_deref(), Some("Another Name"));
        assert_eq!(card.biography.as_deref(), Some("an invented bio"));
        assert_eq!(
            card.picture.as_deref(),
            Some("https://cdn.example.invalid/1_n.jpg")
        );
        assert!(card.seen_at.is_some());
    }

    #[test]
    fn another_persons_words_are_kept_printable() {
        let root = tempfile::tempdir().unwrap();
        let account = crate::store::paths::AppPaths::rooted_at(root.path()).account(42.into());
        std::fs::create_dir_all(account.dir()).unwrap();

        keep(
            &account,
            Face {
                full_name: Some("Invented\u{202e} Name\u{1b}[2K".into()),
                ..Face::default()
            },
        );

        let name = Card::load(&account).unwrap().full_name.unwrap();
        assert!(
            !name.contains('\u{202e}') && !name.contains('\u{1b}'),
            "{name:?}"
        );
    }
}
