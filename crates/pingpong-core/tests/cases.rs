//! Runs the shared cases of the format, which every PingPong client has to pass

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;

use pingpong_core::*;
use serde_json::{Map, Value, json};

fn cases() -> PathBuf {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../format/cases");
    assert!(
        folder.is_dir(),
        "The cases are missing. Get them with: git submodule update --init"
    );
    folder
}

fn load(name: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(cases().join(name)).unwrap()).unwrap()
}

fn list(value: &Value) -> &Vec<Value> {
    value
        .as_array()
        .unwrap_or_else(|| panic!("Expected a list but found {value}"))
}

fn text(value: &Value) -> &str {
    value
        .as_str()
        .unwrap_or_else(|| panic!("Expected text but found {value}"))
}

fn is_error(value: &Value) -> bool {
    value["error"] == true
}

fn variables(values: &Value, literal: &Value) -> Variables {
    let read = |values: &Value, literal| {
        let entries = values.as_object().cloned().unwrap_or_default();
        entries
            .into_iter()
            .map(move |(name, value)| {
                (
                    name,
                    Variable {
                        value: Some(value),
                        literal,
                    },
                )
            })
            .collect::<Vec<_>>()
    };
    read(values, false)
        .into_iter()
        .chain(read(literal, true))
        .collect()
}

fn headers(response: &Value) -> Vec<(String, String)> {
    response["headers"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(name, value)| (name.clone(), text(value).into()))
        .collect()
}

fn response(value: &Value) -> Value {
    response_value(
        value["status"].as_u64().unwrap() as u16,
        "",
        &headers(value),
        text(&value["body"]),
        12,
    )
}

/// JSON is valid YAML, so objects can stand in for files
fn files(entries: &[(&str, Value)]) -> BTreeMap<String, String> {
    entries
        .iter()
        .filter(|(_, data)| !data.is_null())
        .map(|(path, data)| (path.to_string(), data.to_string()))
        .collect()
}

fn suite_for(requests: &[&str]) -> Value {
    json!({ "pingpong": "1.0", "info": { "name": "Test" }, "steps": requests.iter().map(|request| json!({ "request": request })).collect::<Vec<_>>() })
}

fn answer(status: u16, body: &str) -> Result<Incoming> {
    Ok(Incoming {
        status,
        status_text: String::new(),
        headers: Vec::new(),
        body: body.into(),
    })
}

const NO_FILES: &dyn Fn(&str) -> Result<Vec<u8>> = &|path| Err(format!("{path} is not here"));

#[test]
fn assertions() {
    for group in list(&load("assertions.json")["groups"]) {
        let response = response(&group["response"]);
        for case in list(&group["checks"]) {
            let assertion = Assertion {
                expression: text(&case[0]).into(),
                operator: text(&case[1]).into(),
                value: Some(case[2].clone()).filter(|value| !value.is_null()),
                disabled: false,
            };
            let actual = match check(
                &assertion,
                &response,
                &variables(&group["variables"], &Value::Null),
            ) {
                Ok(true) => "pass",
                Ok(false) => "fail",
                Err(_) => "error",
            };
            assert_eq!(actual, case[3], "{}: {case}", group["name"]);
        }
    }
}

#[test]
fn variables_are_filled_in() {
    let fills = &load("variables.json")["fill"];
    let variables = variables(&fills["variables"], &fills["literal"]);
    for case in list(&fills["checks"]) {
        let filled = fill(text(&case[0]), &variables).ok();
        let filled =
            filled.filter(|text| case[1] != "json" || serde_json::from_str::<Value>(text).is_ok());
        assert_eq!(filled.as_deref(), case[2].as_str(), "{case}");
        assert_eq!(filled.is_none(), is_error(&case[2]), "{case}");
    }
}

#[test]
fn values_are_extracted() {
    let extract = &load("variables.json")["extract"];
    let response = response(&extract["response"]);
    for case in list(&extract["checks"]) {
        match read(text(&case[0]), &response) {
            Ok(Found::Value(value)) => assert_eq!(*value, case[1], "{case}"),
            _ => assert!(is_error(&case[1]), "{case}"),
        }
    }
}

#[test]
fn requests() {
    for case in list(&load("requests.json")["cases"]) {
        let name = &case["name"];
        let project = read_project(&files(&[
            ("opencollection.yml", json!({ "opencollection": "1.0.0", "request": case["collection"].as_object().cloned().unwrap_or_default() })),
            ("a/folder.yml", json!({ "request": case["folder"].as_object().cloned().unwrap_or_default() })),
            ("a/request.yml", case["request"].clone()),
            ("one.suite.yaml", suite_for(&["a/request.yml"])),
            ("environments/own.yml", case["environment"].clone()),
        ]))
        .unwrap();
        let workspace = case["workspace"].is_object().then(|| {
            let files = files(&[
                ("workspace.yml", json!({ "opencollection": "1.0.0", "info": { "name": "W", "type": "workspace" } })),
                ("environments/own.yml", case["workspace"].clone()),
            ]);
            read_workspace(&files).unwrap().environments
        });
        let sent = RefCell::new(Vec::new());
        let result = run_suite(
            &project,
            "one.suite.yaml",
            Options {
                environment: (case["environment"].is_object() || workspace.is_some())
                    .then(|| "own".into()),
                workspace: workspace.as_ref(),
                secret: &|_| None,
                send: &|request| {
                    sent.borrow_mut().push(request.clone());
                    answer(200, "")
                },
                read_file: &|path| Ok(path.into()),
                row: None,
                tokens: &Tokens::default(),
            },
        );
        let sent = sent.into_inner();
        if is_error(case) {
            assert!(sent.is_empty(), "{name}");
            assert!(
                result.is_err() || result.unwrap().steps[0].outcome == Outcome::Error,
                "{name}"
            );
            continue;
        }
        assert_eq!(result.unwrap().steps[0].error, None, "{name}");
        for (key, expected) in case["sends"].as_object().unwrap() {
            let sent = &sent[0];
            let actual = match key.as_str() {
                "method" => json!(sent.method),
                "url" => json!(sent.url),
                "timeout" => json!(sent.timeout),
                "followRedirects" => json!(sent.follow_redirects),
                "maxRedirects" => json!(sent.max_redirects),
                "headers" => expected
                    .as_object()
                    .unwrap()
                    .keys()
                    .map(|header| (header.clone(), json!(sent.headers.get(header))))
                    .collect::<Map<_, _>>()
                    .into(),
                "body" => match &sent.body {
                    Some(Payload::Text(text)) => json!(text),
                    other => panic!("{name}: {other:?}"),
                },
                "form" => match &sent.body {
                    Some(Payload::Form(parts)) => parts.iter().map(describe).collect(),
                    other => panic!("{name}: {other:?}"),
                },
                other => panic!("{name} has {other}, which this test doesn't know"),
            };
            assert_eq!(actual, *expected, "{name}: {key}");
        }
    }
}

fn describe(part: &Part) -> Value {
    let content = String::from_utf8(part.content.clone()).unwrap();
    match &part.file_name {
        Some(file_name) => json!([part.name, { "name": file_name, "content": content }]),
        None => json!([part.name, content]),
    }
}

#[test]
fn projects() {
    for case in list(&load("projects.json")["cases"]) {
        let files = case["files"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(path, data)| {
                let data = data.as_str().map_or_else(|| data.to_string(), String::from);
                (path.clone(), data)
            })
            .collect();
        let project = read_project(&files).unwrap();
        let reads = json!({
            "requests": project.requests.keys().collect::<Vec<_>>(),
            "problems": project.problems.keys().collect::<Vec<_>>(),
        });
        let expected = json!({ "requests": case["requests"], "problems": case["problems"] });
        assert_eq!(reads, expected, "{}", case["name"]);
    }
}

#[test]
fn workspaces() {
    for case in list(&load("workspaces.json")["cases"]) {
        let files = case["files"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(path, data)| (path.clone(), data.to_string()))
            .collect();
        let workspace = read_workspace(&files);
        if is_error(case) {
            assert!(workspace.is_err(), "{}", case["name"]);
            continue;
        }
        let Workspace {
            name,
            collections,
            environments,
            problems,
        } = workspace.unwrap();
        let collections = collections.iter().map(|WorkspaceCollection { path, name, project }| {
            json!({ "path": path, "name": name, "requests": project.requests.keys().collect::<Vec<_>>(), "environments": project.environments.keys().collect::<Vec<_>>() })
        });
        let reads = json!({
            "name": name,
            "collections": collections.collect::<Vec<_>>(),
            "environments": environments.keys().collect::<Vec<_>>(),
            "problems": problems.iter().map(|(path, _)| path).collect::<Vec<_>>(),
        });
        assert_eq!(reads, case["reads"], "{}", case["name"]);
    }
}

#[test]
fn runs() {
    let data = load("runs.json");
    let (files, links) = read_folder(&cases().join(text(&data["project"]))).unwrap();
    assert!(links.is_empty(), "{links:?}");
    let project = read_project(&files).unwrap();
    assert!(project.problems.is_empty(), "{:?}", project.problems);
    for run in list(&data["runs"]) {
        let secrets = run.get("secrets").unwrap_or(&data["secrets"]);
        let expected: Vec<&Value> = list(&run["sends"])
            .iter()
            .map(|name| &data["exchanges"][text(name)])
            .collect();
        let sent = RefCell::new(Vec::new());
        let result = run_suite(
            &project,
            text(&run["suite"]),
            Options {
                environment: None,
                workspace: None,
                secret: &|name| secrets[name].as_str().map(String::from),
                send: &|request| {
                    let response = &expected[sent.borrow().len()]["response"];
                    sent.borrow_mut().push(request.clone());
                    Ok(Incoming {
                        headers: headers(response),
                        ..answer(
                            response["status"].as_u64().unwrap() as u16,
                            text(&response["body"]),
                        )?
                    })
                },
                read_file: NO_FILES,
                row: None,
                tokens: &Tokens::default(),
            },
        );
        let sent = sent.into_inner();
        assert_eq!(sent.len(), expected.len(), "{run}");
        for (sent, exchange) in sent.iter().zip(expected) {
            let request = &exchange["request"];
            assert_eq!(
                (json!(sent.method), json!(sent.url)),
                (request["method"].clone(), request["url"].clone())
            );
            assert_eq!(
                sent.body,
                request["body"]
                    .as_str()
                    .map(|body| Payload::Text(body.into()))
            );
            for (name, value) in request["headers"].as_object().unwrap() {
                assert_eq!(
                    sent.headers.get(name).map(String::as_str),
                    value.as_str(),
                    "{name}"
                );
            }
        }
        let mut result = serde_json::to_value(result.unwrap()).unwrap();
        for step in result["steps"].as_array_mut().unwrap() {
            let step = step.as_object_mut().unwrap();
            step.retain(|key, _| !["responseTime", "error"].contains(&key.as_str()));
        }
        assert_eq!(result, run["result"]);
    }
}
