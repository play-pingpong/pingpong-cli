//! The results as JUnit XML, which GitHub, GitLab and Jenkins read

use pingpong_core::{Outcome, StepResult};
use serde_json::Value;

/// A suite, or something that couldn't run at all
pub struct Suite<'a> {
    pub name: &'a str,
    pub steps: &'a [StepResult],
}

/// `problems` are what couldn't run, with their names. Values that checks found are left out, because they can
/// be secret and these files are kept.
pub fn junit(suites: &[Suite], problems: &[(String, String)]) -> String {
    let mut body = String::new();
    let (mut tests, mut failures, mut errors, mut skipped, mut time) = (0, 0, 0, 0, 0);
    let mut add = |name: &str, cases: String, counts: [usize; 4], milliseconds: u64| {
        let [all, failed, broken, left] = counts;
        tests += all;
        failures += failed;
        errors += broken;
        skipped += left;
        time += milliseconds;
        body += &format!(
            "  <testsuite name=\"{}\" tests=\"{all}\" failures=\"{failed}\" errors=\"{broken}\" skipped=\"{left}\" time=\"{}\">\n{cases}  </testsuite>\n",
            escape(name),
            seconds(milliseconds)
        );
    };
    for Suite { name, steps } in suites {
        let count = |outcome| steps.iter().filter(|step| step.outcome == outcome).count();
        let counts = [
            steps.len(),
            count(Outcome::Failed),
            count(Outcome::Error),
            count(Outcome::Skipped),
        ];
        let cases = steps.iter().map(|step| case(name, step)).collect();
        let milliseconds = steps.iter().filter_map(|step| step.response_time).sum();
        add(name, cases, counts, milliseconds);
    }
    for (name, problem) in problems {
        let cases = format!(
            "    <testcase name=\"{0}\" classname=\"{0}\" time=\"0.000\">\n      <error message=\"{1}\"/>\n    </testcase>\n",
            escape(name),
            escape(problem)
        );
        add(name, cases, [1, 0, 1, 0], 0);
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<testsuites tests=\"{tests}\" failures=\"{failures}\" errors=\"{errors}\" skipped=\"{skipped}\" time=\"{}\">\n{body}</testsuites>\n",
        seconds(time)
    )
}

fn case(suite: &str, step: &StepResult) -> String {
    let result = match step.outcome {
        Outcome::Passed => String::new(),
        Outcome::Skipped => "      <skipped/>\n".into(),
        Outcome::Error => format!(
            "      <error message=\"{}\"/>\n",
            escape(step.error.as_deref().unwrap_or_default())
        ),
        Outcome::Failed => {
            let failed = step
                .assertions
                .iter()
                .flatten()
                .filter(|check| !check.passed);
            let failed: Vec<String> = failed
                .map(|check| {
                    let expected = check.value.as_ref().and_then(Value::as_str);
                    let expected = expected
                        .map(|value| format!(" {value}"))
                        .unwrap_or_default();
                    format!("{} {}{expected}", check.expression, check.operator)
                })
                .collect();
            format!(
                "      <failure message=\"{}\">{}</failure>\n",
                escape(&failed.join(", ")),
                escape(&format!("Expected:\n{}", failed.join("\n")))
            )
        }
    };
    format!(
        "    <testcase name=\"{}\" classname=\"{}\" time=\"{}\">\n{result}    </testcase>\n",
        escape(&step.request),
        escape(suite),
        seconds(step.response_time.unwrap_or_default())
    )
}

fn seconds(milliseconds: u64) -> String {
    format!("{}.{:03}", milliseconds / 1000, milliseconds % 1000)
}

/// Writes what has a meaning in XML as XML wants it, and leaves out what it doesn't allow at all
fn escape(text: &str) -> String {
    let allowed = text.chars().filter(|letter| {
        matches!(letter, '\t' | '\n' | '\r' | ' '..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..)
    });
    allowed
        .map(|letter| match letter {
            '&' => "&amp;".into(),
            '<' => "&lt;".into(),
            '>' => "&gt;".into(),
            '"' => "&quot;".into(),
            '\r' => "&#13;".into(),
            _ => letter.to_string(),
        })
        .collect()
}
