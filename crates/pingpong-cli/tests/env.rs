//! Runs the `env` commands, and `send` with variables, in a temporary home folder

mod server;

use std::fs;

use server::{Folder, Server, outcome_at, pingpong_at};

const FILE: &str = ".config/pingpong/environments.json";

/// Runs commands that have to work, and gives what the last one printed to stdout
fn all(home: &Folder, commands: &[&[&str]]) -> String {
    let mut printed = String::new();
    for command in commands {
        let output = pingpong_at(home, command, "");
        assert!(
            output.status.success(),
            "{command:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        printed = String::from_utf8(output.stdout).unwrap();
    }
    printed
}

#[test]
fn environments_are_created_changed_and_deleted() {
    let home = Folder::new(&[]);
    let run = |command: &[&str]| all(&home, &[command]);
    assert!(run(&["env"]).contains("env:create"));
    all(
        &home,
        &[
            &["env:create", "prod"],
            &["env:create", "dev"],
            &["env:set", "dev", "key", "-a=b c"],
            &["env:set", "dev", "empty", ""],
        ],
    );
    assert_eq!(run(&["env:get", "dev", "key"]), "-a=b c\n");
    assert_eq!(run(&["env:get", "dev"]), "key=-a=b c\nempty=\n");
    assert!(run(&["env:create", "dev"]).contains("nothing changed"));
    assert_eq!(run(&["env:get", "dev", "empty"]), "\n");
    assert!(!run(&["env:set", "dev", "password", "pw-1"]).contains("pw-1"));
    run(&["env:use", "dev"]);
    assert_eq!(run(&["env"]), "✓ dev (in use)\n  prod\n");

    assert_eq!(outcome_at(&home, &["env:delete", "dev"], "n\n").0, 0);
    let (code, text) = outcome_at(&home, &["env:delete", "dev"], "");
    assert!(code == 1 && text.contains("nothing was deleted"), "{text}");
    assert!(run(&["env"]).contains("dev"));
    assert_eq!(outcome_at(&home, &["env:delete", "dev"], "y\n").0, 0);
    // A new one with the same name isn't in use
    run(&["env:create", "dev"]);
    assert_eq!(run(&["env"]), "  dev\n  prod\n");

    for command in [
        &["env:get", "nobody"][..],
        &["env:get", "dev", "key"],
        &["env:set", "nobody", "a", "b"],
        &["env:use", "nobody"],
        &["env:delete", "nobody"],
    ] {
        assert_eq!(outcome_at(&home, command, "y\n").0, 1, "{command:?}");
    }
}

#[test]
fn send_fills_in_the_environment_in_use() {
    let (server, home) = (Server::start(), Folder::new(&[]));
    let set = |key: &str, value: &str| all(&home, &[&["env:set", "dev", key, value]]);
    all(&home, &[&["env:create", "dev"], &["env:use", "dev"]]);
    set("api", &server.url);
    set("who", "a b");
    set("odd", "{{who}} $who");
    all(
        &home,
        &[&[
            "send",
            "POST",
            "{{api}}/{{ who }}/${who}/$who",
            "-H",
            "X-Who: $who",
            "X-Odd: {{odd}}",
            "-d",
            "query ($id: ID!) { $who }",
        ]],
    );
    let request = server.received().remove(0);
    assert!(
        request.starts_with("POST /a%20b/a%20b/a%20b HTTP"),
        "{request}"
    );
    assert!(
        request.contains("x-who: a b") && request.contains("x-odd: {{who}} $who"),
        "{request}"
    );
    assert!(request.ends_with("query ($id: ID!) { a b }"), "{request}");

    // A `#` in a value doesn't cut off what comes after it
    set("term", "C# and Go");
    all(
        &home,
        &[&["send", "GET", "{{api}}/find?q=$term&limit=5#$term"]],
    );
    let request = server.received().remove(0);
    assert!(
        request.starts_with("GET /find?q=C%23%20and%20Go&limit=5 HTTP"),
        "{request}"
    );

    for url in ["{{api}}/{{nobody}}", "{{api}}/${nobody}"] {
        let (code, text) = outcome_at(&home, &["send", "GET", url], "");
        assert!(
            code == 1 && text.contains("Unknown variable nobody, it isn't in 'dev'"),
            "{text}"
        );
    }
    assert!(server.received().is_empty());
}

#[test]
fn a_value_is_kept_for_the_next_command() {
    let (server, home) = (Server::start(), Folder::new(&[]));
    let login = format!("{}/login", server.url);
    let send = |more: &[&str]| outcome_at(&home, &[&["send", "GET", &login], more].concat(), "");
    let (code, text) = send(&["-e", "token=$.token"]);
    assert!(code == 0 && text.contains("env:use"), "{text}");
    assert!(!home.0.join(FILE).exists());

    all(&home, &[&["env:create", "dev"], &["env:use", "dev"]]);
    let (code, text) = send(&["-e", "token=$.token", "user=$.user"]);
    assert!(
        code == 0
            && text.contains("✓ token\n")
            && !text.contains("= \"t-1\"")
            && text.contains("Kept in the environment 'dev'"),
        "{text}"
    );
    assert_eq!(
        all(&home, &[&["env:get", "dev"]]),
        "token=t-1\nuser={\"id\":7}\n"
    );
    server.received();
    all(
        &home,
        &[&[
            "send",
            "GET",
            &server.url,
            "-H",
            "Authorization: Bearer {{token}}",
        ]],
    );
    assert!(server.received()[0].contains("authorization: Bearer t-1"));

    assert_eq!(send(&["-e", "secret=$.token", "--no-save"]).0, 0);
    // The rest is still kept, and the command fails
    let (code, text) = send(&["-e", "nothing=$.nobody", "id=$.user.id"]);
    assert!(code == 1 && text.contains("There is no $.nobody"), "{text}");
    assert_eq!(send(&["-e", "wrong=$.token", "-a", "status == 500"]).0, 1);
    assert_eq!(
        all(&home, &[&["env:get", "dev"]]),
        "token=t-1\nuser={\"id\":7}\nid=7\n"
    );

    server.received();
    for wrong in ["token", "=$.token", "token=", "a b=$.token"] {
        assert_eq!(send(&["-e", wrong]).0, 1, "{wrong}");
    }
    assert!(
        server.received().is_empty(),
        "A mistake is found before sending"
    );
}

#[test]
fn what_else_is_in_the_file_is_not_lost() {
    let text = "{\n\t\"environments\": {\n\t\t\"dev\": {\n\t\t\t\"name\": \"dev\",\n\t\t\t\"variables\": { \"z\": \"1\", \"a\": 2 },\n\t\t\t\"color\": \"red\"\n\t\t}\n\t},\n\t\"active\": \"dev\",\n\t\"more\": [1]\n}";
    let home = Folder::new(&[(FILE, text)]);
    all(&home, &[&["env:set", "dev", "b", "3"]]);
    let saved: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(home.0.join(FILE)).unwrap()).unwrap();
    let expected = serde_json::json!({
        "environments": { "dev": { "name": "dev", "variables": { "z": "1", "a": 2, "b": "3" }, "color": "red" } }, "active": "dev", "more": [1]
    });
    assert_eq!(saved, expected);
    assert_eq!(
        fs::read_dir(home.0.join(".config/pingpong"))
            .unwrap()
            .count(),
        1,
        "Nothing else is left there"
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::{PermissionsExt, symlink};
        assert_eq!(
            fs::metadata(home.0.join(FILE))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        // Some people keep such files in another folder, with a link to it
        fs::rename(home.0.join(FILE), home.0.join("elsewhere.json")).unwrap();
        symlink(home.0.join("elsewhere.json"), home.0.join(FILE)).unwrap();
        all(&home, &[&["env:set", "dev", "c", "4"]]);
        assert!(
            fs::symlink_metadata(home.0.join(FILE))
                .unwrap()
                .is_symlink()
        );
        assert!(
            fs::read_to_string(home.0.join("elsewhere.json"))
                .unwrap()
                .contains("\"c\"")
        );
    }
}

#[test]
fn a_file_that_can_not_be_read_is_not_replaced() {
    for broken in ["{\"environments\": {", "[]", "{\"environments\": 5}", ""] {
        let home = Folder::new(&[(FILE, broken)]);
        for command in [
            &["env"][..],
            &["env:create", "dev"],
            &["env:use", "dev"],
            &["send", "GET", "http://127.0.0.1:9"],
        ] {
            let (code, text) = outcome_at(&home, command, "");
            assert!(
                code == 1 && text.contains("environments.json can't be read"),
                "{command:?}: {text}"
            );
        }
        assert_eq!(fs::read_to_string(home.0.join(FILE)).unwrap(), broken);
    }
}
