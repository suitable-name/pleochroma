//! The output file of a long run: written beside its target under another name, and given the
//! target's name only when it is complete.

use crate::outcome::CliError;
use std::{
    fs::File,
    io::{BufWriter, Write as _},
    path::{Path, PathBuf},
};

/// A file that is being written. Dropped before [`Target::finish`], it removes what it wrote.
pub(in crate::commands) struct Target {
    partial: PathBuf,
    out: PathBuf,
    /// Taken by [`Target::finish`].
    writer: Option<BufWriter<File>>,
    /// Whether the partial file stays when this is dropped.
    keep: bool,
}

impl Target {
    /// Creates the partial file beside `out`; no file is replaced.
    ///
    /// # Errors
    ///
    /// [`CliError::io`] when it cannot be created.
    pub(in crate::commands) fn create(out: &Path) -> Result<Self, CliError> {
        let mut name = out.file_name().unwrap_or_default().to_os_string();
        name.push(format!(".{}.partial", std::process::id()));
        let partial = out.with_file_name(name);
        let file =
            File::create_new(&partial).map_err(|error| failed("create", &partial, &error))?;
        Ok(Self {
            partial,
            out: out.to_path_buf(),
            writer: Some(BufWriter::new(file)),
            keep: false,
        })
    }

    /// The path the lines are written to until the run is complete.
    #[cfg(test)]
    pub(super) fn partial(&self) -> &Path {
        &self.partial
    }

    /// Appends `text`.
    ///
    /// # Errors
    ///
    /// [`CliError::io`] when it cannot be written.
    pub(in crate::commands) fn write(&mut self, text: &str) -> Result<(), CliError> {
        let Some(writer) = self.writer.as_mut() else {
            return Err(CliError::io("the output file is closed"));
        };
        writer
            .write_all(text.as_bytes())
            .map_err(|error| failed("write", &self.partial, &error))
    }

    /// Writes the file out and gives it the target's name. A complete file that cannot take the
    /// name stays where it is, and the error names it.
    ///
    /// # Errors
    ///
    /// [`CliError::io`] when the file cannot be written out, when a file of the target's name
    /// has appeared during the run, or when the file cannot be renamed.
    pub(in crate::commands) fn finish(mut self) -> Result<(), CliError> {
        let Some(writer) = self.writer.take() else {
            return Err(CliError::io("the output file is closed"));
        };
        let file = writer
            .into_inner()
            .map_err(|error| failed("write", &self.partial, error.error()))?;
        file.sync_all()
            .map_err(|error| failed("write", &self.partial, &error))?;
        drop(file);
        self.keep = true;
        if self.out.symlink_metadata().is_ok() {
            return Err(CliError::io(format!(
                "{} appeared during the run and is not replaced; the complete result is {}",
                self.out.display(),
                self.partial.display()
            )));
        }
        std::fs::rename(&self.partial, &self.out).map_err(|error| {
            CliError::io(format!(
                "cannot name the result {}: {error}; the complete result is {}",
                self.out.display(),
                self.partial.display()
            ))
        })
    }
}

impl Drop for Target {
    fn drop(&mut self) {
        // Closed first, so that the file can be removed everywhere.
        self.writer = None;
        if !self.keep {
            let _ = std::fs::remove_file(&self.partial);
        }
    }
}

fn failed(what: &str, path: &Path, error: &std::io::Error) -> CliError {
    CliError::io(format!("cannot {what} {}: {error}", path.display()))
}
