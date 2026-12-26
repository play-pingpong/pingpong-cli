//! Runs `pingpong` in a terminal, which the program `script` stands in for
#![cfg(any(target_os = "linux", target_os = "macos"))]

mod server;

use std::process::{Command, Stdio};

use server::{Folder, Server, pingpong};

fn in_terminal(arguments: &[&str]) -> String {
    let home = Folder::new(&[]);
    let program = env!("CARGO_BIN_EXE_pingpong");
    let mut script = Command::new("script");
    if cfg!(target_os = "macos") {
        script.args(["-q", "/dev/null", program]).args(arguments);
    } else {
        let command = [&[program], arguments].concat().join(" ");
        script.args(["-qec", &command, "/dev/null"]);
    }
    let output = script
        .env("HOME", home.path())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn a_terminal_shows_that_it_waits() {
    let server = Server::start();
    let slow = format!("{}/slow", server.url);
    let text = in_terminal(&["send", "GET", &slow]);
    let (waiting, answer) = text.split_once("200 OK").expect(&text);
    assert!(waiting.contains("⠋ Sending"), "{text:?}");
    assert!(waiting.contains(" Sending (2 s)"), "{text:?}");
    // The line is empty again before the answer comes
    assert!(waiting.ends_with(" \r\u{1b}[32m"), "{text:?}");
    assert!(!answer.contains("Sending"), "{text:?}");

    let request = format!("http: {{ method: GET, url: '{slow}' }}");
    let suite = "pingpong: '1.0'\ninfo: { name: Smoke }\nsteps: [{ request: a.yml }]";
    let project = Folder::new(&[
        ("opencollection.yml", "opencollection: 1.0.0"),
        ("a.yml", &request),
        ("suites/smoke.suite.yaml", suite),
    ]);
    let text = in_terminal(&["run", project.path()]);
    let waiting = "⠋ Request 1 of suites/smoke.suite.yaml";
    assert!(text.contains(waiting), "{text:?}");
}

#[test]
fn others_only_get_the_answer() {
    let server = Server::start();
    let slow = format!("{}/slow", server.url);
    let output = pingpong(&["send", "GET", &slow]);
    assert_eq!(output.stdout, b"{}");
    assert!(output.stderr.starts_with(b"200 OK "), "{output:?}");
    assert!(!in_terminal(&["curl", "-s", &slow]).contains("Sending"));
    // Too quick to be worth it
    assert!(!in_terminal(&["send", "GET", &server.url]).contains("Sending"));
}
