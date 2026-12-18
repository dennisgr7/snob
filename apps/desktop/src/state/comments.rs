//! What a list of comments does wherever it is shown, the Reels section's
//! panel and the post viewer's alike: when its next page is read, how far
//! a key scrolls it, a thread of replies as it is shown, and whose small
//! pictures are wanted of the comments come.
//!
//! Zero I/O, zero GPUI types.

use std::collections::HashSet;

use snob_core::Pk;
use snob_engine::reels::comments::LEFT_WHEN_ASKED;

use crate::backend::reels::CommentItem;

/// How close to the end of a list scrolled the end counts as in sight, in
/// logical pixels: some four comments of one line, so the next page is
/// asked for before the person is there.
pub const NEAR_THE_END: f32 = 240.0;

/// How far one press of Up or Down scrolls a list: a line and a half of
/// a comment.
pub const A_STEP: f32 = 48.0;

/// The thread of replies shown under one comment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ThreadState {
    pub replies: Vec<CommentItem>,
    /// Instagram holds replies it did not hand out.
    pub more: bool,
    pub expanded: bool,
}

/// Whether a list scrolled `scrolled` down of the `most` it scrolls shows
/// its end, or nearly: a list too short to scroll always does.
pub fn near_the_end(scrolled: f32, most: f32) -> bool {
    most <= 0.0 || scrolled >= most - NEAR_THE_END
}

/// Whether the person, come to the comment `at` of the `held` read, is near
/// enough the last for the next page to be asked for: as the engine reads
/// a reel's (`snob_engine::reels::comments`).
pub fn reads_on(held: usize, at: usize) -> bool {
    held.saturating_sub(at + 1) <= LEFT_WHEN_ASKED
}

/// How far `key` scrolls a list `seen` tall, toward its start when
/// positive: none for a key that does not scroll it.
pub fn scrolled_by(key: &str, seen: f32) -> Option<f32> {
    match key {
        "down" => Some(-A_STEP),
        "up" => Some(A_STEP),
        "pagedown" => Some(-seen),
        "pageup" => Some(seen),
        "home" => Some(f32::MAX),
        "end" => Some(f32::MIN),
        _ => None,
    }
}

/// Where a list at `offset` (zero at its start, negative down it) is after
/// `by`, within the `most` it scrolls.
pub fn scrolled_to(offset: f32, by: f32, most: f32) -> f32 {
    (offset + by).clamp(-most.max(0.0), 0.0)
}

/// The small pictures wanted of the authors of `came`, comments or replies
/// just read: **each author once**, whoever was `asked` for before left
/// out, and none of one with no id or no picture. What is wanted is added
/// to `asked`, so a picture that never comes is not asked for again.
pub fn pictures_wanted<'a>(
    came: impl IntoIterator<Item = &'a CommentItem>,
    asked: &mut HashSet<Pk>,
) -> Vec<(Pk, String)> {
    came.into_iter()
        .filter_map(|comment| Some((comment.author?, comment.picture_from.clone()?)))
        .filter(|(pk, _)| asked.insert(*pk))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::reels::CommentId;

    fn by(author: Option<u64>, picture: Option<&str>) -> CommentItem {
        CommentItem {
            id: CommentId(1),
            text: String::new(),
            username: Some("someone".into()),
            author: author.map(Pk::new),
            picture_from: picture.map(str::to_string),
            is_verified: false,
            created_at: None,
            likes: None,
            replies: 0,
            edited: false,
        }
    }

    #[test]
    fn each_authors_picture_is_wanted_once_and_none_without_an_id_or_a_picture() {
        let mut asked = HashSet::new();
        let page = [
            by(Some(1), Some("a")),
            by(Some(2), Some("b")),
            by(Some(1), Some("a")),
            by(None, Some("c")),
            by(Some(3), None),
        ];
        assert_eq!(
            pictures_wanted(&page, &mut asked),
            [(Pk::new(1), "a".to_string()), (Pk::new(2), "b".to_string())]
        );
        let next = [by(Some(2), Some("b")), by(Some(4), Some("d"))];
        assert_eq!(
            pictures_wanted(&next, &mut asked),
            [(Pk::new(4), "d".to_string())],
            "never asked again, come or not"
        );
    }

    #[test]
    fn the_end_is_near_within_its_reach_and_a_list_too_short_to_scroll_is_at_it() {
        assert!(near_the_end(0.0, 0.0));
        assert!(near_the_end(0.0, -3.0));
        assert!(!near_the_end(0.0, 1_000.0));
        assert!(!near_the_end(1_000.0 - NEAR_THE_END - 1.0, 1_000.0));
        assert!(near_the_end(1_000.0 - NEAR_THE_END, 1_000.0));
        assert!(near_the_end(1_000.0, 1_000.0));
    }

    #[test]
    fn the_next_page_is_asked_for_with_a_few_comments_left() {
        assert!(reads_on(15, 14));
        assert!(reads_on(15, 15 - LEFT_WHEN_ASKED - 1));
        assert!(!reads_on(15, 15 - LEFT_WHEN_ASKED - 2));
        assert!(reads_on(0, 0));
    }

    #[test]
    fn each_key_scrolls_by_its_own_and_others_do_not() {
        assert_eq!(scrolled_by("down", 300.0), Some(-A_STEP));
        assert_eq!(scrolled_by("up", 300.0), Some(A_STEP));
        assert_eq!(scrolled_by("pagedown", 300.0), Some(-300.0));
        assert_eq!(scrolled_by("pageup", 300.0), Some(300.0));
        assert_eq!(scrolled_by("home", 300.0), Some(f32::MAX));
        assert_eq!(scrolled_by("end", 300.0), Some(f32::MIN));
        assert_eq!(scrolled_by("space", 300.0), None);
        assert_eq!(scrolled_by("j", 300.0), None);
    }

    #[test]
    fn a_scroll_stays_between_the_start_and_the_end() {
        assert_eq!(scrolled_to(0.0, A_STEP, 500.0), 0.0);
        assert_eq!(scrolled_to(0.0, -A_STEP, 500.0), -A_STEP);
        assert_eq!(scrolled_to(-480.0, f32::MIN, 500.0), -500.0);
        assert_eq!(scrolled_to(-480.0, f32::MAX, 500.0), 0.0);
        assert_eq!(scrolled_to(0.0, -A_STEP, 0.0), 0.0);
    }
}
