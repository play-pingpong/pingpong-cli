//! The collections of this computer. A PingPong project is a folder instead, for `run`.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{BuildHasher, Hasher, RandomState};
use std::io::{IsTerminal, Write, stdout};
use std::time::Duration;

use clap::{Args, Subcommand};
use pingpong_core::{Client, Cookies, Outgoing, Result, clean_url};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::checks::check;
use crate::config::Settings;
use crate::env::{Environments, Variables, as_text, names};
use crate::load::Plan;
use crate::send::{
    Extract, describe, fill, parse_extracts, parse_header, print_checks, print_extracts, read_data,
    send_one,
};
use crate::waiting::wait;
use crate::{
    CertificateArguments, GRAY, RESET, YELLOW, clean, clean_lines, client, confirm, print, store,
};

#[derive(Subcommand)]
pub enum Command {
    /// List the collections
    #[command(name = "collection", visible_alias = "col")]
    List,
    /// Create a collection
    #[command(name = "collection:create")]
    Create {
        name: String,
        /// Goes before every url that doesn't start with http
        #[arg(short = 'u', long, value_name = "URL")]
        base_url: Option<String>,
    },
    /// Add a request to a collection, or replace the one with this name
    #[command(name = "collection:add")]
    Add(AddArguments),
    /// Send the requests of a collection in order, until one fails
    #[command(name = "collection:run")]
    Run(RunArguments),
    /// Write a collection to a file
    #[command(name = "collection:export")]
    Export { name: String, file: String },
    /// Read a collection from a file
    #[command(name = "collection:import")]
    Import { file: String },
    /// Delete a collection
    #[command(name = "collection:delete")]
    Delete { name: String },
}

#[derive(Args)]
pub struct AddArguments {
    collection: String,
    name: String,
    /// GET, POST or any other method
    #[arg(short, long)]
    method: String,
    /// The url, or what comes after the one of the collection
    #[arg(short, long)]
    url: String,
    /// Headers, such as "Accept: text/plain"
    #[arg(short = 'H', long = "header", value_name = "NAME: VALUE", num_args = 1..)]
    headers: Vec<String>,
    /// The body, or @ and the path of a file with it
    #[arg(short, long, allow_hyphen_values = true)]
    data: Option<String>,
    /// Values for the next requests, such as token=$.token
    #[arg(short, long, value_name = "NAME=PATH", num_args = 1..)]
    extract: Vec<String>,
    /// Checks of the answer, such as "status == 200"
    #[arg(short = 'a', long = "assert", value_name = "CHECK", num_args = 1..)]
    checks: Vec<String>,
}

#[derive(Args)]
pub struct RunArguments {
    /// The name of a collection, or a file with --file
    collection: String,
    /// Send only this request
    request: Option<String>,
    /// The environment to use instead of the one in use. With --file, none is used without this.
    #[arg(short, long)]
    env: Option<String>,
    /// Read the collection from a file that collection:export wrote
    #[arg(short, long)]
    file: bool,
    /// Also print the headers of the answers
    #[arg(long)]
    show_headers: bool,
    /// Let several users run it again and again, and measure how long the answers take
    #[arg(long)]
    load: bool,
    /// How many times to run it. Without it 10, or as often as fits in --duration.
    #[arg(short = 'n', long, requires = "load")]
    requests: Option<u64>,
    /// How many users run it at the same time
    #[arg(short, long, requires = "load", default_value_t = 5, value_parser = clap::value_parser!(u64).range(1..))]
    concurrency: u64,
    /// Seconds after which no user starts again
    #[arg(short, long, requires = "load")]
    duration: Option<u64>,
    /// Write the results to a file as JSON
    #[arg(short, long, value_name = "FILE", requires = "load")]
    output: Option<String>,
    #[command(flatten)]
    certificates: CertificateArguments,
}

#[derive(Default, Deserialize, Serialize)]
struct Collections {
    #[serde(default)]
    collections: BTreeMap<String, Collection>,
    #[serde(flatten)]
    other: Map<String, Value>,
}

#[derive(Default, Deserialize, Serialize)]
struct Collection {
    #[serde(default)]
    id: String,
    name: String,
    /// Read one by one, so that a wrong one doesn't stop the other commands
    #[serde(default)]
    requests: Vec<Value>,
    #[serde(default, rename = "baseURL", skip_serializing_if = "Option::is_none")]
    base_url: Option<String>,
    #[serde(flatten)]
    other: Map<String, Value>,
}

#[derive(Deserialize)]
struct Request {
    method: String,
    url: String,
    headers: Option<Map<String, Value>>,
    body: Option<String>,
    extracts: Option<Vec<Value>>,
    assertions: Option<Vec<Value>>,
}

impl Collections {
    fn load() -> Result<Self> {
        store::load("collections")
    }

    fn save(&self) -> Result<()> {
        store::save("collections", self)
    }

    fn get(&mut self, name: &str) -> Result<&mut Collection> {
        self.collections
            .get_mut(name)
            .ok_or_else(|| format!("There is no collection '{name}'"))
    }
}

fn new_id() -> String {
    format!("{:x}", RandomState::new().build_hasher().finish())
}

pub fn run(command: Command) -> Result<bool> {
    match command {
        Command::List => list(),
        Command::Create { name, base_url } => create(name, base_url),
        Command::Add(arguments) => add(arguments),
        Command::Run(arguments) => return send_all(&arguments),
        Command::Export { name, file } => {
            store::write(&file, Collections::load()?.get(&name)?)?;
            print(&format!("Wrote '{name}' to {file}\n"))
        }
        Command::Import { file } => {
            let collection: Collection = store::read(&file)?;
            let name = collection.name.clone();
            let about = describe_import(&collection);
            let mut all = Collections::load()?;
            let before = all.collections.insert(name.clone(), collection);
            all.save()?;
            print(&format!(
                "{} '{}'\n{about}",
                if before.is_some() {
                    "Replaced"
                } else {
                    "Added"
                },
                clean(&name)
            ))
        }
        Command::Delete { name } => {
            let mut all = Collections::load()?;
            all.get(&name)?;
            if !confirm(&format!("Delete the collection '{name}'?"))? {
                return print("Nothing was deleted\n").map(|()| true);
            }
            all.collections.remove(&name);
            all.save()?;
            print(&format!("Deleted '{name}'\n"))
        }
    }?;
    Ok(true)
}

fn list() -> Result<()> {
    let all = Collections::load()?;
    if all.collections.is_empty() {
        return print(
            "There are no collections yet. Create one with: pingpong collection:create shop\n",
        );
    }
    all.collections.iter().try_for_each(|(name, collection)| {
        let count = collection.requests.len();
        print(&format!(
            "{} {GRAY}({count} {}){RESET}\n",
            clean(name),
            if count == 1 { "request" } else { "requests" }
        ))
    })
}

fn create(name: String, base_url: Option<String>) -> Result<()> {
    let mut all = Collections::load()?;
    // A script that starts with this must not empty what is there
    let text = if let Some(collection) = all.collections.get_mut(&name) {
        collection.base_url = base_url.or(collection.base_url.take());
        format!("'{name}' exists already, and its requests stay\n")
    } else {
        let collection = Collection {
            id: new_id(),
            name: name.clone(),
            base_url,
            ..Collection::default()
        };
        all.collections.insert(name.clone(), collection);
        format!("Created '{name}'\n")
    };
    all.save()?;
    print(&text)
}

fn add(arguments: AddArguments) -> Result<()> {
    let AddArguments {
        collection, name, ..
    } = &arguments;
    let headers = arguments
        .headers
        .iter()
        .map(|header| parse_header(header))
        .collect::<Result<Vec<_>>>()?;
    let mut request = json!({ "id": new_id(), "name": name, "method": arguments.method.to_uppercase(), "url": arguments.url });
    if !headers.is_empty() {
        request["headers"] = headers
            .into_iter()
            .map(|(name, value)| (name, json!(value)))
            .collect::<Map<_, _>>()
            .into();
    }
    if let Some(data) = &arguments.data {
        request["body"] = json!(read_data(data)?);
    }
    if !arguments.extract.is_empty() {
        request["extracts"] = json!(parse_extracts(&arguments.extract)?);
    }
    if !arguments.checks.is_empty() {
        request["assertions"] = json!(arguments.checks);
    }
    let mut all = Collections::load()?;
    let requests = &mut all.get(collection)?.requests;
    let text = match requests.iter_mut().find(|other| other["name"] == **name) {
        Some(other) => {
            *other = request;
            format!("Replaced '{name}' in '{collection}'\n")
        }
        None => {
            requests.push(request);
            format!("Added '{name}' to '{collection}'\n")
        }
    };
    all.save()?;
    print(&text)
}

/// Which servers the requests go to and which variables they use, so that the person sees it before running the
/// file of a stranger. Variables are filled in from the environment, and so could be sent anywhere.
fn describe_import(collection: &Collection) -> String {
    let (mut servers, mut variables) = (BTreeSet::new(), BTreeSet::new());
    let requests = collection.requests.iter();
    for request in requests.filter_map(|request| Request::deserialize(request).ok()) {
        let url = full_url(&request.url, collection.base_url.as_deref());
        servers.insert(clean(&server_of(&url)));
        let headers = request.headers.iter().flat_map(Map::values).map(as_text);
        let checks = request.assertions.iter().flatten().map(as_text);
        let body = request.body.clone();
        for text in [url].into_iter().chain(headers).chain(checks).chain(body) {
            variables.extend(names(&text).map(String::from));
        }
    }
    let list = |values: BTreeSet<String>| values.into_iter().collect::<Vec<_>>().join(", ");
    let mut about = String::new();
    if !servers.is_empty() {
        about += &format!("Its requests go to: {}\n", list(servers));
    }
    if !variables.is_empty() {
        about += &format!("They use these variables: {}\n", list(variables));
    }
    about
}

/// The scheme and host of a url, also when it still has variables
fn server_of(url: &str) -> String {
    // Written as it will be sent, unless a variable has to be kept as it is
    let url = clean_url(url)
        .ok()
        .filter(|_| !url.contains(['{', '$']))
        .unwrap_or_else(|| url.into());
    let (scheme, rest) = url
        .split_once("://")
        .map_or((None, url.as_str()), |(scheme, rest)| (Some(scheme), rest));
    let host = rest.split(['/', '\\', '?', '#']).next().unwrap_or_default();
    let host = host.rsplit('@').next().unwrap_or_default();
    match scheme {
        Some(scheme) => format!("{scheme}://{host}"),
        None => host.into(),
    }
}

fn full_url(url: &str, base_url: Option<&str>) -> String {
    let base_url = base_url
        .filter(|_| !url.starts_with("http"))
        .unwrap_or_default();
    format!("{base_url}{url}")
}

fn send_all(arguments: &RunArguments) -> Result<bool> {
    let name = &arguments.collection;
    let collection = if arguments.file {
        store::read(name)?
    } else {
        std::mem::take(Collections::load()?.get(name)?)
    };
    let is_filled = |key: &&str| {
        collection
            .other
            .get(*key)
            .is_some_and(|value| ![json!(null), json!([]), json!({})].contains(value))
    };
    let unused: Vec<&str> = ["folders", "headers", "assertions"]
        .into_iter()
        .filter(is_filled)
        .collect();
    if !unused.is_empty() {
        let _ = writeln!(
            anstream::stderr(),
            "{YELLOW}Note:{RESET} The {} of this collection aren't used here",
            unused.join(", ")
        );
    }

    let is_wanted = |request: &&Value| {
        arguments
            .request
            .as_ref()
            .is_none_or(|wanted| request["name"] == **wanted)
    };
    let requests: Vec<&Value> = collection.requests.iter().filter(is_wanted).collect();
    if requests.is_empty() {
        return Err(match &arguments.request {
            Some(wanted) => format!("There is no request '{wanted}' in '{}'", collection.name),
            None => format!("There are no requests in '{}'", collection.name),
        });
    }
    let timeout = Settings::load()?.default_timeout;
    // A file can be from a stranger, so it only gets the variables of an environment that is named
    let mut variables = if arguments.file && arguments.env.is_none() {
        Variables::default()
    } else {
        Environments::load()?.variables(arguments.env.as_deref())?
    };
    let base_url = collection.base_url.as_deref();
    if arguments.load {
        return send_many(arguments, &requests, base_url, &variables, timeout);
    }
    // The requests share cookies, and each run starts without
    let certificates = arguments.certificates.read()?;
    let client = client(None, Some(Cookies::default()), &certificates)?;
    let mut is_passed = true;
    for request in requests {
        let name = as_text(&request["name"]);
        let _ = writeln!(anstream::stderr(), "\n{}", clean(&name));
        match send_saved(
            &client,
            request,
            base_url,
            &mut variables,
            timeout,
            arguments.show_headers,
        ) {
            Ok(Outcome::Passed) => {}
            // The next ones may not need the value that is missing
            Ok(Outcome::Incomplete) => is_passed = false,
            Ok(Outcome::Failed) => {
                return Err(format!(
                    "'{name}' failed, so the ones after it weren't sent"
                ));
            }
            Err(problem) => return Err(format!("{name}: {problem}")),
        }
    }
    Ok(is_passed)
}

enum Outcome {
    Passed,
    /// A value wasn't in the answer
    Incomplete,
    Failed,
}

/// What users do in a load test: the whole collection from the start, until something fails
fn send_many(
    arguments: &RunArguments,
    requests: &[&Value],
    base_url: Option<&str>,
    variables: &Variables,
    timeout: u64,
) -> Result<bool> {
    let plan = Plan {
        turns: arguments
            .requests
            .or(arguments.duration.is_none().then_some(10)),
        duration: arguments.duration.map(Duration::from_secs),
        users: arguments.concurrency,
        ramp_up: Duration::ZERO,
        rate: None,
        certificates: arguments.certificates.read()?,
    };
    plan.run(false, arguments.output.as_deref(), &|client, tally| {
        client.forget_cookies();
        let mut variables = variables.clone();
        for request in requests {
            let label = format!("{}: ", as_text(&request["name"]));
            let Prepared {
                outgoing,
                checks,
                extracts,
            } = match prepare(request, base_url, &variables, timeout) {
                Ok(prepared) => prepared,
                Err(problem) => return tally.reject(format!("{label}{problem}")),
            };
            let Some((answer, milliseconds)) = tally.send(client, &outgoing, &label) else {
                return;
            };
            if checks.is_empty() && !tally.expect_success(&answer, &label) {
                return;
            }
            if let Some(text) = checks
                .iter()
                .find(|text| check(text, &answer, milliseconds).is_err())
            {
                return tally.fail(format!("{label}the check \"{text}\" failed"));
            }
            for entry in &extracts {
                match entry.find(&answer) {
                    Ok(Some(value)) => drop(
                        variables
                            .values
                            .insert(entry.name.clone(), json!(as_text(&value))),
                    ),
                    Ok(None) => {
                        return tally
                            .fail(format!("{label}there is no {} in the answer", entry.path));
                    }
                    Err(problem) => return tally.fail(format!("{label}{problem}")),
                }
            }
        }
    })
}

/// A saved request with its variables filled in
struct Prepared {
    outgoing: Outgoing,
    checks: Vec<String>,
    extracts: Vec<Extract>,
}

fn prepare(
    request: &Value,
    base_url: Option<&str>,
    variables: &Variables,
    timeout: u64,
) -> Result<Prepared> {
    let request: Request = serde_json::from_value(request.clone())
        .map_err(|error| format!("It can't be read: {error}"))?;
    let url = full_url(&request.url, base_url);
    let headers: Vec<(String, String)> = request
        .headers
        .into_iter()
        .flatten()
        .map(|(name, value)| {
            let value = match &value {
                Value::Array(all) => all.iter().map(as_text).collect::<Vec<_>>().join(", "),
                other => as_text(other),
            };
            (name, value)
        })
        .collect();
    let outgoing = fill(
        &request.method,
        &url,
        &headers,
        request.body.as_deref().filter(|body| !body.is_empty()),
        variables,
        timeout,
    )?;
    let extracts = request
        .extracts
        .into_iter()
        .flatten()
        .map(read_extract)
        .collect::<Result<Vec<_>>>()?;

    let checks = request
        .assertions
        .into_iter()
        .flatten()
        .map(|check| match check {
            Value::String(text) => variables.fill(&text),
            other => Err(format!(
                "This check isn't written as text, which is not supported: {other}"
            )),
        });
    Ok(Prepared {
        outgoing,
        checks: checks.collect::<Result<_>>()?,
        extracts,
    })
}

fn send_saved(
    client: &Client,
    request: &Value,
    base_url: Option<&str>,
    variables: &mut Variables,
    timeout: u64,
    with_headers: bool,
) -> Result<Outcome> {
    let Prepared {
        outgoing,
        checks,
        extracts,
    } = prepare(request, base_url, variables, timeout)?;
    let (answer, milliseconds) = wait(&|| "Sending".into(), || send_one(client, &outgoing))?;
    let _ = anstream::stderr().write_all(describe(&answer, milliseconds, with_headers).as_bytes());
    // Not exactly as it came, like `send` does: this is a log of several answers, and a pipeline reads commands in it
    let shown = match (
        serde_json::from_slice::<Value>(&answer.body),
        str::from_utf8(&answer.body),
    ) {
        (Ok(value), _) if stdout().is_terminal() => format!("{value:#}"),
        (_, Ok(text)) => clean_lines(text),
        _ => "The answer isn't text.".into(),
    };
    print(&format!("{shown}\n"))?;
    if !print_checks(&checks, &answer, milliseconds) {
        return Ok(Outcome::Failed);
    }
    let values = print_extracts(&extracts, &answer)?;
    let is_complete = values.len() == extracts.len();
    variables.values.extend(
        values
            .into_iter()
            .map(|(name, value)| (name, json!(as_text(&value)))),
    );
    Ok(if is_complete {
        Outcome::Passed
    } else {
        Outcome::Incomplete
    })
}

/// In a file written by hand, it can also be the short form `name=$.path`
fn read_extract(entry: Value) -> Result<Extract> {
    match entry {
        Value::String(text) => Ok(parse_extracts(&[text])?.remove(0)),
        other => serde_json::from_value(other)
            .map_err(|error| format!("A value to extract can't be read: {error}")),
    }
}
