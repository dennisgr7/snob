//! Set operations between two account lists, **always by `pk`**: a username
//! changes, and crossing by name would turn a rename into a departure and an
//! arrival.

use std::collections::HashSet;

use crate::Pk;
use crate::model::{ListKind, User};

fn pk_set(users: &[User]) -> HashSet<Pk> {
    users.iter().map(|u| u.pk).collect()
}

/// Those in `a` and not in `b`, keeping the order of `a`.
pub fn difference(a: &[User], b: &[User]) -> Vec<User> {
    let in_b = pk_set(b);
    a.iter()
        .filter(|u| !in_b.contains(&u.pk))
        .cloned()
        .collect()
}

/// Those in both, keeping the order of `a`.
pub fn intersection(a: &[User], b: &[User]) -> Vec<User> {
    let in_b = pk_set(b);
    a.iter().filter(|u| in_b.contains(&u.pk)).cloned().collect()
}

/// A crossing of one account's two lists, as `unfollowers`, `fans` and
/// `friends` read them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Crossing {
    /// Those it follows who do not follow it back.
    Unfollowers,
    /// Those who follow it and it does not follow.
    Fans,
    /// Those that follow each other with it.
    Friends,
}

impl Crossing {
    pub const ALL: [Self; 3] = [Self::Unfollowers, Self::Fans, Self::Friends];

    /// The list the result comes out of.
    pub const fn base(self) -> ListKind {
        match self {
            Self::Unfollowers => ListKind::Following,
            Self::Fans | Self::Friends => ListKind::Followers,
        }
    }

    /// The list it is crossed against, **which must be whole**: an account
    /// missing from it shows up in the result without deserving to.
    pub const fn against(self) -> ListKind {
        match self {
            Self::Unfollowers => ListKind::Followers,
            Self::Fans | Self::Friends => ListKind::Following,
        }
    }

    /// The two lists in the order a crossing walks them, which is the order
    /// it is priced in: the one crossed against first, so an incomplete one
    /// is found out before the second walk is spent.
    pub const fn walk_order(self) -> &'static [ListKind] {
        match self {
            Self::Unfollowers => const { &[Self::Unfollowers.against(), Self::Unfollowers.base()] },
            Self::Fans => const { &[Self::Fans.against(), Self::Fans.base()] },
            Self::Friends => const { &[Self::Friends.against(), Self::Friends.base()] },
        }
    }

    /// The crossing of `base` against `against`, by pk, in `base`'s order.
    pub fn of(self, base: &[User], against: &[User]) -> Vec<User> {
        match self {
            Self::Unfollowers | Self::Fans => difference(base, against),
            Self::Friends => intersection(base, against),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unfollowers => "unfollowers",
            Self::Fans => "fans",
            Self::Friends => "friends",
        }
    }
}

/// One of the sets a scan of an account's two lists shows: either list, a
/// crossing of them, or who of the viewer's following follow the account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScanSet {
    Followers,
    Following,
    Friends,
    Fans,
    Unfollowers,
    /// The accounts the viewer follows among the account's followers: only
    /// of another account.
    FollowedBy,
}

impl ScanSet {
    pub const ALL: [Self; 6] = [
        Self::Followers,
        Self::Following,
        Self::Friends,
        Self::Fans,
        Self::Unfollowers,
        Self::FollowedBy,
    ];

    /// The command that prints it, and its key in `scan`'s JSON.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Followers => "followers",
            Self::Following => "following",
            Self::Friends => "friends",
            Self::Fans => "fans",
            Self::Unfollowers => "unfollowers",
            Self::FollowedBy => "followed_by",
        }
    }

    /// The crossing it is, for the three that are one.
    pub fn crossing(self) -> Option<Crossing> {
        match self {
            Self::Friends => Some(Crossing::Friends),
            Self::Fans => Some(Crossing::Fans),
            Self::Unfollowers => Some(Crossing::Unfollowers),
            Self::Followers | Self::Following | Self::FollowedBy => None,
        }
    }

    /// The list its accounts come out of, in whose order they are.
    pub fn base(self) -> ListKind {
        match self {
            Self::Followers | Self::FollowedBy | Self::Friends | Self::Fans => ListKind::Followers,
            Self::Following | Self::Unfollowers => ListKind::Following,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_scan_set_is_spelled_as_its_command() {
        let spelled: Vec<&str> = ScanSet::ALL.iter().map(|set| set.as_str()).collect();
        assert_eq!(
            spelled,
            [
                "followers",
                "following",
                "friends",
                "fans",
                "unfollowers",
                "followed_by"
            ]
        );
        for crossing in Crossing::ALL {
            let set = ScanSet::ALL
                .into_iter()
                .find(|set| set.crossing() == Some(crossing))
                .unwrap();
            assert_eq!(set.as_str(), crossing.as_str());
            assert_eq!(set.base(), crossing.base());
        }
        assert_eq!(ScanSet::FollowedBy.base(), ListKind::Followers);
        assert_eq!(ScanSet::Unfollowers.base(), ListKind::Following);
    }

    #[test]
    fn a_crossing_walks_the_list_it_is_crossed_against_first() {
        for crossing in Crossing::ALL {
            assert_eq!(
                crossing.walk_order(),
                [crossing.against(), crossing.base()],
                "{crossing:?}"
            );
        }
        assert_eq!(
            Crossing::Fans.walk_order(),
            [ListKind::Following, ListKind::Followers]
        );
    }

    /// Plain numbers in, ids out: the arithmetic under test is about which
    /// accounts are in which list, and spelling `Pk::new` sixteen times says
    /// nothing about it.
    fn users(pks: &[u64]) -> Vec<User> {
        pks.iter()
            .map(|&pk| User::named(Pk::new(pk), format!("u{pk}")))
            .collect()
    }

    fn pks(us: &[User]) -> Vec<u64> {
        us.iter().map(|u| u.pk.get()).collect()
    }

    #[test]
    fn difference_keeps_the_order_of_the_first_list() {
        let a = users(&[3, 1, 2, 4]);
        let b = users(&[2, 4]);
        assert_eq!(pks(&difference(&a, &b)), vec![3, 1]);
    }

    #[test]
    fn intersection_keeps_the_order_of_the_first_list() {
        let a = users(&[3, 1, 2, 4]);
        let b = users(&[4, 2]);
        assert_eq!(pks(&intersection(&a, &b)), vec![2, 4]);
    }

    #[test]
    fn an_empty_list_gives_the_expected_result() {
        let a = users(&[1, 2]);
        assert_eq!(pks(&difference(&a, &[])), vec![1, 2]);
        assert!(intersection(&a, &[]).is_empty());
        assert!(difference(&[], &a).is_empty());
    }

    /// Someone who renamed themselves between captures is still the same
    /// person: crossing by username would show them as a departure and an
    /// arrival at once.
    #[test]
    fn lists_are_crossed_by_id_and_not_by_username() {
        let before = users(&[7]);
        let mut after = users(&[7]);
        after[0].username = "renamed_themselves".into();

        assert!(difference(&before, &after).is_empty());
        assert_eq!(pks(&intersection(&before, &after)), vec![7]);
    }

    #[test]
    fn two_identical_lists_leave_no_difference() {
        let a = users(&[1, 2, 3]);
        assert!(difference(&a, &a).is_empty());
        assert_eq!(pks(&intersection(&a, &a)), vec![1, 2, 3]);
    }

    /// Each crossing reads out of its base list against the other, and the
    /// three with the two lists add up as the commands' counts do.
    #[test]
    fn the_crossings_read_their_base_against_the_other_list() {
        let followers = users(&[1, 2, 3]);
        let following = users(&[2, 3, 4, 5]);
        let of = |crossing: Crossing| {
            let (base, against) = match crossing.base() {
                ListKind::Followers => (&followers, &following),
                ListKind::Following => (&following, &followers),
            };
            crossing
                .of(base, against)
                .iter()
                .map(|u| u.pk.get())
                .collect::<Vec<_>>()
        };
        assert_eq!(of(Crossing::Unfollowers), [4, 5]);
        assert_eq!(of(Crossing::Fans), [1]);
        assert_eq!(of(Crossing::Friends), [2, 3]);
        for crossing in Crossing::ALL {
            assert_ne!(crossing.base(), crossing.against());
        }
    }
}
