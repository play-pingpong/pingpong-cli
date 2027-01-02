//! Reads PingPong projects, sends their requests and runs their test suites.
//!
//! The format is described in <https://github.com/play-pingpong/pingpong-format>, and
//! `tests/cases.rs` runs its test cases.

mod assertions;
mod certificates;
mod change;
mod cookies;
mod folder;
mod http;
mod oauth;
mod project;
mod request;
mod rows;
mod run;
mod values;

/// What went wrong is told in words, for the person who runs the project
pub type Result<T> = std::result::Result<T, String>;

pub use assertions::{Assertion, check};
pub use certificates::Certificates;
pub use change::change_file;
pub use cookies::{Cookie, Cookies};
pub use folder::{Files, read_file, read_folder, write_file};
pub use http::{Client, Incoming};
pub use oauth::{TokenRequest, Tokens};
pub use project::*;
pub use request::{GetToken, Outgoing, Part, Payload, build_request, clean_method, clean_url};
pub use rows::{Row, parse_rows};
pub use run::{
    CheckResult, Options, Outcome, Run, StepResult, SuiteResult, request_paths, run_all,
    run_requests, run_suite,
};
pub use values::{Found, Variable, Variables, fill, parse_json, read, response_value};
