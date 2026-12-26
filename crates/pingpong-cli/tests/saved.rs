//! What stays between two commands: cookies, history and settings, in a temporary home folder

mod server;

use std::fs;

use serde_json::{Value, json};
use server::{Folder, Server, outcome_at, pingpong_at};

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

fn saved(home: &Folder, name: &str) -> Value {
    let text = fs::read_to_string(home.0.join(format!(".config/pingpong/{name}.json"))).unwrap();
    serde_json::from_str(&text).unwrap()
}

#[test]
fn cookies_are_kept_for_the_next_command() {
    let (server, home) = (Server::start(), Folder::new(&[]));
    let login = format!("{}/login", server.url);
    let sent = |more: &[&str]| {
        run(&home, &[&["send", "GET", &server.url], more].concat());
        server.received().pop().unwrap()
    };
    run(&home, &["send", "GET", &login, "--no-cookies"]);
    assert!(run(&home, &["cookies"]).contains("no cookies"));
    run(&home, &["send", "GET", &login, "--no-save"]);
    assert_eq!(run(&home, &["cookies"]), "127.0.0.1\n  visit=1 path /\n");
    assert_eq!(
        saved(&home, "cookies"),
        json!({ "cookies": { "127.0.0.1": [{ "name": "visit", "value": "1", "path": "/" }] } })
    );

    assert!(sent(&[]).contains("cookie: visit=1"));
    assert!(sent(&["-c", "2"]).contains("cookie: visit=1"));
    assert!(!sent(&["--no-cookies"]).contains("cookie"));
    let own = sent(&["-H", "Cookie: mine=2"]);
    assert!(
        own.contains("cookie: mine=2") && !own.contains("visit"),
        "{own}"
    );

    let file = home.0.join("cookies.json").display().to_string();
    run(&home, &["cookies:export", &file]);
    assert!(run(&home, &["cookies:clear", "nobody.test"]).contains("no cookies for"));
    run(&home, &["cookies:clear", "127.0.0.1"]);
    assert!(!sent(&[]).contains("cookie"));
    run(&home, &["cookies:import", &file]);
    assert!(sent(&[]).contains("cookie: visit=1"));
    let (code, text) = outcome_at(&home, &["cookies:clear", "--all"], "");
    assert!(code == 1 && text.contains("nothing was deleted"), "{text}");
    assert_eq!(outcome_at(&home, &["cookies:clear"], "n\n").0, 0);
    assert!(run(&home, &["cookies"]).contains("visit"));
    assert_eq!(outcome_at(&home, &["cookies:clear"], "y\n").0, 0);
    assert!(run(&home, &["cookies"]).contains("no cookies"));
}

#[test]
fn the_history_has_every_request_that_got_an_answer() {
    let (server, home) = (Server::start(), Folder::new(&[("a.txt", "private")]));
    assert!(run(&home, &["history"]).contains("no history"));
    run(
        &home,
        &[
            "send",
            "POST",
            &format!("{}/login", server.url),
            "-H",
            "X-A: 1",
            "-d",
            "{\"q\":1}",
        ],
    );
    let file = format!("a=@{}", home.0.join("a.txt").display());
    run(&home, &["send", "POST", &server.url, "-f", &file]);
    run(&home, &["send", "GET", &server.url, "--no-save"]);
    // A failed check doesn't make it another request
    assert_eq!(
        outcome_at(
            &home,
            &[
                "send",
                "GET",
                &format!("{}/missing", server.url),
                "-a",
                "status == 200"
            ],
            ""
        )
        .0,
        1
    );
    assert_eq!(
        outcome_at(&home, &["send", "GET", "http://127.0.0.1:9"], "").0,
        1
    );

    let items = saved(&home, "history")["items"].clone();
    assert_eq!(items.as_array().unwrap().len(), 3);
    assert_eq!(items[0]["response"]["status"], 404);
    assert_eq!(items[1]["request"]["body"], json!(file));
    assert!(!items.to_string().contains("private"));
    let first = &items[2];
    assert_eq!(
        first["request"],
        json!({ "method": "POST", "url": format!("{}/login", server.url), "headers": { "content-type": "application/json", "x-a": "1" }, "body": "{\"q\":1}" })
    );
    assert_eq!(first["response"]["headers"]["set-cookie"], "visit=1");
    assert_eq!(
        first["response"]["body"],
        "{\"token\":\"t-1\",\"user\":{\"id\":7}}"
    );
    assert!(first["timestamp"].as_str().unwrap().ends_with('Z'));

    let shown = run(&home, &["history"]);
    let lines: Vec<&str> = shown.lines().collect();
    assert!(
        lines.len() == 3 && lines[0].contains("GET     404") && lines[2].contains("/login"),
        "{shown}"
    );

    let file = home.0.join("history.json").display().to_string();
    run(&home, &["h", "--export", &file]);
    assert_eq!(
        serde_json::from_str::<Value>(&fs::read_to_string(&file).unwrap()).unwrap(),
        items
    );
    assert_eq!(outcome_at(&home, &["history", "--clear"], "y\n").0, 0);
    assert!(run(&home, &["history"]).contains("no history"));
    run(&home, &["history", "--import", &file]);
    assert_eq!(saved(&home, "history")["items"], items);
    for wrong in ["[1]", "{}", "no json"] {
        fs::write(&file, wrong).unwrap();
        assert_eq!(
            outcome_at(&home, &["history", "--import", &file], "").0,
            1,
            "{wrong}"
        );
    }
    assert_eq!(saved(&home, "history")["items"], items);
}

#[test]
fn settings_change_what_send_does() {
    let (server, home) = (Server::start(), Folder::new(&[]));
    assert_eq!(
        run(&home, &["config"]),
        "defaultTimeout=30000\nmaxHistoryItems=100\ntheme=dark\nautoSaveHistory=true\n"
    );
    let slow = format!("{}/slow", server.url);
    run(&home, &["config", "--set", "defaultTimeout=200"]);
    assert_eq!(run(&home, &["config", "--get", "defaultTimeout"]), "200\n");
    let (code, text) = outcome_at(&home, &["send", "GET", &slow], "");
    assert!(
        code == 1 && text.contains("No answer within 200 ms"),
        "{text}"
    );
    run(&home, &["send", "GET", &server.url, "-t", "20000"]);

    run(&home, &["config", "--set", "maxHistoryItems=2"]);
    for path in ["/1", "/2", "/3"] {
        run(&home, &["send", "GET", &format!("{}{path}", server.url)]);
    }
    let shown = run(&home, &["history"]);
    assert!(
        shown.lines().count() == 2 && shown.contains("/3") && shown.contains("/2"),
        "{shown}"
    );
    run(&home, &["config", "--set", "autoSaveHistory=false"]);
    run(&home, &["send", "GET", &format!("{}/4", server.url)]);
    assert!(!run(&home, &["history"]).contains("/4"));

    for wrong in [
        "defaultTimeout=soon",
        "maxHistoryItems=-1",
        "autoSaveHistory=maybe",
        "nobody=1",
        "defaultTimeout",
    ] {
        assert_eq!(
            outcome_at(&home, &["config", "--set", wrong], "").0,
            1,
            "{wrong}"
        );
    }
    let (code, text) = outcome_at(&home, &["config", "--get", "nobody"], "");
    assert!(
        code == 1 && text.contains("defaultTimeout, maxHistoryItems"),
        "{text}"
    );
    assert_eq!(run(&home, &["config", "--get", "defaultTimeout"]), "200\n");
}

#[test]
fn what_can_not_be_saved_is_only_a_note() {
    let server = Server::start();
    let login = format!("{}/login", server.url);
    // A file is where the folder should be
    let home = Folder::new(&[(".config", "")]);
    let (code, text) = outcome_at(&home, &["send", "GET", &login], "");
    assert!(
        code == 0 && text.contains("t-1") && text.contains("Note: Can't save"),
        "{text}"
    );
    // But a value that was asked for has to be kept
    assert_eq!(outcome_at(&home, &["env:create", "dev"], "").0, 1);

    let home = Folder::new(&[(".config/pingpong/history.json", "{")]);
    let (code, text) = outcome_at(&home, &["send", "GET", &login], "");
    assert!(
        code == 0 && text.contains("history.json can't be read"),
        "{text}"
    );
    assert_eq!(
        fs::read_to_string(home.0.join(".config/pingpong/history.json")).unwrap(),
        "{"
    );
    // Without its cookies it would be another request
    let home = Folder::new(&[(".config/pingpong/cookies.json", "{")]);
    assert_eq!(outcome_at(&home, &["send", "GET", &login], "").0, 1);
    assert_eq!(
        outcome_at(&home, &["send", "GET", &login, "--no-cookies"], "").0,
        0
    );
}

#[cfg(unix)]
#[test]
fn only_the_person_can_read_what_is_saved() {
    use std::os::unix::fs::PermissionsExt;
    let (server, home) = (Server::start(), Folder::new(&[]));
    let modes = |expected: usize| {
        let files: Vec<_> = fs::read_dir(home.0.join(".config/pingpong"))
            .unwrap()
            .map(|file| file.unwrap().path())
            .collect();
        assert_eq!(files.len(), expected, "{files:?}");
        for file in files {
            assert_eq!(
                fs::metadata(&file).unwrap().permissions().mode() & 0o777,
                0o600,
                "{file:?}"
            );
            // As the Node CLI saved them up to version 2.0.0
            fs::set_permissions(&file, PermissionsExt::from_mode(0o666)).unwrap();
        }
    };
    run(&home, &["env:create", "dev"]);
    run(&home, &["config", "--set", "defaultTimeout=5000"]);
    run(&home, &["send", "GET", &format!("{}/login", server.url)]);
    modes(4);
    run(&home, &["send", "GET", &server.url, "--no-save"]);
    run(&home, &["history"]);
    modes(4);
}
