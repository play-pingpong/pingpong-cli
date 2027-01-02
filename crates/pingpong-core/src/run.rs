use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;
use std::time::Instant;

use regex::Regex;
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::Result;
use crate::assertions::{Assertion, check, validate};
use crate::http::Incoming;
use crate::oauth::Tokens;
use crate::project::{Defaults, Environment, OnFailure, Project, ProjectVariable, Request};
use crate::request::{Outgoing, active, build_request};
use crate::values::{Found, Variable, Variables, parse_json, parse_path, read, response_value};

/// What a run gets from the program around it
pub struct Options<'a> {
    /// File name of the environment. Replaces the suite's own default.
    pub environment: Option<String>,
    /// The environments that a workspace shares with its collections. The one with the name above is in use too,
    /// and the collection's own variables and environment come before it.
    pub workspace: Option<&'a BTreeMap<String, Environment>>,
    /// Finds the value of a `secret: true` variable by its name
    pub secret: &'a dyn Fn(&str) -> Option<String>,
    /// Makes one network call, and fails when there is no answer
    pub send: &'a dyn Fn(&Outgoing) -> Result<Incoming>,
    /// Reads a file that a form sends, by its path in the project
    pub read_file: &'a dyn Fn(&str) -> Result<Vec<u8>>,
    /// One row of a data file. Each column is a variable that counts like an extracted value.
    pub row: Option<&'a Map<String, Value>>,
    /// The OAuth 2.0 tokens that runs share
    pub tokens: &'a Tokens,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Passed,
    Failed,
    Error,
    Skipped,
}

#[derive(Debug, Serialize)]
pub struct CheckResult {
    pub expression: String,
    pub operator: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    pub passed: bool,
    /// What a failed check found instead. It isn't part of the result, because it can be a secret.
    #[serde(skip)]
    pub found: Option<Value>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepResult {
    pub request: String,
    pub outcome: Outcome,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    /// Milliseconds
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response_time: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assertions: Option<Vec<CheckResult>>,
    /// Names only, because the values can be secret
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extracted: Option<Vec<String>>,
}

impl StepResult {
    fn without_answer(request: &str, outcome: Outcome, error: Option<String>) -> Self {
        StepResult {
            request: request.into(),
            outcome,
            error,
            status: None,
            response_time: None,
            assertions: None,
            extracted: None,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct SuiteResult {
    pub suite: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub environment: Option<String>,
    pub passed: bool,
    pub steps: Vec<StepResult>,
}

pub(crate) fn is_name(name: &str) -> bool {
    static NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_.-]+$").unwrap());
    NAME.is_match(name)
}

fn check_environment(environment: &Environment, name: &str) -> Result<()> {
    let is_empty =
        |value: &Value| [json!(null), json!(false), json!(""), json!([])].contains(value);
    let unsupported = [
        "extends",
        "externalSecrets",
        "dotEnvFilePath",
        "clientCertificates",
    ]
    .into_iter()
    .find(|key| {
        environment
            .other
            .get(*key)
            .is_some_and(|value| !is_empty(value))
    });
    match unsupported {
        Some(key) => Err(format!(
            "Environment {name} uses {key}, which is not supported"
        )),
        None => Ok(()),
    }
}

/// The folder files around a request, from the outside in
fn folder_files(path: &str) -> impl Iterator<Item = String> {
    path.match_indices('/')
        .map(|(end, _)| format!("{}/folder.yml", &path[..end]))
}

/// One run. Later requests see the variables that earlier ones extracted.
pub struct Run<'a> {
    project: &'a Project,
    environment: Option<&'a Environment>,
    shared: Option<&'a Environment>,
    options: Options<'a>,
    extracted: HashMap<String, Value>,
}

impl<'a> Run<'a> {
    /// Fails when nothing can run: a missing environment, or a setting that affects every request
    pub fn new(project: &'a Project, options: Options<'a>) -> Result<Self> {
        let (mut environment, mut shared) = (None, None);
        if let Some(name) = &options.environment {
            environment = project.environments.get(name);
            shared = options.workspace.and_then(|workspace| workspace.get(name));
            if let Some(problem) = project.problems.get(&format!("environments/{name}.yml")) {
                return Err(problem.clone());
            }
            if environment.or(shared).is_none() {
                return Err(format!("No environment named {name}"));
            }
            for environment in [environment, shared].into_iter().flatten() {
                check_environment(environment, name)?;
            }
        }
        let config = &project.collection.config;
        if config.proxy.as_ref().is_some_and(|proxy| {
            !proxy.is_null() && proxy["inherit"] != true && proxy["disabled"] != true
        }) {
            return Err("The collection uses a proxy, which is not supported".into());
        }
        if config
            .client_certificates
            .as_ref()
            .is_some_and(|list| !list.is_empty())
        {
            return Err("The collection uses client certificates, which are not supported".into());
        }
        let extracted = options.row.into_iter().flatten();
        let extracted = extracted
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        Ok(Run {
            project,
            environment,
            shared,
            options,
            extracted,
        })
    }

    /// Runs one request. What goes wrong is in its result.
    pub fn request(&mut self, path: &str) -> StepResult {
        self.try_request(path)
            .unwrap_or_else(|error| StepResult::without_answer(path, Outcome::Error, Some(error)))
    }

    fn try_request(&mut self, path: &str) -> Result<StepResult> {
        let problems = &self.project.problems;
        let missing = || {
            problems
                .get(path)
                .cloned()
                .unwrap_or_else(|| format!("No request at {path}"))
        };
        let request = self.project.requests.get(path).ok_or_else(missing)?;
        let mut outer = vec![&self.project.collection.request];
        for file in folder_files(path) {
            if let Some(problem) = problems.get(&file) {
                return Err(format!("{file}: {problem}"));
            }
            outer.extend(
                self.project
                    .folders
                    .get(&file)
                    .map(|folder| &folder.request),
            );
        }
        validate_request(request, &outer)?;

        let mut variables = self.variables_for(request, &outer)?;
        let get_token =
            |token: &_| -> Result<String> { self.options.tokens.get(token, self.options.send) };
        let outgoing = build_request(
            request,
            &outer,
            &variables,
            self.options.read_file,
            &get_token,
        )?;
        let start = Instant::now();
        let answer = (self.options.send)(&outgoing)?;
        let milliseconds = start.elapsed().as_millis() as u64;
        let response = response_value(
            answer.status,
            &answer.status_text,
            &answer.headers,
            &answer.text(),
            milliseconds,
        );

        let mut names = Vec::new();
        let mut error = None;
        for action in active!(request.runtime.actions) {
            let expression = &action.selector.expression;
            let Found::Value(value) = read(expression, &response)? else {
                error = Some(format!(
                    "{expression} is missing from the response (status {})",
                    answer.status
                ));
                break;
            };
            let name = action.variable.name.clone();
            self.extracted
                .insert(name.clone(), value.clone().into_owned());
            variables.insert(
                name.clone(),
                Variable {
                    value: Some(value.into_owned()),
                    literal: true,
                },
            );
            names.push(name);
        }

        let mut checks = Vec::new();
        for assertion in active!(request.runtime.assertions) {
            match run_check(assertion, &response, &variables) {
                Ok(result) => checks.push(result),
                // It can need the value that is missing. The others still say what the response was like.
                Err(_) if error.is_some() => {}
                Err(problem) => return Err(problem),
            }
        }
        let outcome = match error {
            Some(_) => Outcome::Error,
            None if checks.iter().all(|check| check.passed) => Outcome::Passed,
            None => Outcome::Failed,
        };
        Ok(StepResult {
            request: path.into(),
            outcome,
            extracted: error.is_none().then_some(names),
            error,
            status: Some(answer.status),
            response_time: Some(milliseconds),
            assertions: Some(checks),
        })
    }

    /// The most specific value wins, so it is added last
    fn variables_for(&self, request: &Request, outer: &[&Defaults]) -> Result<Variables> {
        let mut variables = Variables::new();
        let (collection, folders) = outer.split_first().ok_or("A request needs a collection")?;
        let lists = [
            self.shared.map(|environment| &environment.variables),
            Some(&collection.variables),
        ]
        .into_iter()
        .chain([self.environment.map(|environment| &environment.variables)])
        .flatten()
        .chain(folders.iter().map(|folder| &folder.variables))
        .chain([&request.runtime.variables]);
        for variable in lists.flat_map(|list| active!(list)) {
            variables.insert(variable.name.clone(), self.read_variable(variable)?);
        }
        for (name, value) in &self.extracted {
            variables.insert(
                name.clone(),
                Variable {
                    value: Some(value.clone()),
                    literal: true,
                },
            );
        }
        Ok(variables)
    }

    fn read_variable(
        &self,
        ProjectVariable {
            name,
            value,
            secret,
            ..
        }: &ProjectVariable,
    ) -> Result<Variable> {
        if !is_name(name) {
            return Err(format!("Invalid variable name: {name}"));
        }
        if *secret {
            return Ok(Variable {
                value: (self.options.secret)(name).map(Value::String),
                literal: true,
            });
        }
        let value = match value {
            Some(Value::String(text)) => json!(text),
            Some(Value::Object(typed)) => {
                let (Some(kind), Some(data)) = (
                    typed.get("type").and_then(Value::as_str),
                    typed.get("data").and_then(Value::as_str),
                ) else {
                    return Err(format!("Variable {name} must have a type and data"));
                };
                let parsed = if kind == "string" {
                    Some(json!(data))
                } else {
                    parse_json(data)
                };
                parsed
                    .filter(|value| kind == type_of(value))
                    .ok_or_else(|| format!("Variable {name} is not a valid {kind}"))?
            }
            _ => {
                return Err(format!(
                    "Variable {name} must be text, or have a type and data"
                ));
            }
        };
        Ok(Variable {
            value: Some(value),
            literal: false,
        })
    }
}

fn type_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) | Value::Object(_) => "object",
    }
}

fn run_check(
    assertion: &Assertion,
    response: &Value,
    variables: &Variables,
) -> Result<CheckResult> {
    let passed = check(assertion, response, variables)?;
    let found = match read(&assertion.expression, response)? {
        Found::Value(value) if !passed => Some(value.into_owned()),
        _ => None,
    };
    let Assertion {
        expression,
        operator,
        value,
        ..
    } = assertion.clone();
    Ok(CheckResult {
        expression,
        operator,
        value,
        passed,
        found,
    })
}

/// Finds everything that can't work before anything is sent
fn validate_request(request: &Request, outer: &[&Defaults]) -> Result<()> {
    if outer
        .iter()
        .map(|layer| &layer.scripts)
        .chain([&request.runtime.scripts])
        .flatten()
        .any(|scripts| !scripts.is_empty())
    {
        return Err("Scripts are not supported".into());
    }
    for assertion in active!(request.runtime.assertions) {
        validate(assertion)?;
    }
    for action in active!(request.runtime.actions) {
        let is_supported = action.kind == "set-variable"
            && action.phase == "after-response"
            && action.selector.method == "jsonq"
            && ["runtime", "environment"].contains(&action.variable.scope.as_str());
        if !is_supported {
            return Err("Only set-variable actions with phase after-response, method jsonq and scope runtime or environment are supported".into());
        }
        parse_path(&action.selector.expression)?;
        if !is_name(&action.variable.name) {
            return Err(format!("Invalid variable name: {}", action.variable.name));
        }
    }
    Ok(())
}

/// Runs a suite's steps in order. Fails when the suite is missing or its run can't start.
pub fn run_suite(project: &Project, path: &str, mut options: Options) -> Result<SuiteResult> {
    let missing = || {
        project
            .problems
            .get(path)
            .cloned()
            .unwrap_or_else(|| format!("No suite at {path}"))
    };
    let suite = project.suites.get(path).ok_or_else(missing)?;
    options.environment = options.environment.or_else(|| suite.environment.clone());
    let environment = options.environment.clone();
    let mut run = Run::new(project, options)?;

    let mut steps: Vec<StepResult> = Vec::new();
    let mut is_stopped = false;
    for step in &suite.steps {
        let result = if is_stopped {
            StepResult::without_answer(&step.request, Outcome::Skipped, None)
        } else {
            run.request(&step.request)
        };
        is_stopped |= result.outcome != Outcome::Passed && suite.on_failure == OnFailure::Stop;
        steps.push(result);
    }
    Ok(SuiteResult {
        suite: suite.info.name.clone(),
        environment,
        passed: steps.iter().all(|step| step.outcome == Outcome::Passed),
        steps,
    })
}

/// Runs every request of a project in the order the web app shows them. Without a suite nobody said that any
/// status is fine, so a request that doesn't check its status needs a 2xx, as in the web app.
pub fn run_all(project: &Project, options: Options) -> Result<SuiteResult> {
    run_requests(project, None, options)
}

/// The same for one request file, or for the requests in one folder
pub fn run_requests(
    project: &Project,
    only: Option<&str>,
    options: Options,
) -> Result<SuiteResult> {
    let mut paths = request_paths(project);
    if let Some(only) = only {
        let folder = format!("{only}/");
        paths.retain(|path| path == only || path.starts_with(&folder));
        if paths.is_empty() {
            return Err(format!("There is no suite, request or folder at {only}"));
        }
    }
    let environment = options.environment.clone();
    let mut run = Run::new(project, options)?;
    let mut steps = Vec::new();
    for path in paths {
        let mut step = run.request(&path);
        let is_checked = step
            .assertions
            .iter()
            .flatten()
            .any(|check| check.expression == "res.status");
        if let Some(status) = step
            .status
            .filter(|status| !is_checked && !(200..300).contains(status))
        {
            let expected = CheckResult {
                expression: "res.status".into(),
                operator: "between".into(),
                value: Some(json!("200, 299")),
                passed: false,
                found: Some(json!(status)),
            };
            step.assertions.get_or_insert_default().push(expected);
            if step.outcome == Outcome::Passed {
                step.outcome = Outcome::Failed;
            }
        }
        steps.push(step);
    }
    Ok(SuiteResult {
        suite: only
            .map(String::from)
            .or_else(|| project.collection.info.name.clone())
            .unwrap_or_else(|| "All requests".into()),
        environment,
        passed: steps.iter().all(|step| step.outcome == Outcome::Passed),
        steps,
    })
}

/// The request files, also those that can't be read. In each folder its requests come first and then its folders,
/// both by `seq` and then by path.
pub fn request_paths(project: &Project) -> Vec<String> {
    let is_request = |path: &&String| {
        !path.ends_with(".suite.yaml")
            && !path.starts_with("environments/")
            && !format!("/{path}").ends_with("/folder.yml")
    };
    let broken = project.problems.keys().filter(is_request);
    let mut paths: Vec<&String> = project.requests.keys().chain(broken).collect();
    let place = |seq: Option<f64>| seq.unwrap_or(f64::INFINITY);
    paths.sort_by_cached_key(|path| {
        let folders = folder_files(path).map(|file| {
            let seq = project
                .folders
                .get(&file)
                .and_then(|folder| folder.info.seq);
            (true, Seq(place(seq)), file)
        });
        let seq = project
            .requests
            .get(*path)
            .and_then(|request| request.info.seq);
        folders
            .chain([(false, Seq(place(seq)), path.to_string())])
            .collect::<Vec<_>>()
    });
    paths.into_iter().cloned().collect()
}

/// A number that can be sorted
#[derive(PartialEq)]
struct Seq(f64);
impl Eq for Seq {}
impl PartialOrd for Seq {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Seq {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.total_cmp(&other.0)
    }
}
