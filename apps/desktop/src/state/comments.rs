use std::collections::HashSet;

use snob_core::Pk;
use snob_engine::reels::comments::LEFT_WHEN_ASKED;

use crate::backend::reels::CommentItem;

pub const NEAR_THE_END: f32 = 240.0;

pub const A_STEP: f32 = 48.0;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ThreadState {
    pub replies: Vec<CommentItem>,
    pub more: bool,
    pub expanded: bool,
}

pub fn near_the_end(scrolled: f32, most: f32) -> bool {
    most <= 0.0 || scrolled >= most - NEAR_THE_END
}

pub fn reads_on(held: usize, at: usize) -> bool {
    held.saturating_sub(at + 1) <= LEFT_WHEN_ASKED
}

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

pub fn scrolled_to(offset: f32, by: f32, most: f32) -> f32 {
    (offset + by).clamp(-most.max(0.0), 0.0)
}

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
