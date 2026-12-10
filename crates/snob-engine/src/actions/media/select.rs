//! Which of a listing's things a download takes, by the numbers the listing
//! printed (`-d 1,3`, `-d all`, an agent's `items`), and **the one sentence
//! for a number it does not hold**, whichever front asked.
//!
//! A number past the listing is refused before the first file is asked for,
//! so `-d 3,9` against five saves nothing rather than three files and an
//! error. A container holds its items (a post, a highlight); an account has
//! its stories and its highlights.

use anyhow::{Result, anyhow};
use serde::Serialize;
use snob_core::model::printable;

/// The things of a listing a download takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Selection {
    /// Every one listed; none of an empty listing.
    All,
    /// These, counted from 1, in the order they were asked for.
    These(Vec<usize>),
}

/// What a listing is of, as its sentence names it: what holds or has the
/// things a [`Selection`] numbers, and how many.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holder<'a> {
    /// A post's items, the post by its code.
    Post { code: &'a str, items: usize },
    /// The stories an account has up.
    Stories { username: &'a str, stories: usize },
    /// An account's highlights tray.
    Tray {
        username: &'a str,
        highlights: usize,
    },
    /// The items of highlight `number` of an account's tray.
    Highlight {
        username: &'a str,
        number: usize,
        items: usize,
    },
    /// The posts read from an account's grid or tab.
    Grid {
        username: &'a str,
        posts: usize,
        more: bool,
    },
}

impl Selection {
    /// The numbers chosen of what `of` holds, each once, in the order they
    /// were asked for; refused with [`Holder::no_such`] at the first that is
    /// not there, zero among them.
    pub fn numbers(self, of: &Holder<'_>) -> Result<Vec<usize>> {
        let len = of.len();
        let asked = match self {
            Selection::All => return Ok((1..=len).collect()),
            Selection::These(asked) => asked,
        };
        let mut chosen = Vec::with_capacity(asked.len());
        for number in asked {
            if number == 0 || number > len {
                return Err(of.no_such(number));
            }
            if !chosen.contains(&number) {
                chosen.push(number);
            }
        }
        Ok(chosen)
    }
}

impl Holder<'_> {
    /// How many things the listing holds.
    pub fn len(&self) -> usize {
        match *self {
            Holder::Post { items, .. } | Holder::Highlight { items, .. } => items,
            Holder::Stories { stories, .. } => stories,
            Holder::Tray { highlights, .. } => highlights,
            Holder::Grid { posts, .. } => posts,
        }
    }

    /// Whether the listing holds nothing.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The refusal of `asked`, a number the listing does not hold: what
    /// was asked for, and what there is.
    pub fn no_such(&self, asked: usize) -> anyhow::Error {
        match *self {
            Holder::Post { code, items } => anyhow!(
                "there is no item {asked}: the post {code} holds {}",
                counted(items, "items")
            ),
            Holder::Stories { username, stories } => anyhow!(
                "there is no story {asked}: @{} has {}",
                printable(username),
                counted(stories, "stories")
            ),
            Holder::Tray {
                username,
                highlights,
            } => anyhow!(
                "there is no highlight {asked}: @{} has {}",
                printable(username),
                counted(highlights, "highlights")
            ),
            Holder::Highlight {
                username,
                number,
                items,
            } => anyhow!(
                "there is no item {asked}: highlight {number} of @{} holds {}",
                printable(username),
                counted(items, "items")
            ),
            Holder::Grid {
                username,
                posts,
                more,
            } => {
                let tail = if more {
                    " in the pages read; --pages reads further"
                } else {
                    ""
                };
                anyhow!(
                    "there is no post {asked}: the grid of @{} holds {}{tail}",
                    printable(username),
                    counted(posts, "posts")
                )
            }
        }
    }
}

/// `one`, `no items` or `3 items`: how many a sentence says there are.
fn counted(count: usize, things: &str) -> String {
    match count {
        0 => format!("no {things}"),
        1 => "one".to_string(),
        n => format!("{n} {things}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every holder says its sentence, for none, one and several, and the
    /// account's name is made safe to print.
    #[test]
    fn every_holder_says_its_sentence() {
        let post = |items| Holder::Post {
            code: "ABC123",
            items,
        };
        let stories = |stories| Holder::Stories {
            username: "some\u{1b}one",
            stories,
        };
        let tray = |highlights| Holder::Tray {
            username: "someone",
            highlights,
        };
        let highlight = |items| Holder::Highlight {
            username: "someone",
            number: 2,
            items,
        };
        let cases = [
            (
                post(0),
                1,
                "there is no item 1: the post ABC123 holds no items",
            ),
            (post(1), 2, "there is no item 2: the post ABC123 holds one"),
            (
                post(3),
                9,
                "there is no item 9: the post ABC123 holds 3 items",
            ),
            (
                stories(0),
                1,
                "there is no story 1: @someone has no stories",
            ),
            (stories(1), 3, "there is no story 3: @someone has one"),
            (stories(4), 9, "there is no story 9: @someone has 4 stories"),
            (
                tray(0),
                1,
                "there is no highlight 1: @someone has no highlights",
            ),
            (tray(1), 2, "there is no highlight 2: @someone has one"),
            (
                tray(5),
                9,
                "there is no highlight 9: @someone has 5 highlights",
            ),
            (
                highlight(0),
                1,
                "there is no item 1: highlight 2 of @someone holds no items",
            ),
            (
                highlight(1),
                4,
                "there is no item 4: highlight 2 of @someone holds one",
            ),
            (
                highlight(2),
                9,
                "there is no item 9: highlight 2 of @someone holds 2 items",
            ),
        ];
        for (holder, asked, said) in cases {
            assert_eq!(holder.no_such(asked).to_string(), said, "{holder:?}");
        }
    }

    /// `all` is every number of the listing and none of an empty one; the
    /// numbers asked for keep their order, each once.
    #[test]
    fn a_selection_is_the_listings_numbers_in_the_order_asked() {
        let five = Holder::Stories {
            username: "someone",
            stories: 5,
        };
        let none = Holder::Stories {
            username: "someone",
            stories: 0,
        };
        assert_eq!(Selection::All.numbers(&five).unwrap(), [1, 2, 3, 4, 5]);
        assert!(Selection::All.numbers(&none).unwrap().is_empty());
        assert_eq!(
            Selection::These(vec![3, 1, 3]).numbers(&five).unwrap(),
            [3, 1]
        );
    }

    /// A number the listing does not hold refuses the whole selection with
    /// the holder's sentence for the first such number, zero included.
    #[test]
    fn a_number_past_the_listing_refuses_the_whole_selection() {
        let tray = Holder::Tray {
            username: "someone",
            highlights: 5,
        };
        let refused = Selection::These(vec![3, 9, 7]).numbers(&tray);
        assert_eq!(
            refused.unwrap_err().to_string(),
            "there is no highlight 9: @someone has 5 highlights"
        );
        let zero = Selection::These(vec![0]).numbers(&tray);
        assert_eq!(
            zero.unwrap_err().to_string(),
            "there is no highlight 0: @someone has 5 highlights"
        );
        let empty = Holder::Tray {
            username: "someone",
            highlights: 0,
        };
        assert_eq!(
            Selection::These(vec![1])
                .numbers(&empty)
                .unwrap_err()
                .to_string(),
            "there is no highlight 1: @someone has no highlights"
        );
    }

    /// A request carries its selection as a token an agent's yes is bound to.
    #[test]
    fn a_selection_serializes_as_a_token() {
        assert_eq!(
            serde_json::to_value(Selection::All).unwrap(),
            serde_json::json!("all")
        );
        assert_eq!(
            serde_json::to_value(Selection::These(vec![2, 4])).unwrap(),
            serde_json::json!({"these": [2, 4]})
        );
    }
}
