//! The accounts that liked a post: the `--format json` document of `snob
//! likers`, and what an agent is handed for `snob_post_likers`. `accounts`
//! is **a sample**, as many as Instagram shows the web app.

pub use crate::model::post::{Liker, Likers};

use super::schema::{Described, array, boolean, integer, nullable, object, object_with, string};
use super::{Document, json};

impl Document for Likers {
    const NAME: &'static str = "likers";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

impl Described for Likers {
    fn schema() -> serde_json::Value {
        // Every field named: one added does not compile until it is
        // declared below.
        let _: fn(&Likers) = |Likers {
                                  code: _,
                                  url: _,
                                  likes: _,
                                  shown: _,
                                  complete: _,
                                  accounts: _,
                              }| {};
        let _: fn(&Liker) = |Liker {
                                 account: _,
                                 you_follow: _,
                                 follows_you: _,
                             }| {};
        object(&[
            ("code", string()),
            ("url", string()),
            ("likes", nullable(integer())),
            ("shown", integer()),
            ("complete", boolean()),
            ("accounts", array(liker())),
        ])
    }
}

/// A liker: its account flattened (`schema::user`), whose own `you_follow`
/// it never carries, and how the viewer stands with it, `null` where the
/// answer did not say.
fn liker() -> serde_json::Value {
    let _: fn(&crate::model::User) = |crate::model::User {
                                          pk: _,
                                          username: _,
                                          full_name: _,
                                          is_private: _,
                                          is_verified: _,
                                          pfp_url: _,
                                          pfp_anonymous: _,
                                          you_follow: _,
                                          you_requested: _,
                                      }| {};
    object_with(
        &[
            ("pk", integer()),
            ("username", string()),
            ("you_follow", nullable(boolean())),
            ("follows_you", nullable(boolean())),
        ],
        &[
            ("full_name", string()),
            ("is_private", boolean()),
            ("is_verified", boolean()),
            ("pfp_url", string()),
            ("pfp_anonymous", boolean()),
            ("you_requested", boolean()),
        ],
    )
}

/// A sample of a post's likers with every key a liker may carry: one read
/// from the REST answer, one from the dialog's, which says no `is_private`.
#[cfg(any(test, feature = "samples"))]
pub fn populated() -> Likers {
    use crate::Pk;
    use crate::model::User;
    let close = User {
        pk: Pk::new(9),
        username: "close".into(),
        full_name: Some("Some One".into()),
        is_private: Some(true),
        is_verified: Some(false),
        pfp_url: Some("https://scontent.cdninstagram.com/v/pfp.jpg".into()),
        pfp_anonymous: Some(false),
        you_follow: None,
        you_requested: None,
    };
    let other = User {
        pk: Pk::new(10),
        username: "other".into(),
        full_name: None,
        is_private: None,
        is_verified: None,
        pfp_url: None,
        pfp_anonymous: None,
        you_follow: None,
        you_requested: None,
    };
    Likers {
        code: "DdzEShhEWCR".into(),
        url: "https://www.instagram.com/p/DdzEShhEWCR/".into(),
        likes: Some(80),
        shown: 2,
        complete: false,
        accounts: vec![
            Liker {
                account: close,
                you_follow: Some(true),
                follows_you: Some(false),
            },
            Liker {
                account: other,
                you_follow: None,
                follows_you: None,
            },
        ],
    }
}

/// The same post with its counts hidden by its owner: no total, so never
/// complete.
#[cfg(any(test, feature = "samples"))]
pub fn hidden() -> Likers {
    Likers {
        likes: None,
        ..populated()
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<super::Sample> {
    vec![
        (Likers::NAME, json(&populated())),
        ("likers_hidden", json(&hidden())),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_populated_likers_document_is_pinned() {
        insta::assert_snapshot!(
            Likers::NAME,
            serde_json::to_string_pretty(&populated().to_json()).unwrap()
        );
    }

    #[test]
    fn its_schema_takes_every_sample() {
        for (_, sample) in samples() {
            assert_eq!(
                super::super::schema::accepts(&Likers::schema(), &sample),
                Ok(()),
                "{sample}"
            );
        }
    }

    /// A liker says how the viewer stands with it once, `null` where the
    /// answer did not say, and a key it was not told is left out.
    #[test]
    fn a_liker_is_its_account_and_how_you_stand() {
        let json = populated().to_json();
        let other = &json["accounts"][1];
        assert_eq!(other["you_follow"], serde_json::Value::Null, "{json}");
        assert!(other.get("is_private").is_none(), "{json}");
        assert!(json["likes"].is_number(), "{json}");
        assert!(hidden().to_json()["likes"].is_null());
    }
}
