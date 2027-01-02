use std::collections::BTreeMap;
use std::fs;
use std::io::{IsTerminal, Write, stdout};
use std::path::Path;
use std::thread;
use std::time::Instant;

use clap::Args;
use pingpong_core::{
    Certificates, Client, Cookies, Incoming, Outgoing, Part, Payload, Result, clean_method,
    clean_url, parse_json,
};
use regex::Regex;
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::checks::check;
use crate::config::Settings;
use crate::env::{Environments, Variables};
use crate::json_path::extract;
use crate::waiting::wait;
use crate::{
    CertificateArguments, GRAY, GREEN, RED, RESET, YELLOW, clean, client, color_of, cookies,
    history, print,
};

#[derive(Args, Default)]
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
    #[command(flatten)]
    certificates: CertificateArguments,
}

impl Arguments {
    pub fn new(method: String, url: String, headers: Vec<String>, data: Option<String>) -> Self {
        Arguments {
            method,
            url,
            headers,
            data,
            ..Arguments::default()
        }
    }
}

/// Any answer is a success, also a 404, unless a check fails. The answer goes to stdout and everything about it
/// to stderr, so that another program can read it.
pub fn send(arguments: Arguments) -> Result<bool> {
    let settings = Settings::load()?;
    let mut environments = Environments::load()?;
    let extracts = parse_extracts(&arguments.extract)?;
    let request = build(&arguments, &settings, &environments.variables(None)?)?;
    let cookies = if arguments.no_cookies {
        None
    } else {
        Some(cookies::load()?)
    };
    let certificates = arguments.certificates.read()?;
    if arguments.concurrent > 1 {
        return send_many(&arguments, &request, &cookies, &certificates);
    }
    let client = client(arguments.proxy.as_deref(), cookies.clone(), &certificates)?;
    let (answer, milliseconds) = wait(&|| "Sending".into(), || send_one(&client, &request))?;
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
    let is_passed = print_checks(&arguments.checks, &answer, milliseconds);
    picked?;
    if !is_passed || extracts.is_empty() {
        return Ok(is_passed);
    }

    // The next command is a new process, and only finds them in the environment
    let values = print_extracts(&extracts, &answer)?;
    let is_complete = values.len() == extracts.len();
    let place = if arguments.no_save {
        "Not kept, because of --no-save".into()
    } else {
        match environments.keep(values)? {
            Some(name) => format!("Kept in the environment '{name}'"),
            None => "Not kept. Choose an environment with 'pingpong env:use' to use them in the next command.".into(),
        }
    };
    let _ = writeln!(anstream::stderr(), "{place}");
    Ok(is_complete)
}

/// Whether all checks pass
pub fn print_checks(checks: &[String], answer: &Incoming, milliseconds: u64) -> bool {
    let mut is_passed = true;
    for text in checks {
        let line = match check(text, answer, milliseconds) {
            Ok(()) => format!("{GREEN}✓{RESET} {}\n", clean(text)),
            Err(problem) => {
                is_passed = false;
                format!("{RED}✗ {}{RESET}\n  {}\n", clean(text), clean(&problem))
            }
        };
        let _ = anstream::stderr().write_all(line.as_bytes());
    }
    is_passed
}

/// Where to find a value in an answer
#[derive(Clone, Deserialize, Serialize)]
pub struct Extract {
    pub name: String,
    /// `json`, `header` or `regex`
    #[serde(rename = "type")]
    kind: String,
    pub path: String,
}

/// Reads `name=$.path`
pub fn parse_extracts(texts: &[String]) -> Result<Vec<Extract>> {
    let is_name = |name: &str| {
        !name.is_empty()
            && name
                .chars()
                .all(|letter| letter.is_ascii_alphanumeric() || "_.-".contains(letter))
    };
    let parse = |text: &String| {
        let parts = text
            .split_once('=')
            .map(|(name, path)| (name.trim(), path.trim()));
        let parts = parts.filter(|(name, path)| is_name(name) && !path.is_empty());
        let (name, path) =
            parts.ok_or_else(|| format!("Write a value to keep as name=$.path, not {text}"))?;
        Ok(Extract {
            name: name.into(),
            kind: "json".into(),
            path: path.into(),
        })
    };
    texts.iter().map(parse).collect()
}

impl Extract {
    pub fn find(&self, answer: &Incoming) -> Result<Option<Value>> {
        let path = &self.path;
        Ok(match self.kind.as_str() {
            "json" => parse_json(&answer.text()).and_then(|data| extract(&data, path)),
            "header" => answer
                .headers
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(path))
                .map(|(_, value)| json!(value)),
            "regex" => {
                let pattern = Regex::new(path)
                    .map_err(|_| format!("Unsupported regular expression: {path}"))?;
                let body = answer.text();
                // The part in brackets, or else everything
                pattern.captures(&body).and_then(|found| {
                    found
                        .get(1)
                        .filter(|part| !part.is_empty())
                        .or(found.get(0))
                        .map(|part| json!(part.as_str()))
                })
            }
            kind => return Err(format!("Can't find a value by {kind}")),
        })
    }
}

/// Shows which values are there, and gives them. They aren't shown, because they are often tokens.
pub fn print_extracts(extracts: &[Extract], answer: &Incoming) -> Result<Vec<(String, Value)>> {
    let mut values = Vec::new();
    for entry in extracts {
        let Extract { name, path, .. } = entry;
        let found = entry.find(answer)?;
        let (name_shown, path) = (clean(name), clean(path));
        let line = match &found {
            Some(_) => format!("{GREEN}✓{RESET} {name_shown}\n"),
            None => format!("{RED}✗ There is no {path} in the answer for {name_shown}{RESET}\n"),
        };
        let _ = anstream::stderr().write_all(line.as_bytes());
        values.extend(found.map(|value| (name.clone(), value)));
    }
    Ok(values)
}

fn build(arguments: &Arguments, settings: &Settings, variables: &Variables) -> Result<Outgoing> {
    let headers = arguments
        .headers
        .iter()
        .map(|header| parse_header(header))
        .collect::<Result<Vec<_>>>()?;
    let data = arguments.data.as_deref().map(read_data).transpose()?;
    let timeout = arguments.timeout.unwrap_or(settings.default_timeout);
    let mut request = fill(
        &arguments.method,
        &arguments.url,
        &headers,
        data.as_deref(),
        variables,
        timeout,
    )?;
    request.follow_redirects = !arguments.no_redirect;
    if !arguments.files.is_empty() {
        let parts = arguments.files.iter().map(|file| read_part(file));
        request.body = Some(Payload::Form(parts.collect::<Result<_>>()?));
        // The network call adds it with the form's boundary
        request.headers.remove("content-type");
    }
    Ok(request)
}

/// The text itself, or the content of the file after an @
pub fn read_data(data: &str) -> Result<String> {
    match data.strip_prefix('@') {
        Some(path) => fs::read_to_string(path).map_err(|error| format!("{path}: {error}")),
        None => Ok(data.into()),
    }
}

pub fn parse_header(header: &str) -> Result<(String, String)> {
    let parts = header
        .split_once(':')
        .map(|(name, value)| (name.trim(), value.trim()));
    let (name, value) = parts
        .filter(|(name, _)| !name.is_empty())
        .ok_or_else(|| format!("Write a header as \"Name: value\", not \"{header}\""))?;
    Ok((name.into(), value.into()))
}

/// Makes a request with its variables filled in
pub fn fill(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: Option<&str>,
    variables: &Variables,
    timeout: u64,
) -> Result<Outgoing> {
    let mut filled = BTreeMap::new();
    let body = body.map(|body| variables.fill(body)).transpose()?;
    if let Some(body) = &body {
        let is_json = serde_json::from_str::<IgnoredAny>(body).is_ok();
        filled.insert(
            "content-type".into(),
            if is_json {
                "application/json"
            } else {
                "text/plain"
            }
            .into(),
        );
    }
    for (name, value) in headers {
        filled.insert(name.to_lowercase(), variables.fill(value)?);
    }
    // A `#` in the url ends it, but one in a value must not cut off what comes after it
    let url = variables.fill(url.split('#').next().unwrap_or_default())?;
    Ok(Outgoing {
        method: clean_method(method)?,
        url: clean_url(&url.replace('#', "%23"))?,
        headers: filled,
        body: body.map(Payload::Text),
        timeout,
        follow_redirects: true,
        max_redirects: 5,
    })
}

pub fn read_part(file: &str) -> Result<Part> {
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
pub fn send_one(client: &Client, request: &Outgoing) -> Result<(Incoming, u64)> {
    let start = Instant::now();
    let answer = client.send(request)?;
    Ok((answer, start.elapsed().as_millis() as u64))
}

pub fn describe(answer: &Incoming, milliseconds: u64, with_headers: bool) -> String {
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
                .map(|(name, value)| format!("{GRAY}{name}:{RESET} {}\n", clean(value))),
        );
    }
    about
}

pub fn print_body(answer: &Incoming) -> Result<()> {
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

fn send_many(
    arguments: &Arguments,
    request: &Outgoing,
    cookies: &Option<Cookies>,
    certificates: &Certificates,
) -> Result<bool> {
    let what = || format!("Sending {} requests", arguments.concurrent);
    let results: Vec<Result<(Incoming, u64)>> = wait(&what, || {
        thread::scope(|scope| {
            // Each has its own connection and the same cookies
            let send = || {
                send_one(
                    &client(arguments.proxy.as_deref(), cookies.clone(), certificates)?,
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
        })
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
