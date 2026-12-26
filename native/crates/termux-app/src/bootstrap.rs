//! Unpacks the bootstrap packages on the first start.

use std::fs;
use std::io::{self, Cursor, Read, Write};
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::Path;

use zip::result::ZipError;
use zip::ZipArchive;

use crate::files::{paths, Exception, FileError, Files};

/// The entry that lists the symbolic links, which the archive cannot hold itself.
const SYMLINKS: &str = "SYMLINKS.txt";
/// Entries that start like this are programs.
const PROGRAMS: [&str; 4] = ["bin/", "libexec", "lib/apt/apt-helper", "lib/apt/methods"];

/// Why the packages could not be unpacked.
#[derive(Debug)]
pub enum Failure {
    /// A directory could not be created.
    Directory(FileError),
    Other(Exception),
}

impl From<FileError> for Failure {
    fn from(error: FileError) -> Self {
        Self::Directory(error)
    }
}

impl From<Exception> for Failure {
    fn from(exception: Exception) -> Self {
        Self::Other(exception)
    }
}

impl From<ZipError> for Failure {
    fn from(error: ZipError) -> Self {
        Exception::new("java.util.zip.ZipException", error.to_string()).into()
    }
}

fn runtime(message: String) -> Failure {
    Exception::new("java.lang.RuntimeException", message).into()
}

/// Unpacks `archive` into `directory` and then creates the links that it lists.
pub fn extract(files: &mut Files, archive: &[u8], directory: &str) -> Result<(), Failure> {
    let mut archive = ZipArchive::new(Cursor::new(archive))?;
    let mut links = Vec::new();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        // Java reads all names as UTF-8, whatever the archive says.
        let name = String::from_utf8_lossy(entry.name_raw()).into_owned();
        if name == SYMLINKS {
            let mut list = Vec::new();
            entry.read_to_end(&mut list).map_err(unreadable)?;
            for line in String::from_utf8_lossy(&list).lines() {
                let (target, link) = parse_link(line)
                    .ok_or_else(|| runtime(format!("Malformed symlink line: {line}")))?;
                let link = format!("{directory}/{link}");
                create_parent(files, &link)?;
                links.push((target.to_owned(), link));
            }
            continue;
        }

        let path = format!("{directory}/{name}");
        if name.ends_with('/') {
            let path = paths::file_path(&path);
            files.create_directory(None, Some(&path.to_string_lossy()), Default::default())?;
            continue;
        }
        create_parent(files, &path)?;
        let path = paths::file_path(&path);
        write_file(&mut entry, &path)?;
        if PROGRAMS.iter().any(|program| name.starts_with(program)) {
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700))
                .map_err(|error| Exception::errno("chmod", &error))?;
        }
    }

    if links.is_empty() {
        return Err(runtime(format!("No {SYMLINKS} encountered")));
    }
    for (target, link) in links {
        symlink(target, link).map_err(|error| Exception::errno("symlink", &error))?;
    }
    Ok(())
}

/// Splits `target←link`.
fn parse_link(line: &str) -> Option<(&str, &str)> {
    // As in Java, arrows at the end do not count.
    let (target, link) = line.trim_end_matches('←').split_once('←')?;
    (!link.contains('←')).then_some((target, link))
}

fn create_parent(files: &mut Files, path: &str) -> Result<(), FileError> {
    let path = paths::file_path(path);
    let parent = path.parent().unwrap_or(Path::new("/"));
    files.create_directory(None, Some(&parent.to_string_lossy()), Default::default())
}

fn unreadable(error: io::Error) -> Exception {
    Exception::new("java.util.zip.ZipException", error.to_string())
}

fn write_file(entry: &mut impl Read, path: &Path) -> Result<(), Exception> {
    let mut file = fs::File::create(path).map_err(|error| Exception::open(path, &error))?;
    let mut buffer = [0; 64 * 1024];
    loop {
        let length = entry.read(&mut buffer).map_err(unreadable)?;
        if length == 0 {
            return Ok(());
        }
        file.write_all(&buffer[..length])
            .map_err(|error| Exception::write(&error))?;
    }
}

#[cfg(test)]
mod tests {
    use super::parse_link;

    #[test]
    fn a_link_has_two_parts() {
        assert_eq!(parse_link("a b←./c"), Some(("a b", "./c")));
        assert_eq!(parse_link("←c"), Some(("", "c")));
        assert_eq!(parse_link("a←c←←"), Some(("a", "c")));
        for line in ["", "a", "a←", "←", "a←b←c", "a←←c"] {
            assert_eq!(parse_link(line), None, "{line}");
        }
    }
}
