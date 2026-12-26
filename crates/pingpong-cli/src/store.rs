//! What stays on this computer between two commands, in the same files as the Node CLI: `~/.config/pingpong/*.json`

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::PathBuf;
use std::{env, process};

use pingpong_core::Result;
use serde::Serialize;
use serde::de::DeserializeOwned;

fn file(name: &str) -> Result<PathBuf> {
    let names = if cfg!(windows) {
        ["USERPROFILE", "HOME"]
    } else {
        ["HOME", "USERPROFILE"]
    };
    let home = names
        .iter()
        .filter_map(env::var_os)
        .find(|home| !home.is_empty());
    let home = home.ok_or("There is no home folder, because HOME isn't set")?;
    Ok(PathBuf::from(home)
        .join(".config/pingpong")
        .join(format!("{name}.json")))
}

/// Without a file there is nothing saved yet. One that can't be read is an error, so that it isn't replaced.
pub fn load<T: Default + DeserializeOwned>(name: &str) -> Result<T> {
    let path = file(name)?;
    match fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text)
            .map_err(|error| format!("{} can't be read: {error}", path.display())),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(T::default()),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

// shortcut: of two commands that save the same file at the same moment, only the last one counts, as in the Node CLI; lock the file when that happens to someone
pub fn save<T: Serialize>(name: &str, data: &T) -> Result<()> {
    let path = file(name)?;
    let problem = |error: std::io::Error| format!("Can't save {}: {error}", path.display());
    fs::create_dir_all(path.parent().unwrap_or(&path)).map_err(problem)?;
    // The file can be a link to another place, which has to stay one
    let target = path.canonicalize().unwrap_or(path.clone());
    let temporary = target.with_extension(format!("json.{}", process::id()));

    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    // Only for the person themself, because it can hold tokens
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let text = serde_json::to_string_pretty(data).map_err(|error| error.to_string())?;
    // Written next to it first, so that a full disk can't leave half a file
    let written = options
        .open(&temporary)
        .and_then(|mut file| file.write_all(text.as_bytes()));
    written
        .and_then(|()| fs::rename(&temporary, &target))
        .map_err(|error| {
            let _ = fs::remove_file(&temporary);
            problem(error)
        })
}
