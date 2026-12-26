//! Paths to a value in a JSON answer, such as `$.users[0].name`, `$.items[-1]` and `$.items[*].id`

use serde_json::{Value, json};

enum Part {
    Field(String),
    Index(i64),
    All,
}

/// Finds a value. A path with `[*]` gives a list, without what isn't there.
pub fn extract(data: &Value, path: &str) -> Option<Value> {
    let path = path.strip_prefix('$').unwrap_or(path);
    read(data, &parse(path.strip_prefix('.').unwrap_or(path)))
}

fn parse(path: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut rest = path;
    while !rest.is_empty() {
        if let Some((inside, after)) = rest.strip_prefix('[').and_then(|rest| rest.split_once(']'))
        {
            parts.push(match inside.trim().parse() {
                _ if inside == "*" => Part::All,
                Ok(index) => Part::Index(index),
                Err(_) => Part::Field(inside.replace(['"', '\''], "")),
            });
            rest = after;
        } else {
            let next = rest
                .char_indices()
                .skip(1)
                .find(|(_, letter)| ['.', '['].contains(letter));
            let end = next.map_or(rest.len(), |(end, _)| end);
            let name = rest[..end].trim_start_matches('.');
            if !name.is_empty() {
                parts.push(Part::Field(name.into()));
            }
            rest = &rest[end..];
        }
    }
    parts
}

fn read(data: &Value, parts: &[Part]) -> Option<Value> {
    let Some((part, rest)) = parts.split_first() else {
        return Some(data.clone());
    };
    match (part, data) {
        (Part::All, Value::Array(items)) => Some(read_all(items.iter(), rest)),
        (Part::All, Value::Object(fields)) => Some(read_all(fields.values(), rest)),
        (Part::Index(index), Value::Array(items)) => {
            let index = if *index < 0 {
                index + items.len() as i64
            } else {
                *index
            };
            read(items.get(usize::try_from(index).ok()?)?, rest)
        }
        (Part::Field(name), Value::Object(fields)) => read(fields.get(name)?, rest),
        (Part::Field(name), Value::Array(items)) if name == "length" => {
            read(&json!(items.len()), rest)
        }
        (Part::Field(name), Value::Array(items)) => {
            read(items.get(name.parse::<usize>().ok()?)?, rest)
        }
        (Part::Field(name), Value::String(text)) if name == "length" => {
            read(&json!(text.encode_utf16().count()), rest)
        }
        _ => None,
    }
}

fn read_all<'a>(items: impl Iterator<Item = &'a Value>, rest: &[Part]) -> Value {
    let found = items.filter_map(|item| read(item, rest));
    if !rest.iter().any(|part| matches!(part, Part::All)) {
        return found.collect();
    }
    // [*] after another [*] goes on in the same list
    let lists = found.flat_map(|item| match item {
        Value::Array(items) => items,
        other => vec![other],
    });
    lists.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths() {
        let data = json!({ "id": 7, "a.b": 1, "list": [{ "n": 1, "t": ["x", "y"] }, { "t": ["z"] }, { "n": null }], "text": "Zoë", "o": { "k": 5 } });
        let cases = [
            ("$", Some(data.clone())),
            ("", Some(data.clone())),
            ("$.id", Some(json!(7))),
            ("id", Some(json!(7))),
            ("$['a.b']", Some(json!(1))),
            ("$.list[0].t[1]", Some(json!("y"))),
            ("$.list[-1]", Some(json!({ "n": null }))),
            ("$.list[*].n", Some(json!([1, null]))),
            ("$.list[*].t[*]", Some(json!(["x", "y", "z"]))),
            ("$.o[*]", Some(json!([5]))),
            ("$.list.length", Some(json!(3))),
            ("$.text.length", Some(json!(3))),
            ("$.list[9]", None),
            ("$.list[-9]", None),
            ("$.o[0]", None),
            ("$.id.x", None),
            ("$.no.deeper", None),
            ("$.ä.ö[", None),
        ];
        for (path, expected) in cases {
            assert_eq!(extract(&data, path), expected, "{path}");
        }
    }
}
