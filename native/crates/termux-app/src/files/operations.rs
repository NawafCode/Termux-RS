//! The operations on files, with the checks before and after them.

use std::fs;
use std::io::Write;
use std::os::unix::fs::{symlink, OpenOptionsExt, PermissionsExt};
use std::path::Path;

use super::error::{self, Exception, FileError};
use super::paths::{
    absolute, can_execute, can_read, can_write, canonical, create_directories, entries, exists,
    file_path, is_directory, is_path_in_directories, parent,
};
use super::{delete, file_type, replace, transfer, Host, Log};
use crate::file_names::{
    file_type_names, is_permission_text, type_name, DIRECTORY, NO_EXIST, REGULAR, SYMLINK,
};
use crate::shell_text;

type Result = std::result::Result<(), FileError>;

/// The types that are copied and deleted unless the caller asks for others.
const NORMAL_TYPES: i32 = REGULAR | DIRECTORY | SYMLINK;

/// Permissions a file must have, and whether to set them first.
#[derive(Clone, Copy, Default)]
pub struct Permissions<'a> {
    /// Text like `r-x`.
    pub check: Option<&'a str>,
    pub set: bool,
    /// Whether to leave permissions that are not in `check` as they are.
    pub set_missing_only: bool,
}

/// How to copy or move a file.
pub struct Copy {
    pub move_file: bool,
    pub ignore_missing_source: bool,
    pub allowed_types: i32,
    pub overwrite: bool,
    pub overwrite_same_type_only: bool,
    /// Whether copies of regular files get the time but not the mode of the source,
    /// as before Android 8.
    pub keep_time: bool,
}

/// A file and the existing one whose place it takes.
#[derive(Clone, Copy)]
struct Replacement<'a> {
    label: &'a str,
    source: &'a str,
    destination: &'a str,
    source_file: &'a Path,
    destination_file: &'a Path,
    source_type: i32,
    destination_type: i32,
    mode: &'a str,
}

/// Copies to a path at which there is nothing.
fn copy(
    source: &Path,
    destination: &Path,
    source_type: i32,
    options: &Copy,
    is_temporary: bool,
) -> std::result::Result<(), Exception> {
    match source_type {
        DIRECTORY => transfer::copy_directory(source, destination, is_temporary),
        SYMLINK => transfer::copy_file(source, destination),
        _ if options.keep_time => transfer::check_source(source)
            .and_then(|()| transfer::copy_contents(source, destination)),
        _ => transfer::copy_file(source, destination),
    }
}

fn moved_into_itself(label: &str, source: &str, destination: &str) -> FileError {
    error::CANNOT_MOVE_INTO_ITSELF.error(&[
        &format!("{label}source directory"),
        source,
        destination,
    ])
}

/// A text before the name of a file in messages.
fn prefix(label: Option<&str>) -> String {
    match label {
        None | Some("") => String::new(),
        Some(label) => format!("{label} "),
    }
}

/// Fails if a parameter is not set. The Java API accepts null and empty paths.
fn required<'a>(
    path: Option<&'a str>,
    label: &str,
    parameter: &str,
    function: &str,
) -> std::result::Result<&'a str, FileError> {
    path.filter(|path| !path.is_empty()).ok_or_else(|| {
        error::NULL_OR_EMPTY_PARAMETER.error(&[&format!("{label}{parameter}"), function])
    })
}

pub struct Files<'a> {
    host: &'a mut dyn Host,
}

impl<'a> Files<'a> {
    pub fn new(host: &'a mut dyn Host) -> Self {
        Self { host }
    }

    fn verbose(&mut self, message: String) {
        self.host.log(Log::Verbose(message));
    }

    fn type_of(&mut self, path: &str) -> i32 {
        file_type(self.host, path, false)
    }

    /// Fails unless the directory is empty or has only files in `ignored`.
    pub fn check_directory_is_empty(
        &mut self,
        label: Option<&str>,
        path: Option<&str>,
        ignored: &[String],
        ignore_missing: bool,
    ) -> Result {
        let label = prefix(label);
        let function = "isDirectoryFileEmptyOrOnlyContainsSpecificFiles";
        let path = required(path, &label, "file path", function)?;
        match self.type_of(path) {
            DIRECTORY => {}
            NO_EXIST if ignore_missing => return Ok(()),
            NO_EXIST => {
                let label = format!(
                    "{label}directory to check if is empty or only contains specific files"
                );
                return Err(error::FILE_NOT_FOUND.labelled(label, path));
            }
            _ => return Err(error::NON_DIRECTORY_FILE.labelled(format!("{label}directory"), path)),
        }
        let files: Vec<String> = entries(&file_path(path))
            .unwrap_or_default()
            .iter()
            .map(|file| absolute(file).to_string_lossy().into_owned())
            .collect();
        if self.has_other_files(&files, ignored) {
            return Err(error::NON_EMPTY_DIRECTORY.error(&[&label, path]));
        }
        Ok(())
    }

    /// Whether one of `files`, or a file below them, is not in `ignored`. Directories
    /// that lead to an existing file in `ignored` do not count.
    pub fn has_other_files(&mut self, files: &[String], ignored: &[String]) -> bool {
        files.iter().any(|file| {
            let below = format!("{file}/");
            let is_ignored = ignored.contains(file)
                || ignored
                    .iter()
                    .any(|other| other.starts_with(&below) && self.type_of(other) != NO_EXIST);
            if !is_ignored {
                return true;
            }
            if self.type_of(file) != DIRECTORY {
                return false;
            }
            let files: Vec<String> = entries(Path::new(file))
                .unwrap_or_default()
                .iter()
                .map(|file| file.to_string_lossy().into_owned())
                .collect();
            self.has_other_files(&files, ignored)
        })
    }

    /// Fails if there is no regular file or it lacks permissions.
    pub fn check_regular_file(
        &mut self,
        label: Option<&str>,
        path: Option<&str>,
        parent_directory: Option<&str>,
        permissions: Permissions,
        ignore_errors_under_parent: bool,
    ) -> Result {
        let label = prefix(label);
        let function = "validateRegularFileExistenceAndPermissions";
        let path = required(path, &label, "regular file path", function)?;
        let file_label = format!("{label}file");
        let file_type = self.type_of(path);
        if file_type != NO_EXIST && file_type != REGULAR {
            return Err(error::NON_REGULAR_FILE.labelled(file_label, path));
        }
        let is_under_parent = parent_directory
            .is_some_and(|parent| is_path_in_directories(path, &[parent.to_owned()], true));
        let may_change = match parent_directory {
            None => true,
            Some(parent) => is_under_parent && self.type_of(parent) == DIRECTORY,
        };
        if file_type == REGULAR && may_change {
            self.apply_permissions(&file_label, path, permissions);
        }
        if file_type != REGULAR {
            return Err(error::FILE_NOT_FOUND.labelled(format!("{label}regular file"), path));
        }
        if is_under_parent && ignore_errors_under_parent {
            return Ok(());
        }
        match permissions.check {
            Some(check) => {
                self.check_permissions(Some(&format!("{label}regular")), Some(path), check, false)
            }
            None => Ok(()),
        }
    }

    /// Fails if there is no directory or it lacks permissions. Can create it first.
    #[expect(
        clippy::too_many_arguments,
        reason = "the parameters of the Java method"
    )]
    pub fn check_directory(
        &mut self,
        label: Option<&str>,
        path: Option<&str>,
        parent_directory: Option<&str>,
        create: bool,
        permissions: Permissions,
        ignore_errors_in_parent: bool,
        ignore_not_executable: bool,
    ) -> Result {
        let label = prefix(label);
        let function = "validateDirectoryExistenceAndPermissions";
        let path = required(path, &label, "directory file path", function)?;
        let directory_label = format!("{label}directory");
        let mut file_type = self.type_of(path);
        if file_type != NO_EXIST && file_type != DIRECTORY {
            return Err(error::NON_DIRECTORY_FILE.labelled(directory_label, path));
        }
        let is_in_parent = parent_directory
            .is_some_and(|parent| is_path_in_directories(path, &[parent.to_owned()], false));
        if create || permissions.set {
            let may_change = match parent_directory {
                None => true,
                Some(parent) => is_in_parent && self.type_of(parent) == DIRECTORY,
            };
            if may_change && create && file_type == NO_EXIST {
                self.verbose(format!("Creating {label}directory file at path \"{path}\""));
                let created = create_directories(&file_path(path));
                file_type = self.type_of(path);
                if !created && file_type != DIRECTORY {
                    let label = format!("{label}directory file");
                    return Err(error::CREATING_FAILED.error(&[&label, path]));
                }
            }
            if may_change && file_type == DIRECTORY {
                self.apply_permissions(&directory_label, path, permissions);
            }
        }
        if is_in_parent && ignore_errors_in_parent {
            return Ok(());
        }
        if file_type != DIRECTORY {
            return Err(error::FILE_NOT_FOUND.labelled(directory_label, path));
        }
        match permissions.check {
            Some(check) => self.check_permissions(
                Some(&directory_label),
                Some(path),
                check,
                ignore_not_executable,
            ),
            None => Ok(()),
        }
    }

    /// Creates an empty file and its parent directory, unless the file exists.
    pub fn create_regular_file(
        &mut self,
        label: Option<&str>,
        path: Option<&str>,
        permissions: Permissions,
    ) -> Result {
        let label = prefix(label);
        let path = required(path, &label, "file path", "createRegularFile")?;
        match self.type_of(path) {
            NO_EXIST => {}
            REGULAR => return Ok(()),
            _ => return Err(error::NON_REGULAR_FILE.labelled(format!("{label}file"), path)),
        }
        let parent_label = format!("{label}regular file parent");
        self.create_parent_directory(Some(&parent_label), Some(path))?;

        self.verbose(format!("Creating {label}regular file at path \"{path}\""));
        let file_label = format!("{label}regular file");
        let created = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o666)
            .open(file_path(path));
        if let Err(failure) = created {
            return Err(if failure.raw_os_error() == Some(libc::EEXIST) {
                error::CREATING_FAILED.error(&[&file_label, path])
            } else {
                error::CREATING_FAILED_WITH_EXCEPTION.caused_by(
                    &[&file_label, path],
                    Exception::io(error::description(&failure)),
                )
            });
        }
        self.check_regular_file(Some(&label), Some(path), None, permissions, false)
    }

    pub fn create_parent_directory(&mut self, label: Option<&str>, path: Option<&str>) -> Result {
        // Java shows a missing label here.
        let path = required(
            path,
            label.unwrap_or("null"),
            "file path",
            "createParentDirectoryFile",
        )?;
        let path = file_path(path);
        match parent(&path) {
            Some(parent) => {
                self.create_directory(label, Some(&parent.to_string_lossy()), Default::default())
            }
            None => Ok(()),
        }
    }

    pub fn create_directory(
        &mut self,
        label: Option<&str>,
        path: Option<&str>,
        permissions: Permissions,
    ) -> Result {
        self.check_directory(label, path, None, true, permissions, false, false)
    }

    /// Creates a link at `destination` to `target`.
    pub fn create_symlink(
        &mut self,
        label: Option<&str>,
        target: Option<&str>,
        destination: Option<&str>,
        allow_dangling: bool,
        overwrite: bool,
        overwrite_links_only: bool,
    ) -> Result {
        let label = prefix(label);
        let function = "createSymlinkFile";
        let target = required(target, &label, "target file path", function)?;
        let destination = required(destination, &label, "destination file path", function)?;

        let destination_file = file_path(destination);
        let target_path = match parent(&destination_file) {
            Some(parent) if !target.starts_with('/') => format!("{}/{target}", parent.display()),
            _ => target.to_owned(),
        };
        let target_type = self.type_of(&target_path);
        let destination_type = self.type_of(destination);
        if target_type == NO_EXIST && !allow_dangling {
            let label = format!("{label}symlink target file");
            return Err(error::FILE_NOT_FOUND.labelled(label, &target_path));
        }
        if destination_type != NO_EXIST {
            if !overwrite {
                return Ok(());
            }
            if overwrite_links_only && destination_type != SYMLINK {
                return Err(error::CANNOT_OVERWRITE_NON_SYMLINK.error(&[
                    &format!("{label} file"),
                    destination,
                    target,
                    type_name(destination_type),
                ]));
            }
            let label = format!("{label}symlink destination");
            self.delete_normal(&label, destination)?;
        } else {
            let label = format!("{label}symlink destination file parent");
            self.create_parent_directory(Some(&label), Some(destination))?;
        }

        self.verbose(format!(
            "Creating {label}symlink file at path \"{destination}\" to \"{target}\""
        ));
        symlink(target, destination).map_err(|failure| {
            error::CREATING_SYMLINK_FAILED.caused_by(
                &[&format!("{label}symlink file"), destination, target],
                Exception::errno("symlink", &failure),
            )
        })
    }

    pub fn copy_or_move(
        &mut self,
        label: Option<&str>,
        source: Option<&str>,
        destination: Option<&str>,
        options: &Copy,
    ) -> Result {
        let label = prefix(label);
        let source = required(source, &label, "source file path", "copyOrMoveFile")?;
        let destination = required(
            destination,
            &label,
            "destination file path",
            "copyOrMoveFile",
        )?;
        let (mode, mode_past) = if options.move_file {
            ("Moving", "moved")
        } else {
            ("Copying", "copied")
        };
        let failed = |exception| {
            error::COPYING_OR_MOVING_FAILED.caused_by(
                &[&format!("{mode} {label}file"), source, destination],
                exception,
            )
        };

        self.verbose(format!(
            "{mode} {label}source file from \"{source}\" to destination \"{destination}\""
        ));
        let (source_file, destination_file) = (file_path(source), file_path(destination));
        let source_type = self.type_of(source);
        let destination_type = self.type_of(destination);
        let canonical_source = canonical(&source_file).map_err(failed)?;
        let canonical_destination = canonical(&destination_file).map_err(failed)?;

        if source_type == NO_EXIST {
            if options.ignore_missing_source {
                return Ok(());
            }
            return Err(error::FILE_NOT_FOUND.labelled(format!("{label}source file"), source));
        }
        if options.allowed_types & source_type <= 0 {
            // One argument is missing, so Java shows this message with its placeholders.
            return Err(error::NOT_ALLOWED_FILE_TYPE.error(&[
                &format!("{label}source file meant to be {mode_past}"),
                source,
                &type_names(options.allowed_types),
            ]));
        }
        if canonical_source == canonical_destination {
            return Err(error::SAME_PATH.error(&[
                &format!("{mode} {label}source file"),
                source,
                destination,
            ]));
        }
        if destination_type != NO_EXIST {
            if !options.overwrite {
                return Ok(());
            }
            if options.overwrite_same_type_only && destination_type != source_type {
                return Err(error::CANNOT_OVERWRITE_DIFFERENT_TYPE.error(&[
                    &format!("{label}source file"),
                    &mode.to_lowercase(),
                    source,
                    destination,
                    type_name(destination_type),
                    type_name(source_type),
                ]));
            }
            let replacement = Replacement {
                label: &label,
                source,
                destination,
                source_file: &source_file,
                destination_file: &destination_file,
                source_type,
                destination_type,
                mode,
            };
            return self.replace(&replacement, options);
        }

        if options.move_file {
            self.verbose("Attempting to rename source to destination.".to_owned());
            if fs::rename(&source_file, &destination_file).is_ok() {
                return self.finish_copy(&label, source, mode, true);
            }
            if source_type == DIRECTORY && replace::contains(&source_file, &destination_file) {
                return Err(moved_into_itself(&label, source, destination));
            }
            self.verbose(format!(
                "Renaming {label}source file to destination failed, attempting to copy."
            ));
        }

        self.verbose("Attempting to copy source to destination.".to_owned());
        let parent_label = format!("{label}dest file parent");
        self.create_parent_directory(Some(&parent_label), Some(destination))?;
        copy(&source_file, &destination_file, source_type, options, false).map_err(failed)?;
        self.finish_copy(&label, source, mode, options.move_file)
    }

    /// Copies or moves a file to the place of another one, which is only deleted once the new
    /// one is next to it. Until then both stay as they are if something fails. A directory of
    /// which only some files can be deleted loses those, but the source is kept.
    fn replace(&mut self, replacement: &Replacement, options: &Copy) -> Result {
        let Replacement {
            label,
            source,
            destination,
            source_file,
            destination_file,
            source_type,
            destination_type,
            mode,
        } = *replacement;
        let failed = |exception| {
            error::COPYING_OR_MOVING_FAILED.caused_by(
                &[&format!("{mode} {label}file"), source, destination],
                exception,
            )
        };
        let destination_label = format!("{label}destination");
        if NORMAL_TYPES & destination_type <= 0 {
            // Returns the error for this type.
            self.delete_normal(&destination_label, destination)?;
        }
        replace::check_replaceable(destination_file).map_err(|exception| {
            error::DELETING_FAILED.caused_by(
                &[&format!("{destination_label} file"), destination],
                exception,
            )
        })?;

        // The paths can lead through each other, like `a` and `a/../b`.
        let old_source = replace::resolve_directory(source_file).map_err(failed)?;
        let target = replace::resolve_directory(destination_file).map_err(failed)?;
        let (old_source, target) = (old_source.as_path(), target.as_path());
        let target_text = target.to_str().unwrap_or(destination);
        // A slash after the name of a link makes it look like a directory.
        let moves_directory = options.move_file && replace::is_real_directory(old_source);
        let replaces_directory = replace::is_real_directory(target);

        if replace::is_same_file(source_file, destination_file) {
            if replace::is_same_entry(source_file, destination_file)
                || !options.move_file && !replace::has_hard_links(source_file)
            {
                return Err(error::SAME_PATH.error(&[
                    &format!("{mode} {label}source file"),
                    source,
                    destination,
                ]));
            }
            if options.move_file {
                // The names are hard links, or differ only in the case of letters. Renaming the
                // file directly can do nothing, and deleting one name can delete the file.
                self.rename_in_steps(old_source, target).map_err(failed)?;
                self.verbose(format!("{mode} successful."));
                return Ok(());
            }
        }
        if replaces_directory && replace::contains(target, old_source) {
            return Err(error::CANNOT_OVERWRITE_DIRECTORY_OF_SOURCE.error(&[
                &format!("{label}source file"),
                &mode.to_lowercase(),
                source,
                destination,
            ]));
        }
        if moves_directory && replace::contains(old_source, target) {
            return Err(moved_into_itself(label, source, destination));
        }

        let temporary = replace::temporary_path(target);
        if options.move_file {
            self.verbose("Attempting to rename source to destination.".to_owned());
            // Only a file that is not a directory can be replaced in a single step.
            if !moves_directory && !replaces_directory && fs::rename(old_source, target).is_ok() {
                self.verbose(format!("{mode} successful."));
                return Ok(());
            }
            if fs::rename(old_source, &temporary).is_ok() {
                if let Err(error) = self.delete_normal(&destination_label, target_text) {
                    self.rename_back(&temporary, old_source);
                    return Err(error);
                }
                if let Err(error) = fs::rename(&temporary, target) {
                    self.rename_back(&temporary, old_source);
                    return Err(failed(Exception::nio(destination_file, &error)));
                }
                self.verbose(format!("{mode} successful."));
                return Ok(());
            }
            self.verbose(format!(
                "Renaming {label}source file to destination failed, attempting to copy."
            ));
        }

        self.verbose("Attempting to copy source to destination.".to_owned());
        let parent_label = format!("{label}dest file parent");
        self.create_parent_directory(Some(&parent_label), Some(destination))?;
        let result = copy(source_file, &temporary, source_type, options, true)
            .map_err(|exception| {
                failed(replace::with_path(exception, &temporary, destination_file))
            })
            .and_then(|()| {
                if !replaces_directory && !replace::is_real_directory(&temporary) {
                    return Ok(());
                }
                self.delete_normal(&destination_label, target_text)
            })
            .and_then(|()| {
                fs::rename(&temporary, target)
                    .map_err(|error| failed(Exception::nio(destination_file, &error)))
            });
        if result.is_err() {
            // A part of a copy must not stay behind.
            let _ = delete::delete(&temporary);
            return result;
        }
        self.finish_copy(label, source, mode, options.move_file)
    }

    /// Renames a file to a name that already leads to it, or that is a hard link of it.
    fn rename_in_steps(
        &mut self,
        source: &Path,
        destination: &Path,
    ) -> std::result::Result<(), Exception> {
        let temporary = replace::temporary_path(source);
        fs::rename(source, &temporary).map_err(|error| Exception::nio(source, &error))?;
        if let Err(error) = fs::rename(&temporary, destination) {
            self.rename_back(&temporary, source);
            return Err(Exception::nio(destination, &error));
        }
        // Renaming a file to one of its hard links does nothing, so this name is still there.
        if fs::symlink_metadata(&temporary).is_ok() {
            fs::remove_file(&temporary).map_err(|error| Exception::nio(source, &error))?;
        }
        Ok(())
    }

    fn rename_back(&mut self, temporary: &Path, source: &Path) {
        if let Err(error) = fs::rename(temporary, source) {
            self.host.log(Log::Error(format!(
                "The file \"{}\" is now at \"{}\", since it could not be renamed back: {error}",
                source.display(),
                temporary.display()
            )));
        }
    }

    fn finish_copy(&mut self, label: &str, source: &str, mode: &str, move_file: bool) -> Result {
        if move_file {
            self.delete_normal(&format!("{label}source"), source)?;
        }
        self.verbose(format!("{mode} successful."));
        Ok(())
    }

    fn delete_normal(&mut self, label: &str, path: &str) -> Result {
        self.delete(Some(label), Some(path), true, false, NORMAL_TYPES)
    }

    /// Deletes a file, or a directory with everything in it.
    pub fn delete(
        &mut self,
        label: Option<&str>,
        path: Option<&str>,
        ignore_missing: bool,
        ignore_wrong_type: bool,
        allowed_types: i32,
    ) -> Result {
        let label = prefix(label);
        let path = required(path, &label, "file path", "deleteFile")?;
        let file_type = self.type_of(path);
        let type_name = type_name(file_type);
        self.verbose(format!(
            "Processing delete of {label}file at path \"{path}\" of type \"{type_name}\""
        ));
        let target = format!("{label}file meant to be deleted");
        if file_type == NO_EXIST {
            if ignore_missing {
                return Ok(());
            }
            return Err(error::FILE_NOT_FOUND.labelled(target, path));
        }
        if allowed_types & file_type <= 0 {
            let allowed = type_names(allowed_types);
            if ignore_wrong_type {
                self.verbose(format!("Ignoring deletion of {label}file at path \"{path}\" of type \"{type_name}\" not matching allowed file types: {allowed}"));
                return Ok(());
            }
            return Err(error::NOT_ALLOWED_FILE_TYPE.error(&[&target, path, type_name, &allowed]));
        }

        self.verbose(format!("Deleting {label}file at path \"{path}\""));
        delete::delete(&file_path(path)).map_err(|exception| {
            error::DELETING_FAILED.caused_by(&[&format!("{label}file"), path], exception)
        })?;
        if self.type_of(path) != NO_EXIST {
            return Err(error::STILL_EXISTS_AFTER_DELETING.error(&[&target, path]));
        }
        Ok(())
    }

    /// Deletes everything in a directory, or creates it.
    pub fn clear_directory(&mut self, label: Option<&str>, path: Option<&str>) -> Result {
        let label = prefix(label);
        let path = required(path, &label, "file path", "clearDirectory")?;
        self.verbose(format!("Clearing {label}directory at path \"{path}\""));
        let directory_label = format!("{label}directory");
        match self.type_of(path) {
            DIRECTORY => delete::delete_contents(&file_path(path)).map_err(|exception| {
                error::CLEARING_FAILED.caused_by(&[&directory_label, path], exception)
            }),
            NO_EXIST => self.create_directory(Some(&label), Some(path), Default::default()),
            _ => Err(error::NON_DIRECTORY_FILE.labelled(directory_label, path)),
        }
    }

    /// Deletes files that were not changed after `cutoff`, in milliseconds since 1970.
    ///
    /// The host decides which directories below `path` to search. Directories stay.
    pub fn delete_old_files(
        &mut self,
        label: Option<&str>,
        path: Option<&str>,
        days: i32,
        cutoff: i64,
        ignore_missing: bool,
        allowed_types: i32,
    ) -> Result {
        let label = prefix(label);
        let function = "deleteFilesOlderThanXDays";
        let path = required(path, &label, "file path", function)?;
        if days < 0 {
            return Err(error::INVALID_PARAMETER.error(&[
                &format!("{label}days"),
                function,
                " It must be >= 0.",
            ]));
        }
        self.verbose(format!(
            "Deleting files under {label}directory at path \"{path}\" older than {days} days"
        ));
        match self.type_of(path) {
            DIRECTORY => {}
            NO_EXIST if ignore_missing => return Ok(()),
            NO_EXIST => {
                let label = format!("{label}directory under which files had to be deleted");
                return Err(error::FILE_NOT_FOUND.labelled(label, path));
            }
            _ => return Err(error::NON_DIRECTORY_FILE.labelled(format!("{label}directory"), path)),
        }
        let mut old_files = Vec::new();
        let search = self.find_old_files(&file_path(path), cutoff, &mut old_files);
        if search.is_none() {
            return Ok(());
        }
        let label = format!("{label} directory sub");
        for file in old_files {
            self.delete(Some(&label), Some(&file), true, true, allowed_types)?;
        }
        Ok(())
    }

    /// Looks at the target of links, for the time as well as for directories.
    fn find_old_files(
        &mut self,
        directory: &Path,
        cutoff: i64,
        found: &mut Vec<String>,
    ) -> Option<()> {
        for file in entries(directory).unwrap_or_default() {
            if is_directory(&file) {
                if self.host.accepts_directory(&file.to_string_lossy())? {
                    self.find_old_files(&file, cutoff, found)?;
                }
            } else if !exists(&file) || modification_time(&file) <= cutoff {
                found.push(absolute(&file).to_string_lossy().into_owned());
            }
        }
        Some(())
    }

    /// Fails if there is something other than a regular file to read.
    ///
    /// `label` ends with a space if there is one, as in the Java methods for reading.
    pub fn check_file_to_read(&mut self, label: &str, path: &str, ignore_missing: bool) -> Result {
        match self.type_of(path) {
            REGULAR => Ok(()),
            NO_EXIST if ignore_missing => Ok(()),
            NO_EXIST => {
                let label = format!("{label}file meant to be read");
                Err(error::FILE_NOT_FOUND.labelled(label, path))
            }
            _ => Err(error::NON_REGULAR_FILE.labelled(format!("{label}file"), path)),
        }
    }

    /// Creates the parent directory of a file that is about to be written.
    pub fn prepare_file_to_write(&mut self, label: &str, path: &str) -> Result {
        let file_type = self.type_of(path);
        if file_type != NO_EXIST && file_type != REGULAR {
            return Err(error::NON_REGULAR_FILE.labelled(format!("{label}file"), path));
        }
        self.create_parent_directory(Some(&format!("{label}file parent")), Some(path))
    }

    /// Writes text to a file and creates its parent directory.
    ///
    /// `label` ends with a space if there is one, as in the Java method.
    pub fn write_text(&mut self, label: &str, path: &str, text: &str, append: bool) -> Result {
        const MAX_LOG_LENGTH: i64 = 4000;
        let units: Vec<u16> = text.encode_utf16().collect();
        let shown = shell_text::cut(&units, MAX_LOG_LENGTH, true, false, true);
        self.verbose(format!(
            "Writing text to {label}file at path \"{path}\":\n```\n{}\n```\n",
            String::from_utf16_lossy(&shown)
        ));
        self.prepare_file_to_write(label, path)?;

        let failed = |exception| {
            error::WRITING_TEXT_FAILED.caused_by(&[&format!("{label}file"), path], exception)
        };
        let path = file_path(path);
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .append(append)
            .truncate(!append)
            .open(&path)
            .map_err(|failure| failed(Exception::open(&path, &failure)))?;
        file.write_all(text.as_bytes())
            .map_err(|failure| failed(Exception::write(&failure)))
    }

    fn apply_permissions(&mut self, label: &str, path: &str, permissions: Permissions) {
        if let (Some(check), true) = (permissions.check, permissions.set) {
            self.set_permissions(Some(label), Some(path), check, permissions.set_missing_only);
        }
    }

    /// Changes the permissions of the owner to `permissions`, or only adds the missing ones.
    pub fn set_permissions(
        &mut self,
        label: Option<&str>,
        path: Option<&str>,
        permissions: &str,
        missing_only: bool,
    ) {
        let label = prefix(label);
        let Some(path) = path.filter(|path| !path.is_empty()) else {
            return;
        };
        if !is_permission_text(permissions) {
            let function = if missing_only {
                "setMissingFilePermissions"
            } else {
                "setFilePermissions"
            };
            self.host.log(Log::Error(format!(
                "Invalid permissionsToSet passed to {function}: \"{permissions}\""
            )));
            return;
        }
        let file = file_path(path);
        type HasAccess = fn(&Path) -> bool;
        let access: [(char, &str, HasAccess, u32); 3] = [
            ('r', "read", can_read, 0o400),
            ('w', "write", can_write, 0o200),
            ('x', "execute", can_execute, 0o100),
        ];
        for (letter, name, has_access, bit) in access {
            let wanted = permissions.contains(letter);
            if wanted == has_access(&file) || missing_only && !wanted {
                continue;
            }
            let action = match (missing_only, wanted) {
                (true, _) => "Setting missing",
                (false, true) => "Setting",
                (false, false) => "Removing",
            };
            self.verbose(format!(
                "{action} {name} permissions for {label}file at path \"{path}\""
            ));
            // Like Java, this does not report a failure. The callers check afterwards.
            if let Ok(metadata) = fs::metadata(&file) {
                let mode = metadata.permissions().mode() & 0o7777;
                let mode = if wanted { mode | bit } else { mode & !bit };
                let _ = fs::set_permissions(&file, fs::Permissions::from_mode(mode));
            }
        }
    }

    /// Fails if the app lacks one of the permissions.
    pub fn check_permissions(
        &mut self,
        label: Option<&str>,
        path: Option<&str>,
        permissions: &str,
        ignore_not_executable: bool,
    ) -> Result {
        let label = prefix(label);
        let path = required(path, &label, "file path", "checkMissingFilePermissions")?;
        if !is_permission_text(permissions) {
            self.host.log(Log::Error(format!(
                "Invalid permissionsToCheck passed to checkMissingFilePermissions: \"{permissions}\""
            )));
            return Err(error::INVALID_PERMISSIONS.error(&[]));
        }
        let file = file_path(path);
        let missing = if permissions.contains('r') && !can_read(&file) {
            error::NOT_READABLE
        } else if permissions.contains('w') && !can_write(&file) {
            error::NOT_WRITABLE
        } else if permissions.contains('x') && !ignore_not_executable && !can_execute(&file) {
            error::NOT_EXECUTABLE
        } else {
            return Ok(());
        };
        Err(missing.labelled(format!("{label}file"), path))
    }
}

fn type_names(flags: i32) -> String {
    // The port returns a `Result` only for rust-anything.
    file_type_names(flags.into()).unwrap_or_default()
}

fn modification_time(path: &Path) -> i64 {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(path).map_or(0, |metadata| {
        metadata.mtime() * 1000 + metadata.mtime_nsec() / 1_000_000
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct TestHost(Vec<String>);

    impl Host for TestHost {
        fn log(&mut self, message: Log) {
            let (Log::Verbose(text) | Log::Error(text) | Log::UntaggedError(text)) = message;
            self.0.push(text);
        }

        fn accepts_directory(&mut self, path: &str) -> Option<bool> {
            (!path.ends_with("failing")).then_some(!path.ends_with("skipped"))
        }
    }

    /// An empty directory that is deleted at the end of a test.
    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("termux-{name}-{}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self, name: &str) -> String {
            self.0.join(name).to_str().unwrap().to_owned()
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const MOVE: Copy = Copy {
        move_file: true,
        ignore_missing_source: false,
        allowed_types: NORMAL_TYPES,
        overwrite: true,
        overwrite_same_type_only: true,
        keep_time: false,
    };

    #[test]
    fn deleting_a_link_keeps_its_target() {
        let root = TestDirectory::new("link");
        fs::create_dir(root.path("target")).unwrap();
        fs::write(root.path("target/file"), "text").unwrap();
        fs::create_dir(root.path("deleted")).unwrap();
        symlink(root.path("target"), root.path("deleted/link")).unwrap();

        let mut host = TestHost(Vec::new());
        let mut files = Files::new(&mut host);
        let result = files.delete_normal("", &root.path("deleted"));
        assert_eq!(result, Ok(()));
        assert!(!Path::new(&root.path("deleted")).exists());
        assert_eq!(fs::read(root.path("target/file")).unwrap(), b"text");
    }

    #[test]
    fn a_directory_is_not_moved_into_itself() {
        let root = TestDirectory::new("move");
        fs::create_dir(root.path("a")).unwrap();
        fs::write(root.path("a/file"), "text").unwrap();

        let mut host = TestHost(Vec::new());
        let error = Files::new(&mut host)
            .copy_or_move(None, Some(&root.path("a")), Some(&root.path("a/b")), &MOVE)
            .unwrap_err();
        assert!(error.message.contains("itself") || error.message.contains("sub"));
        assert_eq!(fs::read(root.path("a/file")).unwrap(), b"text");
    }

    #[test]
    fn a_file_of_another_type_is_not_overwritten() {
        let root = TestDirectory::new("type");
        fs::create_dir(root.path("directory")).unwrap();
        fs::write(root.path("file"), "text").unwrap();

        let mut host = TestHost(Vec::new());
        let result = Files::new(&mut host).copy_or_move(
            None,
            Some(&root.path("file")),
            Some(&root.path("directory")),
            &MOVE,
        );
        assert!(result.is_err());
        assert!(Path::new(&root.path("directory")).is_dir());
        assert!(Path::new(&root.path("file")).is_file());
    }

    const COPY: Copy = Copy {
        move_file: false,
        ..MOVE
    };

    fn run(root: &TestDirectory, source: &str, destination: &str, options: &Copy) -> i32 {
        let mut host = TestHost(Vec::new());
        let (source, destination) = (root.path(source), root.path(destination));
        Files::new(&mut host)
            .copy_or_move(None, Some(&source), Some(&destination), options)
            .map_or_else(|error| error.code, |()| 0)
    }

    /// The names of all files in a directory, to notice what is lost or left behind.
    fn names(root: &TestDirectory, path: &str) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(root.path(path))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_directory_is_not_replaced_by_something_in_it() {
        for options in [&COPY, &MOVE] {
            let root = TestDirectory::new("ancestor");
            fs::create_dir_all(root.path("a/b/c")).unwrap();
            fs::write(root.path("a/b/c/file"), "text").unwrap();
            assert_eq!(run(&root, "a/b/c", "a", options), 254);
            assert_eq!(run(&root, "a/b", "a", options), 254);
            assert_eq!(fs::read(root.path("a/b/c/file")).unwrap(), b"text");
            assert_eq!(names(&root, "a"), ["b"]);
        }
    }

    #[test]
    fn a_directory_in_the_source_is_not_deleted_for_a_failing_move() {
        let root = TestDirectory::new("descendant");
        fs::create_dir_all(root.path("a/b")).unwrap();
        fs::write(root.path("a/b/file"), "text").unwrap();
        assert_eq!(run(&root, "a", "a/b", &MOVE), 253);
        assert_eq!(fs::read(root.path("a/b/file")).unwrap(), b"text");
    }

    #[test]
    fn hard_links_are_moved_and_copied() {
        let root = TestDirectory::new("links");
        fs::write(root.path("a"), "text").unwrap();
        fs::hard_link(root.path("a"), root.path("b")).unwrap();
        assert_eq!(run(&root, "a", "b", &COPY), 0);
        assert_eq!(names(&root, ""), ["a", "b"]);
        fs::remove_file(root.path("b")).unwrap();
        fs::hard_link(root.path("a"), root.path("b")).unwrap();
        assert_eq!(run(&root, "a", "b", &MOVE), 0);
        assert_eq!(names(&root, ""), ["b"]);
        assert_eq!(fs::read(root.path("b")).unwrap(), b"text");
    }

    #[test]
    fn the_destination_is_kept_if_the_copy_fails() {
        let root = TestDirectory::new("kept");
        fs::write(root.path("old"), "old").unwrap();
        fs::create_dir_all(root.path("directory")).unwrap();
        fs::write(root.path("directory/old"), "old").unwrap();
        // The link to nothing cannot be copied, as links in directories are followed.
        fs::create_dir_all(root.path("source")).unwrap();
        fs::write(root.path("source/file"), "new").unwrap();
        symlink("missing", root.path("source/link")).unwrap();
        assert_eq!(run(&root, "source", "directory", &COPY), 250);
        assert_eq!(names(&root, "directory"), ["old"]);
        assert_eq!(names(&root, ""), ["directory", "old", "source"]);
    }

    #[test]
    fn files_and_directories_are_replaced() {
        for options in [&COPY, &MOVE] {
            let root = TestDirectory::new("replaced");
            for directory in ["new", "old"] {
                fs::create_dir(root.path(directory)).unwrap();
                fs::write(root.path(&format!("{directory}/{directory}")), directory).unwrap();
                fs::write(root.path(&format!("{directory}-file")), directory).unwrap();
            }
            assert_eq!(run(&root, "new", "old", options), 0);
            assert_eq!(run(&root, "new-file", "old-file", options), 0);
            assert_eq!(names(&root, "old"), ["new"]);
            assert_eq!(fs::read(root.path("old-file")).unwrap(), b"new");
            let left = names(&root, "").len();
            assert_eq!(left, if options.move_file { 2 } else { 4 });
        }
    }

    #[test]
    fn old_files_are_searched_only_in_accepted_directories() {
        let root = TestDirectory::new("old");
        for directory in ["searched", "skipped"] {
            fs::create_dir(root.path(directory)).unwrap();
            fs::write(root.path(&format!("{directory}/file")), "text").unwrap();
        }
        let mut host = TestHost(Vec::new());
        let result = Files::new(&mut host).delete_old_files(
            None,
            Some(&root.path("")),
            0,
            i64::MAX,
            false,
            NORMAL_TYPES,
        );
        assert_eq!(result, Ok(()));
        assert!(!Path::new(&root.path("searched/file")).exists());
        assert!(Path::new(&root.path("searched")).is_dir());
        assert!(Path::new(&root.path("skipped/file")).exists());
    }

    #[test]
    fn nothing_is_deleted_if_the_search_stops() {
        let root = TestDirectory::new("stop");
        fs::create_dir(root.path("failing")).unwrap();
        fs::write(root.path("file"), "text").unwrap();
        let mut host = TestHost(Vec::new());
        let path = root.path("");
        let result =
            Files::new(&mut host).delete_old_files(None, Some(&path), 0, i64::MAX, false, REGULAR);
        assert_eq!(result, Ok(()));
        assert!(Path::new(&root.path("file")).exists());
    }
}
