//! Tone-mapping a summed radiance buffer to RGBA bytes, and writing those bytes out as
//! a PNG.
//!
//! Used only by `render_cmd` -- `serve` sends raw summed radiance over the wire instead
//! (see `pleochroma_net::radiance`), never tone-maps or encodes an image itself.

use glam::Vec3;
use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
use std::{
    fs::File,
    io::{BufWriter, Write as _},
    path::{Path, PathBuf},
};

/// Divides `sums` by `total_samples` and tone-maps the result to RGBA bytes.
///
/// A thin wrapper around `pleochroma::renderer::tonemap::tonemap_accumulation` in sRGB, the
/// same conversion as the GUI export, so `render` output matches it byte for byte. `sums`
/// is what [`crate::render_core::trace_samples`] returns: radiance stays summed until this
/// point.
#[must_use]
pub fn tonemap_to_rgba(width: u32, height: u32, total_samples: u32, sums: &[Vec3]) -> Vec<u8> {
    pleochroma::renderer::tonemap::tonemap_accumulation(
        width,
        height,
        total_samples.max(1),
        sums,
        pleochroma::color::ColorSpace::Srgb,
    )
}

/// The place a PNG is going to be written, opened and checked before the picture exists.
///
/// [`PngTarget::open`] creates the parent folder and a temporary file next to the final one, so
/// an output that cannot be written is found before a long trace starts, not after it.
/// [`PngTarget::write`] encodes into the temporary file and renames it over the final path only
/// after a complete write, so a failed or cancelled run never leaves a truncated PNG (and never
/// damages a picture that was already there). Dropping the target without writing removes the
/// temporary file.
#[derive(Debug)]
pub struct PngTarget {
    /// Where the finished PNG goes.
    out_path: PathBuf,
    /// The temporary file next to `out_path`.
    partial_path: PathBuf,
    /// The open temporary file; `None` once it has been written and renamed.
    file: Option<File>,
}

impl PngTarget {
    /// Creates the parent folder of `out_path` and opens the temporary file next to it.
    ///
    /// # Errors
    ///
    /// A human-readable message if `out_path` names a folder, if the parent folder cannot be
    /// created, or if the temporary file cannot be created in it.
    pub fn open(out_path: &Path) -> Result<Self, String> {
        if out_path.is_dir() {
            return Err(format!(
                "the output path {} is a folder; --out names the PNG file",
                out_path.display()
            ));
        }
        let name = out_path
            .file_name()
            .ok_or_else(|| format!("the output path {} has no file name", out_path.display()))?;
        let folder = match out_path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => {
                std::fs::create_dir_all(parent).map_err(|e| {
                    format!(
                        "could not create output directory {}: {e}",
                        parent.display()
                    )
                })?;
                parent.to_path_buf()
            }
            _ => PathBuf::from("."),
        };
        let mut partial_name = std::ffi::OsString::from(".");
        partial_name.push(name);
        partial_name.push(format!(".{}.partial", std::process::id()));
        let partial_path = folder.join(partial_name);
        let file = File::create(&partial_path).map_err(|e| {
            format!(
                "could not create a file in the output directory {}: {e}",
                folder.display()
            )
        })?;
        Ok(Self {
            out_path: out_path.to_path_buf(),
            partial_path,
            file: Some(file),
        })
    }

    /// The temporary file the picture is written to before it is renamed.
    #[must_use]
    pub fn partial_path(&self) -> &Path {
        &self.partial_path
    }

    /// Encodes `rgba` (as produced by [`tonemap_to_rgba`]) as a PNG, whatever the extension of
    /// the output name is, and moves it over the output path.
    ///
    /// # Errors
    ///
    /// A human-readable message if `rgba`'s length doesn't match `width * height * 4`, if
    /// encoding or writing fails, or if the file cannot be moved into place. The output path
    /// is untouched then.
    pub fn write(mut self, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
        let expected = u64::from(width) * u64::from(height) * 4;
        if u64::try_from(rgba.len()).ok() != Some(expected) {
            return Err("internal error: pixel buffer size did not match dimensions".to_string());
        }
        let file = self
            .file
            .take()
            .ok_or_else(|| "internal error: the output file was already written".to_string())?;
        let failed = |e: &dyn std::fmt::Display| {
            format!("failed to write PNG to {}: {e}", self.out_path.display())
        };
        let mut writer = BufWriter::new(file);
        PngEncoder::new(&mut writer)
            .write_image(rgba, width, height, ExtendedColorType::Rgba8)
            .map_err(|e| failed(&e))?;
        writer.flush().map_err(|e| failed(&e))?;
        let file = writer.into_inner().map_err(|e| failed(&e))?;
        file.sync_all().map_err(|e| failed(&e))?;
        drop(file);
        std::fs::rename(&self.partial_path, &self.out_path).map_err(|e| failed(&e))
    }
}

impl Drop for PngTarget {
    fn drop(&mut self) {
        // The temporary file is gone after a rename; any other way out leaves it behind.
        drop(self.file.take());
        let _ = std::fs::remove_file(&self.partial_path);
    }
}

/// Writes `rgba` (as produced by [`tonemap_to_rgba`]) to `out_path` as a PNG, creating
/// parent directories as needed. The format is PNG whatever the extension of `out_path` is.
///
/// # Errors
///
/// The errors of [`PngTarget::open`] and [`PngTarget::write`].
pub fn write_png(width: u32, height: u32, rgba: &[u8], out_path: &Path) -> Result<(), String> {
    PngTarget::open(out_path)?.write(width, height, rgba)
}

#[cfg(test)]
mod tests;
