//! Files with the result of a command, for the app that asked for it.

use crate::file_names::REGULAR;
use crate::files::{Copy, FileError, Files};
use crate::messages::{self, Text};
use crate::shell_text;

/// What a command returned. Text that is not set is empty.
pub struct CommandResult {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: String,
    /// The messages of all errors.
    pub errmsg: String,
    /// The code of the last error.
    pub err: i32,
}

impl CommandResult {
    /// The text for a single file, unless the caller has a format of its own.
    pub fn text(self, failed: bool) -> Result<String, String> {
        let code = |text: &str, block| {
            let code: Text = messages::code(&messages::utf16(text), block);
            String::from_utf16_lossy(&code)
        };
        let exit_code = code(&self.exit_code, false);
        if failed {
            return shell_text::failed_result(
                code(&self.err.to_string(), false),
                code(&self.errmsg, true),
                code(&self.stdout, true),
                code(&self.stderr, true),
                exit_code,
            );
        }
        if !self.stderr.is_empty() {
            let (stdout, stderr) = (code(&self.stdout, true), code(&self.stderr, true));
            return shell_text::full_result(stdout, stderr, exit_code);
        }
        if self.exit_code == "0" {
            return Ok(self.stdout + "\n");
        }
        shell_text::stdout_result(self.stdout, exit_code)
    }

    /// Writes one file for each part of the result.
    ///
    /// The caller waits for the file `err`, so that one comes last and is complete at once.
    pub fn write_files(
        &self,
        files: &mut Files,
        directory: &str,
        suffix: &str,
        timestamp: &str,
        keep_time: bool,
    ) -> Result<(), FileError> {
        for (name, text) in [
            ("stdout", &self.stdout),
            ("stderr", &self.stderr),
            ("exit_code", &self.exit_code),
            ("errmsg", &self.errmsg),
        ] {
            if !text.is_empty() {
                let name = format!("{name}{suffix}");
                let path = format!("{directory}/{name}");
                files.write_text(&format!("{name} "), &path, text, false)?;
            }
        }
        let separator = if suffix.is_empty() { "" } else { "-" };
        let temporary = format!("err-{timestamp}{separator}{suffix}");
        let output = Output {
            directory,
            name: &format!("err{suffix}"),
            temporary: &temporary,
            label: "err temp file",
            keep_time,
        };
        output.write(files, &self.err.to_string())
    }
}

/// A file that appears with all of its text at once.
struct Output<'a> {
    directory: &'a str,
    name: &'a str,
    temporary: &'a str,
    label: &'a str,
    keep_time: bool,
}

impl Output<'_> {
    fn write(&self, files: &mut Files, text: &str) -> Result<(), FileError> {
        let temporary = format!("{}/{}", self.directory, self.temporary);
        files.write_text(&format!("{} ", self.temporary), &temporary, text, false)?;
        files.copy_or_move(
            Some(self.label),
            Some(&temporary),
            Some(&format!("{}/{}", self.directory, self.name)),
            &Copy {
                move_file: true,
                ignore_missing_source: false,
                allowed_types: REGULAR,
                overwrite: true,
                overwrite_same_type_only: true,
                keep_time: self.keep_time,
            },
        )
    }
}

/// Writes the whole result to one file.
pub fn write_file(
    files: &mut Files,
    directory: &str,
    name: &str,
    text: &str,
    timestamp: &str,
    keep_time: bool,
) -> Result<(), FileError> {
    let output = Output {
        directory,
        name,
        temporary: &format!("{name}-{timestamp}"),
        label: "error or output temp file",
        keep_time,
    };
    output.write(files, text)
}
