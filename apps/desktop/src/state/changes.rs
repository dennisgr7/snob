use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use snob_core::Pk;

use super::post::{Circle, Opening};
use super::profile::Side;
use crate::backend::{Moves, Person};

pub const STACKED: usize = 4;
pub const LISTED: usize = 30;
pub const PICTURE_CIRCLE: f32 = 26.0;
pub const RING: f32 = 2.0;
pub const OVERLAP: f32 = 9.0;
pub const TOGGLE: f32 = 36.0;
pub const TOGGLE_PAD: f32 = 4.0;
pub const CHEVRON: f32 = 14.0;
pub const GAP: f32 = 10.0;
pub const ROW: f32 = 44.0;
pub const ROW_CIRCLE: f32 = 30.0;
pub const LIST_PAD: f32 = 2.0;
pub const LEFT_OUT: f32 = 24.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Place {
    Home,
    Details,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Gained,
    Lost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Key {
    pub place: Place,
    pub owner: Pk,
    pub side: Side,
    pub kind: Kind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group<'a> {
    pub key: Key,
    pub people: &'a [Person],
}

pub fn groups<'a>(place: Place, owner: Pk, moves: &'a [Moves; 2]) -> Vec<Group<'a>> {
    let mut found = Vec::new();
    for (side, moved) in [Side::Followers, Side::Following].into_iter().zip(moves) {
        for (kind, people) in [(Kind::Gained, &moved.gained), (Kind::Lost, &moved.lost)] {
            if !people.is_empty() {
                found.push(Group {
                    key: Key {
                        place,
                        owner,
                        side,
                        kind,
                    },
                    people,
                });
            }
        }
    }
    found
}

pub fn stacked(people: &[Person]) -> &[Person] {
    &people[..people.len().min(STACKED)]
}

pub fn more(people: &[Person]) -> usize {
    people.len().saturating_sub(STACKED)
}

pub fn listed(people: &[Person]) -> &[Person] {
    &people[..people.len().min(LISTED)]
}

pub fn left_out(people: &[Person]) -> usize {
    people.len().saturating_sub(LISTED)
}

pub fn stack_wide(shown: usize) -> f32 {
    if shown == 0 {
        0.0
    } else {
        PICTURE_CIRCLE + (shown - 1) as f32 * (PICTURE_CIRCLE - OVERLAP)
    }
}

pub fn stacked_at(n: usize) -> f32 {
    n as f32 * (PICTURE_CIRCLE - OVERLAP)
}

pub fn list_tall(people: &[Person]) -> f32 {
    let left_out = if left_out(people) > 0 { LEFT_OUT } else { 0.0 };
    LIST_PAD + listed(people).len() as f32 * ROW + left_out
}

pub fn stacked_circle(n: usize, shown: usize, wide: f32) -> Circle {
    let stack_left = wide - TOGGLE_PAD - CHEVRON - GAP - stack_wide(shown);
    Circle {
        x: stack_left + stacked_at(n) + RING,
        y: (TOGGLE - PICTURE_CIRCLE) / 2.0 + RING,
        size: PICTURE_CIRCLE - 2.0 * RING,
    }
}

pub fn row_circle(at: usize) -> Circle {
    Circle {
        x: TOGGLE_PAD,
        y: TOGGLE + LIST_PAD + at as f32 * ROW + (ROW - ROW_CIRCLE) / 2.0,
        size: ROW_CIRCLE,
    }
}

#[derive(Debug, Default)]
pub struct Open(HashMap<Key, Opening>);

impl Open {
    pub fn is_open(&self, key: &Key) -> bool {
        self.0.get(key).is_some_and(|opening| opening.open)
    }

    pub fn at(&self, key: &Key, through: f32) -> f32 {
        self.0.get(key).map_or(0.0, |opening| opening.at(through))
    }

    pub fn toggle(&mut self, key: Key, through: f32) -> bool {
        self.0.entry(key).or_default().turn(through)
    }
}

#[derive(Debug, Default)]
pub struct Pictures {
    came: HashMap<Pk, PathBuf>,
    asked: HashSet<Pk>,
}

impl Pictures {
    pub fn of(&self, person: &Person) -> Option<PathBuf> {
        person
            .picture
            .clone()
            .or_else(|| self.came.get(&person.named.pk).cloned())
    }

    pub fn arrived(&mut self, pk: Pk, picture: PathBuf) {
        self.came.insert(pk, picture);
    }

    pub fn wanted<'a>(&mut self, shown: impl IntoIterator<Item = &'a Person>) -> Vec<(Pk, String)> {
        shown
            .into_iter()
            .filter(|person| person.picture.is_none() && !self.came.contains_key(&person.named.pk))
            .filter_map(|person| Some((person.named.pk, person.picture_from.clone()?)))
            .filter(|(pk, _)| self.asked.insert(*pk))
            .collect()
    }

    pub fn forget(&mut self) {
        self.came.clear();
        self.asked.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::flow::Named;

    fn person(n: u64, from: Option<&str>) -> Person {
        Person {
            named: Named {
                pk: Pk::new(n),
                username: Some(format!("user{n}")),
            },
            full_name: None,
            is_private: false,
            is_verified: false,
            picture: None,
            picture_from: from.map(str::to_string),
            you_follow: None,
            you_requested: None,
        }
    }

    fn crowd(n: u64) -> Vec<Person> {
        (1..=n)
            .map(|n| person(n, Some("https://x/y.jpg")))
            .collect()
    }

    fn key(kind: Kind) -> Key {
        Key {
            place: Place::Home,
            owner: Pk::new(1),
            side: Side::Followers,
            kind,
        }
    }

    #[test]
    fn a_change_starts_collapsed_and_each_click_flips_it() {
        let mut open = Open::default();
        assert!(!open.is_open(&key(Kind::Gained)));
        assert_eq!(open.at(&key(Kind::Gained), 1.0), 0.0);
        assert!(open.toggle(key(Kind::Gained), 1.0));
        assert!(open.is_open(&key(Kind::Gained)));
        assert_eq!(open.at(&key(Kind::Gained), 0.5), 0.5);
        assert_eq!(open.at(&key(Kind::Gained), 1.0), 1.0);
        assert!(!open.is_open(&key(Kind::Lost)));
        assert!(!open.toggle(key(Kind::Gained), 1.0));
        assert!(!open.is_open(&key(Kind::Gained)));
        assert_eq!(open.at(&key(Kind::Gained), 1.0), 0.0);
    }

    #[test]
    fn a_click_halfway_turns_back_from_where_the_list_is() {
        let mut open = Open::default();
        open.toggle(key(Kind::Gained), 1.0);
        assert!(!open.toggle(key(Kind::Gained), 0.4));
        assert_eq!(open.at(&key(Kind::Gained), 0.0), 0.4);
        assert_eq!(open.at(&key(Kind::Gained), 1.0), 0.0);
    }

    #[test]
    fn the_stacked_pictures_sit_left_of_the_chevron_and_fly_to_their_rows() {
        let wide = 300.0;
        let last = stacked_circle(2, 3, wide);
        assert_eq!(last.x + last.size + RING, wide - TOGGLE_PAD - CHEVRON - GAP);
        assert!(stacked_circle(0, 3, wide).x < last.x);
        assert_eq!(last.size, PICTURE_CIRCLE - 2.0 * RING);
        let row = row_circle(1);
        assert_eq!(row.y, TOGGLE + LIST_PAD + ROW + (ROW - ROW_CIRCLE) / 2.0);
        let landed = last.toward(row, 1.0);
        assert!((landed.x - row.x).abs() < 1e-3 && (landed.y - row.y).abs() < 1e-3);
        assert_eq!(last.toward(row, 0.0), last);
    }

    #[test]
    fn the_list_is_as_tall_as_its_rows_and_the_line_of_those_left_out() {
        assert_eq!(list_tall(&crowd(3)), LIST_PAD + 3.0 * ROW);
        assert_eq!(
            list_tall(&crowd(LISTED as u64 + 2)),
            LIST_PAD + LISTED as f32 * ROW + LEFT_OUT
        );
    }

    #[test]
    fn the_stack_shows_a_few_pictures_and_counts_the_rest() {
        let few = crowd(3);
        assert_eq!(stacked(&few).len(), 3);
        assert_eq!(more(&few), 0);
        let exact = crowd(STACKED as u64);
        assert_eq!(more(&exact), 0);
        let many = crowd(STACKED as u64 + 7);
        assert_eq!(stacked(&many).len(), STACKED);
        assert_eq!(more(&many), 7);
    }

    #[test]
    fn the_list_is_bounded_and_says_how_many_it_left_out() {
        let many = crowd(LISTED as u64 + 5);
        assert_eq!(listed(&many).len(), LISTED);
        assert_eq!(left_out(&many), 5);
        assert_eq!(left_out(&crowd(2)), 0);
    }

    #[test]
    fn a_change_with_nobody_in_it_shows_nothing() {
        let nobody = [Moves::default(), Moves::default()];
        assert!(groups(Place::Home, Pk::new(1), &nobody).is_empty());
        assert_eq!(stack_wide(0), 0.0);
        let some = [
            Moves {
                gained: crowd(2),
                lost: Vec::new(),
            },
            Moves {
                gained: Vec::new(),
                lost: crowd(1),
            },
        ];
        let found = groups(Place::Details, Pk::new(1), &some);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].key.side, Side::Followers);
        assert_eq!(found[0].key.kind, Kind::Gained);
        assert_eq!(found[1].key.side, Side::Following);
        assert_eq!(found[1].key.kind, Kind::Lost);
    }

    #[test]
    fn a_picture_is_asked_for_once_and_only_when_it_is_missing() {
        let mut pictures = Pictures::default();
        let mut kept = person(2, Some("https://x/2.jpg"));
        kept.picture = Some(PathBuf::from("kept.jpg"));
        let people = [person(1, Some("https://x/1.jpg")), kept, person(3, None)];
        let wanted = pictures.wanted(&people);
        assert_eq!(wanted, vec![(Pk::new(1), "https://x/1.jpg".to_string())]);
        assert!(pictures.wanted(&people).is_empty());
        assert_eq!(pictures.of(&people[1]), Some(PathBuf::from("kept.jpg")));
        assert_eq!(pictures.of(&people[0]), None);
        pictures.arrived(Pk::new(1), PathBuf::from("one.jpg"));
        assert_eq!(pictures.of(&people[0]), Some(PathBuf::from("one.jpg")));
    }

    #[test]
    fn the_stack_is_as_wide_as_its_overlapping_circles() {
        assert_eq!(stack_wide(1), PICTURE_CIRCLE);
        assert_eq!(
            stack_wide(3),
            PICTURE_CIRCLE + 2.0 * (PICTURE_CIRCLE - OVERLAP)
        );
        assert_eq!(stacked_at(0), 0.0);
    }
}
