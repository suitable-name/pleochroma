//! Publishes complete still images and optional legends without replacing existing files.
//!
//! The legend is placed first and the picture last so a completed picture already has its
//! legend. A failed or cancelled publication withdraws its outputs while it still owns them.
//! An interruption between the two placements can leave the small legend on its own.

use crate::publish::{PublishError, Published, StagedFile, stage_in_folder_of};
use std::{
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

type Place<'a> = dyn Fn(StagedFile, &Path) -> Result<Published, PublishError> + 'a;

fn next_name(wanted: &Path, suffix: u32) -> io::Result<PathBuf> {
    if suffix == 1 {
        return Ok(wanted.to_path_buf());
    }
    let stem = wanted
        .file_stem()
        .ok_or_else(|| io::Error::other("the still export requires a filename stem"))?;
    let mut name = stem.to_os_string();
    name.push(format!(" ({suffix})"));
    if let Some(ext) = wanted.extension() {
        name.push(".");
        name.push(ext);
    }
    Ok(wanted.with_file_name(name))
}

fn occupied(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn staged(beside: &Path, bytes: &[u8]) -> io::Result<StagedFile> {
    let mut stage = stage_in_folder_of(beside)?;
    stage.write_all(bytes)?;
    stage.finish()?;
    Ok(stage)
}

fn withdraw_logged(published: &Published) {
    if let Err(error) = published.withdraw() {
        tracing::warn!(path = %published.path().display(), %error, "Could not withdraw still output");
    }
}

pub(super) fn publish(
    wanted: &Path,
    picture: &[u8],
    legend: Option<&str>,
    cancel: &AtomicBool,
) -> io::Result<Option<PathBuf>> {
    publish_with(wanted, picture, legend, cancel, &StagedFile::publish_new)
}

fn publish_with(
    wanted: &Path,
    picture: &[u8],
    legend: Option<&str>,
    cancel: &AtomicBool,
    place: &Place<'_>,
) -> io::Result<Option<PathBuf>> {
    if cancel.load(Ordering::Acquire) {
        return Ok(None);
    }
    let mut picture_stage = staged(wanted, picture)?;
    let mut suffix = 1_u32;
    loop {
        if cancel.load(Ordering::Acquire) {
            return Ok(None);
        }
        let candidate = next_name(wanted, suffix)?;
        suffix = suffix.saturating_add(1);
        let legend_name = candidate.with_extension("optical.txt");
        if occupied(&candidate)? || occupied(&legend_name)? {
            continue;
        }

        let published_legend = if let Some(text) = legend {
            let legend_stage = staged(&legend_name, text.as_bytes())?;
            match place(legend_stage, &legend_name) {
                Ok(published) => Some(published),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error.into()),
            }
        } else {
            None
        };
        let published_picture = match place(picture_stage, &candidate) {
            Ok(published) => published,
            Err(refused) => {
                let (error, stage) = refused.into_parts();
                if let Some(published) = &published_legend {
                    withdraw_logged(published);
                }
                if error.kind() != ErrorKind::AlreadyExists {
                    return Err(error);
                }
                picture_stage = stage;
                continue;
            }
        };

        if published_legend.is_none()
            && occupied(&legend_name).inspect_err(|_| withdraw_logged(&published_picture))?
        {
            withdraw_logged(&published_picture);
            picture_stage = staged(wanted, picture)?;
            continue;
        }

        if cancel.load(Ordering::Acquire) {
            withdraw_logged(&published_picture);
            if let Some(published) = &published_legend {
                withdraw_logged(published);
            }
            return Ok(None);
        }
        return Ok(Some(candidate));
    }
}

#[cfg(test)]
mod tests;
