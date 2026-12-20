use std::collections::HashSet;

use crate::Epoch;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seen {
    pub pk: u64,
    pub taken_at: Epoch,
    pub pinned: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct Read<'a> {
    pub posts: &'a [Seen],
    pub ended: bool,
    pub stopped_at_known: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Basis {
    Baseline,
    Compared,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compared {
    pub basis: Basis,
    pub news: Vec<u64>,
    pub floor: Epoch,
    pub complete: bool,
}

pub fn compare(known: &HashSet<u64>, floor: Option<Epoch>, read: &Read<'_>) -> Compared {
    let newest_read = read.posts.iter().map(|post| post.taken_at).max();
    let Some(floor) = floor else {
        return Compared {
            basis: Basis::Baseline,
            news: Vec::new(),
            floor: newest_read.unwrap_or_default(),
            complete: true,
        };
    };

    let news = read
        .posts
        .iter()
        .filter(|post| !known.contains(&post.pk) && post.taken_at > floor)
        .map(|post| post.pk)
        .collect();

    let reached_the_known = read
        .posts
        .iter()
        .filter(|post| !post.pinned)
        .any(|post| known.contains(&post.pk) || post.taken_at <= floor);

    Compared {
        basis: Basis::Compared,
        news,
        floor: newest_read.map_or(floor, |newest| newest.max(floor)),
        complete: read.ended || read.stopped_at_known || reached_the_known,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post(pk: u64, taken_at: i64) -> Seen {
        Seen {
            pk,
            taken_at: Epoch::new(taken_at),
            pinned: false,
        }
    }

    fn pinned(pk: u64, taken_at: i64) -> Seen {
        Seen {
            pinned: true,
            ..post(pk, taken_at)
        }
    }

    fn read(posts: &[Seen]) -> Read<'_> {
        Read {
            posts,
            ended: false,
            stopped_at_known: false,
        }
    }

    fn known(pks: &[u64]) -> HashSet<u64> {
        pks.iter().copied().collect()
    }

    #[test]
    fn a_first_read_is_a_baseline_and_names_nothing() {
        let posts = [post(3, 300), post(2, 200)];
        let compared = compare(&HashSet::new(), None, &read(&posts));
        assert_eq!(compared.basis, Basis::Baseline);
        assert!(compared.news.is_empty());
        assert_eq!(compared.floor, Epoch::new(300));
        assert!(compared.complete);
    }

    #[test]
    fn a_post_newer_than_everything_seen_is_news() {
        let posts = [post(4, 400), post(3, 300), post(2, 200)];
        let compared = compare(&known(&[3, 2]), Some(Epoch::new(300)), &read(&posts));
        assert_eq!(compared.basis, Basis::Compared);
        assert_eq!(compared.news, vec![4]);
        assert_eq!(compared.floor, Epoch::new(400));
        assert!(compared.complete);
    }

    #[test]
    fn an_old_post_that_moved_up_after_a_deletion_is_not_news() {
        let posts = [post(2, 200), post(1, 100)];
        let compared = compare(&known(&[2]), Some(Epoch::new(300)), &read(&posts));
        assert!(compared.news.is_empty());
        assert_eq!(
            compared.floor,
            Epoch::new(300),
            "the floor never moves back"
        );
    }

    #[test]
    fn a_newly_pinned_old_post_is_not_news() {
        let posts = [pinned(1, 100), post(3, 300), post(2, 200)];
        let compared = compare(&known(&[3, 2]), Some(Epoch::new(300)), &read(&posts));
        assert!(compared.news.is_empty());
    }

    #[test]
    fn a_post_already_seen_is_never_news_again() {
        let posts = [post(4, 400)];
        let compared = compare(&known(&[4]), Some(Epoch::new(300)), &read(&posts));
        assert!(compared.news.is_empty());
    }

    #[test]
    fn two_posts_in_the_same_second_are_told_apart_by_pk() {
        let posts = [post(5, 400), post(4, 400)];
        let compared = compare(&known(&[4]), Some(Epoch::new(300)), &read(&posts));
        assert_eq!(compared.news, vec![5]);
    }

    #[test]
    fn a_read_that_reached_nothing_known_says_it_is_not_complete() {
        let posts = [post(9, 900), post(8, 800), pinned(1, 100)];
        let compared = compare(&known(&[1]), Some(Epoch::new(300)), &read(&posts));
        assert_eq!(compared.news, vec![9, 8]);
        assert!(
            !compared.complete,
            "a pinned post seen before says nothing about where the read reached"
        );

        let ended = Read {
            ended: true,
            ..read(&posts)
        };
        assert!(compare(&known(&[1]), Some(Epoch::new(300)), &ended).complete);
        let stopped = Read {
            stopped_at_known: true,
            ..read(&posts)
        };
        assert!(compare(&known(&[1]), Some(Epoch::new(300)), &stopped).complete);
    }

    #[test]
    fn the_first_post_of_an_empty_account_is_news() {
        let nothing = compare(&HashSet::new(), None, &read(&[]));
        assert_eq!(nothing.floor, Epoch::new(0));

        let posts = [post(1, 100)];
        let compared = compare(
            &HashSet::new(),
            Some(nothing.floor),
            &Read {
                ended: true,
                ..read(&posts)
            },
        );
        assert_eq!(compared.news, vec![1]);
    }
}
