//! A served reel's comment asks and variables as the reels surface sends them.

use serde::{Deserialize, Serialize};

use crate::allowlist::{self, Operation};
use crate::model::clips::ServedReel;
use crate::model::comments::CommentsCursor;
use crate::shortcode::{CommentPk, MediaPk};

use super::vars::flags_of;
use super::{Ask, ReelsAsk};

/// A read of a served reel's comments. Made only by the four builders, from
/// a [`ServedReel`], so the person's pace never reads any other post's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentsAsk {
    reel: MediaPk,
    read: CommentsRead,
}

/// Which of a reel's comment calls a [`CommentsAsk`] is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CommentsRead {
    /// What the popover opens with: the count.
    Header,
    /// The first page.
    First,
    /// The page after this cursor, as the page before handed it out.
    After(String),
    /// The first page of the replies under this comment.
    Replies(CommentPk),
}

impl CommentsAsk {
    /// The reel whose comments are read.
    pub fn reel(&self) -> MediaPk {
        self.reel
    }

    pub fn read(&self) -> &CommentsRead {
        &self.read
    }

    pub fn operation(&self) -> Operation {
        match self.read {
            CommentsRead::Header => Operation::ReelCommentsHeader,
            CommentsRead::First => Operation::ReelComments,
            CommentsRead::After(_) => Operation::ReelCommentsPage,
            CommentsRead::Replies(_) => Operation::ReelReplies,
        }
    }

    /// The variables as the reels surface sends them
    /// ([`comments_variables`]).
    pub fn variables(&self) -> String {
        comments_variables(Some(self.reel), &self.read).unwrap_or_default()
    }
}

/// The variables of the comment call `read` of `reel`, exactly as every
/// call of 2026-11-21 sent them, compact and in their order: the popover's
/// `media_id` and its one flag; a first page's `media_id` and five flags; a
/// next page's cursor as it came, ten asked, the fixed values, `media_id`,
/// `sort_order` `popular` and the same five; a thread's comment, its
/// cursors and counts null, and four flags. `None` when a read of the reel
/// names none.
pub fn comments_variables(reel: Option<MediaPk>, read: &CommentsRead) -> Option<String> {
    let media = |reel: Option<MediaPk>| reel.map(|pk| serde_json::Value::from(pk.to_string()));
    Some(match read {
        CommentsRead::Header => format!(
            r#"{{"media_id":{},{}}}"#,
            media(reel)?,
            flags_of(&allowlist::COMMENTS_HEADER_FLAGS)
        ),
        CommentsRead::First => format!(
            r#"{{"media_id":{},{}}}"#,
            media(reel)?,
            flags_of(&allowlist::COMMENTS_FLAGS)
        ),
        CommentsRead::After(after) => format!(
            r#"{{"after":{},"first":10,"is_mobile_web":false,"liked_by_author_badge_enabled":false,"media_id":{},"sort_order":"popular",{}}}"#,
            serde_json::Value::from(after.as_str()),
            media(reel)?,
            flags_of(&allowlist::COMMENTS_FLAGS)
        ),
        CommentsRead::Replies(comment) => format!(
            r#"{{"after":null,"before":null,"parent_comment_id":{},"first":null,"last":null,{}}}"#,
            serde_json::Value::from(comment.to_string()),
            flags_of(&allowlist::REPLIES_FLAGS)
        ),
    })
}

/// What `reel`'s comments popover opens with: its count, by its pk.
pub fn reel_comments_header(reel: &ServedReel) -> Ask {
    comments_ask(reel, CommentsRead::Header)
}

/// `reel`'s first page of comments.
pub fn reel_comments(reel: &ServedReel) -> Ask {
    comments_ask(reel, CommentsRead::First)
}

/// `reel`'s page of comments after `after`, the cursor the page before
/// handed out, **handed back as it came**.
pub fn reel_comments_after(reel: &ServedReel, after: &CommentsCursor) -> Ask {
    comments_ask(reel, CommentsRead::After(after.as_str().to_string()))
}

/// The first page of the replies under `comment`, one of `reel`'s. The
/// thread's next page is not built: its shape was never recorded (the
/// reels spec's B.2.7).
pub fn reel_replies(reel: &ServedReel, comment: CommentPk) -> Ask {
    comments_ask(reel, CommentsRead::Replies(comment))
}

fn comments_ask(reel: &ServedReel, read: CommentsRead) -> Ask {
    Ask::Reels(ReelsAsk::Comments(CommentsAsk {
        reel: reel.pk(),
        read,
    }))
}

#[cfg(test)]
mod tests {
    use super::super::fixtures::{app, page};
    use super::super::test_support::{
        VIEWER, call, field_of, query, reels_call, served, variables_of,
    };
    use super::super::{Seen, Unbuilt, build_call};
    use super::*;
    use crate::client::page::Tab;
    use crate::graphql::CLIPS_ROUTE;

    /// A served reel's four comment calls go out as the reels surface sent
    /// every one of 2026-11-21: from the reel's address, under the reels
    /// route, by their pinned numbers, the cursor handed back as it came;
    /// the reels tab's alone, and never built as a query.
    #[test]
    fn a_reels_comment_calls_are_built_as_the_reels_surface_sends_them() {
        use crate::allowlist::{Rediscovered, refused, refused_from};
        use crate::model::comments::CommentsPage;

        let (page, mut app) = (page(), app());
        let feed = served();
        let reel = feed.items[0].served();
        let cursor = CommentsPage::read_comments(concat!(
            r#"{"data":{"comments_media":{"comments_connection":{"edges":[],"#,
            r#""page_info":{"end_cursor":"{\"server_cursor\":\"QVFI+invented==\"}","has_next_page":true}}}}}"#
        ))
        .unwrap()
        .end_cursor
        .unwrap();
        let comment = CommentPk::parse("18000000000000001").unwrap();
        let flags = concat!(
            r#""__relay_internal__pv__PolarisIsMobileWebrelayprovider":false,"#,
            r#""__relay_internal__pv__PolarisLikedByAuthorBadgeEnabledrelayprovider":false,"#,
            r#""__relay_internal__pv__PolarisIsLoggedInrelayprovider":true,"#,
            r#""__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider":false,"#,
            r#""__relay_internal__pv__PolarisPinnedCommentsEnabledrelayprovider":false}"#
        );
        for (ask, name, doc_id, variables) in [
            (
                reel_comments_header(reel),
                "PolarisClipsDesktopCommentsPopoverQuery",
                "39609627958651343",
                concat!(
                    r#"{"media_id":"3100000000000000011","#,
                    r#""__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider":false}"#
                )
                .to_string(),
            ),
            (
                reel_comments(reel),
                "PolarisPostCommentsContainerQuery",
                "28967752479583802",
                format!(r#"{{"media_id":"3100000000000000011",{flags}"#),
            ),
            (
                reel_comments_after(reel, &cursor),
                "PolarisPostCommentsPaginationQuery",
                "29250323357962155",
                format!(
                    concat!(
                        r#"{{"after":"{{\"server_cursor\":\"QVFI+invented==\"}}","first":10,"is_mobile_web":false,"#,
                        r#""liked_by_author_badge_enabled":false,"media_id":"3100000000000000011","sort_order":"popular",{}"#
                    ),
                    flags
                ),
            ),
            (
                reel_replies(reel, comment),
                "PolarisPostChildCommentsQuery",
                "29474154138887404",
                concat!(
                    r#"{"after":null,"before":null,"parent_comment_id":"18000000000000001","first":null,"last":null,"#,
                    r#""__relay_internal__pv__PolarisIsLoggedInrelayprovider":true,"#,
                    r#""__relay_internal__pv__PolarisLikedByAuthorBadgeEnabledrelayprovider":false,"#,
                    r#""__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider":false,"#,
                    r#""__relay_internal__pv__PolarisPinnedCommentsEnabledrelayprovider":false}"#
                )
                .to_string(),
            ),
        ] {
            assert_eq!(ask.tab(), Tab::Reels);
            let request = build_call(
                &reels_call(ask, "/reels/DAbCdEfGhIj/"),
                &page,
                &mut app,
                VIEWER,
                &Seen::default(),
            )
            .unwrap();
            assert_eq!(
                field_of(&request, "fb_api_req_friendly_name").as_deref(),
                Some(name)
            );
            assert_eq!(field_of(&request, "doc_id").as_deref(), Some(doc_id));
            assert_eq!(field_of(&request, "__crn").as_deref(), Some(CLIPS_ROUTE));
            assert_eq!(
                request.referrer,
                "https://www.instagram.com/reels/DAbCdEfGhIj/"
            );
            assert_eq!(variables_of(&request), variables, "{name}");
            assert_eq!(
                refused_from(Tab::Reels, &request, &Rediscovered::default()),
                None,
                "{name}"
            );
            assert!(refused(&request).is_some(), "{name} from the account's tab");
        }
        for operation in [
            Operation::ReelCommentsHeader,
            Operation::ReelComments,
            Operation::ReelCommentsPage,
            Operation::ReelReplies,
        ] {
            let built = build_call(
                &call(query(operation, r#"{"media_id":"3100000000000000011"}"#)),
                &page,
                &mut app,
                VIEWER,
                &Seen::default(),
            );
            assert!(
                matches!(built, Err(Unbuilt::NotAllowed(_))),
                "{operation:?}"
            );
        }
    }
}
