//! The data file for `run`

use std::fs;
use std::path::Path;

use pingpong_core::{Result, Row, parse_rows};

/// Reads a CSV file with its columns in the first line, or a JSON list of objects
pub fn read_rows(path: &Path) -> Result<Vec<Row>> {
    let text = fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let is_json = path
        .extension()
        .is_some_and(|ending| ending.eq_ignore_ascii_case("json"));
    parse_rows(&text, is_json).map_err(|problem| format!("{}: {problem}", path.display()))
}
