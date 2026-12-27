use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value, json};

use crate::Result;

/// `literal` values come from a server or a secret. `{{...}}` inside them is not filled in, otherwise a
/// server could answer `{{password}}` and have the next request send it the password.
#[derive(Clone, Debug)]
pub struct Variable {
    /// None is a secret that nobody gave a value
    pub value: Option<Value>,
    pub literal: bool,
}

pub type Variables = HashMap<String, Variable>;

/// A few short variables that use each other could fill the memory otherwise
const MOST_CHARACTERS: usize = 10_000_000;
const MOST_LEVELS: usize = 100;

/// Replaces every `{{name}}`
pub fn fill(text: &str, variables: &Variables) -> Result<String> {
    fill_nested(
        text,
        variables,
        &mut Vec::new(),
        &mut MOST_CHARACTERS.clone(),
    )
}

/// `room` is how many characters the values can still add, together with the ones they use themselves
fn fill_nested(
    text: &str,
    variables: &Variables,
    open: &mut Vec<String>,
    room: &mut usize,
) -> Result<String> {
    static BRACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{\{([^{}]*)\}\}").unwrap());
    let mut filled = String::new();
    let mut end = 0;
    for found in BRACES.captures_iter(text) {
        let place = found.get_match();
        let name = &found[1];
        filled += &text[end..place.start()];
        end = place.end();

        let variable = variables
            .get(name)
            .ok_or_else(|| format!("Unknown variable {{{{{name}}}}}"))?;
        let value = variable
            .value
            .as_ref()
            .ok_or_else(|| format!("Secret {{{{{name}}}}} has no value"))?;
        if open.iter().any(|other| other == name) {
            return Err(format!("Variable {{{{{name}}}}} refers back to itself"));
        }
        let value_text = as_text(value);
        *room = room
            .checked_sub(utf16_length(&value_text))
            .ok_or("The text gets longer than 10 million characters")?;
        match value {
            Value::String(_) if !variable.literal => {
                if open.len() == MOST_LEVELS {
                    return Err("Variables are nested more than 100 levels deep".into());
                }
                open.push(name.to_string());
                filled += &fill_nested(&value_text, variables, open, room)?;
                open.pop();
            }
            _ => filled += &value_text,
        }
    }
    Ok(filled + &text[end..])
}

/// Text as it is, and everything else as compact JSON
pub(crate) fn as_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// Reads JSON. `2.0` and `2` are the same number, so both become 2, the way every other client writes it.
pub fn parse_json(text: &str) -> Option<Value> {
    let mut value = serde_json::from_str(text).ok()?;
    unify_numbers(&mut value);
    Some(value)
}

fn unify_numbers(value: &mut Value) {
    match value {
        Value::Number(number) if number.is_f64() => {
            let float = number.as_f64().unwrap_or_default();
            if float.fract() == 0.0 && float.abs() < 9e15 {
                *value = json!(float as i64);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(unify_numbers),
        Value::Object(fields) => fields.values_mut().for_each(unify_numbers),
        _ => {}
    }
}

/// The response as expressions see it: `res` in `res.body.id`
pub fn response_value(
    status: u16,
    status_text: &str,
    headers: &[(String, String)],
    body: &str,
    milliseconds: u64,
) -> Value {
    let mut joined = Map::new();
    for (name, value) in headers {
        match joined
            .entry(name.to_lowercase())
            .or_insert_with(|| json!(""))
        {
            Value::String(all) if all.is_empty() => *all = value.clone(),
            Value::String(all) => *all += &format!(", {value}"),
            _ => {}
        }
    }
    json!({
        "status": status,
        "statusText": status_text,
        "responseTime": milliseconds,
        "headers": joined,
        "body": parse_json(body).unwrap_or_else(|| json!(body)),
        "text": body,
    })
}

/// What an expression finds in a response
#[derive(Debug, PartialEq)]
pub enum Found<'a> {
    Value(Cow<'a, Value>),
    /// There is no such field
    Missing,
    /// The expression reads further into something missing or null
    Unreadable,
}

/// Splits `res.body.items[0]` into `body`, `items` and `0`. Anything that isn't a plain path is an error.
pub(crate) fn parse_path(expression: &str) -> Result<Vec<String>> {
    const STEP: &str =
        r#"\.[A-Za-z_$][A-Za-z0-9_$]*|\[(?:0|[1-9][0-9]*)\]|\['[^'\\]*'\]|\["[^"\\]*"\]"#;
    static STEPS: LazyLock<Regex> = LazyLock::new(|| Regex::new(STEP).unwrap());
    static PATH: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(r"^res\.(?:(status|statusText|responseTime|text)|(headers)({STEP})|(body)((?:{STEP})*))$")).unwrap()
    });
    let found = PATH
        .captures(expression)
        .ok_or_else(|| format!("Unsupported expression: {expression}"))?;
    let group = |index| found.get(index).map(|part| part.as_str());
    let first = group(1).or(group(2)).or(group(4)).unwrap_or_default();
    let rest = group(3).or(group(5)).unwrap_or_default();
    let names = STEPS
        .find_iter(rest)
        .map(|step| match step.as_str().strip_prefix('.') {
            Some(name) => name,
            None => {
                let inner = &step.as_str()[1..step.len() - 1];
                inner
                    .strip_prefix(['\'', '"'])
                    .map_or(inner, |quoted| &quoted[..quoted.len() - 1])
            }
        });
    Ok([first].into_iter().chain(names).map(String::from).collect())
}

/// Reads a value from what `response_value` made
pub fn read<'a>(expression: &str, response: &'a Value) -> Result<Found<'a>> {
    let mut found = Found::Value(Cow::Borrowed(response));
    for key in parse_path(expression)? {
        found = match found {
            Found::Value(Cow::Borrowed(value)) => read_field(value, &key),
            // Only a length is owned, and a number has no fields
            Found::Value(Cow::Owned(_)) => Found::Missing,
            Found::Missing | Found::Unreadable => Found::Unreadable,
        };
    }
    Ok(found)
}

fn read_field<'a>(value: &'a Value, key: &str) -> Found<'a> {
    let length = |count: usize| Found::Value(Cow::Owned(json!(count)));
    let field = match value {
        Value::Null => return Found::Unreadable,
        Value::String(text) if key == "length" => return length(utf16_length(text)),
        Value::Array(items) if key == "length" => return length(items.len()),
        // Not "01", which is no index
        Value::Array(items) => key
            .parse()
            .ok()
            .filter(|index: &usize| index.to_string() == key)
            .and_then(|index| items.get(index)),
        Value::Object(fields) => fields.get(key),
        _ => None,
    };
    field.map_or(Found::Missing, |value| Found::Value(Cow::Borrowed(value)))
}

/// The format counts text in UTF-16 units
pub(crate) fn utf16_length(text: &str) -> usize {
    text.encode_utf16().count()
}
