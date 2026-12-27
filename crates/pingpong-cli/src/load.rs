//! Load tests: several users who send again and again at the same time

use std::collections::BTreeMap;
use std::io::{IsTerminal, stderr};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::thread;
use std::time::{Duration, Instant};

use clap::Args;
use pingpong_core::{Certificates, Client, Cookies, Incoming, Outgoing, Result};
use serde_json::{Value, json};

use crate::config::Settings;
use crate::env::Environments;
use crate::send::{fill, parse_header, read_data};
use crate::{CertificateArguments, GREEN, RED, RESET, clean, client, color_of, print, store};

#[derive(Args)]
pub struct Arguments {
    url: String,
    /// GET, POST or any other method
    #[arg(short, long, default_value = "GET")]
    method: String,
    /// Headers, such as "Accept: text/plain"
    #[arg(short = 'H', long = "header", value_name = "NAME: VALUE", num_args = 1..)]
    headers: Vec<String>,
    /// The body, or @ and the path of a file with it
    #[arg(short, long, allow_hyphen_values = true)]
    data: Option<String>,
    /// How many requests to send. Without it 100, or as many as fit in --duration.
    #[arg(short = 'n', long)]
    requests: Option<u64>,
    /// How many users send at the same time
    #[arg(short, long, default_value_t = 10, value_parser = clap::value_parser!(u64).range(1..))]
    concurrency: u64,
    /// Seconds after which no more requests are sent
    #[arg(short = 't', long)]
    duration: Option<u64>,
    /// Seconds over which the users start, one after another
    #[arg(short, long, default_value_t = 0)]
    ramp_up: u64,
    /// The most requests to send in a second
    #[arg(long)]
    rate: Option<f64>,
    /// Milliseconds to wait for an answer, instead of the setting defaultTimeout
    #[arg(long)]
    timeout: Option<u64>,
    /// Write the results to a file as JSON
    #[arg(short, long, value_name = "FILE")]
    output: Option<String>,
    /// Print nothing. The exit code still says whether a request failed.
    #[arg(short, long)]
    quiet: bool,
    #[command(flatten)]
    certificates: CertificateArguments,
}

pub fn run(arguments: Arguments) -> Result<bool> {
    let headers = arguments
        .headers
        .iter()
        .map(|header| parse_header(header))
        .collect::<Result<Vec<_>>>()?;
    let body = arguments.data.as_deref().map(read_data).transpose()?;
    let timeout = arguments.timeout.map_or_else(
        || Settings::load().map(|settings| settings.default_timeout),
        Ok,
    )?;
    let variables = Environments::load()?.variables(None)?;
    let request = fill(
        &arguments.method,
        &arguments.url,
        &headers,
        body.as_deref(),
        &variables,
        timeout,
    )?;
    if arguments
        .rate
        .is_some_and(|rate| rate.is_nan() || rate <= 0.0)
    {
        return Err("The rate must be more than 0".into());
    }
    let plan = Plan {
        turns: arguments
            .requests
            .or(arguments.duration.is_none().then_some(100)),
        duration: arguments.duration.map(Duration::from_secs),
        users: arguments.concurrency,
        ramp_up: Duration::from_secs(arguments.ramp_up),
        rate: arguments.rate,
        certificates: arguments.certificates.read()?,
    };
    plan.run(
        arguments.quiet,
        arguments.output.as_deref(),
        &|client, tally| {
            if let Some((answer, _)) = tally.send(client, &request, "") {
                tally.expect_success(&answer, "");
            }
        },
    )
}

pub struct Plan {
    /// How often all users together do what is tested. None is only limited by the duration.
    pub turns: Option<u64>,
    pub duration: Option<Duration>,
    pub users: u64,
    pub ramp_up: Duration,
    /// Turns in a second
    pub rate: Option<f64>,
    pub certificates: Certificates,
}

/// What all users did so far, for the line that is shown meanwhile
#[derive(Default)]
struct Progress {
    total: AtomicU64,
    failed: AtomicU64,
}

/// What one user did
pub struct Tally<'a> {
    progress: &'a Progress,
    total: u64,
    failed: u64,
    /// Microseconds of each answer
    times: Vec<u64>,
    bytes: u64,
    statuses: BTreeMap<u16, u64>,
    failures: BTreeMap<String, u64>,
    end: Option<Instant>,
}

impl<'a> Tally<'a> {
    fn new(progress: &'a Progress) -> Self {
        Tally {
            progress,
            total: 0,
            failed: 0,
            times: Vec::new(),
            bytes: 0,
            statuses: BTreeMap::new(),
            failures: BTreeMap::new(),
            end: None,
        }
    }

    /// Gives the answer with the milliseconds it took. Without one, the request failed. `label` goes before the reason.
    pub fn send(
        &mut self,
        client: &Client,
        request: &Outgoing,
        label: &str,
    ) -> Option<(Incoming, u64)> {
        let start = Instant::now();
        let answer = client.send(request);
        let time = start.elapsed();
        self.count();
        match answer {
            Ok(answer) => {
                self.times.push(time.as_micros() as u64);
                self.bytes += answer.body.len() as u64;
                *self.statuses.entry(answer.status).or_default() += 1;
                Some((answer, time.as_millis() as u64))
            }
            Err(problem) => {
                self.fail(format!("{label}{problem}"));
                None
            }
        }
    }

    /// Counts a request that couldn't be sent
    pub fn reject(&mut self, reason: String) {
        self.count();
        self.fail(reason);
    }

    /// Without checks, an answer such as 404 or 503 is a failure, because a server under load often gives one
    pub fn expect_success(&mut self, answer: &Incoming, label: &str) -> bool {
        if answer.status >= 400 {
            self.fail(format!("{label}{} {}", answer.status, answer.status_text));
        }
        answer.status < 400
    }

    pub fn fail(&mut self, reason: String) {
        self.failed += 1;
        self.progress.failed.fetch_add(1, Relaxed);
        *self.failures.entry(reason).or_default() += 1;
    }

    fn count(&mut self) {
        self.total += 1;
        self.progress.total.fetch_add(1, Relaxed);
        self.end = Some(Instant::now());
    }

    fn add(&mut self, other: Tally) {
        self.total += other.total;
        self.failed += other.failed;
        self.times.extend(other.times);
        self.bytes += other.bytes;
        other
            .statuses
            .into_iter()
            .for_each(|(status, count)| *self.statuses.entry(status).or_default() += count);
        other
            .failures
            .into_iter()
            .for_each(|(reason, count)| *self.failures.entry(reason).or_default() += count);
        self.end = self.end.max(other.end);
    }
}

impl Plan {
    /// Lets each user take turns until the plan is done, and reports it. `turn` is what a user does in one turn.
    pub fn run(
        &self,
        is_quiet: bool,
        output: Option<&str>,
        turn: &(dyn Fn(&Client, &mut Tally) + Sync),
    ) -> Result<bool> {
        let progress = Progress::default();
        let next = AtomicU64::new(0);
        let start = Instant::now();
        let is_late = || {
            self.duration
                .is_some_and(|duration| start.elapsed() >= duration)
        };
        let is_over = || is_late() || self.turns.is_some_and(|turns| next.load(Relaxed) >= turns);
        // In small steps, so that nobody waits for a time after the end
        let wait_until = |time: Duration, is_enough: &dyn Fn() -> bool| {
            while start.elapsed() < time && !is_enough() {
                thread::sleep(
                    time.saturating_sub(start.elapsed())
                        .min(Duration::from_millis(20)),
                );
            }
        };
        let user = |index: u64| -> Result<Tally> {
            // Everyone has their own connection and cookies
            let client = client(None, Some(Cookies::default()), &self.certificates)?;
            let mut tally = Tally::new(&progress);
            wait_until(
                self.ramp_up.mul_f64(index as f64 / self.users as f64),
                &is_over,
            );
            while !is_over() {
                let number = next.fetch_add(1, Relaxed);
                if self.turns.is_some_and(|turns| number >= turns) {
                    break;
                }
                if let Some(rate) = self.rate {
                    wait_until(
                        Duration::try_from_secs_f64(number as f64 / rate).unwrap_or(Duration::MAX),
                        &is_late,
                    );
                    if is_late() {
                        break;
                    }
                }
                turn(&client, &mut tally);
            }
            Ok(tally)
        };

        let mut all = Tally::new(&progress);
        thread::scope(|scope| {
            let start_user =
                |index| thread::Builder::new().spawn_scoped(scope, move || user(index));
            let users: Vec<_> = (0..self.users)
                .map(start_user)
                .collect::<std::io::Result<_>>()
                .map_err(|error| {
                    // The ones that started already have to stop
                    next.store(u64::MAX / 2, Relaxed);
                    format!("Can't start {} users: {error}", self.users)
                })?;
            let is_shown = !is_quiet && stderr().is_terminal();
            while is_shown && users.iter().any(|user| !user.is_finished()) {
                let (total, failed, seconds) = (
                    progress.total.load(Relaxed),
                    progress.failed.load(Relaxed),
                    start.elapsed().as_secs_f64(),
                );
                eprint!(
                    "\r\x1b[K{seconds:.0} s: {total} requests, {:.1} per second, {failed} failed",
                    total as f64 / seconds.max(0.001)
                );
                thread::sleep(Duration::from_millis(100));
            }
            if is_shown {
                eprint!("\r\x1b[K");
            }
            for user in users {
                all.add(user.join().map_err(|_| "A user crashed")??);
            }
            Ok::<_, String>(())
        })?;

        if all.total == 0 {
            return Err("Nothing was sent".into());
        }
        let report = Report::new(all, start);
        if !is_quiet {
            print(&report.describe())?;
        }
        if let Some(file) = output {
            store::write(file, &report.as_json())?;
            if !is_quiet {
                print(&format!("Wrote the results to {file}\n"))?;
            }
        }
        Ok(report.failed == 0)
    }
}

struct Report {
    seconds: f64,
    total: u64,
    failed: u64,
    bytes: u64,
    /// Milliseconds of each answer, the fastest first
    times: Vec<f64>,
    statuses: BTreeMap<u16, u64>,
    failures: Vec<(String, u64)>,
}

impl Report {
    fn new(tally: Tally, start: Instant) -> Self {
        let mut times: Vec<f64> = tally
            .times
            .iter()
            .map(|time| *time as f64 / 1000.0)
            .collect();
        times.sort_by(f64::total_cmp);
        let mut failures: Vec<(String, u64)> = tally.failures.into_iter().collect();
        failures.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        Report {
            seconds: tally
                .end
                .map_or(0.0, |end| (end - start).as_secs_f64())
                .max(0.001),
            total: tally.total,
            failed: tally.failed,
            bytes: tally.bytes,
            times,
            statuses: tally.statuses,
            failures,
        }
    }

    /// The time within which this part of the answers came
    fn within(&self, part: f64) -> f64 {
        let place = (self.times.len() as f64 * part).ceil() as usize;
        self.times
            .get(place.saturating_sub(1))
            .copied()
            .unwrap_or_default()
    }

    fn average(&self) -> f64 {
        self.times.iter().sum::<f64>() / self.times.len().max(1) as f64
    }

    fn describe(&self) -> String {
        let bytes = self.bytes as f64 / self.seconds;
        let size = if bytes < 1024.0 {
            format!("{bytes:.0} bytes")
        } else {
            format!("{:.1} KB", bytes / 1024.0)
        };
        let rate = self.total as f64 / self.seconds;
        let mut text = format!(
            "{} {} in {:.1} s, {rate:.1} per second, {size} per second\n",
            self.total,
            if self.total == 1 {
                "request"
            } else {
                "requests"
            },
            self.seconds
        );
        text += &if self.failed == 0 {
            format!("{GREEN}None failed{RESET}\n")
        } else {
            format!(
                "{RED}{} failed ({:.1}%){RESET}\n",
                self.failed,
                self.failed as f64 * 100.0 / self.total as f64
            )
        };
        if !self.times.is_empty() {
            let time = |milliseconds: f64| {
                if milliseconds < 10.0 {
                    format!("{milliseconds:.1} ms")
                } else {
                    format!("{milliseconds:.0} ms")
                }
            };
            text += &format!(
                "\nFastest {}, average {}, slowest {}\n",
                time(self.within(0.0)),
                time(self.average()),
                time(self.within(1.0))
            );
            text += &format!(
                "50% within {}, 95% within {}, 99% within {}\n\n",
                time(self.within(0.5)),
                time(self.within(0.95)),
                time(self.within(0.99))
            );
            text.extend(self.statuses.iter().map(|(status, count)| {
                format!("{}{status}{RESET}: {count}\n", color_of((*status).into()))
            }));
        }
        if !self.failures.is_empty() {
            text += "\nWhat failed:\n";
            text.extend(
                self.failures
                    .iter()
                    .map(|(reason, count)| format!("  {count}x {}\n", clean(reason))),
            );
        }
        text
    }

    fn as_json(&self) -> Value {
        json!({ "metrics": {
            // Milliseconds, as for all times
            "duration": (self.seconds * 1000.0).round(),
            "requests": { "total": self.total, "failed": self.failed, "errors": self.failures.iter().cloned().collect::<BTreeMap<_, _>>() },
            "latency": {
                "min": self.within(0.0), "mean": self.average(), "median": self.within(0.5),
                "p95": self.within(0.95), "p99": self.within(0.99), "max": self.within(1.0),
            },
            "throughput": { "requestsPerSecond": self.total as f64 / self.seconds, "bytesPerSecond": self.bytes as f64 / self.seconds },
            "statusCodes": self.statuses,
        }})
    }
}
