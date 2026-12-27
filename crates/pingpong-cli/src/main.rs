//! Reads the command, lets `pingpong-core` do the work, and prints what came out

mod checks;
mod collection;
mod config;
mod cookies;
mod curl;
mod data;
mod env;
mod history;
mod interactive;
mod json_path;
mod junit;
mod load;
mod run;
mod send;
mod store;
mod waiting;

use std::io::{Write, stdin};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use pingpong_core::{Certificates, Client, Cookies, Result};
use serde_json::Value;

/// Sends requests to an API and checks what comes back
#[derive(Parser)]
#[command(name = "pingpong", version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Send one request and print the answer
    Send(send::Arguments),
    /// Run a curl command as it is, such as one from the documentation of an API
    Curl(curl::Arguments),
    /// Ask for the parts of a request one by one, and send it
    #[command(visible_alias = "i")]
    Request,
    /// Send many requests and measure how long the answers take
    Load(load::Arguments),
    /// Run a PingPong project, or one of its suites
    Run(run::Arguments),
    #[command(flatten)]
    Collection(collection::Command),
    #[command(flatten)]
    Env(env::Command),
    #[command(flatten)]
    Cookies(cookies::Command),
    /// Show the last requests of `send`
    #[command(visible_alias = "h")]
    History(history::Arguments),
    /// Show or change the settings
    Config(config::Arguments),
}

/// Exits with 0 only when everything worked and passed. A mistyped command ends with 2, in `parse`.
fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Command::Send(arguments) => send::send(arguments),
        Command::Curl(arguments) => curl::run(arguments),
        Command::Request => interactive::ask().and_then(send::send),
        Command::Load(arguments) => load::run(arguments),
        Command::Run(arguments) => run::run(arguments),
        Command::Collection(command) => collection::run(command),
        Command::Env(command) => env::run(command),
        Command::Cookies(command) => cookies::run(command),
        Command::History(arguments) => history::run(arguments),
        Command::Config(arguments) => config::run(arguments),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(problem) => {
            let problem = clean(&problem);
            let _ = writeln!(anstream::stderr(), "{RED}Error:{RESET} {problem}");
            ExitCode::FAILURE
        }
    }
}

const USER_AGENT: &str = concat!("pingpong/", env!("CARGO_PKG_VERSION"));

fn client(
    proxy: Option<&str>,
    cookies: Option<Cookies>,
    certificates: &Certificates,
) -> Result<Client> {
    Client::new(USER_AGENT, proxy, cookies, false, certificates)
}

/// The options for certificates of your own, the same in every command that sends
#[derive(Args, Default)]
struct CertificateArguments {
    /// Also trust the certificates in this PEM file, such as the one of your company
    #[arg(long, value_name = "FILE")]
    cacert: Option<PathBuf>,
    /// Your own certificate in PEM form, for a server that asks for one
    #[arg(long, value_name = "FILE")]
    cert: Option<PathBuf>,
    /// The key of --cert in PEM form. Without it, the key is in the same file.
    #[arg(long, value_name = "FILE", requires = "cert")]
    key: Option<PathBuf>,
}

impl CertificateArguments {
    fn read(&self) -> Result<Certificates> {
        Certificates::read(
            self.cacert.as_deref(),
            self.cert.as_deref(),
            self.key.as_deref(),
        )
    }
}

/// Text from a file or a server, made safe to print: it can't start a line, send codes to the terminal, or be
/// read by GitHub as a command
fn clean(text: &str) -> String {
    let text = text.replace(char::is_control, " ").replace("##[", "## [");
    match text.trim_start().starts_with("::") {
        true => text.replacen("::", ": :", 1),
        false => text,
    }
}

/// The same for the body of an answer, whose lines and tabs stay
fn clean_lines(text: &str) -> String {
    let clean_line = |line: &str| line.split('\t').map(clean).collect::<Vec<_>>().join("\t");
    text.lines().map(clean_line).collect::<Vec<_>>().join("\n")
}

fn color_of(status: u64) -> &'static str {
    match status {
        200..300 => GREEN,
        400.. => RED,
        _ => YELLOW,
    }
}

/// What a check found. It is written as JSON, so that the text "7" doesn't look like the number 7.
fn shorten(found: Option<&Value>) -> String {
    let found = found.map_or("nothing".into(), Value::to_string);
    match found.char_indices().nth(100) {
        Some((end, _)) => format!("{}...", &found[..end]),
        None => found,
    }
}

// anstream removes these when the output isn't a terminal, or when NO_COLOR is set
const RED: &str = "\x1b[31m";
const GREEN: &str = "\x1b[32m";
const YELLOW: &str = "\x1b[33m";
const GRAY: &str = "\x1b[90m";
const RESET: &str = "\x1b[0m";

/// Unlike `println!`, this doesn't crash when the reader stops early, as `head` does
fn print(text: &str) -> Result<()> {
    anstream::stdout()
        .write_all(text.as_bytes())
        .map_err(|error| format!("Can't write the output: {error}"))
}

/// Asks before something is deleted. Without anyone to answer, nothing is.
fn confirm(question: &str) -> Result<bool> {
    let _ = write!(anstream::stderr(), "{question} (y/N) ");
    let mut answer = String::new();
    match stdin().read_line(&mut answer) {
        Ok(0) | Err(_) => Err("Nobody answered, so nothing was deleted".into()),
        Ok(_) => Ok(["y", "yes"].contains(&answer.trim().to_lowercase().as_str())),
    }
}
