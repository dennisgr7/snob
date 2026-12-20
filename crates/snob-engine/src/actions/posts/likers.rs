use anyhow::Result;
use snob_core::model::post::{Liker, Likers};
use snob_ig::model::post::LikersPage;

use super::Post;
use crate::foundations::exit::ExitError;
use crate::foundations::shortcode::Shortcode;
use crate::session::app::Acting;
use crate::store::paths::AccountPaths;
use crate::store::secrets::SessionStore;
use snob_core::outcome::Outcome;

pub const READING: &str = "this reads the accounts that liked a post, which belong to other \
     people, and Instagram shows about a hundred of them, the ones you know first";

pub fn question(code: &str) -> String {
    format!(
        "Read the accounts that liked the post {code} on Instagram? They are other people's \
         accounts, about a hundred of them."
    )
}

pub fn link(typed: &str) -> Result<Shortcode> {
    Shortcode::parse(typed).map_err(|e| {
        ExitError::new(
            Outcome::Error,
            format!("{e}: give a post's or a reel's link"),
        )
        .into()
    })
}

pub fn left_ahead(secrets: &SessionStore, paths: &AccountPaths, held_doing: &str) -> Result<u64> {
    crate::agents::mcp_acts::session_ahead(secrets, paths)?;
    let now = snob_core::clock::now_ms();
    let (_, budget) = crate::session::app::standing(paths, now)?;
    if !crate::store::db::rate_budget::ignoring_cooldowns()
        && let Some(held) = crate::session::app::held_in(&budget, paths, now)
    {
        return Err(crate::foundations::sentences::refuse_held(
            &held, held_doing,
        ));
    }
    Ok(budget.accounts_left())
}

pub const LIKERS_AT_MOST: u32 = 150;

pub fn refuse_short_day(left: u64) -> Result<()> {
    if left >= u64::from(LIKERS_AT_MOST) {
        return Ok(());
    }
    Err(ExitError::new(
        Outcome::Error,
        format!(
            "the accounts this account may read today are nearly spent ({left} left), and a \
             post's likers can be {LIKERS_AT_MOST}; nothing was sent"
        ),
    )
    .with_hint("they free up over 24 hours; \"snob status\" says how many are left")
    .into())
}

pub async fn likers(app: &Acting, post: &Post) -> Result<Likers> {
    let page = app.client().media_likers(post.pk, &post.page()).await?;
    Ok(likers_of(post, &page))
}

fn likers_of(post: &Post, page: &LikersPage) -> Likers {
    let accounts: Vec<Liker> = page
        .accounts()
        .into_iter()
        .map(|(account, standing)| Liker {
            account: snob_core::model::User {
                username: account.safe_username(),
                full_name: account.safe_full_name(),
                you_follow: None,
                you_requested: None,
                ..account
            },
            you_follow: standing.as_ref().map(|s| s.following),
            follows_you: standing.as_ref().map(|s| s.followed_by),
        })
        .collect();
    let likes = if post.likes_hidden {
        None
    } else {
        post.likes.or(page.user_count)
    };
    let shown = accounts.len();
    Likers {
        code: post.code.clone(),
        url: post.link(),
        likes,
        shown,
        complete: likes.is_some_and(|likes| likes == shown as u64),
        accounts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_liker_says_how_you_stand_once() {
        let page: LikersPage = serde_json::from_str(
            r#"{"users":[
                {"pk":"1","username":"one","friendship_status":{"following":true,"followed_by":false}},
                {"pk":"2","username":"two"}
            ],"user_count":2}"#,
        )
        .unwrap();
        let post = Post::from_media(
            &serde_json::from_str(r#"{"pk":"1","code":"DdzEShhEWCR","like_count":2}"#).unwrap(),
            "owner",
        );
        let doc = likers_of(&post, &page);
        let text = serde_json::to_string(&doc).unwrap();
        assert_eq!(text.matches(r#""you_follow""#).count(), 2, "{text}");
        assert!(!text.contains("you_requested"), "{text}");
        let json: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(json["accounts"][0]["you_follow"], true);
        assert_eq!(json["accounts"][1]["you_follow"], serde_json::Value::Null);
    }

    #[test]
    fn the_dialogs_likers_are_counted_by_the_post() {
        let page = serde_json::from_str::<snob_ig::model::post::LikersDialogPage>(
            r#"{"data":{"fetch__XDTMediaDict":{"likers_connection":{"fb_like_count":null,
                "edges":[{"node":{"pk":"1","username":"one",
                  "friendship_status":{"following":true,"followed_by":true}}}]}}}}"#,
        )
        .unwrap()
        .into_page();
        let post = |json: &str| Post::from_media(&serde_json::from_str(json).unwrap(), "owner");
        let counted = likers_of(
            &post(r#"{"pk":"1","code":"DdzEShhEWCR","like_count":80}"#),
            &page,
        );
        assert_eq!(
            (counted.likes, counted.shown, counted.complete),
            (Some(80), 1, false)
        );
        assert_eq!(counted.accounts[0].follows_you, Some(true));
        let hidden = likers_of(
            &post(
                r#"{"pk":"1","code":"DdzEShhEWCR","like_count":3,"like_and_view_counts_disabled":true}"#,
            ),
            &page,
        );
        assert_eq!((hidden.likes, hidden.complete), (None, false));
        let all = likers_of(
            &post(r#"{"pk":"1","code":"DdzEShhEWCR","like_count":1}"#),
            &page,
        );
        assert!(all.complete);
    }

    #[test]
    fn the_likers_day_floor_is_the_documented_one() {
        assert_eq!(
            LIKERS_AT_MOST, 150,
            "at least 150 accounts left in the day before asking for a post's likers"
        );
    }
}
