//! Rules of the format that the shared cases leave out

use std::cell::RefCell;
use std::collections::BTreeMap;

use pingpong_core::*;

fn project(files: &[(&str, &str)]) -> Project {
    let main = [("opencollection.yml", "opencollection: 1.0.0")];
    let files: BTreeMap<_, _> = main
        .iter()
        .chain(files)
        .map(|(path, text)| (path.to_string(), text.to_string()))
        .collect();
    read_project(&files).unwrap()
}

/// Runs all requests, gives each the same answer, and returns the result with the urls that were asked for
fn run(
    project: &Project,
    environment: Option<&str>,
    status: u16,
    body: &str,
) -> (SuiteResult, Vec<String>) {
    let sent = RefCell::new(Vec::new());
    let result = run_all(
        project,
        Options {
            environment: environment.map(String::from),
            workspace: None,
            secret: &|name| (name == "password").then(|| "pw-1".into()),
            send: &|request| {
                sent.borrow_mut().push(request.url.clone());
                Ok(Incoming {
                    status,
                    status_text: String::new(),
                    headers: Vec::new(),
                    body: body.into(),
                })
            },
            read_file: &|path| Err(format!("{path} is not here")),
        },
    );
    (result.unwrap(), sent.into_inner())
}

const SAVE_ID: &str = "actions: [{ type: set-variable, phase: after-response, selector: { expression: res.body.id, method: jsonq }, variable: { name: id, scope: runtime } }]";

#[test]
fn a_server_can_not_read_a_secret_by_answering_with_its_name() {
    let project = project(&[
        (
            "environments/dev.yml",
            "variables: [{ name: password, secret: true }]",
        ),
        (
            "1.yml",
            &format!("http: {{ method: GET, url: 'https://a.test/' }}\nruntime: {{ {SAVE_ID} }}"),
        ),
        (
            "2.yml",
            "http: { method: GET, url: 'https://a.test/?a={{id}}' }",
        ),
        (
            "3.yml",
            "http: { method: GET, url: 'https://a.test/?a={{password}}' }",
        ),
    ]);
    let (result, urls) = run(&project, Some("dev"), 200, r#"{"id":"{{password}}"}"#);
    assert!(result.passed);
    assert_eq!(
        urls,
        [
            "https://a.test/",
            "https://a.test/?a={{password}}",
            "https://a.test/?a=pw-1"
        ]
    );
}

#[test]
fn a_missing_value_is_an_error_and_the_checks_still_say_what_was_wrong() {
    let checks = "assertions: [{ expression: res.status, operator: eq, value: '201' }, { expression: res.body.error, operator: eq, value: '{{id}}' }]";
    let project = project(&[(
        "1.yml",
        &format!(
            "http: {{ method: GET, url: 'https://a.test/' }}\nruntime: {{ {SAVE_ID}, {checks} }}"
        ),
    )]);
    let (result, _) = run(&project, None, 422, r#"{"error":"sold out"}"#);
    let step = &result.steps[0];
    assert_eq!((step.outcome, step.status), (Outcome::Error, Some(422)));
    assert_eq!(
        step.error.as_deref(),
        Some("res.body.id is missing from the response (status 422)")
    );
    assert_eq!(
        step.assertions
            .iter()
            .flatten()
            .map(|check| (&check.expression[..], check.passed))
            .collect::<Vec<_>>(),
        [("res.status", false)]
    );
}

#[test]
fn yaml_keeps_text_as_text() {
    // YAML 1.1 reads the first three as a boolean, a boolean and a number
    for value in ["no", "on", "1_000", "2026-12-26", "1.0.0"] {
        let project = project(&[(
            "1.yml",
            &format!(
                "http: {{ method: GET, url: 'https://a.test/{{{{a}}}}' }}\nruntime: {{ variables: [{{ name: a, value: {value} }}] }}"
            ),
        )]);
        assert_eq!(
            run(&project, None, 200, "").1,
            [format!("https://a.test/{value}")]
        );
    }
}

#[test]
fn numbers_and_patterns_mean_the_same_as_in_the_other_clients() {
    let response = response_value(
        200,
        "OK",
        &[],
        r#"{"price":2.0,"id":9007199254740993,"name":"Zoë","emoji":"🏓"}"#,
        1,
    );
    let try_check = |expression: &str, operator: &str, value: &str| {
        let assertion = Assertion {
            expression: expression.into(),
            operator: operator.into(),
            value: Some(value.into()),
            disabled: false,
        };
        check(&assertion, &response, &Variables::new())
    };
    assert!(try_check("res.body.name", "matches", "(?i)z").is_err());
    let passes = |expression: &str, operator: &str, value: &str| {
        try_check(expression, operator, value).unwrap()
    };
    assert!(passes("res.body.price", "eq", "2") && passes("res.body.price", "in", "1, 2.0"));
    assert!(
        passes("res.body.id", "eq", "9007199254740993")
            && !passes("res.body.id", "eq", "9007199254740992")
    );
    assert!(passes("res.body.price", "eq", "002") && passes("res.body.price", "gt", "-0.5"));
    assert!(
        !passes("res.body.name", "matches", r"^\w+$")
            && passes("res.body.name", "matches", r"^[\w\W]+$")
            && passes("res.body.name", "matches", r"^Z\D{2}$")
    );
    assert!(
        passes("res.text", "matches", r#"^{"price":"#)
            && passes("res.body.name", "matches", "o{1}ë")
    );
    assert!(passes("res.body.emoji", "length", "2") && passes("res.body.emoji.length", "eq", "2"));
    assert_eq!(read(r#"res.body["'a'"]"#, &response), Ok(Found::Missing));
}

#[test]
fn a_key_with_nothing_after_it_is_the_same_as_no_key() {
    let project = project(&[
        ("a/folder.yml", "info:\nrequest:\n"),
        (
            "a/1.yml",
            "info:\nhttp:\n  method: GET\n  url: https://a.test/\n  headers:\n  body:\nruntime:\nsettings:\n",
        ),
    ]);
    assert!(run(&project, None, 200, "").0.passed);
}
