//! The MP4 that ffmpeg makes of the frames, and the arguments of its call.
//!
//! ffmpeg gets the frames through its standard input. When the app ends for any reason, the
//! pipe closes and ffmpeg ends with it.

use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::atomic::AtomicBool,
    thread,
    time::{Duration, Instant},
};

use super::{
    super::params,
    EncodeJob, cancelled,
    color::VideoColor,
    status::{TailShare, encoded_frames, read_tail},
};
use crate::{
    gui::{
        child_process::console_command,
        thread_start::{refusal_sentence, start_scoped},
    },
    publish::{StagedFile, stage_beside},
};

/// What the ffmpeg on the PATH can make of the frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gui) enum Mp4Support {
    /// ffmpeg with the H.264 encoder is there.
    Ready,
    /// No ffmpeg answers.
    NoProgram,
    /// ffmpeg answers but has no `libx264` encoder.
    NoEncoder,
}

impl Mp4Support {
    /// The sentence the video section shows about it; empty when an MP4 can be made.
    #[must_use]
    pub(in crate::gui) const fn note(self) -> &'static str {
        match self {
            Self::Ready => "",
            Self::NoProgram => {
                "ffmpeg was not found, so the video becomes an animated GIF with 256 colors. The PNG frames are kept. For an MP4, install ffmpeg (ffmpeg.org) and open this section again."
            }
            Self::NoEncoder => {
                "This ffmpeg has no H.264 encoder (libx264), so the video becomes an animated GIF with 256 colors. The PNG frames are kept."
            }
        }
    }
}

/// What the answer to `ffmpeg -encoders` says: whether it ended well and its standard output.
pub(super) fn support_of(answer: io::Result<(bool, &str)>) -> Mp4Support {
    answer.map_or(Mp4Support::NoProgram, |(succeeded, list)| {
        if succeeded && list.split_whitespace().any(|word| word == "libx264") {
            Mp4Support::Ready
        } else if succeeded {
            Mp4Support::NoEncoder
        } else {
            Mp4Support::NoProgram
        }
    })
}

/// Asks the ffmpeg on the PATH for its encoders. Runs a program: never on the window thread.
#[must_use]
pub(in crate::gui) fn mp4_support() -> Mp4Support {
    let answer = console_command("ffmpeg")
        .args(["-hide_banner", "-encoders"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    match answer {
        Ok(output) => support_of(Ok((
            output.status.success(),
            &String::from_utf8_lossy(&output.stdout),
        ))),
        Err(error) => support_of(Err(error)),
    }
}

/// Everything of the call between the input and the output file, one element for each word.
///
/// `total` frames of `size` are converted with the matrix of `color`, and the file says so. A
/// `size` above this app's H.264 frame size limit is scaled down for the MP4.
pub(super) fn output_arguments(total: usize, size: (u32, u32), color: VideoColor) -> Vec<String> {
    let VideoColor {
        primaries,
        transfer,
        matrix,
        scaler_matrix,
    } = color;
    let written = params::playable_size(size.0, size.1);
    let (target, square) = if written == size {
        (String::new(), "")
    } else {
        (format!("{}:{}:", written.0, written.1), ",setsar=1")
    };
    let filter = format!(
        "scale={target}flags=bicubic+accurate_rnd+full_chroma_int:out_color_matrix={scaler_matrix}:out_range=tv{square},format=yuv420p,setparams=range=tv:color_primaries={primaries}:color_trc={transfer}:colorspace={matrix}"
    );
    let total = total.to_string();
    [
        "-frames:v",
        &total,
        "-vf",
        &filter,
        "-c:v",
        "libx264",
        "-pix_fmt",
        "yuv420p",
        "-crf",
        "18",
        "-color_primaries",
        primaries,
        "-color_trc",
        transfer,
        "-colorspace",
        matrix,
        "-color_range",
        "tv",
    ]
    .map(str::to_owned)
    .to_vec()
}

pub(super) fn mux_mp4(
    job: &EncodeJob<'_>,
    color: VideoColor,
    stage: &mut StagedFile,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<(), String> {
    let total = job.frame_paths.len();
    let output_arg = ffmpeg_output_arg(stage.path())?;
    stage.release();
    let mut stderr = stage_beside(stage.path()).map_err(|error| error.to_string())?;
    let child_stderr = stderr
        .file()
        .and_then(|file| file.try_clone())
        .map_err(|error| error.to_string())?;
    let mut command = console_command("ffmpeg");
    command
        .args(["-y", "-xerror", "-nostats", "-progress", "pipe:2"])
        .args(["-f", "image2pipe", "-c:v", "png", "-framerate"])
        .arg(job.fps.to_string())
        .args(["-i", "pipe:0"])
        .args(output_arguments(total, job.size, color))
        .args(["-f", "mp4"])
        .arg(output_arg)
        .stdout(Stdio::null())
        .stderr(Stdio::from(child_stderr));
    run_encoder(command, job.frame_paths, stderr.path(), cancel, progress)?;
    if fs::metadata(stage.path())
        .map_err(|error| error.to_string())?
        .len()
        == 0
    {
        return Err("ffmpeg produced an empty MP4".into());
    }
    stage.finish().map_err(|error| error.to_string())
}

/// Runs `command` (ffmpeg with its arguments), gives it `pictures` and waits for its end.
///
/// The caller sets the two outputs of `command`; its status goes into the file `stderr`.
pub(super) fn run_encoder(
    command: Command,
    pictures: &[PathBuf],
    stderr: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<(), String> {
    let total = pictures.len();
    let mut command = command;
    command.stdin(Stdio::piped());
    let status = thread::scope(|scope| -> Result<ExitStatus, String> {
        // Inside the scope: its end waits for the helper, and a helper that is blocked in a
        // full pipe ends only when the drop of the child has killed ffmpeg.
        let mut child = RunningChild(
            command
                .spawn()
                .map_err(|error| format!("Failed to launch ffmpeg: {error}"))?,
        );
        let mut input = child
            .0
            .stdin
            .take()
            .ok_or_else(|| "ffmpeg has no input pipe".to_owned())?;
        let feeder = start_scoped("video-frames-feed", scope, move || {
            feed(pictures, &mut input)
        })
        .map_err(|error| refusal_sentence("The video encoder could not start", &error))?;
        let mut tail = TailShare { total, next: None };
        let status = loop {
            if cancelled(cancel) {
                return Err("Video encoding was cancelled".into());
            }
            if let Some(share) = tail.poll(Instant::now(), || read_tail(stderr)) {
                progress(share);
            }
            match child
                .0
                .try_wait()
                .map_err(|error| format!("Failed waiting for ffmpeg: {error}"))?
            {
                Some(status) => break status,
                None => thread::sleep(Duration::from_millis(25)),
            }
        };
        feeder
            .join()
            .map_err(|_| "The thread that feeds ffmpeg stopped unexpectedly".to_owned())??;
        Ok(status)
    })?;
    let report =
        read_tail(stderr).map_err(|error| format!("Could not read ffmpeg's status: {error}"))?;
    if !status.success() {
        return Err(format!(
            "ffmpeg exited with status {status}{}",
            last_stderr_line(&report)
        ));
    }
    if encoded_frames(&report) != Some(total) {
        return Err(format!("ffmpeg did not encode all {total} frames"));
    }
    // A short encode ends before the first look at the status.
    progress(1.0);
    Ok(())
}

/// Writes the bytes of `pictures`, in order, into `out`.
///
/// A reader that has gone away ends it without an error: the exit status of ffmpeg says more.
pub(super) fn feed(pictures: &[PathBuf], out: &mut impl Write) -> Result<(), String> {
    for path in pictures {
        // Read whole first, so that a failed read and a failed write stay apart.
        let bytes = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
        match out.write_all(&bytes) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::BrokenPipe => return Ok(()),
            Err(error) => return Err(format!("ffmpeg did not take the pictures: {error}")),
        }
    }
    Ok(())
}

struct RunningChild(Child);

impl Drop for RunningChild {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

pub(super) fn ffmpeg_output_arg(path: &Path) -> Result<PathBuf, String> {
    std::path::absolute(path).map_err(|e| format!("Failed to resolve {}: {e}", path.display()))
}

pub(super) fn last_stderr_line(stderr: &[u8]) -> String {
    String::from_utf8_lossy(stderr)
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .map_or_else(String::new, |line| format!(" -- {}", line.trim()))
}
