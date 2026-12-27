//! Runs `pingpong send` against a local server

mod server;

use server::{Server, outcome, pingpong};

#[test]
fn sends_what_it_is_told_and_prints_the_answer() {
    let server = Server::start();
    let output = pingpong(&[
        "send",
        "post",
        &format!("{}/users?a=x y", server.url),
        "-H",
        "X-Key: a:b",
        "-H",
        "accept:text/plain",
        "-d",
        r#"{"name":"Ann"}"#,
    ]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        r#"{"id":7,"name":"Ada","price":2.0}"#
    );
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .starts_with("200 OK ")
    );

    let request = server.received().remove(0);
    let (head, body) = request.split_once("\r\n\r\n").unwrap();
    assert!(head.starts_with("POST /users?a=x%20y HTTP/1.1"), "{head}");
    for header in [
        "x-key: a:b",
        "accept: text/plain",
        "content-type: application/json",
        "content-length: 14",
        "user-agent: pingpong/",
    ] {
        assert!(head.contains(header), "{header} is not in {head}");
    }
    assert_eq!(body, r#"{"name":"Ann"}"#);
}

#[test]
fn a_request_without_a_body_says_so() {
    let server = Server::start();
    for (method, has_length) in [
        ("POST", true),
        ("PUT", true),
        ("PATCH", true),
        ("DELETE", false),
        ("GET", false),
    ] {
        assert_eq!(outcome(&["send", method, &server.url]).0, 0);
        let request = server.received().remove(0);
        assert_eq!(
            request.contains("content-length: 0\r\n"),
            has_length,
            "{request}"
        );
        assert!(
            !request.contains("transfer-encoding") && request.ends_with("\r\n\r\n"),
            "{request}"
        );
    }
}

#[test]
fn a_body_can_come_from_a_file() {
    let server = Server::start();
    let file = std::env::temp_dir().join(format!("pingpong-body-{}.txt", std::process::id()));
    std::fs::write(&file, "hello").unwrap();
    let data = format!("@{}", file.display());
    assert_eq!(outcome(&["send", "PUT", &server.url, "-d", &data]).0, 0);
    std::fs::remove_file(file).unwrap();
    let request = server.received().remove(0);
    assert!(
        request.contains("content-type: text/plain") && request.ends_with("\r\n\r\nhello"),
        "{request}"
    );
}

#[test]
fn any_answer_is_a_success() {
    let server = Server::start();
    let (code, text) = outcome(&[
        "send",
        "GET",
        &format!("{}/missing", server.url),
        "--show-headers",
    ]);
    assert_eq!(code, 0);
    assert!(
        text.contains("404 Not Found")
            && text.contains("content-length: 21")
            && text.contains("not found"),
        "{text}"
    );
}

#[test]
fn compressed_answers_are_unpacked() {
    let server = Server::start();
    let send =
        |method: &str, path: &str| outcome(&["send", method, &format!("{}{path}", server.url)]);
    assert!(send("GET", "/gzip").1.contains("{\"zipped\":true}"));
    assert!(server.received()[0].contains("accept-encoding: gzip"));
    // There can be nothing to unpack
    for (method, path) in [("HEAD", "/gzip"), ("HEAD", "/zipped"), ("GET", "/zipped")] {
        let (code, text) = send(method, path);
        assert!(
            code == 0 && text.contains("200 OK"),
            "{method} {path}: {text}"
        );
    }
    let (code, text) = send("GET", "/cut");
    assert!(code == 1 && text.contains("can't be unpacked"), "{text}");
}

#[test]
fn redirects() {
    let server = Server::start();
    let send = |method: &str, path: &str, more: &[&str]| {
        let url = format!("{}{path}", server.url);
        let result = outcome(
            &[
                &[
                    "send",
                    method,
                    &url,
                    "-H",
                    "Authorization: secret",
                    "-d",
                    "hi",
                ],
                more,
            ]
            .concat(),
        );
        assert_eq!(result.0, 0, "{}", result.1);
        server.received().pop().unwrap()
    };
    let repeated = send("POST", "/moved", &[]);
    assert!(
        repeated.starts_with("POST /new")
            && repeated.contains("authorization: secret")
            && repeated.ends_with("hi"),
        "{repeated}"
    );
    let changed = send("POST", "/found", &[]);
    assert!(
        changed.starts_with("GET /new")
            && !changed.contains("content-type")
            && !changed.ends_with("hi"),
        "{changed}"
    );
    let elsewhere = send("GET", "/away", &[]);
    assert!(
        elsewhere.starts_with("GET /new") && !elsewhere.contains("secret"),
        "{elsewhere}"
    );
    // Only what can't hold a key or a login goes to another server
    let headers = [
        "-H",
        "X-Api-Key: secret",
        "Accept: text/plain",
        "Accept-Language: da",
        "Content-Type: text/x",
    ];
    let elsewhere = send("GET", "/away", &headers);
    assert!(!elsewhere.contains("secret"), "{elsewhere}");
    for kept in [
        "accept: text/plain",
        "accept-language: da",
        "content-type: text/x",
        "user-agent: pingpong/",
    ] {
        assert!(elsewhere.contains(kept), "{kept}: {elsewhere}");
    }
    let changed = send("POST", "/away", &headers);
    assert!(
        changed.starts_with("GET /new") && !changed.contains("content-type"),
        "{changed}"
    );
    assert!(send("GET", "/found", &["--no-redirect"]).starts_with("GET /found"));
}

#[test]
fn a_failure_never_exits_with_0() {
    let server = Server::start();
    let to = |path: &str| format!("{}{path}", server.url);
    let failing: [(&[&str], &str); 10] = [
        // Nothing listens here
        (&["http://127.0.0.1:9"], "No answer"),
        (
            &[&to("/slow"), "--timeout", "200"],
            "No answer within 200 ms",
        ),
        (&[&to("/loop")], "More than 5 redirects"),
        (
            &[&to("/{{nobody}}")],
            "Unknown variable nobody, no environment is in use",
        ),
        (&["127.0.0.1/x"], "must start with http"),
        (&["http://"], "not valid"),
        (
            &[&server.url.replace("//", "//ann:pw@")],
            "A login in the url",
        ),
        (&[&server.url, "-H", "no colon"], "Name: value"),
        (&[&server.url, "-H", "a: b\r\nc: d"], "can't be sent"),
        (&[&server.url, "-d", "@not-there.json"], "not-there.json"),
    ];
    for (arguments, reason) in failing {
        let (code, text) = outcome(&[&["send", "GET"], arguments].concat());
        assert_eq!(code, 1, "{arguments:?}: {text}");
        assert!(text.contains(reason), "{arguments:?}: {text}");
    }
    assert_eq!(outcome(&["send"]).0, 2);
    assert_eq!(outcome(&["sned", "GET", &server.url]).0, 2);
}

#[test]
fn checks_decide_the_exit_code() {
    let server = Server::start();
    let send = |checks: &[&str]| outcome(&[&["send", "GET", &server.url, "-a"], checks].concat());
    let (code, text) = send(&[
        "status == 200",
        "body.name == Ada",
        "header.content-type contains \"json\"",
    ]);
    assert!(code == 0 && text.contains("✓ body.name == Ada"), "{text}");
    let (code, text) = send(&["status == 200", "body.id == 8", "body.no exists"]);
    assert_eq!(code, 1);
    for line in [
        "✓ status == 200",
        "✗ body.id == 8\n  Found 7",
        "✗ body.no exists\n  Found nothing",
    ] {
        assert!(text.contains(line), "{line} is not in {text}");
    }
    assert_eq!(send(&["status = 200"]).0, 1);
}

#[test]
fn a_part_of_the_answer_can_be_used_in_a_script() {
    let server = Server::start();
    let url = format!("{}/login", server.url);
    let printed = |more: &[&str]| {
        let output = pingpong(&[&["send", "GET", &url], more].concat());
        (
            output.status.code(),
            String::from_utf8(output.stdout).unwrap(),
        )
    };
    assert_eq!(printed(&["--pick", "$.token"]), (Some(0), "t-1\n".into()));
    assert_eq!(printed(&["-p", "$.user"]), (Some(0), "{\"id\":7}\n".into()));
    assert_eq!(printed(&["--no-body"]), (Some(0), "".into()));
    let (code, text) = outcome(&["send", "GET", &url, "-p", "$.nobody", "-a", "status == 201"]);
    assert!(
        code == 1 && text.contains("There is no $.nobody") && text.contains("✗ status == 201"),
        "{text}"
    );
}

#[test]
fn files_arrive_as_they_are() {
    let server = Server::start();
    let folder = std::env::temp_dir().join(format!("pingpong-files-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("a=b.PNG"), [0, 255, 10, 128]).unwrap();
    std::fs::write(folder.join("notes"), "hi").unwrap();
    let file = |name: &str, path: &str| format!("{name}=@{}", folder.join(path).display());
    let files = [file("photo", "a=b.PNG"), file("text", "notes")];
    let result = outcome(&[
        "send",
        "POST",
        &server.url,
        "-H",
        "Content-Type: text/plain",
        "-f",
        &files[0],
        &files[1],
    ]);
    let missing = outcome(&["send", "POST", &server.url, "-f", &file("x", "not-there")]);
    std::fs::remove_dir_all(&folder).unwrap();

    assert_eq!(result.0, 0, "{}", result.1);
    let request = server.received().remove(0);
    for part in [
        "content-type: multipart/form-data; boundary=",
        "name=\"photo\"; filename=\"a=b.PNG\"\r\nContent-Type: image/png\r\n\r\n\0\u{ff}\n\u{80}\r\n--",
        "name=\"text\"; filename=\"notes\"\r\nContent-Type: application/octet-stream\r\n\r\nhi\r\n--",
    ] {
        assert!(request.contains(part), "{part} is not in {request}");
    }
    assert!(!request.contains("text/plain"), "{request}");
    assert!(
        missing.0 == 1 && missing.1.contains("not-there"),
        "{}",
        missing.1
    );
    assert_eq!(outcome(&["send", "POST", &server.url, "-f", "photo"]).0, 1);
    assert_eq!(
        outcome(&["send", "POST", &server.url, "-f", "a=@b", "-d", "c"]).0,
        2
    );
}

#[test]
fn a_proxy_gets_everything() {
    let (server, proxy) = (Server::start(), Server::start());
    // These tests set NO_PROXY, which must not win over the option
    let _ = outcome(&[
        "send",
        "GET",
        &format!("{}/x", server.url),
        "--proxy",
        &proxy.url,
    ]);
    assert!(server.received().is_empty());
    let asked = proxy.received().remove(0);
    assert!(
        asked.contains(server.url.strip_prefix("http://").unwrap()),
        "{asked}"
    );

    // Nothing listens at the first, and the others are of a kind that isn't supported
    for proxy in [
        "http://127.0.0.1:9",
        "socks5://127.0.0.1:9",
        "127.0.0.1:9",
        "http://",
        "",
    ] {
        for more in [&[][..], &["-c", "2"]] {
            let (code, text) =
                outcome(&[&["send", "GET", &server.url, "-x", proxy], more].concat());
            assert_eq!(code, 1, "{proxy}: {text}");
        }
    }
    assert!(server.received().is_empty());
}

#[test]
fn many_at_once() {
    let server = Server::start();
    let (code, text) = outcome(&["send", "GET", &server.url, "-c", "5", "-a", "status == 200"]);
    assert_eq!((code, server.received().len()), (0, 5), "{text}");
    for line in [
        "5 requests: 5 answered",
        "slowest",
        "✓ status == 200: 5 of 5",
    ] {
        assert!(text.contains(line), "{line} is not in {text}");
    }
    let (code, text) = outcome(&["send", "GET", &server.url, "-c", "2", "-a", "body.id == 8"]);
    assert!(
        code == 1 && text.contains("✗ body.id == 8: 0 of 2\n  Found 7"),
        "{text}"
    );
    let (code, text) = outcome(&["send", "GET", "http://127.0.0.1:9", "-c", "2"]);
    assert!(
        code == 1 && text.contains("0 answered, 2 without an answer\nNo answer"),
        "{text}"
    );
}
