use std::collections::BTreeMap;
use std::fs;
use std::io::{IsTerminal, Write, stdout};
use std::path::Path;
use std::thread;
use std::time::Instant;

use clap::Args;
use pingpong_core::{
    Client, Cookies, Incoming, Outgoing, Part, Payload, Result, clean_method, clean_url, parse_json,
};
use serde::de::IgnoredAny;
use serde_json::Value;

use crate::checks::check;
use crate::config::Settings;
use crate::env::{Environments, as_text};
use crate::json_path::extract;
use crate::{GRAY, GREEN, RED, RESET, YELLOW, client, color_of, cookies, history, print, shorten};

#[derive(Args)]
pub struct Arguments {
    /// GET, POST or any other method
    method: String,
    url: String,
    /// Headers, such as "Accept: text/plain"
    #[arg(short = 'H', long = "header", value_name = "NAME: VALUE", num_args = 1..)]
    headers: Vec<String>,
    /// The body, or @ and the path of a file with it
    #[arg(short, long, allow_hyphen_values = true)]
    data: Option<String>,
    /// Files to upload in a form, such as photo=@cat.jpg
    #[arg(short, long = "file", value_name = "NAME=@PATH", num_args = 1.., conflicts_with = "data")]
    files: Vec<String>,
    /// Milliseconds to wait for the answer, instead of the setting defaultTimeout. 0 waits forever.
    #[arg(short, long)]
    timeout: Option<u64>,
    /// Send it through a proxy, such as http://localhost:8080
    #[arg(short = 'x', long)]
    proxy: Option<String>,
    /// Checks of the answer, such as "status == 200" or "body.id exists"
    #[arg(short = 'a', long = "assert", value_name = "CHECK", num_args = 1..)]
    checks: Vec<String>,
    /// Send it this many times at once, and print how long the answers took
    #[arg(short, long, value_name = "COUNT", default_value_t = 1)]
    concurrent: usize,
    /// Values to keep for the next command, such as token=$.token
    #[arg(short, long, value_name = "NAME=PATH", num_args = 1.., conflicts_with = "concurrent")]
    extract: Vec<String>,
    /// Print only this part of a JSON answer, such as $.user.name
    #[arg(short, long, value_name = "PATH", conflicts_with = "concurrent")]
    pick: Option<String>,
    /// Show a redirect instead of following it
    #[arg(long)]
    no_redirect: bool,
    /// Don't print the body of the answer
    #[arg(long)]
    no_body: bool,
    /// Also print the headers of the answer
    #[arg(long)]
    show_headers: bool,
    /// Send no cookies, and keep none
    #[arg(long)]
    no_cookies: bool,
    /// Don't keep the request in the history, nor the values of --extract
    #[arg(long)]
    no_save: bool,
}

/// Any answer is a success, also a 404, unless a check fails. The answer goes to stdout and everything about it
/// to stderr, so that another program can read it.
pub fn send(arguments: Arguments) -> Result<bool> {
    let settings = Settings::load()?;
    let mut environments = Environments::load()?;
    let extracts = arguments
        .extract
        .iter()
        .map(|text| parse_extract(text))
        .collect::<Result<Vec<_>>>()?;
    let request = build(&arguments, &settings, &environments)?;
    let cookies = if arguments.no_cookies {
        None
    } else {
        Some(cookies::load()?)
    };
    if arguments.concurrent > 1 {
        return send_many(&arguments, &request, &cookies);
    }
    let client = client(arguments.proxy.as_deref(), cookies.clone())?;
    let (answer, milliseconds) = send_one(&client, &request)?;
    let _ = anstream::stderr()
        .write_all(describe(&answer, milliseconds, arguments.show_headers).as_bytes());

    // The request worked, so a full disk or a missing home folder is only worth a note
    let mut kept = vec![
        client
            .cookies()
            .filter(|now| cookies.as_ref() != Some(now))
            .map_or(Ok(()), cookies::save),
    ];
    if !arguments.no_save {
        kept.push(history::add(
            &settings,
            &request,
            &arguments.files,
            &answer,
            milliseconds,
        ));
    }
    for problem in kept.into_iter().filter_map(Result::err) {
        let _ = writeln!(anstream::stderr(), "{YELLOW}Note:{RESET} {problem}");
    }

    // The checks still say what was wrong with an answer that doesn't have the part
    let picked = match &arguments.pick {
        Some(path) => pick(&answer, path),
        None if arguments.no_body => Ok(()),
        None => print_body(&answer),
    };
    let mut is_passed = true;
    for text in &arguments.checks {
        let line = match check(text, &answer, milliseconds) {
            Ok(()) => format!("{GREEN}✓{RESET} {text}\n"),
            Err(problem) => {
                is_passed = false;
                format!("{RED}✗ {text}{RESET}\n  {problem}\n")
            }
        };
        let _ = anstream::stderr().write_all(line.as_bytes());
    }
    picked?;
    if is_passed && !extracts.is_empty() {
        is_passed = keep(
            &extracts,
            &answer,
            (!arguments.no_save).then_some(&mut environments),
        )?;
    }
    Ok(is_passed)
}

/// Reads `name=$.path`
fn parse_extract(text: &str) -> Result<(&str, &str)> {
    let parts = text
        .split_once('=')
        .map(|(name, path)| (name.trim(), path.trim()));
    let is_name = |name: &str| {
        !name.is_empty()
            && name
                .chars()
                .all(|letter| letter.is_ascii_alphanumeric() || "_.-".contains(letter))
    };
    parts
        .filter(|(name, path)| is_name(name) && !path.is_empty())
        .ok_or_else(|| format!("Write a value to keep as name=$.path, not {text}"))
}

/// Shows the values, and keeps them if there is a place. The next command is a new process and only finds them there.
fn keep(
    extracts: &[(&str, &str)],
    answer: &Incoming,
    environments: Option<&mut Environments>,
) -> Result<bool> {
    let body = parse_json(&answer.text());
    let mut values = Vec::new();
    let mut text = String::new();
    for (name, path) in extracts {
        match body.as_ref().and_then(|body| extract(body, path)) {
            Some(value) => {
                text += &format!("{GREEN}✓{RESET} {name} = {}\n", shorten(Some(&value)));
                values.push((name.to_string(), as_text(&value)));
            }
            None => text += &format!("{RED}✗ There is no {path} in the answer for {name}{RESET}\n"),
        }
    }
    let is_complete = values.len() == extracts.len();
    text += &match environments {
        _ if values.is_empty() => String::new(),
        None => "Not kept, because of --no-save\n".into(),
        Some(environments) => match environments.keep(values)? {
            Some(name) => format!("Kept in the environment '{name}'\n"),
            None => "Not kept. Choose an environment with 'pingpong env:use' to use them in the next command.\n".into(),
        },
    };
    let _ = anstream::stderr().write_all(text.as_bytes());
    Ok(is_complete)
}

fn build(
    arguments: &Arguments,
    settings: &Settings,
    environments: &Environments,
) -> Result<Outgoing> {
    let mut headers = BTreeMap::new();
    let mut body = None;
    if let Some(data) = &arguments.data {
        let text = match data.strip_prefix('@') {
            Some(path) => fs::read_to_string(path).map_err(|error| format!("{path}: {error}"))?,
            None => data.clone(),
        };
        let text = environments.fill(&text)?;
        let is_json = serde_json::from_str::<IgnoredAny>(&text).is_ok();
        headers.insert(
            "content-type".into(),
            if is_json {
                "application/json"
            } else {
                "text/plain"
            }
            .into(),
        );
        body = Some(Payload::Text(text));
    }
    for header in &arguments.headers {
        let parts = header
            .split_once(':')
            .filter(|(name, _)| !name.trim().is_empty());
        let (name, value) =
            parts.ok_or_else(|| format!("Write a header as \"Name: value\", not \"{header}\""))?;
        headers.insert(name.trim().to_lowercase(), environments.fill(value.trim())?);
    }
    if !arguments.files.is_empty() {
        let parts = arguments.files.iter().map(|file| read_part(file));
        body = Some(Payload::Form(parts.collect::<Result<_>>()?));
        // The network call adds it with the form's boundary
        headers.remove("content-type");
    }
    Ok(Outgoing {
        method: clean_method(&arguments.method)?,
        url: clean_url(&environments.fill(&arguments.url)?)?,
        headers,
        body,
        timeout: arguments.timeout.unwrap_or(settings.default_timeout),
        follow_redirects: !arguments.no_redirect,
        max_redirects: 5,
    })
}

fn read_part(file: &str) -> Result<Part> {
    let written = file.split_once("=@").filter(|(name, _)| !name.is_empty());
    let (name, path) = written.ok_or_else(|| format!("Write a file as name=@path, not {file}"))?;
    let content = fs::read(path).map_err(|error| format!("{path}: {error}"))?;
    let path = Path::new(path);
    let content_type = match path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase()
        .as_str()
    {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "pdf" => "application/pdf",
        "json" => "application/json",
        "xml" => "application/xml",
        "txt" => "text/plain",
        "html" => "text/html",
        "css" => "text/css",
        "js" => "application/javascript",
        "mp4" => "video/mp4",
        "mp3" => "audio/mpeg",
        "zip" => "application/zip",
        "csv" => "text/csv",
        _ => "application/octet-stream",
    };
    Ok(Part {
        name: name.into(),
        file_name: Some(
            path.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into(),
        ),
        content_type: Some(content_type.into()),
        content,
    })
}

/// Gives the answer with the milliseconds it took
fn send_one(client: &Client, request: &Outgoing) -> Result<(Incoming, u64)> {
    let start = Instant::now();
    let answer = client.send(request)?;
    Ok((answer, start.elapsed().as_millis() as u64))
}

fn describe(answer: &Incoming, milliseconds: u64, with_headers: bool) -> String {
    let color = color_of(answer.status.into());
    let (status, status_text, size) = (answer.status, &answer.status_text, answer.body.len());
    let mut about = format!(
        "{color}{status} {status_text}{RESET} {GRAY}{milliseconds} ms, {size} bytes{RESET}\n"
    );
    if with_headers {
        about.extend(
            answer
                .headers
                .iter()
                .map(|(name, value)| format!("{GRAY}{name}:{RESET} {value}\n")),
        );
    }
    about
}

fn print_body(answer: &Incoming) -> Result<()> {
    if !stdout().is_terminal() {
        // Exactly as it came
        return stdout()
            .write_all(&answer.body)
            .map_err(|error| format!("Can't write the output: {error}"));
    }
    match (
        serde_json::from_slice::<Value>(&answer.body),
        str::from_utf8(&answer.body),
    ) {
        (Ok(value), _) => print(&format!("{value:#}\n")),
        (_, Ok(text)) => print(&format!("{text}\n")),
        _ => print("The answer isn't text. Add > and a file name to save it.\n"),
    }
}

/// Prints text without quotes, so that a script can use it as it is
fn pick(answer: &Incoming, path: &str) -> Result<()> {
    let body = parse_json(&answer.text())
        .ok_or_else(|| format!("Can't pick {path}, because the answer isn't JSON"))?;
    match extract(&body, path) {
        Some(Value::String(text)) => print(&format!("{text}\n")),
        Some(value) if stdout().is_terminal() => print(&format!("{value:#}\n")),
        Some(value) => print(&format!("{value}\n")),
        None => Err(format!("There is no {path} in the answer")),
    }
}

fn send_many(arguments: &Arguments, request: &Outgoing, cookies: &Option<Cookies>) -> Result<bool> {
    let results: Vec<Result<(Incoming, u64)>> = thread::scope(|scope| {
        // Each has its own connection and the same cookies
        let send = || {
            send_one(
                &client(arguments.proxy.as_deref(), cookies.clone())?,
                request,
            )
        };
        let start = |_| thread::Builder::new().spawn_scoped(scope, send);
        let started: Vec<_> = (0..arguments.concurrent).map(start).collect();
        let finish = |thread: std::io::Result<thread::ScopedJoinHandle<_>>| match thread {
            Ok(thread) => thread
                .join()
                .unwrap_or_else(|_| Err("Sending it crashed".into())),
            Err(error) => Err(format!("Can't send that many at once: {error}")),
        };
        started.into_iter().map(finish).collect()
    });
    let answers: Vec<&(Incoming, u64)> = results.iter().flatten().collect();
    let mut is_passed = answers.len() == results.len();
    let mut text = format!(
        "{} requests: {GREEN}{} answered{RESET}",
        results.len(),
        answers.len()
    );
    if let Some(problem) = results.iter().find_map(|result| result.as_ref().err()) {
        text += &format!(
            ", {RED}{} without an answer{RESET}\n{problem}",
            results.len() - answers.len()
        );
    }
    text += "\n";

    let mut times: Vec<u64> = answers.iter().map(|(_, time)| *time).collect();
    times.sort_unstable();
    if let (Some(first), Some(last)) = (times.first(), times.last()) {
        let average = times.iter().sum::<u64>() / times.len() as u64;
        let p95 = times[times.len() * 95 / 100];
        text += &format!(
            "Fastest {first} ms, average {average} ms, 95% within {p95} ms, slowest {last} ms\n"
        );
    }
    for check_text in &arguments.checks {
        let problems: Vec<String> = answers
            .iter()
            .filter_map(|(answer, time)| check(check_text, answer, *time).err())
            .collect();
        let (color, mark) = if problems.is_empty() {
            (GREEN, "✓")
        } else {
            (RED, "✗")
        };
        let passed = answers.len() - problems.len();
        text += &format!(
            "{color}{mark}{RESET} {check_text}: {passed} of {}\n",
            answers.len()
        );
        if let Some(problem) = problems.first() {
            is_passed = false;
            text += &format!("  {problem}\n");
        }
    }
    print(&text)?;
    Ok(is_passed)
}
