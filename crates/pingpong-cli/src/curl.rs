//! Runs a curl command as it stands in some documentation, with `pingpong` in front of it

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Read, Write, stdin, stdout};
use std::path::Path;
use std::sync::LazyLock;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use clap::Args;
use pingpong_core::{
    Certificates, Client, Incoming, Outgoing, Part, Payload, Result, clean_method, clean_url,
};
use regex::Regex;

use crate::config::Settings;
use crate::send::{describe, print_body, read_part, send_one};
use crate::waiting::wait;
use crate::{RESET, USER_AGENT, YELLOW, history};

#[derive(Args)]
#[command(override_usage = "pingpong curl <everything after \"curl\">")]
pub struct Arguments {
    /// The url and the options of curl, exactly as they are
    #[arg(
        required = true,
        trailing_var_arg = true,
        allow_hyphen_values = true,
        value_name = "ARGUMENTS"
    )]
    all: Vec<String>,
}

/// The long names of the short options
const SHORT: [(char, &str); 26] = [
    ('A', "user-agent"),
    ('b', "cookie"),
    ('c', "cookie-jar"),
    ('d', "data"),
    ('e', "referer"),
    ('E', "cert"),
    ('F', "form"),
    ('f', "fail"),
    ('G', "get"),
    ('g', "globoff"),
    ('H', "header"),
    ('I', "head"),
    ('i', "include"),
    ('k', "insecure"),
    ('L', "location"),
    ('m', "max-time"),
    ('N', "no-buffer"),
    ('O', "remote-name"),
    ('o', "output"),
    ('S', "show-error"),
    ('s', "silent"),
    ('T', "upload-file"),
    ('u', "user"),
    ('v', "verbose"),
    ('X', "request"),
    ('x', "proxy"),
];
/// Options with a value
const WITH_VALUE: [&str; 24] = [
    "cacert",
    "cert",
    "key",
    "cookie",
    "data",
    "data-ascii",
    "data-binary",
    "data-raw",
    "data-urlencode",
    "form",
    "form-string",
    "header",
    "json",
    "max-redirs",
    "max-time",
    "oauth2-bearer",
    "output",
    "proxy",
    "referer",
    "request",
    "upload-file",
    "url",
    "user",
    "user-agent",
];
/// Options that change what is sent or shown
const FLAGS: [&str; 13] = [
    "compressed",
    "fail",
    "fail-with-body",
    "get",
    "globoff",
    "head",
    "include",
    "insecure",
    "location",
    "remote-name",
    "show-error",
    "silent",
    "verbose",
];
/// These are only about the connection or the display. Leaving them out doesn't change the request or the answer.
const UNUSED: [&str; 11] = [
    "http1.1",
    "http2",
    "no-buffer",
    "no-keepalive",
    "no-progress-meter",
    "progress-bar",
    "ssl-no-revoke",
    "tcp-nodelay",
    "tlsv1.2",
    "tlsv1.3",
    "tr-encoding",
];
const UNUSED_WITH_VALUE: [&str; 5] = [
    "connect-timeout",
    "keepalive-time",
    "retry",
    "retry-delay",
    "retry-max-time",
];

pub fn run(arguments: Arguments) -> Result<bool> {
    // `pingpong curl curl https://...` is easy to get when pasting
    let skipped = usize::from(arguments.all[0] == "curl");
    let command = Command::parse(&arguments.all[skipped..])?;
    let settings = Settings::load()?;
    let (request, files) = command.build(settings.default_timeout)?;
    let output = match &command.output {
        Some(path) => Some(path.clone()),
        None if command.has("remote-name") => {
            let path = request.url.split(['?', '#']).next().unwrap_or_default();
            let name = path
                .splitn(4, '/')
                .nth(3)
                .and_then(|path| path.rsplit('/').next())
                .filter(|name| !name.is_empty());
            Some(
                name.ok_or("The url has no file name for --remote-name")?
                    .to_string(),
            )
        }
        None => None,
    };

    let certificates = Certificates::read(
        command.cacert.as_deref().map(Path::new),
        command.cert.as_deref().map(Path::new),
        command.key.as_deref().map(Path::new),
    )?;
    let client = Client::new(
        USER_AGENT,
        command.proxy.as_deref(),
        None,
        command.has("insecure"),
        &certificates,
    )?;
    let send = || send_one(&client, &request);
    let (answer, milliseconds) = if command.has("silent") {
        send()?
    } else {
        wait(&|| "Sending".into(), send)?
    };
    if !command.has("silent") || command.has("verbose") {
        let _ = anstream::stderr()
            .write_all(describe(&answer, milliseconds, command.has("verbose")).as_bytes());
    }
    if let Err(problem) = history::add(&settings, &request, &files, &answer, milliseconds) {
        let _ = writeln!(anstream::stderr(), "{YELLOW}Note:{RESET} {problem}");
    }

    let is_failed = answer.status >= 400 && (command.has("fail") || command.has("fail-with-body"));
    let head = if command.has("include") || command.has("head") {
        head_of(&answer)
    } else {
        String::new()
    };
    let is_body_shown = !command.has("head") && (!is_failed || command.has("fail-with-body"));
    match output {
        // As in curl, this is the usual output
        Some(path) if path != "-" => {
            let body = if is_body_shown { &answer.body[..] } else { &[] };
            if is_body_shown || !head.is_empty() {
                let content = [head.as_bytes(), body].concat();
                fs::write(&path, &content).map_err(|error| format!("{path}: {error}"))?;
                if !command.has("silent") {
                    let _ = writeln!(
                        anstream::stderr(),
                        "Wrote {} bytes to {path}",
                        content.len()
                    );
                }
            }
        }
        _ => {
            stdout()
                .write_all(head.as_bytes())
                .map_err(|error| format!("Can't write the output: {error}"))?;
            if is_body_shown {
                print_body(&answer)?;
            }
        }
    }
    Ok(!is_failed)
}

fn head_of(answer: &Incoming) -> String {
    let mut head = format!("HTTP/1.1 {} {}\r\n", answer.status, answer.status_text);
    head.extend(
        answer
            .headers
            .iter()
            .map(|(name, value)| format!("{name}: {value}\r\n")),
    );
    head + "\r\n"
}

/// What a curl command says
#[derive(Default)]
struct Command {
    url: Option<String>,
    method: Option<String>,
    /// None removes a header that would be sent otherwise
    headers: Vec<(String, Option<String>)>,
    /// All data options together
    data: Option<Vec<u8>>,
    form: Vec<Part>,
    /// The form as it was written, for the history
    written: Vec<String>,
    login: Option<String>,
    timeout: Option<u64>,
    max_redirects: Option<u64>,
    proxy: Option<String>,
    output: Option<String>,
    cacert: Option<String>,
    cert: Option<String>,
    key: Option<String>,
    flags: BTreeSet<String>,
}

impl Command {
    fn has(&self, flag: &str) -> bool {
        self.flags.contains(flag)
    }

    fn parse(arguments: &[String]) -> Result<Self> {
        let mut command = Command::default();
        let mut rest = arguments.iter();
        while let Some(argument) = rest.next() {
            if let Some(name) = argument.strip_prefix("--") {
                let value = if WITH_VALUE.contains(&name) || UNUSED_WITH_VALUE.contains(&name) {
                    rest.next().cloned()
                } else {
                    None
                };
                command.set(name, value, argument)?;
            } else if let Some(letters) = argument
                .strip_prefix('-')
                .filter(|letters| !letters.is_empty())
            {
                // Several can be together, and the last one can have its value attached: -sSLXPOST
                for (place, letter) in letters.char_indices() {
                    let shown = format!("-{letter}");
                    let name = match (SHORT.iter().find(|(short, _)| *short == letter), letter) {
                        (Some((_, name)), _) => name,
                        (None, '#') => "progress-bar",
                        _ => return Err(unsupported(&shown)),
                    };
                    if WITH_VALUE.contains(&name) {
                        let attached = &letters[place + letter.len_utf8()..];
                        let value = if attached.is_empty() {
                            rest.next().cloned()
                        } else {
                            Some(attached.to_string())
                        };
                        command.set(name, value, &shown)?;
                        break;
                    }
                    command.set(name, None, &shown)?;
                }
            } else {
                command.set("url", Some(argument.clone()), argument)?;
            }
        }
        Ok(command)
    }

    /// `shown` is the option as the person wrote it
    fn set(&mut self, name: &str, value: Option<String>, shown: &str) -> Result<()> {
        if FLAGS.contains(&name) {
            self.flags.insert(name.into());
            return Ok(());
        }
        if UNUSED.contains(&name) {
            return Ok(());
        }
        if !WITH_VALUE.contains(&name) && !UNUSED_WITH_VALUE.contains(&name) {
            return Err(unsupported(shown));
        }
        let value = value.ok_or_else(|| format!("{shown} needs a value"))?;
        match name {
            "url" if self.url.is_some() => return Err(format!("Only one url at a time is supported, and {value} is another one")),
            "url" => self.url = Some(value),
            "request" => self.method = Some(value),
            "header" => self.add_header(&value)?,
            "user-agent" | "referer" => self.headers.push((name.into(), Some(value))),
            "oauth2-bearer" => self.headers.push(("authorization".into(), Some(format!("Bearer {value}")))),
            "cookie" if value.contains('=') => self.headers.push(("cookie".into(), Some(value))),
            "cookie" => return Err("Reading cookies from a file isn't supported. `pingpong send` keeps cookies by itself.".into()),
            "user" if value.contains(':') => self.login = Some(value),
            "user" => return Err(format!("Write the password too: {shown} {value}:password")),
            "data" | "data-ascii" => {
                let mut content = read_value(&value)?;
                if value.starts_with('@') {
                    // curl leaves these out of a file, unless it is --data-binary
                    content.retain(|byte| !b"\r\n\0".contains(byte));
                }
                self.add_data(content, b"&");
            }
            "data-raw" => self.add_data(value.into(), b"&"),
            "data-binary" => self.add_data(read_value(&value)?, b"&"),
            "data-urlencode" => self.add_data(encode_value(&value)?.into(), b"&"),
            "json" => {
                self.flags.insert(name.into());
                self.add_data(read_value(&value)?, b"");
            }
            "upload-file" => {
                self.flags.insert(name.into());
                self.data = Some(if value == "-" { read_input()? } else { read_file(&value)? });
            }
            "form" | "form-string" => {
                self.form.push(parse_field(&value, name == "form")?);
                self.written.push(value);
            }
            "max-time" => {
                let seconds: Option<f64> = value.parse().ok().filter(|seconds: &f64| *seconds >= 0.0);
                self.timeout = Some((seconds.ok_or_else(|| format!("{shown} needs a number of seconds"))? * 1000.0) as u64);
            }
            // -1 is no limit
            "max-redirs" => self.max_redirects = Some(if value == "-1" { u64::MAX } else { value.parse().map_err(|_| format!("{shown} needs a number"))? }),
            "proxy" => self.proxy = Some(with_scheme(value)),
            "output" => self.output = Some(value),
            "cacert" => self.cacert = Some(value),
            "cert" => self.cert = Some(value),
            "key" => self.key = Some(value),
            _ => {}
        }
        Ok(())
    }

    fn add_header(&mut self, header: &str) -> Result<()> {
        if let Some(path) = header.strip_prefix('@') {
            let text = String::from_utf8_lossy(&read_file(path)?).into_owned();
            return text
                .lines()
                .filter(|line| !line.trim().is_empty())
                .try_for_each(|line| self.add_header(line));
        }
        let (name, value) = match (header.split_once(':'), header.strip_suffix(';')) {
            (Some((name, value)), _) => {
                (name, Some(value.trim()).filter(|value| !value.is_empty()))
            }
            // This is how curl sends a header without a value
            (None, Some(name)) => (name, Some("")),
            _ => {
                return Err(format!(
                    "Write a header as \"Name: value\", not \"{header}\""
                ));
            }
        };
        self.headers
            .push((name.trim().to_lowercase(), value.map(String::from)));
        Ok(())
    }

    fn add_data(&mut self, more: Vec<u8>, between: &[u8]) {
        match &mut self.data {
            Some(data) => {
                data.extend(between);
                data.extend(more);
            }
            None => self.data = Some(more),
        }
    }

    /// Gives the request, and its form as it was written
    fn build(&self, default_timeout: u64) -> Result<(Outgoing, Vec<String>)> {
        let mut url = with_scheme(self.url.clone().ok_or("The curl command has no url")?);
        // curl makes several urls of these, and a forgotten {id} is a mistake in any case
        static SEVERAL: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"\{[^{}]*\}|\[[0-9A-Za-z]+-[0-9A-Za-z]+(:[0-9]+)?\]").unwrap()
        });
        if let Some(found) = SEVERAL.find(&url).filter(|_| !self.has("globoff")) {
            return Err(format!(
                "Replace {} in the url with a real value, or add --globoff to send it as it is",
                found.as_str()
            ));
        }
        let mut data = self.data.clone();
        if data.is_some() && !self.form.is_empty() {
            return Err("A request can't have both data and a form".into());
        }
        if self.has("get")
            && let Some(data) = data.take()
        {
            let query = String::from_utf8(data).map_err(|_| "The data for the url isn't text")?;
            let (address, fragment) = url
                .split_once('#')
                .map_or((url.as_str(), String::new()), |(address, rest)| {
                    (address, format!("#{rest}"))
                });
            let sign = if address.contains('?') { "&" } else { "?" };
            url = format!("{address}{sign}{query}{fragment}");
        }

        let mut headers: BTreeMap<String, String> = BTreeMap::new();
        for (name, value) in &self.headers {
            match (headers.get_mut(name), value) {
                (Some(before), Some(value)) => {
                    *before += &format!("{}{value}", if name == "cookie" { "; " } else { ", " })
                }
                (None, Some(value)) => drop(headers.insert(name.clone(), value.clone())),
                (_, None) => {}
            }
        }
        // What curl adds, unless the command has its own header or removes it
        let mut add = |name: &str, value: String| {
            if !self.headers.iter().any(|(other, _)| other == name) {
                headers.insert(name.into(), value);
            }
        };
        if self.has("json") {
            add("content-type", "application/json".into());
            add("accept", "application/json".into());
        } else if data.is_some() && !self.has("upload-file") {
            add("content-type", "application/x-www-form-urlencoded".into());
        }
        if let Some(login) = &self.login {
            add(
                "authorization",
                format!("Basic {}", BASE64_STANDARD.encode(login)),
            );
        }
        if self.has("compressed") {
            // A browser's list can have kinds that can't be read here, so the usual one is sent
            headers.remove("accept-encoding");
        }
        // It follows from the body, and a form has a new boundary each time
        headers.remove("content-length");
        if !self.form.is_empty() {
            headers.remove("content-type");
        }

        let default_method = if self.has("head") {
            "HEAD"
        } else if self.has("upload-file") {
            "PUT"
        } else if data.is_some() || !self.form.is_empty() {
            "POST"
        } else {
            "GET"
        };
        let body = match data {
            _ if !self.form.is_empty() => Some(Payload::Form(self.form.clone())),
            Some(data) => Some(
                String::from_utf8(data)
                    .map_or_else(|error| Payload::Bytes(error.into_bytes()), Payload::Text),
            ),
            None => None,
        };
        let request = Outgoing {
            method: clean_method(self.method.as_deref().unwrap_or(default_method))?,
            url: clean_url(&url)?,
            headers,
            body,
            timeout: self.timeout.unwrap_or(default_timeout),
            follow_redirects: self.has("location"),
            max_redirects: self.max_redirects.unwrap_or(50),
        };
        Ok((request, self.written.clone()))
    }
}

fn unsupported(option: &str) -> String {
    format!("The curl option {option} isn't supported, so nothing was sent")
}

fn with_scheme(url: String) -> String {
    if url.contains("://") {
        url
    } else {
        format!("http://{url}")
    }
}

fn read_file(path: &str) -> Result<Vec<u8>> {
    fs::read(path).map_err(|error| format!("{path}: {error}"))
}

fn read_input() -> Result<Vec<u8>> {
    let mut content = Vec::new();
    stdin()
        .read_to_end(&mut content)
        .map_err(|error| error.to_string())?;
    Ok(content)
}

/// The text itself, or after an @ the content of a file, or of the input for @-
fn read_value(value: &str) -> Result<Vec<u8>> {
    match value.strip_prefix('@') {
        Some("-") => read_input(),
        Some(path) => read_file(path),
        None => Ok(value.into()),
    }
}

/// `text`, `=text`, `name=text`, `@file` or `name@file`. Only the text or the file is encoded.
fn encode_value(value: &str) -> Result<String> {
    let (name, content) = match value.find(['=', '@']) {
        Some(place) if value[place..].starts_with('=') => {
            (&value[..place], value.as_bytes()[place + 1..].to_vec())
        }
        Some(place) => (&value[..place], read_value(&value[place..])?),
        None => ("", value.into()),
    };
    let encode = |byte: u8| match byte {
        b'-' | b'_' | b'.' | b'~' => (byte as char).to_string(),
        b' ' => "+".into(),
        _ if byte.is_ascii_alphanumeric() => (byte as char).to_string(),
        _ => format!("%{byte:02X}"),
    };
    let content: String = content.into_iter().map(encode).collect();
    Ok(if name.is_empty() {
        content
    } else {
        format!("{name}={content}")
    })
}

/// `name=text`, `name=@file` or `name=<file`, the last ones also with `;type=` and `;filename=`
fn parse_field(field: &str, has_options: bool) -> Result<Part> {
    let (name, written) = field
        .split_once('=')
        .ok_or_else(|| format!("Write a form field as name=value, not {field}"))?;
    let mut part = Part {
        name: name.into(),
        file_name: None,
        content_type: None,
        content: written.into(),
    };
    if !has_options {
        return Ok(part);
    }
    let mut value = written;
    let mut file_name = None;
    while let Some((before, option)) = value.rsplit_once(';') {
        match option.trim_start().split_once('=') {
            Some(("type", kind)) => part.content_type = Some(kind.into()),
            Some(("filename", name)) => file_name = Some(name.trim_matches('"').to_string()),
            _ => break,
        }
        value = before;
    }
    if let Some(path) = value.strip_prefix('@') {
        let file = read_part(&format!("{name}=@{}", path.trim_matches('"')))?;
        part.content = file.content;
        part.content_type = part.content_type.or(file.content_type);
        part.file_name = file.file_name;
    } else if let Some(path) = value.strip_prefix('<') {
        part.content = read_file(path.trim_matches('"'))?;
    } else {
        part.content = value.into();
    }
    part.file_name = file_name.or(part.file_name);
    Ok(part)
}
