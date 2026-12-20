use serde::{Deserialize, Serialize};

use super::{Document, json};
use crate::Epoch;
use crate::model::{ListKind, StopReason};
use crate::sets::Crossing;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListAsk {
    Followers,
    Following,
    Unfollowers,
    Fans,
    #[serde(alias = "mutuals")]
    Friends,
}

impl ListAsk {
    pub const ALL: [Self; 5] = [
        Self::Followers,
        Self::Following,
        Self::Unfollowers,
        Self::Fans,
        Self::Friends,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Followers => "followers",
            Self::Following => "following",
            Self::Unfollowers => "unfollowers",
            Self::Fans => "fans",
            Self::Friends => "friends",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "mutuals" => Some(Self::Friends),
            name => Self::ALL.into_iter().find(|ask| ask.as_str() == name),
        }
    }

    pub const fn crossing(self) -> Option<Crossing> {
        match self {
            Self::Unfollowers => Some(Crossing::Unfollowers),
            Self::Fans => Some(Crossing::Fans),
            Self::Friends => Some(Crossing::Friends),
            Self::Followers | Self::Following => None,
        }
    }

    pub const fn walks(self) -> &'static [ListKind] {
        match self {
            Self::Followers => &[ListKind::Followers],
            Self::Following => &[ListKind::Following],
            Self::Unfollowers => Crossing::Unfollowers.walk_order(),
            Self::Fans => Crossing::Fans.walk_order(),
            Self::Friends => Crossing::Friends.walk_order(),
        }
    }
}

impl From<ListKind> for ListAsk {
    fn from(kind: ListKind) -> Self {
        match kind {
            ListKind::Followers => Self::Followers,
            ListKind::Following => Self::Following,
        }
    }
}

impl From<Crossing> for ListAsk {
    fn from(crossing: Crossing) -> Self {
        match crossing {
            Crossing::Unfollowers => Self::Unfollowers,
            Crossing::Fans => Self::Fans,
            Crossing::Friends => Self::Friends,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Served {
    #[serde(with = "list_kind")]
    pub list: ListKind,
    pub from: String,
    pub taken_at: Epoch,
    pub cooldown_until: Option<Epoch>,
    #[serde(with = "stop_reason")]
    pub reason: StopReason,
    // contract: absent when none was applied.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub own_changes: usize,
    // contract: absent unless Instagram said so; then true.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub limited: bool,
}

impl Document for Served {
    const NAME: &'static str = "served";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

pub(crate) mod list_kind {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    use crate::model::ListKind;

    pub fn serialize<S: Serializer>(kind: &ListKind, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(kind.as_str())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<ListKind, D::Error> {
        let token = String::deserialize(deserializer)?;
        token
            .parse()
            .map_err(|()| D::Error::unknown_variant(&token, &["followers", "following"]))
    }
}

mod stop_reason {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    use crate::model::StopReason;

    pub fn serialize<S: Serializer>(reason: &StopReason, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(reason.as_str())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<StopReason, D::Error> {
        let token = String::deserialize(deserializer)?;
        StopReason::ALL
            .into_iter()
            .find(|reason| reason.as_str() == token)
            .ok_or_else(|| D::Error::custom(format!("no walk ends as {token:?}")))
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn walked() -> Served {
    Served {
        list: ListKind::Followers,
        from: "walked".into(),
        taken_at: Epoch::new(1_800_000_000),
        cooldown_until: None,
        reason: StopReason::Completed,
        own_changes: 0,
        limited: false,
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn in_a_cooldown() -> Served {
    Served {
        list: ListKind::Following,
        from: "stored_in_cooldown".into(),
        taken_at: Epoch::new(1_773_583_200),
        cooldown_until: Some(Epoch::new(1_773_590_400)),
        reason: StopReason::Truncated,
        own_changes: 2,
        limited: true,
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<super::Sample> {
    vec![
        (Served::NAME, json(&in_a_cooldown())),
        ("served_walked", json(&walked())),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_served_line_serializes_to_the_contract_shape() {
        insta::assert_snapshot!(
            Served::NAME,
            serde_json::to_string_pretty(&in_a_cooldown().to_json()).unwrap()
        );
        insta::assert_snapshot!(
            "served_walked",
            serde_json::to_string_pretty(&walked().to_json()).unwrap()
        );
    }

    #[test]
    fn a_served_line_says_only_what_happened_and_reads_back() {
        let plain = walked().to_json();
        assert!(plain.get("own_changes").is_none());
        assert!(plain.get("limited").is_none());
        let full = in_a_cooldown().to_json();
        assert_eq!(full["own_changes"], 2);
        assert_eq!(full["limited"], true);
        for served in [walked(), in_a_cooldown()] {
            let back: Served = serde_json::from_value(served.to_json()).unwrap();
            assert_eq!(back, served);
        }
        let unknown = serde_json::json!({
            "list": "followers", "from": "walked", "taken_at": 1,
            "cooldown_until": null, "reason": "gave_up",
        });
        assert!(serde_json::from_value::<Served>(unknown).is_err());
    }

    #[test]
    fn every_ask_is_spelled_as_its_command_and_parsed_back() {
        for ask in ListAsk::ALL {
            assert_eq!(ListAsk::parse(ask.as_str()), Some(ask));
            assert_eq!(json(&ask), serde_json::json!(ask.as_str()));
            let read: ListAsk = serde_json::from_value(json(&ask)).unwrap();
            assert_eq!(read, ask);
        }
        assert_eq!(ListAsk::parse("mutuals"), Some(ListAsk::Friends));
        let mutuals: ListAsk = serde_json::from_value(serde_json::json!("mutuals")).unwrap();
        assert_eq!(mutuals, ListAsk::Friends);
        assert_eq!(json(&mutuals), serde_json::json!("friends"));
        assert_eq!(ListAsk::parse("scan"), None);
        for crossing in Crossing::ALL {
            let ask = ListAsk::from(crossing);
            assert_eq!(ask.crossing(), Some(crossing));
            assert_eq!(ask.as_str(), crossing.as_str());
        }
        for kind in [ListKind::Followers, ListKind::Following] {
            let ask = ListAsk::from(kind);
            assert_eq!(ask.crossing(), None);
            assert_eq!(ask.as_str(), kind.as_str());
        }
    }

    #[test]
    fn an_ask_walks_its_lists_in_walk_order() {
        assert_eq!(ListAsk::Followers.walks(), [ListKind::Followers]);
        assert_eq!(ListAsk::Following.walks(), [ListKind::Following]);
        assert_eq!(
            ListAsk::Unfollowers.walks(),
            [ListKind::Followers, ListKind::Following]
        );
        for ask in [ListAsk::Fans, ListAsk::Friends] {
            assert_eq!(ask.walks(), [ListKind::Following, ListKind::Followers]);
        }
        for crossing in Crossing::ALL {
            assert_eq!(ListAsk::from(crossing).walks(), crossing.walk_order());
        }
    }
}
