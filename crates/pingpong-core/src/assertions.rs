use std::sync::LazyLock;

use regex::{Captures, Regex};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::Result;
use crate::values::{Found, Variables, as_text, fill, parse_json, parse_path, read, utf16_length};

#[derive(Clone, Debug, Deserialize)]
pub struct Assertion {
    pub expression: String,
    pub operator: String,
    /// Has to be text. Anything else is kept to say so.
    pub value: Option<Value>,
    #[serde(default)]
    pub disabled: bool,
}

const WITH_VALUE: [&str; 16] = [
    "eq",
    "neq",
    "gt",
    "gte",
    "lt",
    "lte",
    "between",
    "in",
    "notIn",
    "contains",
    "notContains",
    "startsWith",
    "endsWith",
    "matches",
    "notMatches",
    "length",
];
const WITHOUT_VALUE: [&str; 12] = [
    "isEmpty",
    "isNotEmpty",
    "isNull",
    "isUndefined",
    "isDefined",
    "isTruthy",
    "isFalsy",
    "isNumber",
    "isString",
    "isBoolean",
    "isArray",
    "isJson",
];

/// Finds an assertion that can never be checked, so nothing has to be sent to find out
pub(crate) fn validate(
    Assertion {
        expression,
        operator,
        value,
        ..
    }: &Assertion,
) -> Result<()> {
    parse_path(expression)?;
    if WITHOUT_VALUE.contains(&operator.as_str()) {
        return Ok(());
    }
    if !WITH_VALUE.contains(&operator.as_str()) {
        return Err(format!("Unknown operator: {operator}"));
    }
    match value {
        Some(Value::String(_)) => Ok(()),
        _ => Err(format!(
            "{expression} {operator} needs a value written as text, in quotes"
        )),
    }
}

/// Whether the assertion passes. An error means that it can't be checked at all.
pub fn check(assertion: &Assertion, response: &Value, variables: &Variables) -> Result<bool> {
    validate(assertion)?;
    let found = read(&assertion.expression, response)?;
    let actual = match &found {
        Found::Value(value) => Some(value.as_ref()),
        _ => None,
    };
    let passed = match &assertion.value {
        Some(Value::String(text)) if WITH_VALUE.contains(&assertion.operator.as_str()) => {
            compare(&assertion.operator, actual, &fill(text, variables)?)?
        }
        _ => has_type(&assertion.operator, actual),
    };
    Ok(passed && found != Found::Unreadable)
}

fn has_type(operator: &str, actual: Option<&Value>) -> bool {
    let size = match actual {
        Some(Value::String(text)) => Some(text.len()),
        Some(Value::Array(items)) => Some(items.len()),
        Some(Value::Object(fields)) => Some(fields.len()),
        _ => None,
    };
    match operator {
        "isEmpty" => size == Some(0),
        "isNotEmpty" => size.is_some_and(|size| size > 0),
        "isNull" => actual == Some(&Value::Null),
        "isUndefined" => actual.is_none(),
        "isDefined" => actual.is_some(),
        "isTruthy" => actual == Some(&json!(true)),
        "isFalsy" => actual == Some(&json!(false)),
        "isNumber" => actual.is_some_and(Value::is_number),
        "isString" => actual.is_some_and(Value::is_string),
        "isBoolean" => actual.is_some_and(Value::is_boolean),
        "isArray" => actual.is_some_and(Value::is_array),
        "isJson" => actual.is_some_and(|value| value.is_array() || value.is_object()),
        _ => false,
    }
}

fn compare(operator: &str, actual: Option<&Value>, text: &str) -> Result<bool> {
    let actual_text = actual.and_then(Value::as_str);
    let actual_number = actual.and_then(Value::as_f64);
    let is_one_of = || Ok::<_, String>(parse_list(text)?.iter().any(|item| actual == Some(item)));
    match operator {
        "in" => return is_one_of(),
        "notIn" => return Ok(!is_one_of()?),
        "between" => {
            let list = parse_list(text)?;
            let limits: Vec<f64> = list.iter().filter_map(Value::as_f64).collect();
            return Ok(match (actual_number, &limits[..]) {
                (Some(number), [low, high]) if list.len() == 2 => (*low..=*high).contains(&number),
                _ => false,
            });
        }
        "matches" => {
            return Ok(
                parse_pattern(text)?.is_match(actual_text.unwrap_or_default())
                    && actual_text.is_some(),
            );
        }
        "notMatches" => {
            let pattern = parse_pattern(text)?;
            return Ok(match actual_text {
                Some(actual) => !pattern.is_match(actual),
                None => actual.is_none(),
            });
        }
        _ => {}
    }

    let expected = parse_expected(text)?;
    let numbers = |compare: fn(&f64, &f64) -> bool| matches!((actual_number, expected.as_f64()), (Some(a), Some(b)) if compare(&a, &b));
    let texts = |compare: fn(&str, &str) -> bool| matches!((actual_text, expected.as_str()), (Some(a), Some(b)) if compare(a, b));
    let contains = match actual {
        Some(Value::Array(items)) => Some(items.contains(&expected)),
        Some(Value::String(text)) => Some(text.contains(&as_text(&expected))),
        _ => None,
    };
    Ok(match operator {
        "eq" => actual == Some(&expected),
        "neq" => actual != Some(&expected),
        "gt" => numbers(f64::gt),
        "gte" => numbers(f64::ge),
        "lt" => numbers(f64::lt),
        "lte" => numbers(f64::le),
        "contains" => contains == Some(true),
        "notContains" => contains == Some(false),
        "startsWith" => texts(|a, b| a.starts_with(b)),
        "endsWith" => texts(|a, b| a.ends_with(b)),
        "length" => match actual {
            Some(Value::String(text)) => json!(utf16_length(text)) == expected,
            Some(Value::Array(items)) => json!(items.len()) == expected,
            _ => false,
        },
        _ => return Err(format!("Unknown operator: {operator}")),
    })
}

/// Reads an expected value: true, false, null and decimal numbers get those types, the rest is text
fn parse_expected(text: &str) -> Result<Value> {
    static NUMBER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^-?[0-9]+(\.[0-9]+)?([eE][+-]?[0-9]+)?$").unwrap());
    let text = text.trim();
    if text.contains("${") {
        return Err("\"${\" is not supported in an expected value".into());
    }
    if text == "undefined" {
        return Err("Use isUndefined or isDefined instead of the value \"undefined\"".into());
    }
    if ["true", "false", "null"].contains(&text) {
        return Ok(parse_json(text).unwrap_or_default());
    }
    if NUMBER.is_match(text) {
        // JSON has no leading zeros, but the format doesn't mind them
        let digits = text.trim_start_matches('-').trim_start_matches('0');
        let digits = if digits.starts_with(|first: char| first.is_ascii_digit()) {
            digits.to_string()
        } else {
            format!("0{digits}")
        };
        let sign = if text.starts_with('-') { "-" } else { "" };
        return parse_json(&format!("{sign}{digits}"))
            .ok_or_else(|| format!("The number {text} is too large"));
    }
    let quoted = ['"', '\'']
        .iter()
        .find_map(|&quote| text.strip_prefix(quote)?.strip_suffix(quote));
    Ok(json!(quoted.unwrap_or(text)))
}

fn parse_list(text: &str) -> Result<Vec<Value>> {
    let text = text.trim();
    text.strip_prefix('[')
        .and_then(|inner| inner.strip_suffix(']'))
        .unwrap_or(text)
        .split(',')
        .map(parse_expected)
        .collect()
}

fn parse_pattern(text: &str) -> Result<Regex> {
    static TOKEN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?s)\\.|\{(?:[0-9]+(?:,[0-9]*)?\})?").unwrap());
    let text = text.trim();
    let pattern = text
        .strip_prefix('/')
        .and_then(|inner| inner.strip_suffix('/'))
        .unwrap_or(text);
    // The other clients don't know these, so a check would pass here and be an error there
    static FLAGS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\(\?[A-Za-z-]+\)").unwrap());
    if FLAGS.is_match(pattern) {
        return Err(format!("Unsupported regular expression: {text}"));
    }
    // The letters mean only ASCII in the other clients, and every letter or digit of the world in Rust.
    // A brace that doesn't start a count, as in `x{2}`, is an ordinary character there.
    let pattern = TOKEN.replace_all(pattern, |found: &Captures| {
        let token = match &found[0] {
            r"\d" => "[0-9]",
            r"\D" => "[^0-9]",
            r"\w" => "[0-9A-Za-z_]",
            r"\W" => "[^0-9A-Za-z_]",
            r"\b" => r"(?-u:\b)",
            "{" => r"\{",
            other => other,
        };
        token.to_string()
    });
    // Lookaround and backreferences are errors here too, because this kind of regular expression has none
    Regex::new(&pattern).map_err(|_| format!("Unsupported regular expression: {text}"))
}
