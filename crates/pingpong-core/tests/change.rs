//! Changing and saving files must never lose what somebody wrote

use std::fs;
use std::path::PathBuf;

use pingpong_core::{change_file, write_file};
use serde_json::{Map, Value, json};

const REQUEST: &str = r#"# Everyone starts here
info:
  name: Log in # shown in the sidebar
  type: http
  tags: [auth, "smoke"]
http:
  method: POST
  url: "{{baseUrl}}/login?a=1"
  params:
    - name: a
      value: "1"
      type: query
  headers:
    # who we are
    - name: Accept
      value: application/json # always
      x-note: ours
    - name: X-Team
      value: "blue"
  body:
    type: json
    data: |-
      {
        "user": "ada"
      }

# checks of the team
runtime:
  assertions:
    - expression: res.status
      operator: eq
      value: "200"
"#;

/// What a file says, as the engine reads it
fn read(text: &str) -> Map<String, Value> {
    let mut found = Map::new();
    change_file(text, |file| found = file.clone()).unwrap();
    found
}

/// The lines that are only in one of the two
fn difference(before: &str, after: &str) -> (Vec<String>, Vec<String>) {
    let only = |a: &str, b: &str| {
        a.lines()
            .filter(|line| !b.lines().any(|other| other == *line))
            .map(String::from)
            .collect()
    };
    (only(before, after), only(after, before))
}

#[test]
fn changes_only_the_lines_it_has_to() {
    let change = |change: &dyn Fn(&mut Value)| {
        let text = change_file(REQUEST, |file| change(&mut file["http"])).unwrap();
        difference(REQUEST, &text)
    };
    let lines = |lines: &[&str]| {
        lines
            .iter()
            .map(|line| line.to_string())
            .collect::<Vec<_>>()
    };

    assert_eq!(change(&|_| {}), (vec![], vec![]));
    assert_eq!(
        change(&|http| http["method"] = json!("PUT")),
        (lines(&["  method: POST"]), lines(&["  method: PUT"]))
    );
    assert_eq!(
        change(&|http| http["url"] = json!("{{baseUrl}}/in")),
        (
            lines(&["  url: \"{{baseUrl}}/login?a=1\""]),
            lines(&["  url: \"{{baseUrl}}/in\""])
        )
    );
    assert_eq!(
        change(&|http| http["headers"][0]["value"] = json!("text/plain")),
        (
            lines(&["      value: application/json # always"]),
            lines(&["      value: text/plain # always"])
        )
    );
    assert_eq!(
        change(&|http| http["headers"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "name": "X-Day", "value": "2026-12-27" }))),
        (
            vec![],
            lines(&["    - name: X-Day", "      value: \"2026-12-27\""])
        )
    );
    assert_eq!(
        change(&|http| drop(http["headers"].as_array_mut().unwrap().remove(1))),
        (
            lines(&["    - name: X-Team", "      value: \"blue\""]),
            vec![]
        )
    );
    assert_eq!(
        change(&|http| http["body"]["data"] = json!("{\n  \"user\": \"bob\"\n}")),
        (
            lines(&["        \"user\": \"ada\""]),
            lines(&["        \"user\": \"bob\""])
        )
    );
}

#[test]
fn fills_an_empty_list_line_by_line() {
    let text = change_file("a:\n  b: [] # none\n  c: 1\n", |file| {
        file["a"]["b"] = json!([{ "d": "e" }])
    })
    .unwrap();
    assert!(
        text.contains("b:") && text.contains("\n    - d: e") && text.ends_with("\n  c: 1\n"),
        "{text}"
    );
    // One that somebody wrote on a line stays there
    let text = change_file("a: [b, c]\n", |file| file["a"] = json!(["b", "d"])).unwrap();
    assert_eq!(text, "a: [b, d]\n");
}

#[test]
fn keeps_the_kind_of_quotes() {
    let change = |text: &str, value: &str| {
        change_file(text, |file| drop(file.insert("a".into(), value.into()))).unwrap()
    };
    assert_eq!(
        change("a: '{\"b\":1}'\n", "{\"b\":\"it's\"}"),
        "a: '{\"b\":\"it''s\"}'\n"
    );
    assert_eq!(change("a: \"b\"\n", "c"), "a: \"c\"\n");
    assert_eq!(change("a: b\n", "{\"b\":1}"), "a: '{\"b\":1}'\n");
    assert_eq!(change("a: b\n", "{{c}}"), "a: \"{{c}}\"\n");
    assert_eq!(change("a: 'b'\n", "c\td"), "a: \"c\\td\"\n");
}

/// Always the same numbers, so a problem can be found again
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, end: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize % end
    }
}

const TEXTS: [&str; 44] = [
    "",
    " ",
    "a",
    "200",
    "1.0",
    "-1",
    "+1",
    ".5",
    "0x1F",
    "0o7",
    "1e3",
    "1_000",
    "true",
    "no",
    "null",
    "~",
    "2026-12-27",
    "12:30:45",
    "a: b",
    "a:",
    "- a",
    "-",
    "? a",
    "# a",
    "a # b",
    "a #b",
    "{{a}}",
    "{a}",
    "[a]",
    "'a'",
    "\"a\"",
    "a\\nb",
    "a\nb",
    "a\n",
    "\na",
    "  a\n b\n\n",
    "a\n\n\nb",
    "a\tb\t",
    "a\r\nb",
    "---",
    "...",
    "&a *b !c %d @e `f",
    "ü 🏓 \u{2028} \u{feff}",
    "\u{1}\u{7f}\u{85}",
];

fn value(numbers: &mut Numbers, depth: usize) -> Value {
    match numbers.below(if depth > 2 { 6 } else { 9 }) {
        0 => json!(numbers.below(2) == 0),
        1 => json!(numbers.below(1000) as i64 - 500),
        2..=5 => json!(TEXTS[numbers.below(TEXTS.len())]),
        6 | 7 => (0..numbers.below(4))
            .map(|_| value(numbers, depth + 1))
            .collect(),
        _ => Value::Object(
            (0..numbers.below(4))
                .map(|i| (format!("key{i}"), value(numbers, depth + 1)))
                .collect(),
        ),
    }
}

/// Changes one thing somewhere in it
fn disturb(numbers: &mut Numbers, target: &mut Value, depth: usize) {
    let is_deeper = numbers.below(4) > 0;
    match target {
        Value::Object(fields) if !fields.is_empty() && is_deeper => {
            let index = numbers.below(fields.len());
            disturb(numbers, fields.values_mut().nth(index).unwrap(), depth + 1);
        }
        Value::Array(entries) if !entries.is_empty() && is_deeper => {
            let index = numbers.below(entries.len());
            disturb(numbers, &mut entries[index], depth + 1);
        }
        Value::Object(fields) if depth > 0 => match numbers.below(2) {
            0 => drop(fields.insert(format!("new{}", numbers.below(3)), value(numbers, depth))),
            _ => {
                let last = fields.keys().next_back().cloned();
                last.map(|key| fields.remove(&key));
            }
        },
        Value::Array(entries) => {
            let index = numbers.below(entries.len() + 1);
            match numbers.below(2) {
                1 if index < entries.len() => drop(entries.remove(index)),
                _ => entries.insert(index, value(numbers, depth)),
            }
        }
        _ if depth > 0 => *target = value(numbers, depth),
        _ => {}
    }
}

#[test]
fn says_exactly_what_was_meant() {
    let mut numbers = Numbers(1);
    let mut refused = Vec::new();
    let windows = REQUEST.replace('\n', "\r\n");
    for round in 0..300 {
        let mut text = if round % 5 == 0 {
            windows.clone()
        } else {
            REQUEST.to_string()
        };
        // Several changes, because one can leave something behind that only the next one stumbles over
        for _ in 0..4 {
            let mut wanted = Value::Object(read(&text));
            disturb(&mut numbers, &mut wanted, 0);
            let Value::Object(wanted) = wanted else {
                unreachable!()
            };
            match change_file(&text, |file| *file = wanted.clone()) {
                Ok(changed) => {
                    assert_eq!(read(&changed), wanted, "round {round}");
                    assert!(changed.starts_with("# Everyone starts here"), "{changed}");
                    if ["http", "runtime"]
                        .iter()
                        .all(|key| wanted.contains_key(*key))
                    {
                        assert!(changed.contains("# checks of the team"), "{changed}");
                    }
                    text = changed;
                }
                Err(_) => refused.push((
                    round,
                    difference(
                        &serde_json::to_string_pretty(&read(&text)).unwrap(),
                        &serde_json::to_string_pretty(&wanted).unwrap(),
                    ),
                )),
            }
        }
    }
    for (round, change) in refused.iter().take(12) {
        println!("round {round}: {change:?}");
    }
    assert!(
        refused.is_empty(),
        "{} of 1200 changes were refused",
        refused.len()
    );
}

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("pingpong-change-{name}-{}", std::process::id()));
        fs::create_dir_all(folder.join("project")).unwrap();
        Folder(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

#[test]
fn never_overwrites_what_somebody_else_wrote() {
    let folder = Folder::new("others");
    let project = folder.0.join("project");
    let file = project.join("a.yml");
    fs::write(&file, "a: 1\n").unwrap();
    assert_eq!(write_file(&project, "a.yml", "a: 1\n", "a: 2\n"), Ok(true));
    assert_eq!(write_file(&project, "a.yml", "a: 1\n", "a: 3\n"), Ok(false));
    assert_eq!(fs::read_to_string(&file).unwrap(), "a: 2\n");
    // Nothing is left beside it, and what is gone doesn't come back
    assert_eq!(fs::read_dir(&project).unwrap().count(), 1);
    fs::remove_file(&file).unwrap();
    assert_eq!(write_file(&project, "a.yml", "a: 2\n", "a: 3\n"), Ok(false));
    assert!(!file.exists());
}

#[cfg(unix)]
#[test]
fn stays_inside_the_project() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let folder = Folder::new("inside");
    let project = folder.0.join("project");
    fs::write(folder.0.join("secret.yml"), "a: 1\n").unwrap();
    symlink("../secret.yml", project.join("out.yml")).unwrap();
    assert!(write_file(&project, "out.yml", "a: 1\n", "a: 2\n").is_err());
    assert!(write_file(&project, "../secret.yml", "a: 1\n", "a: 2\n").is_err());
    assert_eq!(
        fs::read_to_string(folder.0.join("secret.yml")).unwrap(),
        "a: 1\n"
    );

    // A link inside the project stays a link, and a file keeps who may read it
    let real = project.join("real.yml");
    fs::write(&real, "a: 1\n").unwrap();
    fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).unwrap();
    symlink("real.yml", project.join("link.yml")).unwrap();
    assert_eq!(
        write_file(&project, "link.yml", "a: 1\n", "a: 2\n"),
        Ok(true)
    );
    assert!(
        fs::symlink_metadata(project.join("link.yml"))
            .unwrap()
            .is_symlink()
    );
    assert_eq!(fs::read_to_string(&real).unwrap(), "a: 2\n");
    assert_eq!(
        fs::metadata(&real).unwrap().permissions().mode() & 0o777,
        0o600
    );
}
