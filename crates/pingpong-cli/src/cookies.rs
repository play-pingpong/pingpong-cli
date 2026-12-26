//! The cookies that `send` keeps for the next command

use clap::Subcommand;
use pingpong_core::{Cookies, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{GRAY, RESET, confirm, print, store};

#[derive(Subcommand)]
pub enum Command {
    /// List the cookies
    #[command(name = "cookies")]
    List,
    /// Delete the cookies of a domain, or all of them
    #[command(name = "cookies:clear")]
    Clear {
        domain: Option<String>,
        /// Delete all cookies, which is also what happens without a domain
        #[arg(short, long, conflicts_with = "domain")]
        all: bool,
    },
    /// Write the cookies to a file
    #[command(name = "cookies:export")]
    Export { file: String },
    /// Replace the cookies with the ones in a file
    #[command(name = "cookies:import")]
    Import { file: String },
}

#[derive(Default, Deserialize, Serialize)]
struct Saved {
    #[serde(default)]
    cookies: Cookies,
    #[serde(flatten)]
    other: Map<String, Value>,
}

pub fn load() -> Result<Cookies> {
    Ok(store::load::<Saved>("cookies")?.cookies)
}

pub fn save(cookies: Cookies) -> Result<()> {
    let saved: Saved = store::load("cookies")?;
    store::save("cookies", &Saved { cookies, ..saved })
}

pub fn run(command: Command) -> Result<bool> {
    let mut cookies = load()?;
    match command {
        Command::List if cookies.0.is_empty() => print("There are no cookies\n")?,
        Command::List => {
            for (domain, list) in &cookies.0 {
                print(&format!("{domain}\n"))?;
                for cookie in list {
                    let rules = [
                        cookie.path.as_ref().map(|path| format!("path {path}")),
                        cookie.expires.map(|end| format!("until {}", end.date())),
                        cookie.http_only.then(|| "httpOnly".into()),
                        cookie.secure.then(|| "secure".into()),
                        cookie
                            .same_site
                            .as_ref()
                            .map(|rule| format!("sameSite {rule}")),
                    ];
                    let rules = rules.into_iter().flatten().collect::<Vec<_>>().join(", ");
                    print(&format!(
                        "  {}={} {GRAY}{rules}{RESET}\n",
                        cookie.name, cookie.value
                    ))?;
                }
            }
        }
        Command::Clear {
            domain: Some(domain),
            ..
        } => {
            if cookies
                .0
                .remove(&domain.trim_start_matches('.').to_lowercase())
                .is_none()
            {
                print(&format!("There are no cookies for {domain}\n"))?;
                return Ok(true);
            }
            save(cookies)?;
            print(&format!("Deleted the cookies for {domain}\n"))?;
        }
        Command::Clear { domain: None, .. } => {
            if !confirm("Delete all cookies?")? {
                print("Nothing was deleted\n")?;
                return Ok(true);
            }
            save(Cookies::default())?;
            print("Deleted all cookies\n")?;
        }
        Command::Export { file } => {
            store::write(&file, &cookies)?;
            print(&format!("Wrote the cookies to {file}\n"))?;
        }
        Command::Import { file } => {
            cookies = store::read(&file)?;
            save(cookies)?;
            print(&format!("Replaced the cookies with the ones in {file}\n"))?;
        }
    }
    Ok(true)
}
