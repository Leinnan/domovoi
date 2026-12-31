//! Tool schemas of the user's MCP servers, made fit for Antigravity: `agy`
//! drops a tool whose schema has an array without `items`, or a regular
//! expression Go's `regexp` (RE2) cannot compile. Only those two are
//! touched, and everything else of a schema stays as the server wrote it.

#![expect(
    clippy::disallowed_types,
    reason = "JSON Schemas of any shape, written by other programs"
)]

use serde_json::{Map, Value, json};

/// How deep and how large a schema is looked through. What lies beyond stays as it is.
const DEPTH: u32 = 48;
const NODES: u32 = 20_000;

/// Keywords whose value is one schema (or, `items` of old drafts, a list).
const ONE: [&str; 12] = [
    "items",
    "additionalItems",
    "unevaluatedItems",
    "contains",
    "additionalProperties",
    "unevaluatedProperties",
    "propertyNames",
    "not",
    "if",
    "then",
    "else",
    "contentSchema",
];
const LISTS: [&str; 4] = ["allOf", "anyOf", "oneOf", "prefixItems"];
/// Keywords that map names to schemas.
const NAMED: [&str; 5] = [
    "properties",
    "patternProperties",
    "$defs",
    "definitions",
    "dependentSchemas",
];

/// Repairs the schemas of a `tools/list` answer. Whether anything changed.
pub fn answer(message: &mut Value) -> bool {
    let Some(tools) = message["result"]["tools"].as_array_mut() else {
        return false;
    };
    let mut changed = false;
    for tool in tools {
        for key in ["inputSchema", "outputSchema"] {
            if let Some(schema) = tool.get_mut(key) {
                changed |= repair(schema);
            }
        }
    }
    changed
}

/// Repairs one schema in place. Whether anything changed.
pub fn repair(schema: &mut Value) -> bool {
    walk(schema, 0, &mut NODES.clone())
}

fn walk(schema: &mut Value, depth: u32, left: &mut u32) -> bool {
    let Value::Object(schema) = schema else {
        return false;
    };
    if depth > DEPTH || *left == 0 {
        return false;
    }
    *left -= 1;
    let mut changed = false;
    if is_array(schema) && !schema.contains_key("items") && !schema.contains_key("prefixItems") {
        // What the items are is not known; Gemini wants a type for them.
        schema.insert("items".into(), json!({ "type": "string" }));
        changed = true;
    }
    if schema
        .get("pattern")
        .and_then(Value::as_str)
        .is_some_and(|pattern| !compiles(pattern))
    {
        schema.remove("pattern");
        changed = true;
    }
    if let Some(Value::Object(patterns)) = schema.get_mut("patternProperties") {
        let before = patterns.len();
        patterns.retain(|pattern, _| compiles(pattern));
        changed |= patterns.len() != before;
    }
    for key in ONE {
        match schema.get_mut(key) {
            Some(Value::Array(list)) => {
                for one in list {
                    changed |= walk(one, depth + 1, left);
                }
            }
            Some(one) => changed |= walk(one, depth + 1, left),
            None => {}
        }
    }
    for key in LISTS {
        if let Some(Value::Array(list)) = schema.get_mut(key) {
            for one in list {
                changed |= walk(one, depth + 1, left);
            }
        }
    }
    for key in NAMED {
        if let Some(Value::Object(named)) = schema.get_mut(key) {
            for one in named.values_mut() {
                changed |= walk(one, depth + 1, left);
            }
        }
    }
    changed
}

fn is_array(schema: &Map<String, Value>) -> bool {
    match schema.get("type") {
        Some(Value::String(one)) => one == "array",
        Some(Value::Array(several)) => several.iter().any(|one| one == "array"),
        _ => false,
    }
}

/// Whether RE2 takes `pattern`. Rust's `regex` refuses what RE2 does
/// (look-around, back references); what only RE2 refuses is looked for here.
fn compiles(pattern: &str) -> bool {
    !has_escape(pattern, b"uU<>")
        && !repeats_over_a_thousand(pattern)
        && regex::Regex::new(pattern).is_ok()
}

/// Whether `pattern` has a backslash before one of `letters`.
fn has_escape(pattern: &str, letters: &[u8]) -> bool {
    let mut bytes = pattern.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'\\' && bytes.next().is_some_and(|next| letters.contains(&next)) {
            return true;
        }
    }
    false
}

/// `x{1001}`: RE2 repeats a thousand times at most.
fn repeats_over_a_thousand(pattern: &str) -> bool {
    pattern.split('{').skip(1).any(|after| {
        after.split('}').next().is_some_and(|counts| {
            counts
                .split(',')
                .any(|count| count.parse::<u64>().is_ok_and(|count| count > 1000))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrays_get_items_and_foreign_patterns_go() {
        let mut schema = json!({
            "type": "object",
            "properties": {
                "tags": { "type": "array", "description": "Tags" },
                "maybe": { "type": ["array", "null"] },
                "pair": { "type": "array", "prefixItems": [{ "type": "array" }] },
                "name": { "type": "string", "pattern": "^(?!x).+$" },
                "twice": { "anyOf": [{ "type": "string", "pattern": r"(a)\1" }, { "type": "string", "pattern": "^[a-z]+$" }] },
                "letter": { "type": "string", "pattern": r"^\u00e9$" },
                "long": { "type": "string", "pattern": "^.{0,2000}$" },
                "map": { "type": "object", "patternProperties": { "^(?=a)": { "type": "string" }, "^b": { "type": "array" } } }
            },
            "$defs": { "list": { "items": { "type": "array" }, "type": "array" } }
        });
        assert!(repair(&mut schema));
        let string = json!({ "type": "string" });
        assert_eq!(
            schema,
            json!({
                "type": "object",
                "properties": {
                    "tags": { "type": "array", "description": "Tags", "items": string },
                    "maybe": { "type": ["array", "null"], "items": string },
                    "pair": { "type": "array", "prefixItems": [{ "type": "array", "items": string }] },
                    "name": string,
                    "twice": { "anyOf": [string, { "type": "string", "pattern": "^[a-z]+$" }] },
                    "letter": string,
                    "long": string,
                    "map": { "type": "object", "patternProperties": { "^b": { "type": "array", "items": string } } }
                },
                "$defs": { "list": { "items": { "type": "array", "items": string }, "type": "array" } }
            })
        );
        assert!(!repair(&mut schema), "nothing is left to repair");
    }

    #[test]
    fn a_valid_schema_and_plain_data_stay_as_they_are() {
        // A property may be called `pattern` or `type`, and examples are no schemas.
        let schema = json!({
            "type": "object",
            "properties": { "pattern": { "type": "string" }, "type": { "enum": ["array"] }, "items": { "type": "array", "items": {} } },
            "default": { "type": "array", "pattern": "(?=x)" },
            "examples": [{ "type": "array" }],
            "additionalProperties": false
        });
        let mut same = schema.clone();
        assert!(!repair(&mut same));
        assert_eq!(same, schema);
    }

    #[test]
    fn a_schema_nested_without_end_is_left_alone() {
        let mut deep = json!({ "type": "array" });
        for _ in 0..90 {
            deep = json!({ "type": "object", "properties": { "a": deep } });
        }
        assert!(!repair(&mut deep));
    }

    #[test]
    fn domovois_own_tools_need_no_repair() {
        for mut tool in crate::mcp::tools() {
            let name = tool["name"].clone();
            assert!(!repair(&mut tool["inputSchema"]), "{name}");
        }
    }
}
