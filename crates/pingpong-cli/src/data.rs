//! The rows of a data file for `run`, read the same way as in the web app

use std::fs;
use std::path::Path;
use std::sync::LazyLock;

use pingpong_core::{Result, parse_json};
use regex::Regex;
use serde_json::{Map, Value};

/// Each column is a variable
pub type Row = Map<String, Value>;

/// Reads a CSV file with its columns in the first line, or a JSON list of objects
pub fn read_rows(path: &Path) -> Result<Vec<Row>> {
    let text = fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let is_json = path
        .extension()
        .is_some_and(|ending| ending.eq_ignore_ascii_case("json"));
    parse_rows(&text, is_json).map_err(|problem| format!("{}: {problem}", path.display()))
}

fn parse_rows(text: &str, is_json: bool) -> Result<Vec<Row>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let rows: Vec<Row> = if is_json || text.trim_start().starts_with('[') {
        match parse_json(text) {
            Some(Value::Array(rows)) => rows
                .into_iter()
                .map(|row| match row {
                    Value::Object(row) => Some(row),
                    _ => None,
                })
                .collect(),
            _ => None,
        }
        .ok_or("It has to be a list of objects")?
    } else {
        let mut lines = read_csv(text)?.into_iter();
        let header = lines.next().unwrap_or_default();
        let columns: Vec<&str> = header.iter().map(|column| column.trim()).collect();
        let row = |(index, line): (usize, Vec<String>)| {
            if line.len() > columns.len() {
                return Err(format!(
                    "Row {} has more values than there are columns",
                    index + 1
                ));
            }
            let mut values = line.into_iter();
            Ok(columns
                .iter()
                .map(|column| (column.to_string(), values.next().unwrap_or_default().into()))
                .collect())
        };
        lines.enumerate().map(row).collect::<Result<_>>()?
    };
    if rows.is_empty() {
        return Err("It has no rows".into());
    }
    static NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_.-]+$").unwrap());
    match rows
        .iter()
        .flat_map(Map::keys)
        .find(|name| !NAME.is_match(name))
    {
        Some(name) => Err(format!(
            "\"{name}\" can't be the name of a variable. Use letters, numbers, dots, dashes and underscores"
        )),
        None => Ok(rows),
    }
}

/// Splits CSV as in RFC 4180. The first line says which character is between the fields.
fn read_csv(text: &str) -> Result<Vec<Vec<String>>> {
    static QUOTED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""[^"]*""#).unwrap());
    let first = QUOTED.replace_all(text.lines().next().unwrap_or_default(), "");
    // The first one wins a tie, and `max_by_key` takes the last
    let separator = ['\t', ';', ',']
        .into_iter()
        .max_by_key(|mark| first.matches(*mark).count())
        .unwrap_or(',');

    let mut lines = Vec::new();
    let mut line: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut is_quoted = false;
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        if is_quoted {
            if letter != '"' {
                field.push(letter);
            } else if letters.next_if_eq(&'"').is_some() {
                field.push('"');
            } else {
                is_quoted = false;
            }
        } else if letter == '"' && field.is_empty() {
            is_quoted = true;
        } else if letter == separator {
            line.push(std::mem::take(&mut field));
        } else if letter == '\n' {
            end_line(&mut lines, &mut line, &mut field);
        } else if letter != '\r' {
            field.push(letter);
        }
    }
    if is_quoted {
        return Err("A quoted value has no end".into());
    }
    end_line(&mut lines, &mut line, &mut field);
    Ok(lines)
}

fn end_line(lines: &mut Vec<Vec<String>>, line: &mut Vec<String>, field: &mut String) {
    line.push(std::mem::take(field));
    // An empty line has no row
    if line.iter().any(|value| !value.is_empty()) {
        lines.push(std::mem::take(line));
    }
    line.clear();
}
