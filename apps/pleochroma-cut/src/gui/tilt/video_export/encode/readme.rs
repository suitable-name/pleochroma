//! README.txt of a video that was not made, with the ffmpeg command that makes it.

use std::{
    borrow::Cow,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

use super::{
    super::params, EncodeJob, color::VideoColor, ffmpeg::output_arguments, staged_output,
    video_stem,
};

/// `argument` as it is typed into a shell: in double quotes unless it is plain.
pub(super) fn shell_word(argument: &str) -> Cow<'_, str> {
    let plain = !argument.is_empty()
        && argument
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.:=+/".contains(&byte));
    if plain {
        Cow::Borrowed(argument)
    } else {
        Cow::Owned(format!("\"{argument}\""))
    }
}

/// The command that makes `out_name`.mp4 of the frames of `job`, run inside their folder.
#[must_use]
pub(super) fn ffmpeg_command_line(
    job: &EncodeJob<'_>,
    color: VideoColor,
    out_name: &str,
) -> String {
    let total = job.frame_paths.len();
    let digits = params::frame_number_digits(total);
    let fps = job.fps;
    let output: Vec<String> = output_arguments(total, job.size, color)
        .iter()
        .map(|argument| shell_word(argument).into_owned())
        .collect();
    let output = output.join(" ");
    format!(
        "ffmpeg -n -xerror -start_number 1 -start_number_range 1 -framerate {fps} -i \"frame_%0{digits}d.png\" {output} \"{out_name}.mp4\""
    )
}

pub(in crate::gui::tilt::video_export) fn write_readme(
    job: &EncodeJob<'_>,
    color: VideoColor,
    frame_dir: &Path,
    cancel: &AtomicBool,
) -> Result<PathBuf, String> {
    let folder = std::path::absolute(frame_dir).unwrap_or_else(|_| frame_dir.to_path_buf());
    let stem = video_stem(&folder, job.out_name);
    let safe_name = if stem
        .as_bytes()
        .first()
        .is_some_and(u8::is_ascii_alphanumeric)
        && stem
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b' '))
    {
        stem.as_str()
    } else {
        "tilt-video"
    };
    let body = format!(
        "These are the pictures of a tilt video. No MP4 was made from them. To make one, \
         install ffmpeg (https://ffmpeg.org/) and run this in this folder:\n\n{}\n",
        ffmpeg_command_line(job, color, safe_name)
    );
    staged_output(&frame_dir.join("README.txt"), cancel, |stage| {
        stage
            .write_all(body.as_bytes())
            .map_err(|error| error.to_string())
    })
}
