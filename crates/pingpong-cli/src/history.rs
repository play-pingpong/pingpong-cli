//! The requests that `send` made, newest first

use clap::Args;
use pingpong_core::{Incoming, Outgoing, Payload, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use time::format_description::well_known::Rfc3339;
use time::{OffsetDateTime, UtcOffset};

use crate::config::Settings;
use crate::env::as_text;
use crate::{GRAY, RESET, color_of, confirm, print, store};

#[derive(Args)]
pub struct Arguments {
    /// Delete the history
    #[arg(short, long, group = "action")]
    clear: bool,
    /// Write the history to a file
    #[arg(short, long, value_name = "FILE", group = "action")]
    export: Option<String>,
    /// Replace the history with the one in a file
    #[arg(short, long, value_name = "FILE", group = "action")]
    import: Option<String>,
}

#[derive(Default, Deserialize, Serialize)]
struct History {
    #[serde(default)]
    items: Vec<Value>,
    #[serde(flatten)]
    other: Map<String, Value>,
}

/// Adds a request with its answer. Of uploaded files only their names are kept, in `files`.
// shortcut: reads and writes the whole history each time, as the Node CLI does; use one file for each request when large answers make `send` slow
pub fn add(
    settings: &Settings,
    request: &Outgoing,
    files: &[String],
    answer: &Incoming,
    milliseconds: u64,
) -> Result<()> {
    if !settings.auto_save_history {
        return Ok(());
    }
    let now = OffsetDateTime::now_utc();
    let now = now.replace_millisecond(now.millisecond()).unwrap_or(now);
    let mut headers = Map::new();
    for (name, value) in &answer.headers {
        match headers.get_mut(name) {
            None => drop(headers.insert(name.clone(), json!(value))),
            Some(Value::Array(all)) => all.push(json!(value)),
            Some(first) => *first = json!([first, value]),
        }
    }
    let mut item = json!({
        "id": (now.unix_timestamp_nanos() / 1_000_000).to_string(),
        "timestamp": now.format(&Rfc3339).map_err(|error| error.to_string())?,
        "request": { "method": request.method, "url": request.url, "headers": request.headers },
        "response": {
            "status": answer.status,
            "statusText": answer.status_text,
            "headers": headers,
            "body": answer.text(),
            "time": milliseconds,
            "size": answer.body.len(),
        },
    });
    match &request.body {
        Some(Payload::Text(text)) => item["request"]["body"] = json!(text),
        Some(Payload::Bytes(bytes)) => {
            item["request"]["body"] = json!(format!("({} bytes that aren't text)", bytes.len()))
        }
        Some(Payload::Form(_)) => item["request"]["body"] = json!(files.join(" ")),
        None => {}
    }
    let mut history: History = store::load("history")?;
    history.items.insert(0, item);
    history.items.truncate(settings.max_history_items);
    store::save("history", &history)
}

pub fn run(arguments: Arguments) -> Result<bool> {
    let mut history: History = store::load("history")?;
    if arguments.clear {
        if !confirm("Delete the whole history?")? {
            print("Nothing was deleted\n")?;
            return Ok(true);
        }
        history.items.clear();
        store::save("history", &history)?;
        print("Deleted the history\n")?;
    } else if let Some(file) = arguments.export {
        store::write(&file, &history.items)?;
        print(&format!("Wrote the history to {file}\n"))?;
    } else if let Some(file) = arguments.import {
        let items: Vec<Value> = store::read(&file)?;
        if !items
            .iter()
            .all(|item| item["request"].is_object() && item["response"].is_object())
        {
            return Err(format!(
                "{file} isn't a history that was written with --export"
            ));
        }
        history.items = items;
        store::save("history", &history)?;
        print(&format!("Replaced the history with the one in {file}\n"))?;
    } else if history.items.is_empty() {
        print("There is no history yet\n")?;
    } else {
        const SHOWN: usize = 20;
        history
            .items
            .iter()
            .take(SHOWN)
            .try_for_each(|item| print(&describe(item)))?;
        if history.items.len() > SHOWN {
            print(&format!(
                "{GRAY}{SHOWN} of {} requests{RESET}\n",
                history.items.len()
            ))?;
        }
    }
    Ok(true)
}

fn describe(item: &Value) -> String {
    let (request, response) = (&item["request"], &item["response"]);
    let time = item["timestamp"]
        .as_str()
        .and_then(|text| OffsetDateTime::parse(text, &Rfc3339).ok())
        .map_or("?".into(), |time| {
            let time = time.to_offset(UtcOffset::local_offset_at(time).unwrap_or(UtcOffset::UTC));
            format!("{} {:02}:{:02}", time.date(), time.hour(), time.minute())
        });
    let status = response["status"].as_u64().unwrap_or_default();
    let (method, milliseconds) = (as_text(&request["method"]), as_text(&response["time"]));
    let color = color_of(status);
    format!(
        "{time}  {method:<7} {color}{status}{RESET} {GRAY}{milliseconds:>6} ms{RESET}  {}\n",
        as_text(&request["url"])
    )
}
