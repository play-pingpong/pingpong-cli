//! The environments of this computer. The ones of a project are files in its folder instead.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use clap::Subcommand;
use pingpong_core::Result;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::{GRAY, GREEN, RESET, confirm, print, store};

#[derive(Subcommand)]
pub enum Command {
    /// List the environments
    #[command(name = "env")]
    List,
    /// Create an environment
    #[command(name = "env:create")]
    Create { name: String },
    /// Set a variable of an environment
    #[command(name = "env:set")]
    Set {
        name: String,
        key: String,
        #[arg(allow_hyphen_values = true)]
        value: String,
    },
    /// Print one variable of an environment, or all of them
    #[command(name = "env:get")]
    Get { name: String, key: Option<String> },
    /// Choose the environment that other commands use
    #[command(name = "env:use")]
    Use { name: String },
    /// Delete an environment
    #[command(name = "env:delete")]
    Delete { name: String },
}

#[derive(Default, Deserialize, Serialize)]
pub struct Environments {
    #[serde(default)]
    environments: BTreeMap<String, Environment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    active: Option<String>,
    #[serde(flatten)]
    other: Map<String, Value>,
}

#[derive(Deserialize, Serialize)]
struct Environment {
    name: String,
    #[serde(default)]
    variables: Map<String, Value>,
    #[serde(flatten)]
    other: Map<String, Value>,
}

impl Environments {
    pub fn load() -> Result<Self> {
        store::load("environments")
    }

    fn save(&self) -> Result<()> {
        store::save("environments", self)
    }

    fn get(&mut self, name: &str) -> Result<&mut Environment> {
        self.environments
            .get_mut(name)
            .ok_or_else(|| format!("There is no environment '{name}'"))
    }

    fn active(&mut self) -> Option<&mut Environment> {
        self.environments.get_mut(self.active.as_deref()?)
    }

    /// The variables of an environment, or of the one in use when none is named
    pub fn variables(&self, name: Option<&str>) -> Result<Variables> {
        let environment = match name {
            Some(name) => Some(
                self.environments
                    .get(name)
                    .ok_or_else(|| format!("There is no environment '{name}'"))?,
            ),
            None => self
                .active
                .as_ref()
                .and_then(|name| self.environments.get(name)),
        };
        Ok(Variables {
            values: environment
                .map(|environment| environment.variables.clone())
                .unwrap_or_default(),
            environment: environment.map(|environment| environment.name.clone()),
        })
    }

    /// Keeps values for the next command. Gives the name of the environment, if one is in use.
    pub fn keep(&mut self, values: Vec<(String, Value)>) -> Result<Option<String>> {
        let Some(environment) = self.active() else {
            return Ok(None);
        };
        environment.variables.extend(
            values
                .into_iter()
                .map(|(name, value)| (name, json!(as_text(&value)))),
        );
        let name = environment.name.clone();
        self.save()?;
        Ok(Some(name))
    }
}

#[derive(Clone, Default)]
pub struct Variables {
    pub values: Map<String, Value>,
    /// Where they come from
    environment: Option<String>,
}

/// `{{NAME}}`, `${NAME}` and `$NAME`
static VARIABLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\{\{\s*([A-Za-z0-9_.-]+)\s*\}\}|\$\{([A-Za-z0-9_.-]+)\}|\$([A-Za-z_][A-Za-z0-9_]*)",
    )
    .unwrap()
});

/// The names of the variables that a text uses
pub fn names(text: &str) -> impl Iterator<Item = &str> {
    VARIABLE.captures_iter(text).filter_map(|found| {
        let name = found.get(1).or(found.get(2)).or(found.get(3));
        name.map(|name| name.as_str())
    })
}

impl Variables {
    /// Fills in `{{NAME}}`, `${NAME}` and `$NAME`. Values stay as they are, also when they look like a variable.
    /// An unknown name is an error, except for `$NAME`, because that is often just text, as in GraphQL.
    pub fn fill(&self, text: &str) -> Result<String> {
        let mut filled = String::new();
        let mut end = 0;
        for found in VARIABLE.captures_iter(text) {
            let place = found.get_match();
            filled += &text[end..place.start()];
            end = place.end();
            let bare = found.get(3);
            let name = found
                .get(1)
                .or(found.get(2))
                .or(bare)
                .map_or("", |name| name.as_str());
            match self.values.get(name) {
                Some(value) => filled += &as_text(value),
                None if bare.is_some() => filled += place.as_str(),
                None => {
                    let place = self
                        .environment
                        .as_ref()
                        .map_or("no environment is in use".into(), |name| {
                            format!("it isn't in '{name}'")
                        });
                    return Err(format!("Unknown variable {name}, {place}"));
                }
            }
        }
        Ok(filled + &text[end..])
    }
}

/// Text as it is, and everything else as JSON
pub fn as_text(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), String::from)
}

pub fn run(command: Command) -> Result<bool> {
    let mut all = Environments::load()?;
    match command {
        Command::List if all.environments.is_empty() => {
            print("There are no environments yet. Create one with: pingpong env:create dev\n")?
        }
        Command::List => {
            for name in all.environments.keys() {
                let line = if all.active.as_ref() == Some(name) {
                    format!("{GREEN}✓{RESET} {name} {GRAY}(in use){RESET}\n")
                } else {
                    format!("  {name}\n")
                };
                print(&line)?;
            }
        }
        // A script that starts with this must not empty what is there
        Command::Create { name } if all.environments.contains_key(&name) => {
            print(&format!("'{name}' exists already, nothing changed\n"))?
        }
        Command::Create { name } => {
            let environment = Environment {
                name: name.clone(),
                variables: Map::new(),
                other: Map::new(),
            };
            all.environments.insert(name.clone(), environment);
            all.save()?;
            print(&format!("Created '{name}'\n"))?;
        }
        Command::Set { name, key, value } => {
            all.get(&name)?.variables.insert(key.clone(), json!(value));
            all.save()?;
            // Without the value, because it can be a password and others can read the log
            print(&format!("Set {key} in '{name}'\n"))?;
        }
        Command::Get {
            name,
            key: Some(key),
        } => {
            let value = all
                .get(&name)?
                .variables
                .get(&key)
                .ok_or_else(|| format!("There is no variable {key} in '{name}'"))?;
            print(&format!("{}\n", as_text(value)))?;
        }
        Command::Get { name, key: None } => {
            for (key, value) in &all.get(&name)?.variables {
                print(&format!("{key}={}\n", as_text(value)))?;
            }
        }
        Command::Use { name } => {
            all.get(&name)?;
            all.active = Some(name.clone());
            all.save()?;
            print(&format!("'{name}' is in use now\n"))?;
        }
        Command::Delete { name } => {
            all.get(&name)?;
            if !confirm(&format!("Delete the environment '{name}'?"))? {
                print("Nothing was deleted\n")?;
                return Ok(true);
            }
            all.environments.remove(&name);
            all.active.take_if(|active| *active == name);
            all.save()?;
            print(&format!("Deleted '{name}'\n"))?;
        }
    }
    Ok(true)
}
