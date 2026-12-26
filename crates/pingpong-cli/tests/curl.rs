//! Runs curl commands with `pingpong` in front, against a local server

mod server;

use std::fs;

use server::{Folder, Server, outcome_at, pingpong_at};

/// Runs a command that has to work, and gives the request that arrived
fn sent(server: &Server, home: &Folder, command: &[&str]) -> String {
    let (code, text) = outcome_at(home, &[&["curl"], command].concat(), "typed");
    assert_eq!(code, 0, "{command:?}: {text}");
    server.received().pop().unwrap()
}

#[test]
fn a_command_is_sent_as_curl_sends_it() {
    let server = Server::start();
    let home = Folder::new(&[("body.json", "{\"a\":\n1}\n"), ("notes.txt", "hello")]);
    fs::write(home.0.join("a.png"), [0, 255, 10]).unwrap();
    let file = |name: &str| home.0.join(name).display().to_string();
    let (json, notes, png) = (file("body.json"), file("notes.txt"), file("a.png"));
    let url = server.url.as_str();
    let bare = url.strip_prefix("http://").unwrap();
    let form = "content-type: application/x-www-form-urlencoded";
    let cases: Vec<(Vec<String>, Vec<&str>)> = [
        (vec![url], vec!["GET / HTTP"]),
        (vec!["curl", bare], vec!["GET / HTTP"]),
        (vec!["-X", "DELETE", url], vec!["DELETE / HTTP"]),
        (
            vec!["-XPUT", url, "-da=1", "-d", "b=2"],
            vec!["PUT / ", form, "\r\n\r\na=1&b=2"],
        ),
        (
            vec![
                url,
                "-H",
                "Content-Type: application/json",
                "-H",
                "X-A:1",
                "-H",
                "X-Empty;",
                "-d",
                "{\"a\":1}",
            ],
            vec![
                "POST / ",
                "content-type: application/json",
                "x-a: 1",
                "x-empty: \r\n",
                "\r\n\r\n{\"a\":1}",
            ],
        ),
        (
            vec![url, "-d", &format!("@{json}")],
            vec!["\r\n\r\n{\"a\":1}"],
        ),
        (
            vec![url, "--data-binary", &format!("@{json}")],
            vec!["\r\n\r\n{\"a\":\n1}\n"],
        ),
        (
            vec![url, "--data-binary", &format!("@{png}")],
            vec!["\r\n\r\n\0\u{ff}\n"],
        ),
        (vec![url, "--data-raw", "@x"], vec!["\r\n\r\n@x"]),
        (vec![url, "-d", "@-"], vec!["\r\n\r\ntyped"]),
        (
            vec![
                url,
                "--data-urlencode",
                "q=a b&c",
                "--data-urlencode",
                &format!("f@{notes}"),
            ],
            vec!["\r\n\r\nq=a+b%26c&f=hello"],
        ),
        (
            vec!["-G", &format!("{url}/x?z=0#part"), "-d", "a=1"],
            vec!["GET /x?z=0&a=1 HTTP"],
        ),
        (
            vec!["--json", "{\"a\":1}", url],
            vec![
                "POST / ",
                "content-type: application/json",
                "accept: application/json",
            ],
        ),
        (
            vec!["-u", "sk_test:", url],
            vec!["authorization: Basic c2tfdGVzdDo="],
        ),
        (
            vec!["--oauth2-bearer", "t", url],
            vec!["authorization: Bearer t"],
        ),
        (
            vec!["-A", "mine", "-e", "http://r.test/", "-b", "a=1; b=2", url],
            vec![
                "user-agent: mine",
                "referer: http://r.test/",
                "cookie: a=1; b=2",
            ],
        ),
        (
            vec![
                url,
                "-F",
                "name=Ann",
                "-F",
                &format!("photo=@{png};type=image/x;filename=b.png"),
                "-F",
                "j={};type=application/json",
            ],
            vec![
                "POST / ",
                "name=\"name\"\r\n\r\nAnn\r\n",
                "name=\"photo\"; filename=\"b.png\"\r\nContent-Type: image/x\r\n\r\n\0\u{ff}\n\r\n",
                "name=\"j\"\r\nContent-Type: application/json\r\n\r\n{}\r\n",
            ],
        ),
        (vec!["-T", &png, url], vec!["PUT / ", "\r\n\r\n\0\u{ff}\n"]),
        // What a browser copies as curl
        (
            vec![
                url,
                "-H",
                "accept-encoding: gzip, deflate, br, zstd",
                "-H",
                "Content-Length: 99",
                "-b",
                "s=1",
                "--data-raw",
                "{\"q\":\"{{name}} $x\"}",
                "--compressed",
                "--insecure",
            ],
            vec![
                "accept-encoding: gzip\r\n",
                "content-length: 19",
                "\r\n\r\n{\"q\":\"{{name}} $x\"}",
            ],
        ),
        (
            vec!["-g", &format!("{url}/{{id}}")],
            vec!["GET /%7Bid%7D HTTP"],
        ),
    ]
    .into_iter()
    .map(|(command, parts)| (command.into_iter().map(String::from).collect(), parts))
    .collect();
    for (command, parts) in cases {
        let command: Vec<&str> = command.iter().map(String::as_str).collect();
        let request = sent(&server, &home, &command);
        for part in parts {
            assert!(
                request.contains(part),
                "{command:?}: {part:?} is not in {request}"
            );
        }
    }
    let removed = sent(&server, &home, &[url, "-d", "a", "-H", "Content-Type:"]);
    assert!(!removed.contains("content-type"), "{removed}");
}

#[test]
fn the_output_is_the_one_of_curl() {
    let (server, home) = (Server::start(), Folder::new(&[]));
    let to = |path: &str| format!("{}{path}", server.url);
    let run = |command: &[&str]| {
        let output = pingpong_at(&home, &[&["curl"], command].concat(), "");
        (
            output.status.code().unwrap(),
            String::from_utf8(output.stdout).unwrap(),
            String::from_utf8(output.stderr).unwrap(),
        )
    };
    let (code, out, about) = run(&[&to("/login")]);
    assert!(
        code == 0 && out == r#"{"token":"t-1","user":{"id":7}}"# && about.starts_with("200 OK"),
        "{out} {about}"
    );
    assert_eq!(run(&["-sS", &to("/login")]).2, "");
    let (_, out, _) = run(&["-i", &to("/missing")]);
    assert!(
        out.starts_with("HTTP/1.1 404 Not Found\r\n")
            && out.ends_with("\r\n\r\n{\"error\":\"not found\"}"),
        "{out}"
    );
    let (code, out, _) = run(&["-I", &to("/")]);
    assert!(
        code == 0 && out.starts_with("HTTP/1.1 200 OK\r\n") && out.ends_with("\r\n\r\n"),
        "{out}"
    );
    assert!(server.received().pop().unwrap().starts_with("HEAD / "));

    // Without -L a redirect is the answer
    run(&[&to("/found")]);
    assert_eq!(server.received().len(), 1);
    run(&["-L", &to("/found")]);
    assert_eq!(server.received().len(), 2);

    assert_eq!(run(&["-f", &to("/missing")]).0, 1);
    assert_eq!(run(&["-f", &to("/missing")]).1, "");
    assert!(
        run(&["--fail-with-body", &to("/missing")])
            .1
            .contains("not found")
    );
    let file = home.0.join("saved.json").display().to_string();
    let (code, out, about) = run(&["-o", &file, &to("/login")]);
    assert!(
        code == 0 && out.is_empty() && about.contains("Wrote 31 bytes"),
        "{about}"
    );
    assert!(fs::read_to_string(&file).unwrap().contains("t-1"));
    // The headers go to the same place
    assert_eq!(run(&["-sI", "-o", &file, &to("/")]).1, "");
    let head = fs::read_to_string(&file).unwrap();
    assert!(
        head.starts_with("HTTP/1.1 200 OK\r\n") && head.ends_with("\r\n\r\n"),
        "{head}"
    );
    run(&["-si", "-o", &file, &to("/login")]);
    let all = fs::read_to_string(&file).unwrap();
    assert!(
        all.starts_with("HTTP/1.1 200 OK\r\n") && all.contains("t-1"),
        "{all}"
    );
    fs::remove_file(&file).unwrap();
    assert_eq!(run(&["-sf", "-o", &file, &to("/missing")]).0, 1);
    assert!(!home.0.join("saved.json").exists());
}

#[test]
fn it_uses_no_cookies_or_variables_of_this_computer_but_the_history() {
    let (server, home) = (Server::start(), Folder::new(&[]));
    outcome_at(
        &home,
        &["send", "GET", &format!("{}/login", server.url)],
        "",
    );
    assert!(!sent(&server, &home, &[&server.url, "-H", "X-A: b"]).contains("cookie"));
    let (_, history) = outcome_at(&home, &["history"], "");
    assert_eq!(history.lines().count(), 2, "{history}");
}

#[test]
fn what_can_not_be_done_is_said_and_nothing_is_sent() {
    let (server, home) = (Server::start(), Folder::new(&[]));
    let url = server.url.as_str();
    let (list, range, id) = (
        format!("{url}/{{a,b}}"),
        format!("{url}/[1-3]"),
        format!("{url}/users/{{id}}"),
    );
    let failing: [(&[&str], &str); 15] = [
        (
            &[url, "--digest"],
            "The curl option --digest isn't supported, so nothing was sent",
        ),
        (&[url, "-sZ"], "option -Z isn't"),
        (&[url, "-w", "%{http_code}"], "option -w isn't"),
        (&[url, url], "Only one url"),
        (&[&list], "Replace {a,b}"),
        (&[&range], "Replace [1-3]"),
        (&[&id], "Replace {id} in the url with a real value"),
        (&["-X", "POST"], "has no url"),
        (&[url, "-d"], "-d needs a value"),
        (&[url, "-H", "nonsense"], "Name: value"),
        (&[url, "-u", "ann"], "Write the password too"),
        (&[url, "-b", "cookies.txt"], "`pingpong send` keeps cookies"),
        (&[url, "-d", "@not-there"], "not-there"),
        (&[url, "-d", "a", "-F", "b=c"], "both data and a form"),
        (&[url, "-m", "soon"], "number of seconds"),
    ];
    for (command, reason) in failing {
        let (code, text) = outcome_at(&home, &[&["curl"], command].concat(), "");
        assert!(
            code == 1 && text.contains(reason),
            "{command:?}: {code} {text}"
        );
    }
    assert!(server.received().is_empty());
    assert_eq!(outcome_at(&home, &["curl", "http://127.0.0.1:9"], "").0, 1);
    assert_eq!(
        outcome_at(&home, &["curl", "-m", "0.2", &format!("{url}/slow")], "").0,
        1
    );
    assert_eq!(outcome_at(&home, &["curl"], "").0, 2);
}
