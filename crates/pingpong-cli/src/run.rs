use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use clap::Args;
use pingpong_core::{
    Cookies, Environment, Options, Outcome, Project, Result, StepResult, SuiteResult,
    WorkspaceCollection, read_file, read_folder, read_project, read_workspace, run_all, run_suite,
};
use serde_json::{Value, json};

use crate::waiting::wait;
use crate::{GRAY, GREEN, RED, RESET, YELLOW, client, print, shorten};

#[derive(Args)]
#[command(
    after_help = "A secret variable gets its value from an environment variable: PINGPONG_SECRET_password for the secret \"password\"."
)]
pub struct Arguments {
    /// The folder of a project or a workspace
    folder: PathBuf,
    /// One suite, such as suites/smoke.suite.yaml, or one collection of a workspace. Without it all suites run, or
    /// all requests if there are none.
    suite: Option<String>,
    /// The environment to use instead of the suite's own, by its file name without .yml
    #[arg(short, long)]
    env: Option<String>,
    /// Print each result as one line of JSON
    #[arg(long)]
    json: bool,
}

pub fn run(arguments: Arguments) -> Result<bool> {
    let folder = &arguments.folder;
    let files = read_folder(folder)?;
    let wanted = arguments.suite.as_ref().map(|path| path.replace('\\', "/"));
    let wanted = wanted
        .as_deref()
        .map(|path| path.trim_start_matches("./").trim_end_matches('/'));
    let mut all = Results {
        is_json: arguments.json,
        is_passed: true,
        steps: Vec::new(),
    };

    if files.contains_key("opencollection.yml") {
        let project = read_project(&files)?;
        all.run(&project, wanted, None, folder, &arguments.env, None)?;
    } else if files.contains_key("workspace.yml") {
        let workspace = read_workspace(&files)?;
        // Nothing of a workspace is left out quietly, but one broken part doesn't stop the others
        for (path, problem) in &workspace.problems {
            all.report(path, problem);
        }
        let mut is_found = false;
        for WorkspaceCollection {
            path,
            name,
            project,
        } in &workspace.collections
        {
            // A path can name one collection, or one suite in it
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
    } else {
        return Err(format!(
            "{} is not a PingPong project, because it has no opencollection.yml",
            folder.display()
        ));
    }

    if all.steps.is_empty() && all.is_passed {
        return Err("There is nothing to run here".into());
    }
    if !arguments.json && !all.steps.is_empty() {
        print(&summary(&all.steps))?;
    }
    Ok(all.is_passed)
}

/// What came out of everything that ran so far
struct Results {
    is_json: bool,
    is_passed: bool,
    steps: Vec<StepResult>,
}

impl Results {
    /// Something that couldn't run at all
    fn report(&mut self, name: &str, problem: &str) {
        let _ = writeln!(anstream::stderr(), "{RED}✗{RESET} {name}: {problem}");
        self.is_passed = false;
    }

    /// Runs one suite of a project, or all of them, or all requests if there are none. `collection` is its path and
    /// name in a workspace.
    fn run(
        &mut self,
        project: &Project,
        suite: Option<&str>,
        collection: Option<(&str, &str)>,
        folder: &Path,
        environment: &Option<String>,
        workspace: Option<&BTreeMap<String, Environment>>,
    ) -> Result<()> {
        let broken = project
            .problems
            .keys()
            .filter(|path| path.ends_with(".suite.yaml"));
        let every: BTreeSet<&str> = project
            .suites
            .keys()
            .chain(broken)
            .map(String::as_str)
            .collect();
        let suites: Vec<Option<&str>> = match suite {
            Some(suite) => vec![Some(suite)],
            None if every.is_empty() => vec![None],
            None => every.into_iter().map(Some).collect(),
        };
        for suite in suites {
            // Each run starts without cookies
            let client = client(None, Some(Cookies::default()))?;
            let parts = [collection.map(|(path, _)| path), suite];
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
            };
            let place = match suite {
                Some(_) => format!(" of {name}"),
                None => String::new(),
            };
            let what = || format!("Request {}{place}", sent.load(Relaxed));
            let result = wait(&what, || match suite {
                Some(suite) => run_suite(project, suite, options),
                None => run_all(project, options),
            });
            let result = match result {
                Ok(result) => result,
                Err(problem) => {
                    self.report(
                        if name.is_empty() {
                            "All requests"
                        } else {
                            &name
                        },
                        &problem,
                    );
                    continue;
                }
            };
            if result.steps.is_empty() {
                if let Some((path, _)) = collection {
                    let _ = writeln!(
                        anstream::stderr(),
                        "{YELLOW}Note:{RESET} There is nothing to run in {path}"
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
                print(&format!("{line}\n"))?;
            } else {
                let name = collection
                    .map(|(_, name)| name)
                    .filter(|name| *name != result.suite);
                print(&describe(&result, name))?;
            }
            self.steps.extend(result.steps);
        }
        Ok(())
    }
}

/// The prefix keeps the project of a stranger from reading other variables, such as the keys of a cloud account
fn secret_variable(name: &str) -> String {
    format!("PINGPONG_SECRET_{}", name.replace(['-', '.'], "_"))
}

fn describe(result: &SuiteResult, collection: Option<&str>) -> String {
    let environment = result
        .environment
        .as_ref()
        .map(|name| format!(" {GRAY}({name}){RESET}"))
        .unwrap_or_default();
    let steps: String = result.steps.iter().map(describe_step).collect();
    let collection = collection
        .map(|name| format!("{name} / "))
        .unwrap_or_default();
    format!("\n{collection}{}{environment}\n{steps}", result.suite)
}

fn describe_step(step: &StepResult) -> String {
    let request = &step.request;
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
            .map(|value| format!(" {value}"))
            .unwrap_or_default();
        text += &format!(
            "      {mark} {} {}{expected}",
            check.expression, check.operator
        );
        if !check.passed {
            text += &format!("{RED}, found {}{RESET}", shorten(check.found.as_ref()));
        }
        text += "\n";
    }
    if let Some(error) = &step.error {
        text += &format!("      {RED}{error}{RESET}\n");
        if let Some(secret) = error
            .strip_prefix("Secret {{")
            .and_then(|rest| rest.strip_suffix("}} has no value"))
        {
            text += &format!(
                "      Set it with the environment variable {}\n",
                secret_variable(secret)
            );
        }
    }
    text
}

fn summary(steps: &[StepResult]) -> String {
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
