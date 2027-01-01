//! Names and outputs of the edit dialog: which typed name is good, where a job writes, what is
//! said about a taken name, and the job a name is made from.

use super::{
    naming::JobKindTag,
    seed::{Controls, Seed, edit_from_controls, effective_axes},
    video_curves::placeholder_curves,
};
use pleochroma::color::metrics::FIGURE_MODEL_VERSION;
use pleochroma_formats::native::design::{
    MAX_FILE_STEM_CHARS, is_reserved_device_name, portable_file_stem,
};
use pleochroma_render_jobs::RenderJobFile;
use std::path::{Path, PathBuf};

/// `name` without a final ".png" in any case; a video name is a stem as it is.
fn stem_of(name: &str, kind: JobKindTag) -> &str {
    if kind == JobKindTag::TiltVideo {
        return name;
    }
    let cut = name.len().checked_sub(4).and_then(|at| name.split_at_checked(at));
    cut.filter(|(_, end)| end.eq_ignore_ascii_case(".png"))
        .map_or(name, |(stem, _)| stem)
}

/// `name` as the name of a file or folder, or the sentence why it cannot be one.
///
/// The word in the sentence is "file name" for a picture and "video name" for a video. A name
/// is good when every system stores it as it is; a typed name is never changed behind the
/// person's back.
pub(super) fn typed_name(name: &str, kind: JobKindTag) -> Result<String, String> {
    let name = name.trim();
    let what = match kind {
        JobKindTag::Still => "file name",
        JobKindTag::TiltVideo => "video name",
    };
    let stem = stem_of(name, kind);
    if stem.is_empty() {
        return Err(format!("The {what} is empty."));
    }
    let forbidden = stem
        .chars()
        .find(|&c| c != '_' && portable_file_stem(&c.to_string(), 1) == "_");
    if let Some(c) = forbidden {
        return Err(if c.is_control() {
            format!("The {what} contains a character that cannot be shown.")
        } else {
            format!("The {what} cannot contain \"{c}\".")
        });
    }
    if stem.ends_with(|c: char| c == '.' || c.is_whitespace()) {
        return Err(format!("The {what} cannot end with a dot or a space."));
    }
    if is_reserved_device_name(name) {
        return Err(format!(
            "\"{name}\" is a name Windows keeps for itself. Choose another {what}."
        ));
    }
    if stem.chars().count() > MAX_FILE_STEM_CHARS {
        return Err(format!(
            "The {what} cannot be longer than {MAX_FILE_STEM_CHARS} characters."
        ));
    }
    Ok(name.to_owned())
}

/// Whether the output folder or the name of the output was changed.
pub(super) fn output_changed(seed: &Seed, now: &Controls) -> bool {
    let s = &seed.controls;
    let name_changed = if seed.is_video() {
        now.video_name != s.video_name
    } else {
        now.file_name != s.file_name
    };
    name_changed || now.output_folder != s.output_folder
}

/// Where the job writes with the dialog's settings: its own output while neither the folder nor
/// the name was changed, else the folder joined with the checked name (".png" for a picture).
pub(super) fn wanted_output(seed: &Seed, now: &Controls) -> Result<PathBuf, String> {
    if !output_changed(seed, now) {
        return Ok(PathBuf::from(&seed.job.output));
    }
    let name = if seed.is_video() {
        typed_name(&now.video_name, JobKindTag::TiltVideo)?
    } else {
        let mut name = typed_name(&now.file_name, JobKindTag::Still)?;
        if !name.to_ascii_lowercase().ends_with(".png") {
            name.push_str(".png");
        }
        name
    };
    let folder = now.output_folder.trim();
    if folder.is_empty() {
        return Err("The output folder is empty.".to_string());
    }
    Ok(Path::new(folder).join(name))
}

/// The place Save writes the job to, as the dialog shows it; empty while there is none.
pub(super) fn destination(seed: &Seed, now: &Controls) -> String {
    wanted_output(seed, now).map_or_else(
        |_| String::new(),
        |path| path.to_string_lossy().into_owned(),
    )
}

/// What the message after a save adds when the wanted name was taken; `None` when the job got it.
pub(super) fn taken_note(wanted: &Path, got: &Path) -> Option<String> {
    if wanted == got {
        return None;
    }
    got.file_name().map(|name| {
        format!(
            "The name was taken, so it writes to {}.",
            name.to_string_lossy()
        )
    })
}

/// The job the dialog describes, for its name only: without the typed name and folder, and with
/// placeholder curves while the real ones are not measured.
pub(super) fn job_to_name(seed: &Seed, now: &Controls) -> Result<RenderJobFile, String> {
    if seed.material_blocked {
        return Err(seed.material_note.clone());
    }
    let mut named = now.clone();
    named.output_folder.clone_from(&seed.controls.output_folder);
    named.file_name.clone_from(&seed.controls.file_name);
    named.video_name.clone_from(&seed.controls.video_name);
    let mut edit = edit_from_controls(seed, &named)?;
    if edit.needs_curves(&seed.job) && edit.curves.is_none() {
        edit.curves = Some(placeholder_curves(effective_axes(seed, now).len()));
        edit.curves_model = FIGURE_MODEL_VERSION;
    }
    edit.apply(&seed.job).map_err(|refusal| refusal.to_string())
}

#[cfg(test)]
mod tests;
