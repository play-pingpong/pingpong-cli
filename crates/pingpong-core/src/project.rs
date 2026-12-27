use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;
use serde::Deserialize;
use serde::de::{DeserializeOwned, Deserializer};
use serde_json::{Map, Value};

use crate::{Assertion, Result};

// OpenCollection 1.0.0 files, limited to the fields PingPong uses. Fields that can hold something
// unsupported stay a `Value`, so that they are only an error for the requests that use them.

/// A key with nothing after it, such as `runtime:`, is the same as no key
fn or_default<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(
    data: D,
) -> std::result::Result<T, D::Error> {
    Option::deserialize(data).map(Option::unwrap_or_default)
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Field {
    pub name: String,
    pub value: String,
    #[serde(default)]
    pub disabled: bool,
}

#[derive(Debug, Deserialize)]
pub struct Parameter {
    pub name: String,
    pub value: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub disabled: bool,
}

#[derive(Debug, Deserialize)]
pub struct ProjectVariable {
    pub name: String,
    pub value: Option<Value>,
    #[serde(default)]
    pub secret: bool,
    #[serde(default)]
    pub disabled: bool,
}

/// One part of a form with files. The value of a file is its path in the project folder, or several.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FormField {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub value: Value,
    pub content_type: Option<String>,
    #[serde(default)]
    pub disabled: bool,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "kebab-case")]
pub enum Body {
    Json(String),
    Text(String),
    Xml(String),
    FormUrlencoded(Vec<Field>),
    MultipartForm(Vec<FormField>),
}

#[derive(Debug, Deserialize)]
pub struct Query {
    pub query: Option<String>,
    pub variables: Option<String>,
}

/// `B` is the body, which is the only difference between an http and a GraphQL request
#[derive(Debug, Deserialize)]
pub struct Details<B> {
    pub method: Option<String>,
    pub url: String,
    pub headers: Option<Vec<Field>>,
    pub params: Option<Vec<Parameter>>,
    pub auth: Option<Value>,
    pub body: Option<B>,
}

/// Saves a value from the response for later requests
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Action {
    #[serde(rename = "type")]
    pub kind: String,
    pub phase: String,
    pub selector: Selector,
    pub variable: Target,
    pub disabled: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Selector {
    pub expression: String,
    pub method: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Target {
    pub name: String,
    pub scope: String,
}

#[derive(Debug, Default, Deserialize)]
pub struct Runtime {
    pub variables: Option<Vec<ProjectVariable>>,
    pub scripts: Option<Vec<Value>>,
    pub assertions: Option<Vec<Assertion>>,
    pub actions: Option<Vec<Action>>,
}

#[derive(Debug, Default, Deserialize)]
pub struct Info {
    pub name: Option<String>,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    /// Place in the folder
    pub seq: Option<f64>,
}

#[derive(Debug, Default, Deserialize)]
pub struct Request {
    #[serde(default, deserialize_with = "or_default")]
    pub info: Info,
    pub http: Option<Details<Body>>,
    /// Takes the place of `http` when `info.type` is `graphql`
    pub graphql: Option<Details<Query>>,
    #[serde(default, deserialize_with = "or_default")]
    pub runtime: Runtime,
    pub settings: Option<Map<String, Value>>,
}

/// What a collection or folder gives to every request inside it
#[derive(Debug, Default, Deserialize)]
pub struct Defaults {
    pub headers: Option<Vec<Field>>,
    pub auth: Option<Value>,
    pub variables: Option<Vec<ProjectVariable>>,
    pub scripts: Option<Vec<Value>>,
    #[serde(default, deserialize_with = "or_default")]
    pub settings: DefaultSettings,
}

#[derive(Debug, Default, Deserialize)]
pub struct DefaultSettings {
    pub http: Option<Map<String, Value>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    pub proxy: Option<Value>,
    pub client_certificates: Option<Vec<Value>>,
}

#[derive(Debug, Default, Deserialize)]
pub struct Collection {
    opencollection: Value,
    #[serde(default, deserialize_with = "or_default")]
    pub info: Info,
    #[serde(default, deserialize_with = "or_default")]
    pub config: Config,
    #[serde(default, deserialize_with = "or_default")]
    pub request: Defaults,
}

#[derive(Debug, Default, Deserialize)]
pub struct Folder {
    #[serde(default, deserialize_with = "or_default")]
    pub info: Info,
    #[serde(default, deserialize_with = "or_default")]
    pub request: Defaults,
}

#[derive(Debug, Default, Deserialize)]
pub struct Environment {
    pub variables: Option<Vec<ProjectVariable>>,
    /// Can have fields that aren't supported
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

/// The same rules as format/suite.schema.json
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Suite {
    pingpong: Value,
    pub info: SuiteInfo,
    pub environment: Option<String>,
    #[serde(default, rename = "onFailure")]
    pub on_failure: OnFailure,
    pub steps: Vec<SuiteStep>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SuiteInfo {
    pub name: String,
    pub description: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SuiteStep {
    pub request: String,
}

#[derive(Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum OnFailure {
    #[default]
    Stop,
    Continue,
}

/// Every map uses the file's path in the project folder, except `environments`, which uses the file name
#[derive(Debug, Default)]
pub struct Project {
    pub collection: Collection,
    pub folders: BTreeMap<String, Folder>,
    pub requests: BTreeMap<String, Request>,
    pub environments: BTreeMap<String, Environment>,
    pub suites: BTreeMap<String, Suite>,
    /// Files that couldn't be read, and why. They don't stop the rest of the project from working.
    pub problems: BTreeMap<String, String>,
}

pub(crate) fn parse_yaml(text: &str) -> Result<Value> {
    // Only what YAML 1.2 says is a number or boolean, so `no` and `1_000` stay text
    let options = serde_saphyr::options! {
        strict_booleans: true,
        allow_numeric_underscores: false,
        lowercase_radix_prefixes_only: true,
        with_snippet: false,
    };
    serde_saphyr::from_str_with_options(text, options).map_err(|error| error.to_string())
}

fn parse_file<T: DeserializeOwned>(text: &str) -> Result<T> {
    // Reading it as plain values first keeps `value: 200` a number, which is an error where text belongs
    read_data(parse_yaml(text)?)
}

fn read_data<T: DeserializeOwned>(data: Value) -> Result<T> {
    if !data.is_object() {
        return Err("Expected a YAML object".into());
    }
    serde_path_to_error::deserialize(data).map_err(|error| {
        match error.path().to_string().as_str() {
            "." => error.inner().to_string(),
            path => format!("{path}: {}", error.inner()),
        }
    })
}

/// A misspelled `assertions` would never run, so only the fields of the schema are fine, and your own with `x-`
fn check_fields(data: &Value, known: &[&str], place: &str) -> Result<()> {
    let mut names = data.as_object().into_iter().flat_map(Map::keys);
    match names.find(|name| !known.contains(&name.as_str()) && !name.starts_with("x-")) {
        Some(name) => Err(format!(
            "Unknown field {name}{place}, only {} and names that start with x- are allowed",
            known.join(", ")
        )),
        None => Ok(()),
    }
}

fn parse_request(text: &str) -> Result<Request> {
    let data = parse_yaml(text)?;
    let top = [
        "info", "http", "graphql", "runtime", "settings", "app", "examples", "docs",
    ];
    check_fields(&data, &top, "")?;
    let runtime = ["variables", "scripts", "assertions", "actions"];
    check_fields(&data["runtime"], &runtime, " in runtime")?;
    read_data(data)
}

/// Other tools have `.yaml` files too, so only one that looks like a request is meant to be one
fn is_misnamed_request(text: &str) -> bool {
    parse_yaml(text).is_ok_and(|data| data.get("http").or(data.get("graphql")).is_some())
}

fn check_version(version: &Value) -> Result<()> {
    match version.as_str() {
        Some(version) if version.starts_with("1.") => Ok(()),
        _ => Err("Expected opencollection: \"1.0.0\"".into()),
    }
}

fn parse_suite(text: &str) -> Result<Suite> {
    static STEP: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^([^./\\:][^/\\:]*/)*[^./\\:][^/\\:]*\.yml$").unwrap());
    let suite: Suite = parse_file(text)?;
    if suite.pingpong != "1.0" {
        return Err("Expected pingpong: \"1.0\"".into());
    }
    if suite.info.name.is_empty() {
        return Err("info.name is missing".into());
    }
    if suite.environment.as_deref() == Some("") {
        return Err("environment must be a name".into());
    }
    if suite.steps.is_empty() {
        return Err("steps must list at least one request".into());
    }
    match suite
        .steps
        .iter()
        .find(|step| !STEP.is_match(&step.request))
    {
        Some(step) => Err(format!(
            "Not a request file inside the project: {}",
            step.request
        )),
        None => Ok(suite),
    }
}

/// The name of an environment, if the path is one
fn environment_name(path: &str) -> Option<&str> {
    path.strip_prefix("environments/")?
        .strip_suffix(".yml")
        .filter(|name| !name.is_empty() && !name.contains('/'))
}

/// Reads a project from its files: paths inside the project folder, with forward slashes, and their text
pub fn read_project(files: &BTreeMap<String, String>) -> Result<Project> {
    let main = files
        .get("opencollection.yml")
        .ok_or("opencollection.yml is missing")?;
    let collection: Collection =
        parse_file(main).map_err(|problem| format!("opencollection.yml: {problem}"))?;
    check_version(&collection.opencollection)?;

    let mut project = Project {
        collection,
        ..Project::default()
    };
    for (path, text) in files {
        let key = path.clone();
        let read = if path.ends_with(".suite.yaml") {
            parse_suite(text).map(|suite| drop(project.suites.insert(key, suite)))
        } else if path.ends_with(".yaml") && is_misnamed_request(text) {
            Err("It isn't run, because requests end in .yml".into())
        } else if path == "opencollection.yml" || !path.ends_with(".yml") {
            continue;
        } else if let Some(name) = environment_name(path) {
            parse_file(text)
                .map(|environment| drop(project.environments.insert(name.into(), environment)))
        } else if path == "folder.yml" || path.ends_with("/folder.yml") {
            parse_file(text).map(|folder| drop(project.folders.insert(key, folder)))
        } else {
            parse_request(text).map(|request| drop(project.requests.insert(key, request)))
        };
        if let Err(problem) = read {
            project.problems.insert(path.clone(), problem);
        }
    }
    Ok(project)
}

/// Several collections and the environments they share
#[derive(Debug, Default)]
pub struct Workspace {
    pub name: String,
    /// In the order they are listed
    pub collections: Vec<WorkspaceCollection>,
    /// By file name
    pub environments: BTreeMap<String, Environment>,
    /// Collections and files that couldn't be read, and why
    pub problems: Vec<(String, String)>,
}

#[derive(Debug)]
pub struct WorkspaceCollection {
    /// Its folder in the workspace
    pub path: String,
    pub name: String,
    pub project: Project,
}

#[derive(Deserialize)]
struct WorkspaceFile {
    #[serde(default)]
    opencollection: Value,
    #[serde(default, deserialize_with = "or_default")]
    info: Info,
    collections: Option<Vec<Value>>,
}

/// Reads a workspace from the files in its folder, the same way as `read_project`
pub fn read_workspace(files: &BTreeMap<String, String>) -> Result<Workspace> {
    static FOLDER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^([^./\\:][^/\\:]*/)*[^./\\:][^/\\:]*$").unwrap());
    let file: WorkspaceFile = parse_file(
        files
            .get("workspace.yml")
            .ok_or("workspace.yml is missing")?,
    )?;
    check_version(&file.opencollection)?;
    if file.info.kind.as_deref() != Some("workspace") {
        return Err("Expected info.type: workspace".into());
    }
    let name = file
        .info
        .name
        .filter(|name| !name.is_empty())
        .ok_or("info.name is missing")?;

    let mut workspace = Workspace {
        name,
        ..Workspace::default()
    };
    for (index, entry) in file.collections.unwrap_or_default().iter().enumerate() {
        let written = entry["path"].as_str().unwrap_or_default();
        let path = written.strip_prefix("./").unwrap_or(written);
        let path = path.strip_suffix('/').unwrap_or(path);
        let inside = |(file, text): (&String, &String)| {
            Some((
                file.strip_prefix(path)?.strip_prefix('/')?.to_string(),
                text.clone(),
            ))
        };
        let project = if FOLDER.is_match(path) {
            read_project(&files.iter().filter_map(inside).collect())
        } else {
            Err("Not a folder inside the workspace".into())
        };
        match project {
            Ok(project) => {
                let name = project
                    .collection
                    .info
                    .name
                    .as_deref()
                    .or(entry["name"].as_str())
                    .unwrap_or(path)
                    .to_string();
                workspace.collections.push(WorkspaceCollection {
                    path: path.into(),
                    name,
                    project,
                });
            }
            Err(problem) if path.is_empty() => workspace
                .problems
                .push((format!("collections[{index}]"), problem)),
            Err(problem) => workspace.problems.push((path.into(), problem)),
        }
    }
    for (path, text) in files {
        let Some(name) = environment_name(path) else {
            continue;
        };
        match parse_file(text) {
            Ok(environment) => drop(workspace.environments.insert(name.into(), environment)),
            Err(problem) => workspace.problems.push((path.clone(), problem)),
        }
    }
    Ok(workspace)
}
