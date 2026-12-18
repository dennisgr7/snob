//! A document's shape as JSON Schema (2020-12), for a client to read beside
//! the tool that answers with it (MCP's `outputSchema`). **Written beside its
//! document and held to its samples** (`accepts`): a key a sample has and
//! the schema does not, or one the schema requires and a sample lacks, fails
//! the document's test.

use serde::Serialize;
use serde_json::{Map, Value, json};

use super::{Document, ViewerRef, json as doc_json};

/// A document that says its shape.
pub trait Described: Document {
    /// Every key the document writes, its type, and `null` where it may be;
    /// **no other key** (`additionalProperties: false`), which a front that
    /// adds keys of its own beside the document relaxes.
    fn schema() -> Value;
}

pub fn string() -> Value {
    json!({ "type": "string" })
}

pub fn integer() -> Value {
    json!({ "type": "integer" })
}

pub fn boolean() -> Value {
    json!({ "type": "boolean" })
}

/// A number that may have a fraction: seconds, a coordinate.
pub fn number() -> Value {
    json!({ "type": "number" })
}

/// A string that is one of `values` as the document writes them.
pub fn tokens<T: Serialize>(values: &[T]) -> Value {
    let words: Vec<Value> = values.iter().map(doc_json).collect();
    json!({ "type": "string", "enum": words })
}

pub fn array(items: Value) -> Value {
    json!({ "type": "array", "items": items })
}

/// `schema`, or `null`.
pub fn nullable(mut schema: Value) -> Value {
    if let Some(Value::String(kind)) = schema.get("type").cloned() {
        schema["type"] = json!([kind, "null"]);
        if let Some(Value::Array(words)) = schema.get_mut("enum") {
            words.push(Value::Null);
        }
        return schema;
    }
    json!({ "anyOf": [schema, { "type": "null" }] })
}

/// An object with every key of `keys`, always written, and no other.
pub fn object(keys: &[(&str, Value)]) -> Value {
    object_with(keys, &[])
}

/// [`object`], with the keys of `optional` too, each written only when it
/// has a value.
pub fn object_with(keys: &[(&str, Value)], optional: &[(&str, Value)]) -> Value {
    let mut properties = Map::new();
    for (key, schema) in keys.iter().chain(optional) {
        properties.insert((*key).to_string(), schema.clone());
    }
    let required: Vec<&str> = keys.iter().map(|(key, _)| *key).collect();
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false,
    })
}

/// The account a document was made as ([`ViewerRef`]).
pub fn viewer() -> Value {
    // Every field named: one added does not compile until it is declared.
    let _: fn(&ViewerRef) = |ViewerRef { pk: _, username: _ }| {};
    object(&[("pk", integer()), ("username", nullable(string()))])
}

/// An account as a document lists it (`model::User`): each key that is not
/// known left out.
pub fn user() -> Value {
    // As in `viewer`.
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
        &[("pk", integer()), ("username", string())],
        &[
            ("full_name", string()),
            ("is_private", boolean()),
            ("is_verified", boolean()),
            ("pfp_url", string()),
            ("pfp_anonymous", boolean()),
            ("you_follow", boolean()),
            ("you_requested", boolean()),
        ],
    )
}

/// Whether `value` has the shape `schema` says, for the keywords these
/// schemas use (`type`, `enum`, `const`, `properties`, `required`,
/// `additionalProperties`, `items`, `anyOf`), and if not, where and why.
#[cfg(any(test, feature = "samples"))]
pub fn accepts(schema: &Value, value: &Value) -> Result<(), String> {
    accepts_at("$", schema, value)
}

#[cfg(any(test, feature = "samples"))]
fn accepts_at(at: &str, schema: &Value, value: &Value) -> Result<(), String> {
    let kind = |value: &Value| match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(n) if n.is_i64() || n.is_u64() => "integer",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    };
    if let Some(wanted) = schema.get("type") {
        let wanted: Vec<&str> = match wanted {
            Value::String(one) => vec![one.as_str()],
            Value::Array(many) => many.iter().filter_map(Value::as_str).collect(),
            _ => return Err(format!("{at}: a type that is no type: {wanted}")),
        };
        let is = kind(value);
        if !wanted
            .iter()
            .any(|w| *w == is || (*w == "number" && is == "integer"))
        {
            return Err(format!("{at}: {is}, not {wanted:?}"));
        }
    }
    if let Some(Value::Array(words)) = schema.get("enum")
        && !words.contains(value)
    {
        return Err(format!("{at}: {value} is none of {words:?}"));
    }
    if let Some(constant) = schema.get("const")
        && constant != value
    {
        return Err(format!("{at}: {value}, not {constant}"));
    }
    if let Some(Value::Array(any)) = schema.get("anyOf") {
        let why: Vec<String> = any
            .iter()
            .filter_map(|one| accepts_at(at, one, value).err())
            .collect();
        if why.len() == any.len() {
            return Err(format!("{at}: none of anyOf: {}", why.join("; ")));
        }
    }
    if let Value::Object(fields) = value {
        let properties = schema.get("properties").and_then(Value::as_object);
        if let Some(Value::Array(required)) = schema.get("required") {
            for key in required.iter().filter_map(Value::as_str) {
                if !fields.contains_key(key) {
                    return Err(format!("{at}: no \"{key}\""));
                }
            }
        }
        for (key, field) in fields {
            match properties.and_then(|properties| properties.get(key)) {
                Some(property) => accepts_at(&format!("{at}.{key}"), property, field)?,
                None if schema.get("additionalProperties") == Some(&Value::Bool(false)) => {
                    return Err(format!("{at}: \"{key}\" is not declared"));
                }
                None => {}
            }
        }
    }
    if let (Value::Array(items), Some(each)) = (value, schema.get("items")) {
        for (n, item) in items.iter().enumerate() {
            accepts_at(&format!("{at}[{n}]"), each, item)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_schema_takes_what_it_says_and_nothing_else() {
        let schema = object_with(
            &[
                ("name", string()),
                ("count", nullable(integer())),
                ("kind", nullable(tokens(&["a", "b"]))),
                ("rows", array(object(&[("on", boolean())]))),
            ],
            &[("note", string())],
        );
        let taken = json!({"name": "x", "count": null, "kind": "b", "rows": [{"on": true}]});
        assert_eq!(accepts(&schema, &taken), Ok(()));
        let mut noted = taken.clone();
        noted["note"] = json!("said");
        noted["kind"] = Value::Null;
        assert_eq!(accepts(&schema, &noted), Ok(()));
        for (refused, why) in [
            (json!({"count": 1, "kind": "a", "rows": []}), "no \"name\""),
            (
                json!({"name": 1, "count": 1, "kind": "a", "rows": []}),
                "$.name",
            ),
            (
                json!({"name": "x", "count": 1.5, "kind": "a", "rows": []}),
                "$.count",
            ),
            (
                json!({"name": "x", "count": 1, "kind": "c", "rows": []}),
                "$.kind",
            ),
            (
                json!({"name": "x", "count": 1, "kind": "a", "rows": [{}]}),
                "$.rows[0]",
            ),
            (
                json!({"name": "x", "count": 1, "kind": "a", "rows": [], "more": 1}),
                "\"more\" is not declared",
            ),
        ] {
            let said = accepts(&schema, &refused).unwrap_err();
            assert!(said.contains(why), "{refused}: {said}");
        }
        let either = json!({ "anyOf": [string(), integer()] });
        assert_eq!(accepts(&either, &json!(3)), Ok(()));
        assert!(accepts(&either, &json!(true)).is_err());
        assert!(accepts(&nullable(json!({ "anyOf": [string()] })), &Value::Null).is_ok());
    }
}
