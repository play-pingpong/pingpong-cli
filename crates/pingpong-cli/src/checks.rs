//! The short checks of requests and collections, such as `status == 200` and `body.user.name contains Ann`. Projects have their own,
//! stricter ones, which `pingpong-core` runs.

use std::cmp::Ordering;
use std::sync::LazyLock;

use pingpong_core::{Incoming, parse_json};
use regex::Regex;
use serde_json::{Value, json};

use crate::json_path::extract;

/// Checks an answer. The error says what was wrong.
pub fn check(text: &str, answer: &Incoming, milliseconds: u64) -> Result<(), String> {
    static NUMBER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(status|time)\s*(==|!=|>=|<=|>|<)\s*([0-9]+)$").unwrap());
    static HEADER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"^header\.([A-Za-z0-9_-]+)\s*(?:(exists)|(==|!=|contains|startsWith|endsWith)\s*("[^"]*"|'[^']*'))$"#).unwrap()
    });
    static BODY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^body((?:\.[A-Za-z0-9_$-]+|\[[^\]]+\])*)\s*(?:(exists)(?:\s+(true|false))?|(==|!=|>=|<=|>|<|contains\b|startsWith\b|endsWith\b)\s*(\S.*))$").unwrap()
    });

    let (actual, passed) = if let Some(found) = NUMBER.captures(text) {
        let actual = if &found[1] == "status" {
            json!(answer.status)
        } else {
            json!(milliseconds)
        };
        let passed = compare(Some(&actual), &found[2], &read_value(&found[3]));
        (Some(actual), passed)
    } else if let Some(found) = HEADER.captures(text) {
        let named = answer
            .headers
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case(&found[1]));
        let values: Vec<&str> = named.map(|(_, value)| value.as_str()).collect();
        let actual = (!values.is_empty()).then(|| json!(values.join(", ")));
        let passed = match (&actual, found.get(3)) {
            (None, _) => false,
            (Some(_), None) => true,
            (_, Some(operator)) => compare(
                actual.as_ref(),
                operator.as_str(),
                &json!(unquote(&found[4])),
            ),
        };
        (actual, passed)
    } else if let Some(found) = BODY.captures(text) {
        let body = answer.text();
        let actual = extract(&parse_json(&body).unwrap_or(json!(body)), &found[1]);
        let passed = match found.get(4) {
            Some(operator) => compare(actual.as_ref(), operator.as_str(), &read_value(&found[5])),
            None => {
                let is_there = actual.as_ref().is_some_and(|value| !value.is_null());
                is_there == (found.get(3).map(|word| word.as_str()) != Some("false"))
            }
        };
        (actual, passed)
    } else {
        return Err(
            "This isn't a check. Write it like \"status == 200\" or \"body.id exists\".".into(),
        );
    };
    if passed {
        Ok(())
    } else {
        Err(format!("Found {}", crate::shorten(actual.as_ref())))
    }
}

fn unquote(text: &str) -> &str {
    let inside = ['"', '\'']
        .iter()
        .find_map(|&quote| text.strip_prefix(quote)?.strip_suffix(quote));
    inside.unwrap_or(text)
}

/// Numbers, true, false and null get their type, the rest is text
fn read_value(text: &str) -> Value {
    let text = text.trim();
    match text {
        "true" => json!(true),
        "false" => json!(false),
        "null" => json!(null),
        _ if unquote(text) != text => json!(unquote(text)),
        _ => parse_number(text).map_or(json!(text), |number| {
            parse_json(&number.to_string()).unwrap_or(json!(number))
        }),
    }
}

// These compare like `==` in JavaScript, where the text "7" is equal to the number 7, because nobody writes types
// in a short check.

fn compare(actual: Option<&Value>, operator: &str, expected: &Value) -> bool {
    let order = order(actual, expected);
    let text = actual.and_then(Value::as_str);
    match operator {
        "==" => is_equal(actual, expected),
        "!=" => !is_equal(actual, expected),
        ">" => order == Some(Ordering::Greater),
        "<" => order == Some(Ordering::Less),
        ">=" => order.is_some_and(Ordering::is_ge),
        "<=" => order.is_some_and(Ordering::is_le),
        "contains" => match actual {
            Some(Value::Array(items)) => items.contains(expected),
            _ => text.is_some_and(|text| text.contains(&as_text(expected))),
        },
        "startsWith" => text.is_some_and(|text| text.starts_with(&as_text(expected))),
        "endsWith" => text.is_some_and(|text| text.ends_with(&as_text(expected))),
        _ => false,
    }
}

/// `expected` is never a list or object
fn is_equal(actual: Option<&Value>, expected: &Value) -> bool {
    match (actual.unwrap_or(&Value::Null), expected) {
        (Value::Null, other) | (other, Value::Null) => other.is_null(),
        (Value::Bool(actual), Value::Bool(expected)) => actual == expected,
        (Value::String(_) | Value::Array(_) | Value::Object(_), Value::String(_)) => {
            actual.map(as_text) == Some(as_text(expected))
        }
        _ => order(actual, expected) == Some(Ordering::Equal),
    }
}

/// Two texts by their letters, and everything else as numbers
fn order(actual: Option<&Value>, expected: &Value) -> Option<Ordering> {
    match (actual?, expected) {
        (
            actual @ (Value::String(_) | Value::Array(_) | Value::Object(_)),
            Value::String(expected),
        ) => Some(as_text(actual).as_str().cmp(expected)),
        (actual, expected) => as_number(actual)?.partial_cmp(&as_number(expected)?),
    }
}

fn as_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(items) => {
            let texts = items.iter().map(|item| {
                if item.is_null() {
                    String::new()
                } else {
                    as_text(item)
                }
            });
            texts.collect::<Vec<_>>().join(",")
        }
        Value::Object(_) => "[object Object]".into(),
        other => other.to_string(),
    }
}

fn as_number(value: &Value) -> Option<f64> {
    match value {
        Value::Null => Some(0.0),
        Value::Bool(value) => Some(f64::from(*value)),
        Value::Number(number) => number.as_f64(),
        other => match as_text(other).trim() {
            "" => Some(0.0),
            text => parse_number(text),
        },
    }
}

fn parse_number(text: &str) -> Option<f64> {
    static DECIMAL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^[+-]?([0-9]+\.?[0-9]*|\.[0-9]+)([eE][+-]?[0-9]+)?$").unwrap()
    });
    if let Some(digits) = text.strip_prefix("0x").or(text.strip_prefix("0X")) {
        return i64::from_str_radix(digits, 16)
            .ok()
            .map(|number| number as f64);
    }
    DECIMAL.is_match(text).then(|| text.parse().ok())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks() {
        let header = |name: &str, value: &str| (name.to_string(), value.to_string());
        let body = r#"{"id":7,"text":"7","name":"Ann Lee","none":null,"yes":true,"price":2.0,"list":[1,"2"],"one":[7],"o":{"a-b":"x"}}"#;
        let answer = Incoming {
            status: 201,
            status_text: "Created".into(),
            headers: vec![
                header("Content-Type", "application/json"),
                header("via", "a"),
                header("Via", "b"),
            ],
            body: body.into(),
        };
        let passing = [
            "status == 201",
            "status!=200",
            "status < 300",
            "time <= 12",
            "time >= 12",
            "header.content-type exists",
            "header.Content-Type == \"application/json\"",
            "header.content-type contains 'json'",
            "header.via == \"a, b\"",
            "body exists",
            "body.id == 7",
            "body.id == \"7\"",
            "body.text == 7",
            "body.text == 7.0",
            "body.id > 6.5",
            "body.name startsWith Ann",
            "body.name endsWith \"Lee\"",
            "body.name contains n L",
            "body.name > Ana",
            "body.none exists false",
            "body.no exists false",
            "body.none == null",
            "body.no == null",
            "body.yes == true",
            "body.yes == 1",
            "body.price == 2",
            "body.list contains 1",
            "body.list.length == 2",
            "body.list[1] == 2",
            "body.list[-1] == 2",
            "body.one == 7",
            "body.o['a-b'] == x",
            "body.o.a-b == x",
            "body.no != 1",
        ];
        let failing = [
            "status == 200",
            "status > 201",
            "time < 12",
            "header.x exists",
            "header.x != \"a\"",
            "body.no exists",
            "body.none exists",
            "body.id exists false",
            "body.name == ann lee",
            "body.name > 1",
            "body.name < 1",
            "body.no > 0",
            "body.no < 1",
            "body.list contains 2",
            "body.id contains 7",
            "body.yes == \"true\"",
            "status = 201",
            "status == abc",
            "body.id",
            "header.via == a",
            "nonsense",
            "",
        ];
        for (checks, expected) in [(&passing[..], true), (&failing[..], false)] {
            for text in checks {
                assert_eq!(check(text, &answer, 12).is_ok(), expected, "{text}");
            }
        }
        assert_eq!(check("body.id == 8", &answer, 12), Err("Found 7".into()));
        assert_eq!(
            check("body.no == 8", &answer, 12),
            Err("Found nothing".into())
        );
    }
}
