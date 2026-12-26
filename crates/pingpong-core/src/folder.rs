use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use crate::Result;

/// Reads the project files in a folder. The paths have forward slashes on every system.
pub fn read_folder(folder: &Path) -> Result<BTreeMap<String, String>> {
    let mut files = BTreeMap::new();
    add_files(folder, "", &mut files)?;
    Ok(files)
}

fn add_files(folder: &Path, prefix: &str, files: &mut BTreeMap<String, String>) -> Result<()> {
    let problem = |path: &Path, error: std::io::Error| format!("{}: {error}", path.display());
    for entry in fs::read_dir(folder).map_err(|error| problem(folder, error))? {
        let entry = entry.map_err(|error| problem(folder, error))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        // This doesn't follow links, so a link back to a folder above can't go around forever
        let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if name.starts_with('.') || name == "node_modules" {
            continue;
        }
        if is_folder {
            add_files(&entry.path(), &format!("{prefix}{name}/"), files)?;
        } else if name.ends_with(".yml") || name.ends_with(".suite.yaml") {
            let text =
                fs::read_to_string(entry.path()).map_err(|error| problem(&entry.path(), error))?;
            files.insert(format!("{prefix}{name}"), text);
        }
    }
    Ok(())
}

/// Reads a file that a form sends. The path was checked to stay inside the folder, but a link can still lead out.
pub fn read_file(folder: &Path, path: &str) -> Result<Vec<u8>> {
    let problem = |error| format!("{path}: {error}");
    let file = folder.join(path).canonicalize().map_err(problem)?;
    if !file.starts_with(folder.canonicalize().map_err(problem)?) {
        return Err(format!("Not a file inside the project: {path}"));
    }
    fs::read(file).map_err(problem)
}
