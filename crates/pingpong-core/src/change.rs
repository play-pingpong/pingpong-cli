//! Changes project files and leaves everything else in them as somebody wrote it, including comments and fields
//! that PingPong doesn't know

use std::str::FromStr;

use serde_json::{Map, Value};
use yaml_edit::{AsYaml, Document, Mapping, ScalarStyle, ScalarValue, Sequence, YamlNode};

use crate::Result;
use crate::project::parse_yaml;

/// Returns the new text of a file. `change` gets what the file says, and only what it changes is written anew.
pub fn change_file(text: &str, change: impl FnOnce(&mut Map<String, Value>)) -> Result<String> {
    let Value::Object(before) = parse_yaml(text)? else {
        return Err("Expected a YAML object".into());
    };
    let mut after = before.clone();
    change(&mut after);
    if before == after {
        return Ok(text.into());
    }
    let document = Document::from_str(text).map_err(|error| error.to_string())?;
    if let Some(mapping) = document.as_mapping() {
        change_mapping(&mapping, &before, &after);
    }
    let changed = document.to_string();
    // The file belongs to the person, and other programs read it too. So it has to say exactly what was meant.
    let is_right =
        |text: &String| matches!(parse_yaml(text), Ok(Value::Object(read)) if read == after);
    [keep_blank_lines(text, &changed), changed]
        .into_iter()
        .find(is_right)
        .ok_or_else(|| {
            "This change can't be written without damaging the file. Make it in an editor.".into()
        })
}

/// The library takes blank lines after a text of several lines for a part of it, and drops them along with it
fn keep_blank_lines(before: &str, after: &str) -> String {
    let lines = |text| str::split_inclusive(text, '\n').collect::<Vec<_>>();
    let (before, mut after) = (lines(before), lines(after));
    let pairs = before.iter().rev().zip(after.iter().rev());
    let same = pairs.take_while(|(before, after)| before == after).count();
    let blank = |lines: &[&str]| {
        let lines = lines[..lines.len() - same].iter().rev();
        lines.take_while(|line| line.trim().is_empty()).count()
    };
    let (place, lost) = (
        after.len() - same,
        blank(&before).saturating_sub(blank(&after)),
    );
    let end = before.len() - same;
    after.splice(place..place, before[end - lost..end].iter().copied());
    after.concat()
}

fn change_mapping(mapping: &Mapping, before: &Map<String, Value>, after: &Map<String, Value>) {
    for key in before.keys().filter(|key| !after.contains_key(*key)) {
        mapping.remove(key.as_str());
    }
    for (key, new) in after {
        let old = before.get(key);
        if old == Some(new) {
            continue;
        }
        let node = mapping.get(key.as_str());
        if !change_node(node.as_ref(), old, new) {
            write(node.as_ref(), new, &mut |value| {
                mapping.set(key.as_str(), value)
            });
        }
    }
}

/// Changes an object or a list where it is. False when it has to be written anew, such as an empty one, because
/// everything added to `[]` would end up on its line.
fn change_node(node: Option<&YamlNode>, old: Option<&Value>, new: &Value) -> bool {
    match (node, old, new) {
        (Some(YamlNode::Mapping(mapping)), Some(Value::Object(old)), Value::Object(new))
            if !old.is_empty() && !new.is_empty() =>
        {
            change_mapping(mapping, old, new);
            true
        }
        (Some(YamlNode::Sequence(sequence)), Some(Value::Array(old)), Value::Array(new))
            if !old.is_empty() && !new.is_empty() =>
        {
            change_sequence(sequence, old, new);
            true
        }
        _ => false,
    }
}

/// Entries that are the same at the start and the end stay, so that one can be added or removed in between
fn change_sequence(sequence: &Sequence, old: &[Value], new: &[Value]) {
    let same = |pairs: &mut dyn Iterator<Item = (&Value, &Value)>| {
        pairs.take_while(|(old, new)| old == new).count()
    };
    let start = same(&mut old.iter().zip(new));
    let end = same(&mut old[start..].iter().rev().zip(new[start..].iter().rev()));
    let (old, new) = (&old[start..old.len() - end], &new[start..new.len() - end]);
    for index in (new.len()..old.len()).rev() {
        sequence.remove(start + index);
    }
    for (index, value) in new.iter().enumerate() {
        let place = start + index;
        let node = sequence.get(place).filter(|_| index < old.len());
        if change_node(node.as_ref(), old.get(index), value) {
            continue;
        }
        write(node.as_ref(), value, &mut |value| match index < old.len() {
            true => drop(sequence.set(place, value)),
            false => sequence.insert(place, value),
        });
    }
}

/// Hands a value over in the library's own form. `old` is what it takes the place of.
fn write(old: Option<&YamlNode>, value: &Value, place: &mut dyn FnMut(&dyn AsYaml)) {
    match value {
        Value::Null => place(&ScalarValue::null()),
        Value::Bool(value) => place(value),
        Value::Number(number) => match (number.as_i64(), number.as_u64()) {
            (Some(number), _) => place(&number),
            (_, Some(number)) => place(&number),
            _ => place(&number.as_f64()),
        },
        Value::String(text) => place(&scalar(old, text)),
        Value::Array(values) => {
            let sequence = Sequence::new();
            for value in values {
                write(None, value, &mut |value| sequence.push(value));
            }
            place(&sequence);
        }
        Value::Object(fields) => {
            let mapping = Mapping::new();
            for (key, value) in fields {
                write(None, value, &mut |value| mapping.set(key.as_str(), value));
            }
            place(&mapping);
        }
    }
}

fn scalar(old: Option<&YamlNode>, text: &str) -> ScalarValue {
    let quote = match old {
        Some(YamlNode::Scalar(old)) => old.to_string().chars().next(),
        _ => None,
    };
    let usual = ScalarValue::string(text);
    // Other programs can take text such as 2026-12-27 for a date
    let is_plain = usual.style() == ScalarStyle::Plain
        && !text.starts_with(|first: char| first.is_ascii_digit());
    if text.contains('\n') || (is_plain && !matches!(quote, Some('"' | '\''))) {
        return usual;
    }
    // JSON on one line is easier to read without a backslash before each quote. Anything unusual needs them.
    let is_usual =
        |letter: char| letter.is_ascii_graphic() || letter == ' ' || letter.is_alphanumeric();
    if (quote == Some('\'') || text.contains('"')) && text.chars().all(is_usual) {
        ScalarValue::single_quoted(text)
    } else {
        ScalarValue::double_quoted(text)
    }
}
