use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use clap::Args;
use pingpong_core::{
    Certificates, Cookies, Environment, Options, Outcome, Project, Result, StepResult, SuiteResult,
    Tokens, WorkspaceCollection, read_file, read_folder, read_project, read_workspace,
    request_paths, run_requests, run_suite,
};
use serde_json::{Value, json};

use crate::data::{Row, read_rows};
use crate::junit::{Suite, junit};
use crate::waiting::wait;
use crate::{CertificateArguments, GRAY, GREEN, RED, RESET, YELLOW, clean, client, print, shorten};

#[derive(Args)]
#[command(
    after_help = "A secret variable gets its value from an environment variable: PINGPONG_SECRET_password for the secret \"password\"."
)]
pub struct Arguments {
    /// The folder of a project or a workspace
    folder: PathBuf,
    /// One suite, such as suites/smoke.suite.yaml, one request or folder of requests, or one collection of a
    /// workspace. Without it all suites run, or all requests if there are none.
    suite: Option<String>,
    /// The environment to use instead of the suite's own, by its file name without .yml
    #[arg(short, long)]
    env: Option<String>,
    /// Print each result as one line of JSON
    #[arg(long)]
    json: bool,
    /// Also write the results to a JUnit XML file, which CI systems read
    #[arg(long, value_name = "FILE")]
    junit: Option<PathBuf>,
    /// A CSV or JSON file with rows. Everything runs once for each row, with its columns as variables.
    #[arg(long, value_name = "FILE")]
    data: Option<PathBuf>,
    #[command(flatten)]
    certificates: CertificateArguments,
}

pub fn run(arguments: Arguments) -> Result<bool> {
    let mut all = Results {
        is_passed: true,
        ..Results::default()
    };
    let outcome = run_into(&arguments, &mut all);
    if let Some(file) = &arguments.junit {
        // A pipeline has to see what went wrong, also when nothing could start
        if let Err(problem) = &outcome {
            all.problems.push(("pingpong run".into(), problem.clone()));
        }
        let suites = all.results.iter().map(|(name, result)| Suite {
            name,
            steps: &result.steps,
        });
        let report = junit(&suites.collect::<Vec<_>>(), &all.problems);
        fs::write(file, report).map_err(|error| format!("{}: {error}", file.display()))?;
    }
    outcome
}

fn run_into(arguments: &Arguments, all: &mut Results) -> Result<bool> {
    all.is_json = arguments.json;
    all.certificates = arguments.certificates.read()?;
    let rows = arguments.data.as_deref().map(read_rows).transpose()?;
    let folder = &arguments.folder;
    let (files, links) = read_folder(folder)?;
    for (path, problem) in &links {
        all.report(path, problem);
    }
    let wanted = arguments.suite.as_ref().map(|path| path.replace('\\', "/"));
    let wanted = wanted
        .as_deref()
        .map(|path| path.trim_start_matches("./").trim_end_matches('/'));
    let rounds: Vec<Option<(usize, Row)>> = match rows {
        Some(rows) => (1..).zip(rows).map(Some).collect(),
        None => vec![None],
    };

    if files.contains_key("opencollection.yml") {
        let project = read_project(&files)?;
        for round in rounds {
            all.round = round;
            all.run(&project, wanted, None, folder, &arguments.env, None)?;
        }
    } else if files.contains_key("workspace.yml") {
        let workspace = read_workspace(&files)?;
        // Nothing of a workspace is left out quietly, but one broken part doesn't stop the others
        for (path, problem) in &workspace.problems {
            all.report(path, problem);
        }
        for round in rounds {
            all.round = round;
            let mut is_found = false;
            for WorkspaceCollection {
                path,
                name,
                project,
            } in &workspace.collections
            {
                // A path can name one collection, or something in it
                let suite = match wanted.map(|wanted| wanted.strip_prefix(path.as_str())) {
                    None | Some(Some("")) => None,
                    Some(Some(rest)) if rest.starts_with('/') => Some(&rest[1..]),
                    _ => continue,
                };
                is_found = true;
                all.run(
                    project,
                    suite,
                    Some((path, name)),
                    &folder.join(path),
                    &arguments.env,
                    Some(&workspace.environments),
                )?;
            }
            if let (Some(wanted), false) = (wanted, is_found) {
                return Err(format!(
                    "There is no collection at {wanted} in this workspace"
                ));
            }
        }
    } else {
        return Err(format!(
            "{} is not a PingPong project, because it has no opencollection.yml",
            folder.display()
        ));
    }

    let steps: Vec<&StepResult> = all
        .results
        .iter()
        .flat_map(|(_, result)| &result.steps)
        .collect();
    if steps.is_empty() && all.is_passed {
        return Err("There is nothing to run here".into());
    }
    if !arguments.json && !steps.is_empty() {
        print(&summary(&steps))?;
    }
    Ok(all.is_passed)
}

/// What came out of everything that ran so far
#[derive(Default)]
struct Results {
    is_json: bool,
    is_passed: bool,
    certificates: Certificates,
    tokens: Tokens,
    /// The number and the values of the row of --data that runs now
    round: Option<(usize, Row)>,
    /// Each with the name it has in the JUnit file
    results: Vec<(String, SuiteResult)>,
    /// What couldn't run at all, and why
    problems: Vec<(String, String)>,
}

impl Results {
    /// Something that couldn't run at all
    fn report(&mut self, name: &str, problem: &str) {
        let name = self.in_round(name);
        let _ = writeln!(
            anstream::stderr(),
            "{RED}✗{RESET} {}: {}",
            clean(&name),
            clean(problem)
        );
        self.problems.push((name, problem.into()));
        self.is_passed = false;
    }

    fn in_round(&self, name: &str) -> String {
        match self.number() {
            Some(number) => format!("{name}, row {number}"),
            None => name.into(),
        }
    }

    fn number(&self) -> Option<usize> {
        self.round.as_ref().map(|(number, _)| *number)
    }

    /// Runs one suite of a project, or all of them, or some or all requests. `collection` is its path and name in a
    /// workspace.
    fn run(
        &mut self,
        project: &Project,
        wanted: Option<&str>,
        collection: Option<(&str, &str)>,
        folder: &Path,
        environment: &Option<String>,
        workspace: Option<&BTreeMap<String, Environment>>,
    ) -> Result<()> {
        let is_suite = |path: &&str| path.ends_with(".suite.yaml");
        let broken = project.problems.keys();
        let every: BTreeSet<&str> = project
            .suites
            .keys()
            .chain(broken)
            .map(String::as_str)
            .filter(is_suite)
            .collect();
        // None is all requests
        let targets: Vec<Option<&str>> = match wanted {
            Some(wanted) => vec![Some(wanted)],
            None if every.is_empty() => vec![None],
            None => every.into_iter().map(Some).collect(),
        };
        if self.number().is_none_or(|number| number == 1) {
            note_unused(project, &targets, collection);
        }
        for target in targets {
            // Each run starts without cookies
            let client = client(None, Some(Cookies::default()), &self.certificates)?;
            let parts = [collection.map(|(path, _)| path), target];
            let name = parts.into_iter().flatten().collect::<Vec<_>>().join("/");
            let sent = AtomicU64::new(0);
            let options = Options {
                environment: environment.clone(),
                workspace,
                // Pipelines leave it empty when the name of a secret is wrong
                secret: &|name| {
                    env::var(secret_variable(name))
                        .ok()
                        .filter(|value| !value.is_empty())
                },
                send: &|request| {
                    sent.fetch_add(1, Relaxed);
                    client.send(request)
                },
                read_file: &|path| read_file(folder, path),
                row: self.round.as_ref().map(|(_, row)| row),
                tokens: &self.tokens,
            };
            let place = match target {
                Some(_) => format!(" of {}", clean(&name)),
                None => String::new(),
            };
            let what = || format!("Request {}{place}", sent.load(Relaxed));
            let result = wait(&what, || match target {
                Some(suite) if is_suite(&suite) => run_suite(project, suite, options),
                only => run_requests(project, only, options),
            });
            let result = match result {
                Ok(result) => result,
                Err(problem) => {
                    let name = if name.is_empty() {
                        "All requests"
                    } else {
                        &name
                    };
                    self.report(name, &problem);
                    continue;
                }
            };
            if result.steps.is_empty() {
                if let Some((path, _)) = collection {
                    let _ = writeln!(
                        anstream::stderr(),
                        "{YELLOW}Note:{RESET} There is nothing to run in {}",
                        clean(path)
                    );
                }
                continue;
            }
            self.is_passed &= result.passed;
            if self.is_json {
                let mut line = json!(result);
                if let Some((path, _)) = collection {
                    line["collection"] = json!(path);
                }
                if let Some(number) = self.number() {
                    line["round"] = json!(number);
                }
                print(&format!("{line}\n"))?;
            } else {
                let name = collection
                    .map(|(_, name)| name)
                    .filter(|name| *name != result.suite);
                print(&describe(&result, name, self.number()))?;
            }
            let name = match collection {
                Some((_, name)) if name != result.suite => format!("{name} / {}", result.suite),
                _ => result.suite.clone(),
            };
            self.results.push((self.in_round(&name), result));
        }
        Ok(())
    }
}

/// When suites run, a request that can't be read and that none of them uses would go unnoticed
fn note_unused(project: &Project, targets: &[Option<&str>], collection: Option<(&str, &str)>) {
    let suites: Vec<&str> = targets
        .iter()
        .flatten()
        .copied()
        .filter(|target| target.ends_with(".suite.yaml"))
        .collect();
    if suites.is_empty() {
        return;
    }
    let steps = suites.iter().filter_map(|path| project.suites.get(*path));
    let used: BTreeSet<&str> = steps
        .flat_map(|suite| &suite.steps)
        .map(|step| step.request.as_str())
        .collect();
    let place = collection
        .map(|(path, _)| format!("{path}/"))
        .unwrap_or_default();
    for path in request_paths(project) {
        if let Some(problem) = project.problems.get(&path)
            && !used.contains(path.as_str())
        {
            let _ = writeln!(
                anstream::stderr(),
                "{YELLOW}Note:{RESET} {}: {}",
                clean(&format!("{place}{path}")),
                clean(problem)
            );
        }
    }
}

/// The prefix keeps the project of a stranger from reading other variables, such as the keys of a cloud account
fn secret_variable(name: &str) -> String {
    format!("PINGPONG_SECRET_{}", name.replace(['-', '.'], "_"))
}

fn describe(result: &SuiteResult, collection: Option<&str>, round: Option<usize>) -> String {
    let environment = result
        .environment
        .as_ref()
        .map(|name| format!(" {GRAY}({}){RESET}", clean(name)))
        .unwrap_or_default();
    let steps: String = result.steps.iter().map(describe_step).collect();
    let collection = collection
        .map(|name| format!("{} / ", clean(name)))
        .unwrap_or_default();
    let round = round
        .map(|number| format!(", row {number}"))
        .unwrap_or_default();
    let suite = clean(&result.suite);
    format!("\n{collection}{suite}{environment}{round}\n{steps}")
}

fn describe_step(step: &StepResult) -> String {
    let request = clean(&step.request);
    let mark = match step.outcome {
        Outcome::Passed => format!("{GREEN}✓{RESET}"),
        Outcome::Failed | Outcome::Error => format!("{RED}✗{RESET}"),
        Outcome::Skipped => return format!("  {YELLOW}-{RESET} {request} {GRAY}skipped{RESET}\n"),
    };
    let answer = step
        .status
        .zip(step.response_time)
        .map(|(status, time)| format!(" {GRAY}{status}, {time} ms{RESET}"))
        .unwrap_or_default();
    let mut text = format!("  {mark} {request}{answer}\n");
    for check in step.assertions.iter().flatten() {
        let mark = if check.passed {
            format!("{GREEN}✓{RESET}")
        } else {
            format!("{RED}✗{RESET}")
        };
        let expected = check
            .value
            .as_ref()
            .and_then(Value::as_str)
            .map(|value| format!(" {}", clean(value)))
            .unwrap_or_default();
        text += &format!(
            "      {mark} {} {}{expected}",
            clean(&check.expression),
            check.operator
        );
        if !check.passed {
            text += &format!(
                "{RED}, found {}{RESET}",
                clean(&shorten(check.found.as_ref()))
            );
        }
        text += "\n";
    }
    if let Some(error) = &step.error {
        text += &format!("      {RED}{}{RESET}\n", clean(error));
        if let Some(secret) = error
            .strip_prefix("Secret {{")
            .and_then(|rest| rest.strip_suffix("}} has no value"))
        {
            text += &format!(
                "      Set it with the environment variable {}\n",
                clean(&secret_variable(secret))
            );
        }
    }
    text
}

fn summary(steps: &[&StepResult]) -> String {
    let count = |outcome| steps.iter().filter(|step| step.outcome == outcome).count();
    let kinds = [
        (Outcome::Passed, "passed", GREEN),
        (Outcome::Failed, "failed", RED),
        (Outcome::Error, "with an error", RED),
        (Outcome::Skipped, "skipped", YELLOW),
    ];
    let counts = kinds
        .into_iter()
        .map(|(outcome, name, color)| (count(outcome), name, color))
        .filter(|(count, ..)| *count > 0);
    let parts: Vec<String> = counts
        .map(|(count, name, color)| format!("{color}{count} {name}{RESET}"))
        .collect();
    format!(
        "\n{} {}: {}\n",
        steps.len(),
        if steps.len() == 1 {
            "request"
        } else {
            "requests"
        },
        parts.join(", ")
    )
}
