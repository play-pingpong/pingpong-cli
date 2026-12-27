//! A small server that remembers what it was sent, and a way to run the built program

// Each test file uses only a part of this
#![allow(dead_code)]

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub struct Server {
    pub url: String,
    /// Whole requests, as they arrived, with one letter for each byte
    received: Arc<Mutex<Vec<String>>>,
}

impl Server {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let received = Arc::new(Mutex::new(Vec::new()));
        let shared = received.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let shared = shared.clone();
                std::thread::spawn(move || answer(stream.unwrap(), port, &shared));
            }
        });
        Server {
            url: format!("http://127.0.0.1:{port}"),
            received,
        }
    }

    /// What arrived since the last time
    pub fn received(&self) -> Vec<String> {
        std::mem::take(&mut self.received.lock().unwrap())
    }
}

fn answer(mut stream: TcpStream, port: u16, received: &Mutex<Vec<String>>) {
    let mut bytes = Vec::new();
    let mut buffer = [0; 4096];
    let request = loop {
        let count = stream.read(&mut buffer).unwrap_or(0);
        bytes.extend(&buffer[..count]);
        // One letter for each byte, so that files can be compared too
        let text: String = bytes.iter().map(|byte: &u8| *byte as char).collect();
        if let Some((head, body)) = text.split_once("\r\n\r\n") {
            let length = head
                .to_lowercase()
                .lines()
                .find_map(|line| line.strip_prefix("content-length:")?.trim().parse().ok());
            if body.chars().count() >= length.unwrap_or(0) {
                break text;
            }
        }
        if count == 0 {
            return;
        }
    };
    let path = request.split(' ').nth(1).unwrap_or_default().to_string();
    let is_head = request.starts_with("HEAD ");
    received.lock().unwrap().push(request);

    let ok = "200 OK\r\nContent-Type: application/json";
    let (head, body) = match path.as_str() {
        "/login" => (
            "200 OK\r\nSet-Cookie: visit=1".to_string(),
            r#"{"token":"t-1","user":{"id":7}}"#,
        ),
        "/missing" => ("404 Not Found".into(), r#"{"error":"not found"}"#),
        "/moved" => ("307 Temporary Redirect\r\nLocation: /new".into(), ""),
        "/found" => ("302 Found\r\nLocation: /new".into(), ""),
        "/away" => (
            format!("302 Found\r\nLocation: http://localhost:{port}/new"),
            "",
        ),
        "/token" => (
            ok.into(),
            r#"{"access_token":"tok-9","id_token":"id-9","expires_in":3600}"#,
        ),
        "/short-token" => (ok.into(), r#"{"access_token":"tok-9","expires_in":"5"}"#),
        "/denied" => (
            "400 Bad Request".into(),
            r#"{"error":"invalid_client","error_description":"No s3cret/x here"}"#,
        ),
        "/loop" => ("302 Found\r\nLocation: /loop".into(), ""),
        // Says that it is compressed, but there is nothing
        "/zipped" => (
            "200 OK\r\nContent-Encoding: gzip".into(),
            if is_head { "zipped" } else { "" },
        ),
        "/gzip" | "/cut" => ("200 OK\r\nContent-Encoding: gzip".into(), ""),
        // What a pipeline or a terminal would take for commands
        "/commands" => (
            "200 OK".into(),
            "::error::made up\r\n  ::stop-commands::x\n##[group]a\tb\u{1b}[31m\nlast",
        ),
        "/slow" => {
            std::thread::sleep(Duration::from_secs(3));
            (ok.into(), "{}")
        }
        _ => (ok.into(), r#"{"id":7,"name":"Ada","price":2.0}"#),
    };
    const ZIPPED: &[u8] = b"\x1f\x8b\x08\x00\x00\x00\x00\x00\x02\xff\xab\x56\xaa\xca\x2c\x28\x48\x4d\x51\xb2\x2a\x29\x2a\x4d\xad\x05\x00\x84\x28\xbc\x08\x0f\x00\x00\x00";
    let body = match path.as_str() {
        "/gzip" => ZIPPED,
        "/cut" => &ZIPPED[..20],
        _ => body.as_bytes(),
    };
    let _ = write!(
        stream,
        "HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(if is_head { b"" } else { body });
}

/// A folder that is gone after the test
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new(files: &[(&str, &str)]) -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "pingpong-{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        );
        let folder = Folder(std::env::temp_dir().join(name));
        fs::create_dir_all(&folder.0).unwrap();
        for (path, text) in files {
            let file = folder.0.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        folder
    }

    pub fn path(&self) -> &str {
        self.0.to_str().unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Runs a command with an empty home folder, so that nobody's real data is touched
pub fn pingpong(arguments: &[&str]) -> Output {
    pingpong_at(&Folder::new(&[]), arguments, "")
}

/// Runs a command with this home folder, and types `input`
pub fn pingpong_at(home: &Folder, arguments: &[&str], input: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_pingpong"))
        .args(arguments)
        .env("HOME", &home.0)
        .env("USERPROFILE", &home.0)
        // The computer that runs the tests can have a proxy, which would get the requests instead
        .env("NO_PROXY", "*")
        .env("PINGPONG_SECRET_password", "pw-1")
        .env("PINGPONG_SECRET_blank", "")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // A command that asks nothing can be done before this
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    child.wait_with_output().unwrap()
}

/// Runs a command and gives its exit code with everything it printed
pub fn outcome(arguments: &[&str]) -> (i32, String) {
    outcome_at(&Folder::new(&[]), arguments, "")
}

pub fn outcome_at(home: &Folder, arguments: &[&str], input: &str) -> (i32, String) {
    let output = pingpong_at(home, arguments, input);
    let printed = [output.stdout, output.stderr].concat();
    (
        output.status.code().unwrap(),
        String::from_utf8(printed).unwrap(),
    )
}
