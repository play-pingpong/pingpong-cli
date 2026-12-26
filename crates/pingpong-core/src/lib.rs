//! Reads PingPong projects, sends their requests and runs their test suites.
//!
//! The format is described in <https://github.com/play-pingpong/pingpong-format>, and
//! `tests/cases.rs` runs its test cases.

mod assertions;
mod cookies;
mod folder;
mod http;
mod project;
mod request;
mod run;
mod values;

/// What went wrong is told in words, for the person who runs the project
pub type Result<T> = std::result::Result<T, String>;

pub use assertions::{Assertion, check};
pub use cookies::{Cookie, Cookies};
pub use folder::{read_file, read_folder};
pub use http::{Client, Incoming};
pub use project::*;
pub use request::{Outgoing, Part, Payload, build_request, clean_method, clean_url};
pub use run::{CheckResult, Options, Outcome, Run, StepResult, SuiteResult, run_all, run_suite};
pub use values::{Found, Variable, Variables, fill, parse_json, read, response_value};
