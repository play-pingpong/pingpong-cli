//! Runs `pingpong run` on projects in a temporary folder, against a local server

mod server;

use std::fs;

use server::{Folder, Server, outcome, pingpong};

const MAIN: (&str, &str) = (
    "opencollection.yml",
    "opencollection: 1.0.0\ninfo: { name: Shop }\n",
);
const LOGIN: &str = r#"
http:
  method: POST
  url: "{{api}}/login"
  body: { type: json, data: '{"password":"{{password}}"}' }
runtime:
  assertions:
    - { expression: res.status, operator: eq, value: "200" }
  actions:
    - type: set-variable
      phase: after-response
      selector: { expression: res.body.token, method: jsonq }
      variable: { name: token, scope: runtime }
"#;
const PROFILE: &str = r#"
http:
  method: GET
  url: "{{api}}/users/7"
  auth: { type: bearer, token: "{{token}}" }
runtime:
  assertions:
    - { expression: res.body.name, operator: eq, value: Ada }
"#;

fn environment(server: &Server) -> String {
    format!(
        "variables:\n  - {{ name: api, value: '{}' }}\n  - {{ name: password, secret: true }}\n",
        server.url
    )
}

fn suite(name: &str, requests: &[&str]) -> String {
    let steps: String = requests
        .iter()
        .map(|request| format!("  - request: {request}\n"))
        .collect();
    format!("pingpong: '1.0'\ninfo: {{ name: {name} }}\nenvironment: dev\nsteps:\n{steps}")
}

/// Runs one request that gets `http` as its only content
fn run_request(server: &Server, http: &str) -> (i32, String) {
    let folder = Folder::new(&[
        MAIN,
        ("one.yml", http),
        ("environments/dev.yml", &environment(server)),
    ]);
    outcome(&["run", folder.path(), "-e", "dev"])
}

#[test]
fn a_suite_passes_values_secrets_and_cookies_on() {
    let server = Server::start();
    let files = [
        ("login.yml", LOGIN),
        ("profile.yml", PROFILE),
        ("environments/dev.yml", &environment(&server)),
    ];
    let folder = Folder::new(
        &[
            &[
                MAIN,
                (
                    "suites/smoke.suite.yaml",
                    &suite("Smoke", &["login.yml", "profile.yml"]),
                ),
            ],
            &files[..],
        ]
        .concat(),
    );

    let (code, text) = outcome(&["run", folder.path()]);
    assert_eq!(code, 0, "{text}");
    for line in [
        "Smoke (dev)",
        "✓ login.yml 200",
        "✓ res.body.name eq Ada",
        "2 requests: 2 passed",
    ] {
        assert!(text.contains(line), "{line} is not in {text}");
    }
    let received = server.received();
    assert!(
        received[0].ends_with(r#"{"password":"pw-1"}"#),
        "{}",
        received[0]
    );
    assert!(
        received[1].contains("authorization: Bearer t-1")
            && received[1].contains("cookie: visit=1"),
        "{}",
        received[1]
    );

    let output = pingpong(&["run", folder.path(), "suites/smoke.suite.yaml", "--json"]);
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        (&result["suite"], &result["passed"]),
        (&"Smoke".into(), &true.into())
    );
    assert_eq!(
        result["steps"][0]["extracted"],
        serde_json::json!(["token"])
    );
    assert!(
        !server.received()[0].contains("cookie"),
        "A run starts without cookies"
    );
}

#[test]
fn every_suite_runs_and_a_failure_stops_only_its_own() {
    let server = Server::start();
    let wrong = "http: { method: GET, url: '{{api}}/users/7' }\nruntime: { assertions: [{ expression: res.body.id, operator: eq, value: '\"7\"' }] }";
    let folder = Folder::new(&[
        MAIN,
        ("environments/dev.yml", &environment(&server)),
        ("wrong.yml", wrong),
        ("fine.yml", "http: { method: GET, url: '{{api}}/missing' }"),
        ("a.suite.yaml", &suite("A", &["wrong.yml", "fine.yml"])),
        ("b.suite.yaml", &suite("B", &["fine.yml"])),
        (
            "broken.suite.yaml",
            "pingpong: '1.0'\ninfo: { name: C }\nsteps: []",
        ),
    ]);
    let (code, text) = outcome(&["run", folder.path()]);
    assert_eq!(code, 1);
    for line in [
        "✗ res.body.id eq \"7\", found 7",
        "- fine.yml skipped",
        "✓ fine.yml 404",
        "broken.suite.yaml: steps must",
        "1 passed, 1 failed, 1 skipped",
    ] {
        assert!(text.contains(line), "{line} is not in {text}");
    }
    assert_eq!(outcome(&["run", folder.path(), "./b.suite.yaml"]).0, 0);
}

#[test]
fn without_a_suite_all_requests_run_in_order_and_need_a_2xx() {
    let server = Server::start();
    let get = |path: &str, seq: u8| {
        format!("info: {{ seq: {seq} }}\nhttp: {{ method: GET, url: '{{{{api}}}}{path}' }}")
    };
    let folder = Folder::new(&[
        MAIN,
        ("environments/dev.yml", &environment(&server)),
        ("a/folder.yml", "info: { seq: 2 }"),
        ("a/x.yml", &get("/4", 1)),
        ("b/folder.yml", "info: { seq: 1 }"),
        ("b/x.yml", &get("/3", 1)),
        ("y.yml", &get("/2", 2)),
        ("z.yml", &get("/1", 1)),
    ]);
    assert_eq!(outcome(&["run", folder.path(), "--env", "dev"]).0, 0);
    let paths: Vec<String> = server
        .received()
        .iter()
        .map(|request| request.split(' ').nth(1).unwrap().into())
        .collect();
    assert_eq!(paths, ["/1", "/2", "/3", "/4"]);

    let (code, text) = run_request(&server, "http: { method: GET, url: '{{api}}/missing' }");
    assert!(
        code == 1 && text.contains("✗ res.status between 200, 299, found 404"),
        "{text}"
    );
    let checked = "http: { method: GET, url: '{{api}}/missing' }\nruntime: { assertions: [{ expression: res.status, operator: eq, value: '404' }] }";
    assert_eq!(run_request(&server, checked).0, 0);
}

#[test]
fn a_form_sends_files_of_the_project_and_no_others() {
    let server = Server::start();
    let form = "http: { method: POST, url: '{{api}}/', body: { type: multipart-form, data: [{ name: note, type: text, value: hi }, { name: photo, type: file, value: [files/a.txt] }] } }";
    let folder = Folder::new(&[
        MAIN,
        ("form.yml", form),
        ("files/a.txt", "content"),
        ("environments/dev.yml", &environment(&server)),
    ]);
    let run = ["run", folder.path(), "-e", "dev"];
    assert_eq!(outcome(&run).0, 0);
    let request = server.received().remove(0);
    let boundary = request
        .split("content-type: multipart/form-data; boundary=")
        .nth(1)
        .unwrap()
        .lines()
        .next()
        .unwrap();
    let expected = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"note\"\r\n\r\nhi\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"photo\"; filename=\"a.txt\"\r\nContent-Type: application/octet-stream\r\n\r\ncontent\r\n--{boundary}--\r\n"
    );
    assert_eq!(request.split_once("\r\n\r\n").unwrap().1, expected);

    #[cfg(unix)]
    {
        let outside = Folder::new(&[("secret.txt", "private")]);
        fs::remove_file(folder.0.join("files/a.txt")).unwrap();
        std::os::unix::fs::symlink(outside.0.join("secret.txt"), folder.0.join("files/a.txt"))
            .unwrap();
        let (code, text) = outcome(&run);
        assert!(
            code == 1 && text.contains("Not a file inside the project"),
            "{text}"
        );
        assert!(server.received().is_empty());
    }
}

#[test]
fn what_can_not_run_is_an_error_and_never_a_pass() {
    let server = Server::start();
    let failing = [
        (
            "http: { method: GET, url: '{{nobody}}' }",
            "Unknown variable {{nobody}}",
        ),
        (
            "http: { method: GET, url: 'http://127.0.0.1:9' }",
            "No answer",
        ),
        (
            "http: { method: GET, url: '{{api}}/loop' }",
            "More than 5 redirects",
        ),
        (
            "http: { method: GET, url: '{{api}}/slow' }\nsettings: { timeout: 200 }",
            "No answer within 200 ms",
        ),
        (
            "http: { method: GET, url: '{{api}}', auth: { type: oauth2 } }",
            "Unsupported auth: oauth2",
        ),
        (
            "http: { method: GET, url: '{{api}}' }\nruntime: { scripts: [{ type: tests, code: x }] }",
            "Scripts are not supported",
        ),
        (
            "http: { method: GET, url: '{{api}}' }\nruntime: { assertions: [{ expression: res.status, operator: eq, value: 200 }] }",
            "in quotes",
        ),
        (
            "http: { method: GET, url: '{{api}}', headers: [{ name: a, value: 5 }] }",
            "http.headers[0].value: invalid type: integer `5`, expected a string",
        ),
        ("grpc: {}", "Only http and graphql requests are supported"),
        ("http: [", "one.yml"),
    ];
    for (request, reason) in failing {
        let (code, text) = run_request(&server, request);
        assert!(
            code == 1 && text.contains(reason) && text.contains("1 request: 1 with an error"),
            "{request}: {code} {text}"
        );
    }

    let folder = Folder::new(&[
        MAIN,
        ("one.yml", "http: { method: GET, url: '{{key.a}}' }"),
        (
            "environments/dev.yml",
            "variables: [{ name: key.a, secret: true }]",
        ),
    ]);
    let empty = Folder::new(&[MAIN]);
    let workspace = Folder::new(&[
        (
            "workspace.yml",
            "opencollection: 1.0.0\ninfo: { name: W, type: workspace }\ncollections: [{ path: shop }]",
        ),
        ("shop/opencollection.yml", MAIN.1),
    ]);
    let commands: [(&[&str], &str); 6] = [
        (&[folder.path(), "-e", "dev"], "PINGPONG_SECRET_key_a"),
        (
            &[folder.path(), "-e", "nobody"],
            "No environment named nobody",
        ),
        (
            &[folder.path(), "nobody.suite.yaml"],
            "No suite at nobody.suite.yaml",
        ),
        (&[empty.path()], "nothing to run"),
        (&["not-a-folder"], "not-a-folder"),
        (&[workspace.path()], "This folder is a workspace"),
    ];
    for (arguments, reason) in commands {
        let (code, text) = outcome(&[&["run"], arguments].concat());
        assert!(
            code == 1 && text.contains(reason),
            "{arguments:?}: {code} {text}"
        );
    }
}
