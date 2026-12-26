use std::collections::BTreeSet;
use std::env;
use std::path::{Path, PathBuf};

use clap::Args;
use pingpong_core::{
    Cookies, Options, Outcome, Project, Result, StepResult, SuiteResult, read_file, read_folder,
    read_project, read_workspace, run_all, run_suite,
};
use serde_json::Value;

use crate::{GRAY, GREEN, RED, RESET, YELLOW, client, print, shorten};

#[derive(Args)]
#[command(
    after_help = "A secret variable gets its value from an environment variable: PINGPONG_SECRET_password for the secret \"password\"."
)]
pub struct Arguments {
    /// The folder with opencollection.yml
    folder: PathBuf,
    /// One suite, such as suites/smoke.suite.yaml. Without it all suites run, or all requests if there are none.
    suite: Option<String>,
    /// The environment to use instead of the suite's own, by its file name without .yml
    #[arg(short, long)]
    env: Option<String>,
    /// Print each result as one line of JSON
    #[arg(long)]
    json: bool,
}

pub fn run(arguments: Arguments) -> Result<bool> {
    let project = open(&arguments.folder)?;
    let suites = match &arguments.suite {
        Some(suite) => vec![
            suite
                .replace('\\', "/")
                .trim_start_matches("./")
                .to_string(),
        ],
        None => {
            let broken = project
                .problems
                .keys()
                .filter(|path| path.ends_with(".suite.yaml"));
            project
                .suites
                .keys()
                .chain(broken)
                .cloned()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect()
        }
    };

    let start = |run: &dyn Fn(Options) -> Result<SuiteResult>| {
        // Each run starts without cookies
        let client = client(None, Some(Cookies::default()))?;
        run(Options {
            environment: arguments.env.clone(),
            workspace: None,
            secret: &|name| env::var(secret_variable(name)).ok(),
            send: &|request| client.send(request),
            read_file: &|path| read_file(&arguments.folder, path),
        })
    };
    let results: Box<dyn Iterator<Item = (&str, Result<SuiteResult>)>> = if suites.is_empty() {
        Box::new([("All requests", start(&|options| run_all(&project, options)))].into_iter())
    } else {
        Box::new(suites.iter().map(|path| {
            (
                path.as_str(),
                start(&|options| run_suite(&project, path, options)),
            )
        }))
    };

    let mut steps = Vec::new();
    let mut is_passed = true;
    for (name, result) in results {
        let result = match result {
            Ok(result) => result,
            Err(problem) => {
                eprintln!("{name}: {problem}");
                is_passed = false;
                continue;
            }
        };
        is_passed &= result.passed;
        if arguments.json {
            print(&format!(
                "{}\n",
                serde_json::to_string(&result).map_err(|error| error.to_string())?
            ))?;
        } else {
            print(&describe(&result))?;
        }
        steps.extend(result.steps);
    }
    if steps.is_empty() && is_passed {
        return Err("There is nothing to run in this project".into());
    }
    if !arguments.json && !steps.is_empty() {
        print(&summary(&steps))?;
    }
    Ok(is_passed)
}

fn open(folder: &Path) -> Result<Project> {
    let files = read_folder(folder)?;
    if !files.contains_key("opencollection.yml") {
        if files.contains_key("workspace.yml") {
            let workspace = read_workspace(&files)?;
            let paths: Vec<String> = workspace
                .collections
                .iter()
                .map(|found| folder.join(&found.path).display().to_string())
                .collect();
            return Err(format!(
                "This folder is a workspace. Run one of its collections: {}",
                paths.join(", ")
            ));
        }
        return Err(format!(
            "{} is not a PingPong project, because it has no opencollection.yml",
            folder.display()
        ));
    }
    read_project(&files)
}

/// The prefix keeps the project of a stranger from reading other variables, such as the keys of a cloud account
fn secret_variable(name: &str) -> String {
    format!("PINGPONG_SECRET_{}", name.replace(['-', '.'], "_"))
}

fn describe(result: &SuiteResult) -> String {
    let environment = result
        .environment
        .as_ref()
        .map(|name| format!(" {GRAY}({name}){RESET}"))
        .unwrap_or_default();
    let steps: String = result.steps.iter().map(describe_step).collect();
    format!("\n{}{environment}\n{steps}", result.suite)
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
