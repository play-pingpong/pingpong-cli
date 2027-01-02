//! What `pingpong run` can do besides running a whole project: JUnit, data files, OAuth 2.0 and parts of it

mod server;

use std::fs;

use serde_json::{Value, json};
use server::{Folder, Server, outcome, pingpong};

const MAIN: (&str, &str) = (
    "opencollection.yml",
    "opencollection: 1.0.0\ninfo: { name: Shop }\n",
);

fn get(url: &str) -> String {
    format!("http: {{ method: GET, url: '{url}' }}")
}

fn suite(name: &str, requests: &[&str]) -> String {
    let steps: Vec<Value> = requests
        .iter()
        .map(|path| json!({ "request": path }))
        .collect();
    json!({ "pingpong": "1.0", "info": { "name": name }, "steps": steps }).to_string()
}

fn paths(server: &Server) -> Vec<String> {
    server
        .received()
        .iter()
        .map(|request| request.split(' ').nth(1).unwrap().into())
        .collect()
}

#[test]
fn a_broken_request_is_never_silent() {
    let server = Server::start();
    let good = get(&server.url);
    let typo = format!("{good}\nruntime: {{ asserts: [] }}");
    let files = [
        MAIN,
        ("good.yml", good.as_str()),
        ("typo.yml", &typo),
        ("wrong.yaml", &good),
        ("openapi.yaml", "openapi: 3.1.0"),
        ("broken.yaml", "a: ["),
    ];

    let (code, text) = outcome(&["run", Folder::new(&files).path()]);
    assert_eq!(code, 1, "{text}");
    for part in [
        "Unknown field asserts in runtime",
        "requests end in .yml",
        "3 requests: 1 passed, 2 with an error",
    ] {
        assert!(text.contains(part), "{part} is not in {text}");
    }
    assert!(
        !text.contains("openapi") && !text.contains("broken"),
        "{text}"
    );

    // With suites, what no suite uses is only a note
    let smoke = suite("Smoke", &["good.yml"]);
    let with_suite = [&files[..], &[("suites/smoke.suite.yaml", smoke.as_str())]].concat();
    let folder = Folder::new(&with_suite);
    let (code, text) = outcome(&["run", folder.path()]);
    assert_eq!(code, 0, "{text}");
    for part in ["Note: typo.yml: Unknown field", "Note: wrong.yaml"] {
        assert!(text.contains(part), "{part} is not in {text}");
    }
}

#[cfg(unix)]
#[test]
fn what_can_not_be_read_does_not_stop_the_others() {
    use std::os::unix::fs::PermissionsExt;

    let server = Server::start();
    let folder = Folder::new(&[
        MAIN,
        ("good.yml", &get(&server.url)),
        ("locked/one.yml", ""),
    ]);
    fs::write(folder.0.join("latin.yml"), b"a: caf\xe9").unwrap();
    let allow = |mode| {
        let permissions = fs::Permissions::from_mode(mode);
        fs::set_permissions(folder.0.join("locked"), permissions).unwrap();
    };
    allow(0o000);
    let (code, text) = outcome(&["run", folder.path()]);
    allow(0o755);
    assert_eq!(code, 1, "{text}");
    for part in ["✗ latin.yml: ", "✗ locked: ", "1 request: 1 passed"] {
        assert!(text.contains(part), "{part} is not in {text}");
    }
    assert_eq!(server.received().len(), 1);
}

#[cfg(unix)]
#[test]
fn links_that_lead_out_of_the_project_are_not_followed() {
    use std::os::unix::fs::symlink;

    let server = Server::start();
    let good = get(&server.url);
    let outside = Folder::new(&[("secret.yml", &good), ("more/other.yml", &good)]);
    let smoke = suite("Smoke", &["good.yml"]);
    let project = || {
        Folder::new(&[
            MAIN,
            ("good.yml", &good),
            ("suites/smoke.suite.yaml", &smoke),
        ])
    };

    let inside = project();
    symlink(inside.0.join("good.yml"), inside.0.join("copy.yml")).unwrap();
    // Links to other files don't matter
    symlink("/dev/zero", inside.0.join("notes.txt")).unwrap();
    symlink(outside.0.join("secret.yml"), inside.0.join("api.yaml")).unwrap();
    let (code, text) = outcome(&["run", inside.path()]);
    assert_eq!(code, 0, "{text}");

    for (target, name) in [
        (outside.0.join("secret.yml"), "out.yml"),
        (outside.0.join("secret.yml"), "out.suite.yaml"),
        (outside.0.join("more"), "folder"),
        (inside.0.join("suites"), "again"),
        (outside.0.join("gone"), "gone.yml"),
        ("/dev/zero".into(), "device.yml"),
    ] {
        let folder = project();
        symlink(target, folder.0.join(name)).unwrap();
        server.received();
        let (code, text) = outcome(&["run", folder.path()]);
        assert!(
            code == 1 && text.contains(&format!("✗ {name}: A link")),
            "{name}: {text}"
        );
        assert_eq!(
            server.received().len(),
            1,
            "{name}: only the suite's request"
        );
    }
}

#[test]
fn what_is_printed_can_not_start_a_line_or_send_codes() {
    let name = "::error::a\n::warning::b\u{1b}[2J";
    let server = Server::start();
    let request = format!(
        "{}\nruntime: {{ assertions: [{{ expression: res.body.name, operator: eq, value: \"\\n::x::\" }}] }}",
        get(&server.url)
    );
    let smoke = suite(name, &["one.yml", "\\n::y::.yml"]);
    let folder = Folder::new(&[MAIN, ("one.yml", &request), ("s.suite.yaml", &smoke)]);
    let (code, text) = outcome(&["run", folder.path()]);
    assert_eq!(code, 1, "{text}");
    assert!(!text.contains('\u{1b}'), "{text:?}");
    assert!(
        !text.lines().any(|line| line.trim_start().starts_with("::")),
        "{text}"
    );
}

#[test]
fn a_junit_file_says_what_happened() {
    let server = Server::start();
    let wrong = format!(
        "{}\nruntime: {{ assertions: [{{ expression: res.body.name, operator: eq, value: Bob }}] }}",
        get(&server.url)
    );
    let folder = Folder::new(&[
        MAIN,
        ("wrong.yml", &wrong),
        ("error.yml", &get("{{<&>}}")),
        ("skipped.yml", &get(&server.url)),
        (
            "suites/a.suite.yaml",
            &suite("A <&\"\u{1}>", &["wrong.yml", "error.yml"]),
        ),
        ("suites/b.suite.yaml", "nonsense: 1"),
    ]);
    let report = folder.0.join("report.xml");
    let (code, text) = outcome(&["run", folder.path(), "--junit", report.to_str().unwrap()]);
    assert_eq!(code, 1, "{text}");
    assert!(
        text.contains("2 requests"),
        "The usual output stays: {text}"
    );
    let xml = fs::read_to_string(&report).unwrap();
    for part in [
        r#"<testsuites tests="3" failures="1" errors="1" skipped="1""#,
        r#"<testsuite name="A &lt;&amp;&quot;&gt;" tests="2" failures="1" errors="0" skipped="1""#,
        r#"<testcase name="wrong.yml" classname="A &lt;&amp;&quot;&gt;" time="0."#,
        r#"<failure message="res.body.name eq Bob">"#,
        "<skipped/>",
        r#"<testsuite name="suites/b.suite.yaml" tests="1" failures="0" errors="1""#,
    ] {
        assert!(xml.contains(part), "{part} is not in {xml}");
    }
    assert!(!xml.contains("Ada"), "Found values can be secret: {xml}");
    assert!(!xml.contains('\u{1}'), "{xml:?}");

    // Also when nothing could start
    let code = outcome(&["run", "not-a-folder", "--junit", report.to_str().unwrap()]).0;
    let xml = fs::read_to_string(&report).unwrap();
    assert!(code == 1 && xml.contains("<error message="), "{xml}");
}

#[test]
fn every_row_of_a_data_file_runs_on_its_own() {
    let server = Server::start();
    let url = format!("{}/{{{{who}}}}/{{{{n}}}}/{{{{token}}}}", server.url);
    let login = format!(
        "{}\nruntime: {{ variables: [{{ name: who, value: nobody }}, {{ name: token, value: none }}] }}",
        get(&url)
    );
    let csv = "\u{feff}who; n\n\"a;b\";1\n\n{{n}};\n";
    let rows = r#"[{ "who": "j", "n": 2.0 }, { "who": "k", "n": { "a": 1 } }]"#;
    let folder = Folder::new(&[
        MAIN,
        ("one.yml", &login),
        ("rows.csv", csv),
        ("rows.json", rows),
    ]);
    let data = |name: &str| folder.0.join(name).display().to_string();

    let (code, text) = outcome(&["run", folder.path(), "--data", &data("rows.csv")]);
    assert_eq!(code, 0, "{text}");
    for part in ["Shop, row 1\n", "Shop, row 2\n", "2 requests: 2 passed"] {
        assert!(text.contains(part), "{part} is not in {text}");
    }
    // Text stays text, also when it looks like a variable
    assert_eq!(paths(&server), ["/a;b/1/none", "/%7B%7Bn%7D%7D//none"]);

    let report = data("report.xml");
    let output = pingpong(&[
        "run",
        folder.path(),
        "--data",
        &data("rows.json"),
        "--json",
        "--junit",
        &report,
    ]);
    let lines = String::from_utf8(output.stdout).unwrap();
    let rounds: Vec<Value> = lines
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap()["round"].clone())
        .collect();
    assert_eq!(rounds, [json!(1), json!(2)]);
    assert!(
        fs::read_to_string(report)
            .unwrap()
            .contains(r#"<testsuite name="Shop, row 2""#)
    );
    assert_eq!(paths(&server), ["/j/2/none", "/k/%7B%22a%22:1%7D/none"]);

    for (text, reason) in [
        ("who\n", "It has no rows"),
        ("who\n1,2\n", "Row 1 has more values"),
        ("a b\n1\n", "can't be the name of a variable"),
        ("who\n\"1", "A quoted value has no end"),
        ("[1]", "list of objects"),
    ] {
        fs::write(data("bad.csv"), text).unwrap();
        let (code, said) = outcome(&["run", folder.path(), "--data", &data("bad.csv")]);
        assert!(code == 1 && said.contains(reason), "{text:?}: {said}");
    }
    assert!(server.received().is_empty());
}

#[test]
fn one_request_or_one_folder_can_be_run() {
    let server = Server::start();
    let to = |path: &str| get(&format!("{}{path}", server.url));
    let smoke = suite("Smoke", &["other.yml"]);
    let folder = Folder::new(&[
        (
            "workspace.yml",
            "opencollection: 1.0.0\ninfo: { name: W, type: workspace }\ncollections: [{ path: shop }]",
        ),
        ("shop/opencollection.yml", MAIN.1),
        ("shop/other.yml", &to("/other")),
        ("shop/users/a.yml", &to("/a")),
        ("shop/users/b.yml", &to("/missing")),
        ("shop/s.suite.yaml", &smoke),
    ]);
    let inner = folder.0.join("shop").display().to_string();
    let (code, text) = outcome(&["run", &inner, "users/a.yml"]);
    assert!(code == 0 && text.contains("1 request: 1 passed"), "{text}");
    assert_eq!(paths(&server), ["/a"]);
    // Without a suite, a request needs a 2xx
    for target in [[inner.as_str(), "users/"], [folder.path(), "shop/users"]] {
        let (code, text) = outcome(&["run", target[0], target[1]]);
        assert!(
            code == 1 && text.contains("2 requests: 1 passed, 1 failed"),
            "{text}"
        );
        assert_eq!(paths(&server), ["/a", "/missing"]);
    }
    for wrong in ["nobody", "nobody.yml", "use", "opencollection.yml"] {
        let (code, text) = outcome(&["run", &inner, wrong]);
        assert!(
            code == 1 && text.contains("There is no suite, request or folder at"),
            "{text}"
        );
    }
}

/// One request with OAuth 2.0 and what else its `auth` has
fn oauth(server: &Server, token_path: &str, more: &str) -> String {
    format!(
        "http: {{ method: GET, url: '{0}/a', auth: {{ type: oauth2, flow: client_credentials, accessTokenUrl: '{0}{token_path}', {more} }} }}",
        server.url
    )
}

const LOGIN: &str = "credentials: { clientId: 'my id', clientSecret: '{{password}}' }";

fn run_oauth(files: &[(&str, &str)]) -> (i32, String) {
    let environment = (
        "environments/dev.yml",
        "variables: [{ name: password, secret: true }]",
    );
    let folder = Folder::new(&[&[MAIN, environment], files].concat());
    outcome(&["run", folder.path(), "-e", "dev"])
}

#[test]
fn oauth_asks_for_a_token_once_and_sends_it() {
    let server = Server::start();
    let request = oauth(&server, "/token", &format!("{LOGIN}, scope: read write"));
    let (code, text) = run_oauth(&[("1.yml", &request), ("2.yml", &request)]);
    assert_eq!(code, 0, "{text}");
    let received = server.received();
    assert_eq!(received.len(), 3, "{received:?}");
    // base64 of my%20id:pw-1
    for part in [
        "POST /token",
        "authorization: Basic bXklMjBpZDpwdy0x",
        "content-type: application/x-www-form-urlencoded",
        "\r\n\r\ngrant_type=client_credentials&scope=read+write",
    ] {
        assert!(received[0].contains(part), "{part}: {}", received[0]);
    }
    assert!(!received[0].contains("client_id"), "{}", received[0]);
    for sent in &received[1..] {
        assert!(sent.contains("authorization: Bearer tok-9"), "{sent}");
    }

    // In the body, as a query parameter, and the other token
    let in_body = "credentials: { clientId: me, clientSecret: '{{password}}', placement: body }, tokenConfig: { source: id_token, placement: { query: access } }";
    let word = format!("{LOGIN}, tokenConfig: {{ placement: {{ header: Token }} }}");
    let (code, text) = run_oauth(&[
        ("1.yml", &oauth(&server, "/token", in_body)),
        ("2.yml", &oauth(&server, "/short-token", &word)),
        ("3.yml", &oauth(&server, "/short-token", &word)),
    ]);
    assert_eq!(code, 0, "{text}");
    let received = server.received();
    assert!(
        received[0].ends_with("grant_type=client_credentials&client_id=me&client_secret=pw-1")
            && !received[0].contains("authorization"),
        "{}",
        received[0]
    );
    assert!(
        received[1].starts_with("GET /a?access=id-9 "),
        "{}",
        received[1]
    );
    // A token that is about to end is asked for again
    assert_eq!(received.len(), 6, "{received:?}");
    assert!(
        received[3].contains("authorization: Token tok-9"),
        "{}",
        received[3]
    );
}

#[test]
fn oauth_errors_say_why_and_keep_the_secret() {
    let server = Server::start();
    let secret = "credentials: { clientId: me, clientSecret: 's3cret/x' }";
    for (request, reason, asked) in [
        (oauth(&server, "/denied", secret), "status 400", 1),
        (
            oauth(&server, "/denied", "credentials: { clientId: me }"),
            "invalid_client, No s3cret/x here",
            1,
        ),
        (
            oauth(&server, "/users", secret),
            "gave no token: status 200",
            1,
        ),
        (
            oauth(&server, "/token", secret).replace("client_credentials", "authorization_code"),
            "needs a browser",
            0,
        ),
        // Everything else is checked first
        (
            oauth(&server, "/token", secret).replace("/a'", "/a', body: { type: json, data: '{' }"),
            "not valid JSON",
            0,
        ),
        (
            oauth(&server, "/token", secret).replace("/a'", "/{{nobody}}'"),
            "Unknown variable",
            0,
        ),
    ] {
        let (code, text) = run_oauth(&[("1.yml", &request)]);
        assert!(code == 1 && text.contains(reason), "{reason}: {text}");
        if asked == 1 && reason.starts_with("status") {
            assert!(!text.contains("s3cret"), "{text}");
        }
        assert_eq!(server.received().len(), asked, "{reason}");
    }
}
