//! Asks for the parts of a request, for people who don't want to write them in one line

use std::io::{Write, stdin};

use pingpong_core::{Result, clean_method};

use crate::RED;
use crate::RESET;
use crate::send::{Arguments, parse_header, read_data};

/// The request is sent as if it was written with `send`, so variables, cookies and the history work as well
pub fn ask() -> Result<Arguments> {
    let method = ask_for("Method (GET)", |text| {
        if text.is_empty() {
            Ok("GET".into())
        } else {
            clean_method(&text)
        }
    })?;
    let url = ask_for("Url", |text| {
        if text.is_empty() {
            Err("A request needs a url".into())
        } else {
            Ok(text)
        }
    })?;
    let mut headers = Vec::new();
    loop {
        let header = ask_for("Header, such as \"Accept: text/plain\" (none)", |text| {
            if text.is_empty() {
                Ok(text)
            } else {
                parse_header(&text).map(|_| text)
            }
        })?;
        if header.is_empty() {
            break;
        }
        headers.push(header);
    }
    let data = match method.as_str() {
        "GET" | "HEAD" => None,
        _ => Some(ask_for(
            "Body, or @ and the path of a file with it (none)",
            |text| read_data(&text).map(|_| text),
        )?),
    };
    Ok(Arguments::new(
        method,
        url,
        headers,
        data.filter(|data| !data.is_empty()),
    ))
}

/// Asks again until the answer makes sense
fn ask_for(question: &str, read: impl Fn(String) -> Result<String>) -> Result<String> {
    loop {
        let _ = write!(anstream::stderr(), "{question}: ");
        let mut line = String::new();
        if stdin()
            .read_line(&mut line)
            .map_err(|error| error.to_string())?
            == 0
        {
            return Err("Nobody answered, so nothing was sent".into());
        }
        match read(line.trim().into()) {
            Ok(answer) => return Ok(answer),
            Err(problem) => drop(writeln!(anstream::stderr(), "{RED}{problem}{RESET}")),
        }
    }
}
