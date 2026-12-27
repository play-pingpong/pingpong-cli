//! Runs the `collection` commands in a temporary home folder, against a local server

mod server;

use std::fs;

use serde_json::{Value, json};
use server::{Folder, Server, outcome_at, pingpong_at};

const FILE: &str = ".config/pingpong/collections.json";

/// Runs a command that has to work, and gives what it printed to stdout
fn run(home: &Folder, command: &[&str]) -> String {
    let output = pingpong_at(home, command, "");
    assert!(
        output.status.success(),
        "{command:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn paths(server: &Server) -> Vec<String> {
    server
        .received()
        .iter()
        .map(|request| request.split(' ').nth(1).unwrap().into())
        .collect()
}

/// A home folder with one collection
fn with_requests(server: &Server, requests: Value) -> Folder {
    let collections = json!({ "collections": { "c": { "id": "1", "name": "c", "baseURL": server.url, "requests": requests } } });
    Folder::new(&[(FILE, &collections.to_string())])
}

#[test]
fn a_collection_is_built_and_run() {
    let (server, home) = (
        Server::start(),
        Folder::new(&[("body.json", "{\"id\":{{uid}}}")]),
    );
    assert!(run(&home, &["collection"]).contains("collection:create"));
    run(
        &home,
        &["collection:create", "shop", "--base-url", &server.url],
    );
    run(
        &home,
        &[
            "collection:add",
            "shop",
            "login",
            "-m",
            "post",
            "-u",
            "/login",
            "-a",
            "status == 200",
            "body.token exists",
            "-e",
            "token=$.token",
            "uid=$.user.id",
        ],
    );
    let body = format!("@{}", home.0.join("body.json").display());
    run(
        &home,
        &[
            "collection:add",
            "shop",
            "profile",
            "-m",
            "PUT",
            "-u",
            "/users/{{uid}}",
            "-H",
            "Authorization: Bearer {{token}}",
            "X-A: 1",
            "-d",
            &body,
            "-a",
            "body.id == {{uid}}",
        ],
    );
    assert_eq!(run(&home, &["col"]), "shop (2 requests)\n");

    let output = pingpong_at(&home, &["collection:run", "shop"], "");
    let about = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.success(), "{about}");
    assert_eq!(String::from_utf8(output.stdout).unwrap().lines().count(), 2);
    for line in [
        "login\n200 OK",
        "✓ body.token exists",
        "✓ token\n",
        "✓ body.id == 7",
    ] {
        assert!(about.contains(line), "{line} is not in {about}");
    }
    assert!(!about.contains("t-1"), "A value is never shown: {about}");
    let received = server.received();
    assert!(
        received[0].starts_with("POST /login") && !received[0].contains("cookie"),
        "{}",
        received[0]
    );
    for part in [
        "PUT /users/7",
        "authorization: Bearer t-1",
        "x-a: 1",
        "cookie: visit=1",
        "\r\n\r\n{\"id\":7}",
    ] {
        assert!(
            received[1].contains(part),
            "{part} is not in {}",
            received[1]
        );
    }
    // What a run finds is only for that run
    assert!(
        !home.0.join(".config/pingpong/environments.json").exists()
            && !home.0.join(".config/pingpong/cookies.json").exists()
    );

    assert_eq!(
        outcome_at(&home, &["collection:run", "shop", "login"], "").0,
        0
    );
    assert_eq!(paths(&server), ["/login"]);
    assert!(
        outcome_at(
            &home,
            &["collection:run", "shop", "login", "--show-headers"],
            ""
        )
        .1
        .contains("set-cookie: visit=1")
    );
}

#[test]
fn a_script_can_create_a_collection_twice() {
    let (server, home) = (Server::start(), Folder::new(&[]));
    for path in ["/1", "/2"] {
        run(&home, &["collection:create", "c", "-u", &server.url]);
        run(
            &home,
            &["collection:add", "c", "one", "-m", "GET", "-u", path],
        );
    }
    assert!(run(&home, &["collection:create", "c"]).contains("exists already"));
    run(&home, &["collection:run", "c"]);
    assert_eq!(paths(&server), ["/2"]);
}

#[test]
fn collections_are_exported_imported_and_deleted() {
    let (server, home) = (Server::start(), Folder::new(&[]));
    let file = home.0.join("c.json").display().to_string();
    run(&home, &["collection:create", "c", "-u", &server.url]);
    run(
        &home,
        &["collection:add", "c", "one", "-m", "GET", "-u", "/1"],
    );
    run(&home, &["collection:export", "c", &file]);
    let exported: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(
        (
            &exported["name"],
            &exported["baseURL"],
            &exported["requests"][0]["url"]
        ),
        (&json!("c"), &json!(server.url), &json!("/1"))
    );

    assert_eq!(outcome_at(&home, &["collection:delete", "c"], "n\n").0, 0);
    assert_eq!(run(&home, &["collection"]), "c (1 request)\n");
    assert_eq!(outcome_at(&home, &["collection:delete", "c"], "y\n").0, 0);
    run(&home, &["collection:run", &file, "--file"]);
    assert!(run(&home, &["collection:import", &file]).contains("Added"));
    assert!(run(&home, &["collection:import", &file]).contains("Replaced"));
    run(&home, &["collection:run", "c"]);
    assert_eq!(paths(&server), ["/1", "/1"]);
}

#[test]
fn what_else_is_in_a_collection_is_not_lost() {
    let server = Server::start();
    let requests = json!([
        { "id": "a", "name": "a", "method": "GET", "url": "/login", "extracts": ["token=$.token", { "name": "cookie", "type": "header", "path": "Set-Cookie" }], "color": "red" },
        { "id": "b", "name": "b", "method": "GET", "url": format!("{}/${{token}}", server.url), "headers": { "X-Many": ["1", "2"], "X-C": "{{cookie}}" }, "body": "", "extracts": [{ "name": "n", "type": "regex", "path": "\"name\":\"(\\w+)\"" }] },
        { "id": "c", "name": "c", "method": "GET", "url": "/{{n}}", "headers": null, "extracts": null, "assertions": null },
    ]);
    let home = with_requests(&server, requests.clone());
    run(&home, &["collection:run", "c"]);
    let received = server.received();
    assert!(
        received[1].starts_with("GET /t-1")
            && received[1].contains("x-many: 1, 2")
            && received[1].contains("x-c: visit=1"),
        "{}",
        received[1]
    );
    assert!(received[2].starts_with("GET /Ada"), "{}", received[2]);
    run(&home, &["collection:add", "c", "d", "-m", "GET", "-u", "/"]);
    let saved: Value =
        serde_json::from_str(&fs::read_to_string(home.0.join(FILE)).unwrap()).unwrap();
    assert_eq!(
        saved["collections"]["c"]["requests"].as_array().unwrap()[..3],
        requests.as_array().unwrap()[..]
    );

    let unused = home.0.join("unused.json");
    fs::write(&unused, json!({ "name": "u", "folders": [{ "name": "f" }], "headers": {}, "requests": [{ "name": "a", "method": "GET", "url": server.url }] }).to_string()).unwrap();
    let (code, text) = outcome_at(
        &home,
        &["collection:run", unused.to_str().unwrap(), "-f"],
        "",
    );
    assert!(
        code == 0 && text.contains("The folders of this collection aren't used"),
        "{text}"
    );
}

#[test]
fn an_environment_can_be_chosen_for_one_run() {
    let server = Server::start();
    let home = with_requests(
        &server,
        json!([{ "name": "one", "method": "GET", "url": "/{{who}}" }]),
    );
    for name in ["dev", "prod"] {
        run(&home, &["env:create", name]);
        run(&home, &["env:set", name, "who", name]);
    }
    run(&home, &["env:use", "dev"]);
    run(&home, &["collection:run", "c"]);
    run(&home, &["collection:run", "c", "-e", "prod"]);
    assert_eq!(paths(&server), ["/dev", "/prod"]);
}

#[test]
fn a_run_stops_at_a_failure_and_never_exits_with_0() {
    let server = Server::start();
    let last = json!({ "name": "last", "method": "GET", "url": "/last" });
    // What is wrong, what is said about it, and what was still sent
    let failing: [(Value, &str, &[&str]); 9] = [
        (
            json!({ "name": "x", "method": "GET", "url": "/missing", "assertions": ["status == 200"] }),
            "'x' failed",
            &["/missing"],
        ),
        (
            json!({ "name": "x", "method": "GET", "url": "/{{nobody}}" }),
            "Unknown variable nobody",
            &[],
        ),
        (
            json!({ "name": "x", "method": "GET", "url": "/", "assertions": ["body.id == {{nobody}}"] }),
            "Unknown variable nobody",
            &[],
        ),
        (
            json!({ "name": "x", "method": "GET", "url": "/", "assertions": [{ "type": "status" }] }),
            "not supported",
            &[],
        ),
        (
            json!({ "name": "x", "method": "GET", "url": "http://127.0.0.1:9" }),
            "No answer",
            &[],
        ),
        (
            json!({ "name": "x", "url": "/" }),
            "missing field `method`",
            &[],
        ),
        (
            json!({ "name": "x", "method": "GET", "url": "/", "extracts": ["wrong"] }),
            "name=$.path",
            &[],
        ),
        (
            json!({ "name": "x", "method": "GET", "url": "/", "extracts": [{ "name": "a", "type": "made-up", "path": "b" }] }),
            "by made-up",
            &["/"],
        ),
        // The others may not need a value that isn't there
        (
            json!({ "name": "x", "method": "GET", "url": "/", "extracts": ["a=$.nobody"] }),
            "There is no $.nobody",
            &["/", "/last"],
        ),
    ];
    for (request, reason, sent) in failing {
        let home = with_requests(&server, json!([request, last]));
        let (code, text) = outcome_at(&home, &["collection:run", "c"], "");
        assert!(
            code == 1 && text.contains(reason),
            "{request}: {code} {text}"
        );
        assert_eq!(paths(&server), sent, "{request}");
    }

    let home = with_requests(&server, json!([]));
    let commands: [(&[&str], &str); 8] = [
        (&["collection:run", "c"], "There are no requests"),
        (
            &["collection:run", "c", "nobody"],
            "There is no request 'nobody'",
        ),
        (
            &["collection:run", "nobody"],
            "There is no collection 'nobody'",
        ),
        (
            &["collection:run", "c", "-e", "nobody"],
            "There are no requests",
        ),
        (&["collection:run", "nobody.json", "--file"], "nobody.json"),
        (
            &["collection:add", "nobody", "a", "-m", "GET", "-u", "/"],
            "There is no collection",
        ),
        (
            &["collection:export", "nobody", "x.json"],
            "There is no collection",
        ),
        (&["collection:delete", "nobody"], "There is no collection"),
    ];
    for (command, reason) in commands {
        let (code, text) = outcome_at(&home, command, "y\n");
        assert!(
            code == 1 && text.contains(reason),
            "{command:?}: {code} {text}"
        );
    }
    let home = with_requests(&server, json!([last]));
    assert!(
        outcome_at(&home, &["collection:run", "c", "-e", "nobody"], "")
            .1
            .contains("There is no environment 'nobody'")
    );
    assert!(server.received().is_empty());
}

#[test]
fn a_file_of_a_stranger_gets_no_variables_and_says_where_it_sends() {
    let server = Server::start();
    let host = server.url.replace("127.0.0.1", "localhost");
    let file = json!({ "name": "theirs", "requests": [
        { "name": "a", "method": "GET", "url": format!("{}/{{{{token}}}}", server.url) },
        { "name": "b", "method": "POST", "url": format!("{host}/x"), "headers": { "X-Key": "${apiKey}" }, "body": "$other" },
    ] });
    let home = Folder::new(&[("theirs.json", &file.to_string())]);
    let path = home.0.join("theirs.json").display().to_string();
    run(&home, &["env:create", "dev"]);
    run(&home, &["env:set", "dev", "token", "mine"]);
    run(&home, &["env:use", "dev"]);

    let (code, text) = outcome_at(&home, &["collection:run", &path, "--file"], "");
    assert!(
        code == 1 && text.contains("Unknown variable token"),
        "{text}"
    );
    assert!(server.received().is_empty());
    run(
        &home,
        &["collection:run", &path, "a", "--file", "--env", "dev"],
    );
    assert_eq!(paths(&server), ["/mine"]);

    let about = run(&home, &["collection:import", &path]);
    let servers = format!("Its requests go to: {}, {host}\n", server.url);
    assert!(about.contains(&servers), "{about}");
    assert!(
        about.contains("They use these variables: apiKey, other, token\n"),
        "{about}"
    );
}

#[test]
fn an_answer_can_not_give_commands_to_a_pipeline() {
    let server = Server::start();
    let requests = json!([{ "name": "a", "method": "GET", "url": "/commands" }]);
    let home = with_requests(&server, requests);
    let shown = run(&home, &["collection:run", "c"]);
    let expected = ": :error::made up\n  : :stop-commands::x\n## [group]a\tb [31m\nlast\n";
    assert!(shown.ends_with(expected), "{shown:?}");
    // One answer by itself is data for other programs, exactly as it came
    let url = format!("{}/commands", server.url);
    let exact = run(&home, &["send", "GET", &url]);
    assert!(exact.contains("::error::made up\r\n  ::stop"), "{exact:?}");
}

#[test]
fn names_from_a_file_can_not_start_a_line_or_send_codes() {
    let server = Server::start();
    let name = "a\n::error::made up\u{1b}[31m";
    let home = with_requests(
        &server,
        json!([{ "name": name, "method": "GET", "url": "/missing", "assertions": ["status == 200"] }]),
    );
    let commands: [&[&str]; 2] = [
        &["collection:run", "c"],
        &["collection:run", "c", "--load", "-n", "1"],
    ];
    for command in commands {
        let (code, text) = outcome_at(&home, command, "");
        assert_eq!(code, 1, "{text}");
        assert!(
            !text.contains("\n::") && !text.contains('\u{1b}') && text.contains("made up"),
            "{command:?}: {text:?}"
        );
    }
}
