//! Runs load tests and the interactive request against a local server

mod server;

use std::fs;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use server::{Folder, Server, outcome_at, pingpong_at};

fn run(home: &Folder, command: &[&str]) -> String {
    let output = pingpong_at(home, command, "");
    assert!(
        output.status.success(),
        "{command:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

/// How many requests arrived for this path
fn count(received: &[String], path: &str) -> usize {
    received
        .iter()
        .filter(|request| request.split(' ').nth(1) == Some(path))
        .count()
}

#[test]
fn a_load_test_sends_exactly_what_it_is_told() {
    let (server, home) = (Server::start(), Folder::new(&[]));
    run(&home, &["env:create", "dev"]);
    run(&home, &["env:set", "dev", "who", "ann"]);
    run(&home, &["env:use", "dev"]);
    let file = home.0.join("results.json").display().to_string();
    let url = format!("{}/{{{{who}}}}", server.url);
    let text = run(
        &home,
        &[
            "load",
            &url,
            "-m",
            "post",
            "-H",
            "X-A: 1",
            "-d",
            "{\"a\":1}",
            "-n",
            "30",
            "-c",
            "4",
            "-o",
            &file,
        ],
    );
    for line in [
        "30 requests in ",
        "None failed",
        "Fastest ",
        "95% within ",
        "200: 30",
    ] {
        assert!(text.contains(line), "{line} is not in {text}");
    }
    let received = server.received();
    assert_eq!((received.len(), count(&received, "/ann")), (30, 30));
    assert!(received.iter().all(|request| request.starts_with("POST ")
        && request.contains("x-a: 1")
        && request.ends_with("{\"a\":1}")));

    let results: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    let metrics = &results["metrics"];
    assert_eq!(
        metrics["requests"],
        json!({ "total": 30, "failed": 0, "errors": {} })
    );
    assert_eq!(metrics["statusCodes"], json!({ "200": 30 }));
    let time = |name: &str| metrics["latency"][name].as_f64().unwrap();
    assert!(
        0.0 < time("min")
            && time("min") <= time("median")
            && time("median") <= time("p95")
            && time("p95") <= time("max"),
        "{metrics}"
    );
    // A load test is no history, and nobody's cookies
    assert!(
        !home.0.join(".config/pingpong/history.json").exists()
            && !home.0.join(".config/pingpong/cookies.json").exists()
    );
}

#[test]
fn time_and_rate_limit_a_load_test() {
    let (server, home) = (Server::start(), Folder::new(&[]));
    let start = Instant::now();
    assert_eq!(
        run(
            &home,
            &[
                "load",
                &server.url,
                "-t",
                "1",
                "--rate",
                "20",
                "-c",
                "3",
                "--quiet"
            ]
        ),
        ""
    );
    let sent = server.received().len();
    assert!((5..=20).contains(&sent), "{sent} requests in a second");
    // The users that would start later aren't needed anymore
    run(
        &home,
        &["load", &server.url, "-n", "3", "-c", "5", "--ramp-up", "60"],
    );
    assert_eq!(server.received().len(), 3);
    assert!(start.elapsed() < Duration::from_secs(20));
}

#[test]
fn failures_are_counted_and_never_exit_with_0() {
    let (server, home) = (Server::start(), Folder::new(&[]));
    let to = |path: &str| format!("{}{path}", server.url);
    let failing: [(&[&str], &str); 7] = [
        (&[&to("/missing"), "-n", "4", "-c", "2"], "4x 404 Not Found"),
        (
            &["http://127.0.0.1:9", "-n", "2", "-c", "2"],
            "2x No answer",
        ),
        (
            &[&to("/slow"), "-n", "1", "--timeout", "200"],
            "1x No answer within 200 ms",
        ),
        (&[&to("/{{nobody}}")], "Unknown variable nobody"),
        (&[&to("/"), "-n", "0"], "Nothing was sent"),
        (&[&to("/"), "--rate", "0"], "more than 0"),
        (&["nowhere"], "must start with http"),
    ];
    for (arguments, reason) in failing {
        let (code, text) = outcome_at(&home, &[&["load"], arguments].concat(), "");
        assert!(
            code == 1 && text.contains(reason),
            "{arguments:?}: {code} {text}"
        );
    }
    assert_eq!(
        outcome_at(&home, &["load", &server.url, "-c", "0"], "").0,
        2
    );
    assert_eq!(
        outcome_at(&home, &["load", &to("/missing"), "-n", "1", "-q"], ""),
        (1, String::new())
    );
}

#[test]
fn a_collection_can_be_run_as_a_load_test() {
    let (server, home) = (Server::start(), Folder::new(&[]));
    run(&home, &["collection:create", "c", "-u", &server.url]);
    run(
        &home,
        &[
            "collection:add",
            "c",
            "login",
            "-m",
            "POST",
            "-u",
            "/login",
            "-e",
            "token=$.token",
        ],
    );
    run(
        &home,
        &[
            "collection:add",
            "c",
            "me",
            "-m",
            "GET",
            "-u",
            "/{{token}}",
            "-a",
            "body.name == Ada",
        ],
    );
    let text = run(
        &home,
        &["collection:run", "c", "--load", "-n", "6", "-c", "2"],
    );
    assert!(
        text.contains("12 requests in ") && text.contains("None failed"),
        "{text}"
    );
    let received = server.received();
    assert_eq!(
        (count(&received, "/login"), count(&received, "/t-1")),
        (6, 6)
    );
    // Each turn is somebody new, who gets the cookie at the login
    for request in &received {
        assert_eq!(
            request.contains("cookie: visit=1"),
            request.starts_with("GET /t-1"),
            "{request}"
        );
    }
    run(
        &home,
        &[
            "collection:run",
            "c",
            "login",
            "--load",
            "-n",
            "3",
            "-c",
            "1",
        ],
    );
    assert_eq!(server.received().len(), 3);

    // A turn ends at the first failure, and the other turns go on
    run(
        &home,
        &[
            "collection:add",
            "c",
            "me",
            "-m",
            "GET",
            "-u",
            "/{{token}}",
            "-a",
            "body.name == Bob",
        ],
    );
    run(
        &home,
        &["collection:add", "c", "last", "-m", "GET", "-u", "/last"],
    );
    let (code, text) = outcome_at(&home, &["collection:run", "c", "--load", "-n", "4"], "");
    assert!(
        code == 1
            && text.contains("4 failed (50.0%)")
            && text.contains("4x me: the check \"body.name == Bob\" failed"),
        "{text}"
    );
    assert_eq!(count(&server.received(), "/last"), 0);
    for (url, extract, reason) in [
        ("/missing", "a=$.error", "2x login: 404 Not Found"),
        ("/{{nobody}}", "a=$.b", "2x login: Unknown variable nobody"),
        ("/login", "a=$.b", "2x login: there is no $.b in the answer"),
    ] {
        run(
            &home,
            &[
                "collection:add",
                "c",
                "login",
                "-m",
                "GET",
                "-u",
                url,
                "-e",
                extract,
            ],
        );
        let (code, text) = outcome_at(&home, &["collection:run", "c", "--load", "-n", "2"], "");
        assert!(
            code == 1 && text.contains(reason),
            "{reason} is not in {text}"
        );
    }
    assert_eq!(
        outcome_at(&home, &["collection:run", "c", "-n", "2"], "").0,
        2,
        "-n is only for a load test"
    );
}

#[test]
fn a_request_can_be_asked_for_step_by_step() {
    let (server, home) = (Server::start(), Folder::new(&[]));
    // Wrong answers are asked for again
    let typed = format!(
        "p st\npost\n\n{}/login\nno colon\nX-A: 1\nX-B: 2\n\n@not-there\n{{\"a\":1}}\n",
        server.url
    );
    let (code, text) = outcome_at(&home, &["request"], &typed);
    assert_eq!(code, 0, "{text}");
    for line in [
        "Invalid method: p st",
        "A request needs a url",
        "Write a header as",
        "not-there",
        "200 OK",
        "t-1",
    ] {
        assert!(text.contains(line), "{line} is not in {text}");
    }
    let request = server.received().remove(0);
    assert!(
        request.starts_with("POST /login")
            && request.contains("x-a: 1")
            && request.contains("x-b: 2")
            && request.ends_with("{\"a\":1}"),
        "{request}"
    );
    assert!(run(&home, &["history"]).contains("/login"));

    // GET has no body, so it isn't asked for
    assert_eq!(
        outcome_at(&home, &["i"], &format!("\n{}\n\n", server.url)).0,
        0
    );
    let request = server.received().remove(0);
    assert!(
        request.starts_with("GET / ") && request.contains("cookie: visit=1"),
        "{request}"
    );
    let (code, text) = outcome_at(&home, &["request"], "GET\n");
    assert!(code == 1 && text.contains("nothing was sent"), "{text}");
}
