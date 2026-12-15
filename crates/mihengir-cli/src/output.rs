//! Writes a file so that it is there as a whole or not at all.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::run::interrupted;
use crate::{Exit, Failure, shown};

/// Fails if there is something at `path`, also a link that leads nowhere.
pub(crate) fn check_free(path: &Path) -> Result<(), Failure> {
    match fs::symlink_metadata(path) {
        Ok(_) => Err(exists(path)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(failed(path, &error)),
    }
}

/// Fails if `path` is the script itself, also through a link. A file that the
/// standard input reads counts as the script whatever the script is called:
/// names such as `/dev/stdin` do not always show which file they stand for.
pub(crate) fn check_other(path: &Path, script: &Path) -> Result<(), Failure> {
    // Whatever cannot be found is not the same, or fails later.
    let is_script = match (fs::canonicalize(path), fs::canonicalize(script)) {
        (Ok(path), Ok(script)) => path == script || is_same_file(&path, &script),
        _ => false,
    };
    if is_script || is_input(path) {
        let message = format!("the output file `{}` is the script", shown(path));
        return Err(Failure::new(Exit::Usage, message));
    }
    Ok(())
}

/// What tells files apart, whatever their names are.
#[cfg(unix)]
fn id(data: &fs::Metadata) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt;
    (data.dev(), data.ino())
}

/// Whether two names are hard links to one file.
#[cfg(unix)]
fn is_same_file(a: &Path, b: &Path) -> bool {
    let id = |path| fs::metadata(path).map(|data| id(&data)).ok();
    id(a).is_some() && id(a) == id(b)
}

/// Whether the standard input reads from the file at `path`.
#[cfg(unix)]
fn is_input(path: &Path) -> bool {
    use std::os::fd::AsFd;
    let input = io::stdin().as_fd().try_clone_to_owned();
    let input = input.and_then(|input| File::from(input).metadata());
    match (input, fs::metadata(path)) {
        (Ok(input), Ok(path)) => id(&input) == id(&path),
        _ => false,
    }
}

/// The standard library does not say on this system. Nothing is lost, as only
/// the one name gets the new content.
#[cfg(not(unix))]
fn is_same_file(_: &Path, _: &Path) -> bool {
    false
}

/// The standard library does not say on this system, and the docs do.
#[cfg(not(unix))]
fn is_input(_: &Path) -> bool {
    false
}

/// Writes `bytes` to a temporary file in the same folder and then gives it
/// its name. `replace` allows that the name is taken.
pub(crate) fn write(
    path: &Path,
    bytes: &[u8],
    replace: bool,
    is_interrupted: impl Fn() -> bool,
) -> Result<(), Failure> {
    let (file, temporary) = create(path).map_err(|error| failed(path, &error))?;
    let result = fill(file, bytes)
        .map_err(|error| failed(path, &error))
        .and_then(|()| {
            if is_interrupted() {
                return Err(interrupted());
            }
            if replace {
                fs::rename(&temporary, path).map_err(|error| failed(path, &error))
            } else {
                name(&temporary, path)
            }
        });
    // It is gone if it was renamed. Nothing can be done about other errors.
    let _ = fs::remove_file(&temporary);
    result
}

fn create(path: &Path) -> io::Result<(File, PathBuf)> {
    let mut number = 0;
    loop {
        let name = format!(".mihengir-{}-{number}.tmp", std::process::id());
        let temporary = path.with_file_name(name);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
        {
            // Left by a process that was killed, or in use by another system
            // on a shared disk.
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && number < 100 => {
                number += 1;
            }
            result => return Ok((result?, temporary)),
        }
    }
}

fn fill(mut file: File, bytes: &[u8]) -> io::Result<()> {
    file.write_all(bytes)?;
    file.sync_all()
}

/// Gives the file a name that nothing has. A second link fails if the name is
/// taken, where renaming would replace it.
fn name(temporary: &Path, path: &Path) -> Result<(), Failure> {
    match fs::hard_link(temporary, path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Err(exists(path)),
        // shortcut: memory cards and USB sticks often have no links. A file
        // that appears between these two steps is replaced; the standard
        // library has no rename that would refuse.
        Err(_) => {
            check_free(path)?;
            fs::rename(temporary, path).map_err(|error| failed(path, &error))
        }
    }
}

fn exists(path: &Path) -> Failure {
    let path = shown(path);
    Failure::new(
        Exit::Io,
        format!("`{path}` exists already; `--force` replaces it"),
    )
}

fn failed(path: &Path, error: &io::Error) -> Failure {
    Failure::new(Exit::Io, format!("cannot write `{}`: {error}", shown(path)))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::write;

    #[test]
    fn a_file_that_appears_during_the_build_stays() {
        let folder = std::env::temp_dir().join(format!("mihengir-output-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("a.stl");
        assert!(write(&path, b"one", false, || true).is_err());
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        write(&path, b"one", false, || false).unwrap();
        assert!(write(&path, b"two", false, || false).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"one");
        write(&path, b"two", true, || false).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"two");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        fs::remove_dir_all(&folder).unwrap();
    }
}
