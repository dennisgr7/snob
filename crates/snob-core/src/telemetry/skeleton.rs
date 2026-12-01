//! The structure of an answer without any of its values: which keys of the
//! dictionary it has, and what kind of value each holds.
//!
//! [`Skeleton::of`] is the one constructor. It reads the JSON with a visitor
//! of its own: no scalar is kept (a string is visited and dropped), a key not
//! in the dictionary ([`super::keys`]) becomes `unknown`, an object becomes
//! its fields sorted by key, an array the union of its items, and a value's
//! kinds are a set, so a field that is sometimes `null` says so.

use serde::de::{DeserializeSeed, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};

use super::anon::anonymous;
use super::closed::closed;
use super::keys::Key;

/// How deep an answer is described: an object or array below this is
/// recorded by its kind alone. Instagram's deepest answers snob reads nest
/// about 12 levels, so 32 describes every real one whole.
pub const DEPTH_AT_MOST: u8 = 32;

/// How many keys outside the dictionary one object may have before it is
/// taken for a map keyed by data (pks, media ids, names) and collapses into
/// one `unknown` field holding the union of all its values. No object snob
/// reads has more than a few dozen keys.
pub const UNKNOWN_KEYS_AT_MOST: u32 = 64;

closed! {
    /// A kind of JSON value.
    pub enum Kind {
        Null = "null",
        Bool = "bool",
        Number = "number",
        Text = "string",
        Array = "array",
        Object = "object",
    }
}

impl Kind {
    /// Its bit in [`Skeleton::kinds`].
    pub const fn bit(self) -> u8 {
        1 << self as u8
    }
}

anonymous! {
    /// The structure of a JSON value.
    pub struct Skeleton {
        /// The [`Kind`]s it was seen as, one bit each.
        kinds: u8,
        /// An object's fields, sorted by their keys' words.
        fields: Vec<Field>,
        /// The union of an array's items.
        items: Option<Box<Skeleton>>,
    }
}

anonymous! {
    /// One field of an object.
    pub struct Field {
        key: Key,
        value: Skeleton,
    }
}

/// A skeleton's identity: the first 8 bytes of the SHA-256 of its canonical
/// JSON, so the same structure answered a thousand times is stored once.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(transparent)]
pub struct ShapeId(u64);

impl ShapeId {
    pub const fn new(id: u64) -> Self {
        Self(id)
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

impl Skeleton {
    /// The structure of `body`, a JSON answer, with the `for (;;);` guard
    /// Instagram puts before some stripped. `None` when it is not JSON.
    pub fn of(body: &str) -> Option<Skeleton> {
        let body = body.trim_start();
        let body = body.strip_prefix("for (;;);").unwrap_or(body);
        let mut reader = serde_json::Deserializer::from_str(body);
        let skeleton = Reader(0).deserialize(&mut reader).ok()?;
        reader.end().ok()?;
        Some(skeleton)
    }

    pub fn kinds(&self) -> impl Iterator<Item = Kind> + '_ {
        Kind::ALL
            .iter()
            .copied()
            .filter(|kind| self.kinds & kind.bit() != 0)
    }

    pub fn fields(&self) -> &[Field] {
        &self.fields
    }

    pub fn items(&self) -> Option<&Skeleton> {
        self.items.as_deref()
    }

    /// Every key it names, at any depth, each once, in no promised order.
    pub fn keys(&self) -> Vec<Key> {
        let mut keys = Vec::new();
        self.gather(&mut keys);
        keys.sort_unstable();
        keys.dedup();
        keys
    }

    fn gather(&self, keys: &mut Vec<Key>) {
        for field in &self.fields {
            keys.push(field.key);
            field.value.gather(keys);
        }
        if let Some(items) = &self.items {
            items.gather(keys);
        }
    }

    /// Its identity.
    pub fn id(&self) -> ShapeId {
        use sha2::{Digest, Sha256};
        let canonical = serde_json::to_vec(self).expect("a skeleton serializes");
        let digest = Sha256::digest(&canonical);
        let mut first = [0; 8];
        first.copy_from_slice(&digest[..8]);
        ShapeId(u64::from_be_bytes(first))
    }

    fn of_kind(kind: Kind) -> Skeleton {
        Skeleton {
            kinds: kind.bit(),
            fields: Vec::new(),
            items: None,
        }
    }

    /// Adds what `other` was seen as to this.
    pub fn union(&mut self, other: Skeleton) {
        self.kinds |= other.kinds;
        for field in other.fields {
            self.add_field(field.key, field.value);
        }
        match (&mut self.items, other.items) {
            (Some(mine), Some(theirs)) => mine.union(*theirs),
            (mine @ None, theirs) => *mine = theirs,
            (Some(_), None) => {}
        }
    }

    fn add_field(&mut self, key: Key, value: Skeleton) {
        match self
            .fields
            .binary_search_by(|field| field.key.as_str().cmp(key.as_str()))
        {
            Ok(at) => self.fields[at].value.union(value),
            Err(at) => self.fields.insert(at, Field { key, value }),
        }
    }
}

impl Field {
    pub fn key(&self) -> Key {
        self.key
    }

    pub fn value(&self) -> &Skeleton {
        &self.value
    }
}

/// Reads one value at the depth it holds.
struct Reader(u8);

impl<'de> DeserializeSeed<'de> for Reader {
    type Value = Skeleton;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Skeleton, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Reader {
    type Value = Skeleton;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a JSON value")
    }

    fn visit_unit<E: serde::de::Error>(self) -> Result<Skeleton, E> {
        Ok(Skeleton::of_kind(Kind::Null))
    }

    fn visit_none<E: serde::de::Error>(self) -> Result<Skeleton, E> {
        Ok(Skeleton::of_kind(Kind::Null))
    }

    fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<Skeleton, E> {
        Ok(Skeleton::of_kind(Kind::Bool))
    }

    fn visit_i64<E: serde::de::Error>(self, _: i64) -> Result<Skeleton, E> {
        Ok(Skeleton::of_kind(Kind::Number))
    }

    fn visit_u64<E: serde::de::Error>(self, _: u64) -> Result<Skeleton, E> {
        Ok(Skeleton::of_kind(Kind::Number))
    }

    fn visit_i128<E: serde::de::Error>(self, _: i128) -> Result<Skeleton, E> {
        Ok(Skeleton::of_kind(Kind::Number))
    }

    fn visit_u128<E: serde::de::Error>(self, _: u128) -> Result<Skeleton, E> {
        Ok(Skeleton::of_kind(Kind::Number))
    }

    fn visit_f64<E: serde::de::Error>(self, _: f64) -> Result<Skeleton, E> {
        Ok(Skeleton::of_kind(Kind::Number))
    }

    fn visit_str<E: serde::de::Error>(self, _: &str) -> Result<Skeleton, E> {
        Ok(Skeleton::of_kind(Kind::Text))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Skeleton, A::Error> {
        let mut skeleton = Skeleton::of_kind(Kind::Array);
        if self.0 >= DEPTH_AT_MOST {
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            return Ok(skeleton);
        }
        while let Some(item) = seq.next_element_seed(Reader(self.0 + 1))? {
            match &mut skeleton.items {
                Some(items) => items.union(item),
                None => skeleton.items = Some(Box::new(item)),
            }
        }
        Ok(skeleton)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Skeleton, A::Error> {
        let mut skeleton = Skeleton::of_kind(Kind::Object);
        if self.0 >= DEPTH_AT_MOST {
            while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
            return Ok(skeleton);
        }
        let mut unknown = 0u32;
        while let Some(key) = map.next_key_seed(KeyOf)? {
            let value = map.next_value_seed(Reader(self.0 + 1))?;
            if !key.is_known() {
                unknown = unknown.saturating_add(1);
            }
            skeleton.add_field(key, value);
        }
        if unknown > UNKNOWN_KEYS_AT_MOST {
            let mut all = Skeleton {
                kinds: 0,
                fields: Vec::new(),
                items: None,
            };
            for field in std::mem::take(&mut skeleton.fields) {
                all.union(field.value);
            }
            skeleton.fields = vec![Field {
                key: Key::UNKNOWN,
                value: all,
            }];
        }
        Ok(skeleton)
    }
}

/// Reads a key into its place in the dictionary, keeping nothing of it.
struct KeyOf;

impl<'de> DeserializeSeed<'de> for KeyOf {
    type Value = Key;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Key, D::Error> {
        deserializer.deserialize_str(self)
    }
}

impl Visitor<'_> for KeyOf {
    type Value = Key;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a key")
    }

    fn visit_str<E: serde::de::Error>(self, key: &str) -> Result<Key, E> {
        Ok(Key::of(key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn json(skeleton: &Skeleton) -> String {
        serde_json::to_string(skeleton).unwrap()
    }

    #[test]
    fn no_value_of_the_answer_survives() {
        let body = r#"{"data":{"user":{"pk":"4340136074","username":"someone.private",
            "full_name":"Jane Q. Doe","profile_pic_url":"https://cdn.example/p/abc.jpg",
            "biography":"lives at 12 Elm Street","follower_count":98765,
            "is_private":true,"external_url":null}}}"#;
        let skeleton = Skeleton::of(body).unwrap();
        let written = json(&skeleton);
        for value in [
            "4340136074",
            "someone.private",
            "Jane",
            "Doe",
            "cdn.example",
            "abc.jpg",
            "Elm Street",
            "98765",
            "true",
        ] {
            assert!(!written.contains(value), "{value} survived: {written}");
        }
        for key in [
            "data",
            "user",
            "pk",
            "username",
            "full_name",
            "follower_count",
        ] {
            assert!(written.contains(&format!("\"{key}\"")), "{key} is lost");
        }
    }

    #[test]
    fn the_guard_before_the_json_is_stripped() {
        let with = Skeleton::of(r#"for (;;);{"data":{"viewer":null}}"#).unwrap();
        let without = Skeleton::of(r#"{"data":{"viewer":null}}"#).unwrap();
        assert_eq!(with, without);
        assert_eq!(Skeleton::of("<html>not json</html>"), None);
        assert_eq!(Skeleton::of(r#"{"data":1} trailing"#), None);
    }

    #[test]
    fn an_array_is_the_union_of_its_items() {
        let skeleton = Skeleton::of(r#"[{"pk":1},{"pk":null,"username":"a"},{"id":"2"}]"#).unwrap();
        let items = skeleton.items().unwrap();
        let fields: Vec<&str> = items.fields().iter().map(|f| f.key().as_str()).collect();
        assert_eq!(fields, ["id", "pk", "username"]);
        let pk = &items.fields()[1].value;
        assert_eq!(pk.kinds().collect::<Vec<_>>(), [Kind::Null, Kind::Number]);
    }

    #[test]
    fn the_same_structure_has_the_same_identity_whatever_its_values() {
        let one = Skeleton::of(r#"{"user":{"pk":"1","username":"a"}}"#).unwrap();
        let two = Skeleton::of(r#"{"user":{"username":"b","pk":"2"}}"#).unwrap();
        let other = Skeleton::of(r#"{"user":{"pk":"1"}}"#).unwrap();
        assert_eq!(one.id(), two.id());
        assert_ne!(one.id(), other.id());
    }

    #[test]
    fn a_map_keyed_by_digits_or_names_collapses_to_unknown() {
        let by_pk =
            Skeleton::of(r#"{"reels":{"4340136074":{"id":"1"},"25025320":{"id":"2"}}}"#).unwrap();
        let written = json(&by_pk);
        assert!(!written.contains("4340136074") && !written.contains("25025320"));
        let reels = &by_pk.fields()[0].value;
        let keys: Vec<&str> = reels.fields().iter().map(|f| f.key().as_str()).collect();
        assert_eq!(keys, ["unknown"]);

        let names: String = (0..100)
            .map(|n| format!("\"person{n}\":{{\"id\":\"{n}\"}}"))
            .chain(std::iter::once("\"items\":[]".into()))
            .collect::<Vec<_>>()
            .join(",");
        let wide = Skeleton::of(&format!("{{{names}}}")).unwrap();
        let keys: Vec<&str> = wide.fields().iter().map(|f| f.key().as_str()).collect();
        assert_eq!(
            keys,
            ["unknown"],
            "a map keyed by data keeps no known key apart"
        );
        assert!(!json(&wide).contains("person"));
    }

    #[test]
    fn depth_and_width_are_bounded() {
        let deep = format!("{}1{}", "[".repeat(100), "]".repeat(100));
        let skeleton = Skeleton::of(&deep).unwrap();
        let mut depth = 0;
        let mut at = &skeleton;
        while let Some(items) = at.items() {
            depth += 1;
            at = items;
        }
        assert_eq!(depth, usize::from(DEPTH_AT_MOST));
        assert_eq!(at.kinds().collect::<Vec<_>>(), [Kind::Array]);

        let few: String = (0..UNKNOWN_KEYS_AT_MOST)
            .map(|n| format!("\"k{n}\":1"))
            .collect::<Vec<_>>()
            .join(",");
        let narrow = Skeleton::of(&format!("{{{few},\"pk\":1}}")).unwrap();
        let keys: Vec<&str> = narrow.fields().iter().map(|f| f.key().as_str()).collect();
        assert_eq!(keys, ["pk", "unknown"]);
    }

    #[test]
    fn a_skeleton_round_trips_through_json() {
        let skeleton =
            Skeleton::of(r#"{"data":{"items":[{"pk":1,"caption":null}],"x":true}}"#).unwrap();
        let back: Skeleton = serde_json::from_str(&json(&skeleton)).unwrap();
        assert_eq!(back, skeleton);
        assert_eq!(back.id(), skeleton.id());
    }

    /// Any JSON, with string keys and values drawn freely.
    fn any_json() -> impl Strategy<Value = serde_json::Value> {
        let word = "[a-zA-Z0-9_.@ -]{0,12}";
        let leaf = prop_oneof![
            Just(serde_json::Value::Null),
            any::<bool>().prop_map(serde_json::Value::Bool),
            any::<i64>().prop_map(|n| serde_json::Value::Number(n.into())),
            word.prop_map(serde_json::Value::String),
        ];
        leaf.prop_recursive(6, 64, 8, move |inner| {
            prop_oneof![
                prop::collection::vec(inner.clone(), 0..6).prop_map(serde_json::Value::Array),
                prop::collection::btree_map(word, inner, 0..6)
                    .prop_map(|map| serde_json::Value::Object(map.into_iter().collect())),
            ]
        })
    }

    fn strings_in(value: &serde_json::Value, found: &mut Vec<String>) {
        match value {
            serde_json::Value::String(text) => found.push(text.clone()),
            serde_json::Value::Array(items) => items.iter().for_each(|v| strings_in(v, found)),
            serde_json::Value::Object(map) => {
                for (key, value) in map {
                    found.push(key.clone());
                    strings_in(value, found);
                }
            }
            _ => {}
        }
    }

    proptest! {
        #[test]
        fn reading_never_panics(body in ".{0,256}") {
            let _ = Skeleton::of(&body);
        }

        #[test]
        fn no_string_of_the_answer_but_a_dictionary_key_is_written(value in any_json()) {
            let body = serde_json::to_string(&value).unwrap();
            let skeleton = Skeleton::of(&body).expect("valid JSON is read");
            let written = json(&skeleton);
            let mut strings = Vec::new();
            strings_in(&value, &mut strings);
            for text in strings {
                let own = ["kinds", "fields", "items", "key", "value"].contains(&text.as_str());
                if text.len() > 2 && !Key::of(&text).is_known() && !own {
                    prop_assert!(
                        !written.contains(&format!("\"{text}\"")),
                        "{text:?} survived in {written}"
                    );
                }
            }
        }
    }
}
