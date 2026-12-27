use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use crate::Result;

/// Paths with forward slashes, and the text of each file
pub type Files = BTreeMap<String, String>;

/// Reads the project files in a folder. The paths have forward slashes on every system. The second map has the
/// links that weren't read, and why. A project from a stranger could otherwise send any file of this computer.
pub fn read_folder(folder: &Path) -> Result<(Files, BTreeMap<String, String>)> {
    let root = folder
        .canonicalize()
        .map_err(|error| format!("{}: {error}", folder.display()))?;
    let (mut files, mut problems) = (Files::new(), BTreeMap::new());
    add_files(&root, folder, "", &mut files, &mut problems)?;
    Ok((files, problems))
}

fn add_files(
    root: &Path,
    folder: &Path,
    prefix: &str,
    files: &mut Files,
    problems: &mut BTreeMap<String, String>,
) -> Result<()> {
    let problem = |path: &Path, error: std::io::Error| format!("{}: {error}", path.display());
    for entry in fs::read_dir(folder).map_err(|error| problem(folder, error))? {
        let entry = entry.map_err(|error| problem(folder, error))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name == "node_modules" {
            continue;
        }
        let path = entry.path();
        let kind = entry.file_type().map_err(|error| problem(&path, error))?;
        // Every `.yaml` file is read, to find requests that have the wrong ending
        let is_read = name.ends_with(".yml") || name.ends_with(".yaml");
        let is_project_file = name.ends_with(".yml") || name.ends_with(".suite.yaml");
        let shown = format!("{prefix}{name}");
        // Links to folders are never followed, so one back to a folder above can't go around forever
        if kind.is_dir() {
            add_files(root, &path, &format!("{shown}/"), files, problems)?;
            continue;
        }
        if kind.is_symlink() {
            let target = fs::metadata(&path);
            if target.as_ref().is_ok_and(fs::Metadata::is_dir) {
                problems.insert(shown, "A link to a folder is not followed".into());
                continue;
            }
            let is_inside = path
                .canonicalize()
                .is_ok_and(|target| target.starts_with(root));
            if !is_inside || !target.is_ok_and(|target| target.is_file()) {
                // It could have been a folder, when its name has no ending
                if is_project_file || !name.contains('.') {
                    let why = "A link that doesn't lead to a file inside the project";
                    problems.insert(shown, why.into());
                }
                continue;
            }
        } else if !kind.is_file() {
            // A device or a pipe could be read without end
            if is_project_file {
                problems.insert(shown, "Not a file".into());
            }
            continue;
        }
        if !is_read {
            continue;
        }
        match fs::read_to_string(&path) {
            Ok(text) => drop(files.insert(shown, text)),
            // Such a file of another tool is none of ours
            Err(error) if !is_project_file && error.kind() == ErrorKind::InvalidData => {}
            Err(error) => return Err(problem(&path, error)),
        }
    }
    Ok(())
}

/// Reads a file that a form sends. The path was checked to stay inside the folder, but a link can still lead out.
pub fn read_file(folder: &Path, path: &str) -> Result<Vec<u8>> {
    fs::read(find_file(folder, path)?).map_err(|error| format!("{path}: {error}"))
}

/// Writes a project file, if it still has the text that was read `before`. False means that something else changed it
/// or took it away, and nothing was written.
pub fn write_file(folder: &Path, path: &str, before: &str, text: &str) -> Result<bool> {
    let problem = |error| format!("{path}: {error}");
    if !folder.join(path).exists() {
        return Ok(false);
    }
    let file = find_file(folder, path)?;
    if fs::read(&file).map_err(problem)? != before.as_bytes() {
        return Ok(false);
    }
    // Written next to it and then moved in its place, so a full disk or a crash can't leave half a file. The dot
    // keeps it out of the project until then.
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let new = file.with_file_name(format!(".{name}.{}.new", std::process::id()));
    let written = (|| {
        let mut target = File::options().write(true).create_new(true).open(&new)?;
        target.write_all(text.as_bytes())?;
        target.set_permissions(fs::metadata(&file)?.permissions())?;
        target.sync_all()?;
        fs::rename(&new, &file)
    })();
    if written.is_err() {
        fs::remove_file(&new).ok();
    }
    written.map(|()| true).map_err(problem)
}

/// Where a file really is, when that is inside the project
fn find_file(folder: &Path, path: &str) -> Result<PathBuf> {
    let problem = |error| format!("{path}: {error}");
    let file = folder.join(path).canonicalize().map_err(problem)?;
    if !file.starts_with(folder.canonicalize().map_err(problem)?) {
        return Err(format!("Not a file inside the project: {path}"));
    }
    if !file.is_file() {
        return Err(format!("Not a file: {path}"));
    }
    Ok(file)
}
