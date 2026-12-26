//! The settings of this program. A project has its own, which win there.

use clap::Args;
use pingpong_core::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::env::as_text;
use crate::{print, store};

#[derive(Args)]
pub struct Arguments {
    /// Change a setting, such as defaultTimeout=5000
    #[arg(short, long, value_name = "KEY=VALUE")]
    set: Option<String>,
    /// Print one setting
    #[arg(short, long, value_name = "KEY", conflicts_with = "set")]
    get: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Milliseconds
    pub default_timeout: u64,
    pub max_history_items: usize,
    /// Has no effect, but the Node CLI has it too
    theme: String,
    pub auto_save_history: bool,
    #[serde(flatten)]
    other: Map<String, Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            default_timeout: 30000,
            max_history_items: 100,
            theme: "dark".into(),
            auto_save_history: true,
            other: Map::new(),
        }
    }
}

impl Settings {
    pub fn load() -> Result<Self> {
        store::load("config")
    }
}

pub fn run(arguments: Arguments) -> Result<bool> {
    let mut settings = json!(Settings::load()?);
    let names = || {
        settings
            .as_object()
            .map(|all| all.keys().cloned().collect::<Vec<_>>().join(", "))
            .unwrap_or_default()
    };
    let unknown = |key: &str| format!("There is no setting {key}. There are: {}", names());
    if let Some(text) = arguments.set {
        let (key, value) = text.split_once('=').ok_or("Write a setting as key=value")?;
        if settings.get(key).is_none() {
            return Err(unknown(key));
        }
        settings[key] = serde_json::from_str(value).unwrap_or(json!(value));
        let changed: Settings = serde_json::from_value(settings)
            .map_err(|error| format!("{key} can't be {value}: {error}"))?;
        store::save("config", &changed)?;
        print(&format!("Set {key} to {value}\n"))?;
    } else if let Some(key) = arguments.get {
        let value = settings.get(&key).ok_or_else(|| unknown(&key))?;
        print(&format!("{}\n", as_text(value)))?;
    } else {
        for (key, value) in settings.as_object().into_iter().flatten() {
            print(&format!("{key}={}\n", as_text(value)))?;
        }
    }
    Ok(true)
}
