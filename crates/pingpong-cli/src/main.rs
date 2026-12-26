//! Reads the command, lets `pingpong-core` do the work, and prints what came out

mod checks;
mod collection;
mod config;
mod cookies;
mod curl;
mod env;
mod history;
mod interactive;
mod json_path;
mod load;
mod run;
mod send;
mod store;
mod waiting;

use std::io::{Write, stdin};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use pingpong_core::{Client, Cookies, Result};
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
            let _ = writeln!(anstream::stderr(), "{RED}Error:{RESET} {problem}");
            ExitCode::FAILURE
        }
    }
}

const USER_AGENT: &str = concat!("pingpong/", env!("CARGO_PKG_VERSION"));

fn client(proxy: Option<&str>, cookies: Option<Cookies>) -> Result<Client> {
    Client::new(USER_AGENT, proxy, cookies, false)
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
