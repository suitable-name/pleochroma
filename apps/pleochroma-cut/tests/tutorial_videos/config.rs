//! What a video run is told through the environment, read once before the throw-away profile
//! moves the working directory and redirects the user variables.
//!
//! Tutorials are picked by the harness itself: arguments after `--` that do not start with `-`
//! select scenarios (`video:<id>`) by name substring. The one argument read here is
//! [`ARG_SERIES`]; the harness passes over arguments that start with `-`.

use crate::{
    series::Episode,
    support::{
        SettingsSeed,
        library_source::{ENV_LIBRARY, LibrarySource, configured_source},
        remote_seed::{RemoteSeed, remote_from_env},
    },
};
use std::{ffi::OsString, fs, path::PathBuf};

/// Environment variable that overrides the output folder (default: the workspace `videos`).
pub const ENV_OUT: &str = "PLEOCHROMA_VIDEOS_OUT";
/// Environment variable that keeps the 3840 x 2160 capture instead of encoding 1920 x 1080.
pub const ENV_4K: &str = "PLEOCHROMA_VIDEOS_4K";
/// Environment variable that sets the frame rate (24 to 60, default 30).
pub const ENV_FPS: &str = "PLEOCHROMA_VIDEOS_FPS";
/// Environment variable that switches on debug mode: no video is kept, and each step leaves
/// before/after screenshots and a step log in `<out>/debug/<video-id>/` (see `DEBUG_MODE.md`).
pub const ENV_DEBUG: &str = "PLEOCHROMA_VIDEOS_DEBUG";
/// Environment variable that is rejected: a run with it set makes no video. Recordings need
/// visible user input only; synthetic `GuideModel.event` input is forbidden.
pub const ENV_INJECT: &str = "PLEOCHROMA_VIDEOS_ALLOW_INJECT";
/// Environment variable naming a `settings.toml` whose `[settings.remote]` the live renders use
/// next to this computer (the owner's own settings file; it is read once and never written).
pub const ENV_REMOTE: &str = "PLEOCHROMA_VIDEOS_REMOTE";
/// Environment variable that makes the run film the design videos instead of the tutorials
/// (`crate::series`): the table of episodes, or `1` for the workspace's `designs/series.toml`.
pub const ENV_SERIES: &str = "PLEOCHROMA_VIDEOS_SERIES";
/// Argument after `--` that films the design videos of the workspace's table, as [`ENV_SERIES`]
/// set to `1` does (the `cargo tutorial-series` alias passes it). The variable wins when both
/// are given.
pub const ARG_SERIES: &str = "--series";
/// The tutorials that render on this computer even with [`ENV_REMOTE`] set: their export dialog
/// and Export Script show where a job renders, and the lessons say to keep This Computer.
const LOCAL_ONLY_TUTORIALS: [&str; 2] = ["output-render-jobs", "output-render-jobs-queue"];
/// The window's logical size.
pub const LOGICAL_SIZE: (u32, u32) = (1920, 1080);
/// The middle of the window, where the cursor starts (logical pixels).
pub const WINDOW_CENTER: (f32, f32) = (960.0, 540.0);
/// Physical pixels per logical pixel: the capture is 3840 x 2160, encoded down to 1920 x 1080.
pub const SCALE: f32 = 2.0;
/// The frame rate when [`ENV_FPS`] is not set or is out of range.
pub const DEFAULT_FPS: u32 = 30;
/// The size of the encoded video.
const ENCODE_SIZE: (u32, u32) = (1920, 1080);

/// Text that must never be visible in a video: the parts of a profile path, and the user's name.
const PRIVATE_FRAGMENTS: [&str; 4] = [
    "\\users\\",
    "/users/",
    "appdata\\",
    "pleochroma-tutorial-videos",
];

/// Everything the videos need from the environment.
pub struct Config {
    /// The folder the videos are written to (absolute).
    pub out_dir: PathBuf,
    /// Keep the 4K capture.
    pub four_k: bool,
    /// Frames per second.
    pub fps: u32,
    /// [`ENV_INJECT`] was set; the run is refused.
    pub allow_inject: bool,
    /// [`ENV_DEBUG`] was set: debug mode.
    pub debug: bool,
    /// The database to copy into the profile, `None` for the fixture library.
    pub library: Option<PathBuf>,
    /// A note about [`ENV_LIBRARY`] when it was set but unusable.
    pub library_note: Option<String>,
    /// Lower-case texts a video must not show.
    pub private_words: Vec<String>,
    /// The remote the live renders use, `None` when [`ENV_REMOTE`] is unset or unusable.
    pub remote: Option<RemoteSeed>,
    /// What the run says about [`ENV_REMOTE`]: the remote in use, or why it is not.
    pub remote_note: Option<String>,
    /// The design videos to film when [`ENV_SERIES`] is set or [`ARG_SERIES`] is given, or why
    /// the table cannot be used; `None` for a run of the tutorial videos.
    pub series: Option<Result<Vec<Episode>, String>>,
}

impl Config {
    /// Reads the environment. Call it before `Harness::run`, which moves the working directory
    /// and redirects `USERNAME`, `USERPROFILE` and the temp folder.
    #[must_use]
    pub fn from_env() -> Self {
        let manifest = std::env::var_os("CARGO_MANIFEST_DIR")
            .map_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")), PathBuf::from);
        let wanted = std::env::var_os(ENV_OUT)
            .filter(|value| !value.is_empty())
            .map_or_else(
                || manifest.join("..").join("..").join("videos"),
                PathBuf::from,
            );
        // Created first; a failure leaves the path as given and the first write reports it. The
        // folder is made absolute without `fs::canonicalize`, which gives a `\?\` verbatim
        // path on Windows that would then appear in ffmpeg's arguments, errors and the report.
        let _ = fs::create_dir_all(&wanted);
        let out_dir = if wanted.is_absolute() {
            wanted
        } else {
            std::env::current_dir().map_or_else(|_| wanted.clone(), |cwd| cwd.join(&wanted))
        };
        let fps = std::env::var(ENV_FPS)
            .ok()
            .and_then(|text| text.trim().parse::<u32>().ok())
            .filter(|value| (24..=60).contains(value))
            .unwrap_or(DEFAULT_FPS);
        let (source, source_note) = configured_source();
        let library = match source {
            LibrarySource::Database(path) => Some(path),
            LibrarySource::Fixtures => None,
        };
        let mut private_words = private_words();
        let (remote, remote_note) = match remote_from_env(ENV_REMOTE) {
            Ok(None) => (None, None),
            Ok(Some(remote)) => {
                remote.extend_private_words(&mut private_words);
                let note = format!(
                    "live renders use the remote of {ENV_REMOTE}; {} stay on this computer",
                    LOCAL_ONLY_TUTORIALS.join(", ")
                );
                (Some(remote), Some(note))
            }
            Err(reason) => (
                None,
                Some(format!(
                    "{ENV_REMOTE} is not used: {reason}; live renders stay local"
                )),
            ),
        };
        // The table and its design files are read here, before the profile moves the
        // working directory a relative path would be read against.
        let series = std::env::var_os(ENV_SERIES)
            .filter(|value| !value.is_empty())
            .or_else(|| {
                std::env::args_os()
                    .skip(1)
                    .any(|argument| argument == ARG_SERIES)
                    .then(|| OsString::from("1"))
            })
            .map(|value| crate::series::load(&manifest, &value));
        Self {
            out_dir,
            four_k: flag(ENV_4K),
            fps,
            allow_inject: flag(ENV_INJECT),
            debug: flag(ENV_DEBUG),
            library,
            library_note: source_note,
            private_words,
            remote,
            remote_note,
            series,
        }
    }

    /// The folder the design videos are written to.
    #[must_use]
    pub fn series_dir(&self) -> PathBuf {
        self.out_dir.join("series")
    }

    /// The settings file tutorial `id` starts from: the existing install, plus the remote when
    /// one is configured and the tutorial is not one of [`LOCAL_ONLY_TUTORIALS`].
    #[must_use]
    pub fn seed_for(&self, id: &str) -> SettingsSeed {
        RemoteSeed::seed_for(self.remote.as_ref(), LOCAL_ONLY_TUTORIALS.contains(&id))
    }

    /// A line for the report about where tutorial `id` renders.
    #[must_use]
    pub fn render_line(&self, id: &str) -> String {
        match (&self.remote, &self.remote_note) {
            (Some(_), _) if LOCAL_ONLY_TUTORIALS.contains(&id) => {
                "renders: this computer (the lesson shows where a job renders)".to_owned()
            }
            (Some(_), _) => "renders: the remote of the run and this computer".to_owned(),
            (None, Some(note)) => format!("renders: this computer ({note})"),
            (None, None) => format!("renders: this computer ({ENV_REMOTE} is not set)"),
        }
    }

    /// The MP4 of tutorial `id` in its section's folder, named with its upload number
    /// (`05-solving-and-checking/27-<id>.mp4`, see [`crate::numbering`]); the `.srt` and
    /// `.chapters.txt` take the same stem.
    #[must_use]
    pub fn video_path(&self, id: &str) -> PathBuf {
        self.out_dir
            .join(crate::numbering::relative_stem(id))
            .with_extension("mp4")
    }

    /// The folder of the debug run of tutorial `id`.
    #[must_use]
    pub fn debug_dir(&self, id: &str) -> PathBuf {
        self.out_dir.join("debug").join(id)
    }

    /// Which library the run uses, for the debug log (no path).
    #[must_use]
    pub const fn library_kind(&self) -> &'static str {
        if self.library.is_some() {
            "a copy of the configured library"
        } else {
            "the fixture library"
        }
    }

    /// The size ffmpeg scales the capture to, `None` to keep it.
    #[must_use]
    pub const fn encode_size(&self) -> Option<(u32, u32)> {
        if self.four_k { None } else { Some(ENCODE_SIZE) }
    }

    /// The first private fragment `text` contains, if any.
    #[must_use]
    pub fn private_hit(&self, text: &str) -> Option<&str> {
        first_private(&self.private_words, text)
    }

    /// A line for the report about the library the run uses.
    #[must_use]
    pub fn library_line(&self) -> String {
        match (&self.library, &self.library_note) {
            (Some(path), _) => format!(
                "library: a copy of {} (named by {ENV_LIBRARY}); it is never opened itself",
                path.display()
            ),
            (None, Some(note)) => format!("library: the fixture library ({note})"),
            (None, None) => format!("library: the fixture library ({ENV_LIBRARY} is not set)"),
        }
    }
}

/// The first of `words` (lower case) that `text` contains, ignoring case.
#[must_use]
pub fn first_private<'a>(words: &'a [String], text: &str) -> Option<&'a str> {
    let lower = text.to_lowercase();
    words
        .iter()
        .find(|word| lower.contains(word.as_str()))
        .map(String::as_str)
}

/// Whether the environment variable is set to something other than empty, `0` or `false`.
fn flag(name: &str) -> bool {
    std::env::var(name).is_ok_and(|value| {
        let value = value.trim().to_lowercase();
        !(value.is_empty() || value == "0" || value == "false")
    })
}

/// The user's name (when it is long enough not to match everything) and the fixed fragments.
fn private_words() -> Vec<String> {
    let mut words: Vec<String> = PRIVATE_FRAGMENTS.iter().map(|s| (*s).to_owned()).collect();
    for variable in ["USERNAME", "USER", "LOGNAME"] {
        if let Ok(name) = std::env::var(variable) {
            let name = name.trim().to_lowercase();
            if name.chars().count() >= 3 && !words.contains(&name) {
                words.push(name);
            }
        }
    }
    words
}
