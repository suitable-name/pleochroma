//! What a video run is told through the environment, read once before the throw-away profile
//! moves the working directory and redirects the user variables.
//!
//! Tutorials are picked by the harness itself: arguments after `--` that do not start with `-`
//! select scenarios (`video:<id>`) by name substring. The arguments read here are
//! [`ARG_SERIES`] and [`ARG_SERIES_RENDER`]; the harness passes over arguments that start
//! with `-`.

use crate::{
    series::Episode,
    support::{
        SettingsSeed,
        library_source::{ENV_LIBRARY, LibrarySource, configured_source},
        remote_seed::{RemoteSeed, remote_from_env},
    },
};
use pleochroma_cut::{harness_effects::seed_text::SMALL_STILL, harness_privacy as privacy};
use pleochroma_cut_test_support::video_run::frame_rate;
use std::{ffi::OsString, fs, path::{Path, PathBuf}};

/// Environment variable that overrides the output folder (default: the workspace `videos`).
pub const ENV_OUT: &str = "PLEOCHROMA_VIDEOS_OUT";
/// Environment variable that keeps the 3840 x 2160 capture instead of encoding 1920 x 1080.
pub const ENV_4K: &str = "PLEOCHROMA_VIDEOS_4K";
/// Environment variable that sets the frame rate (24 to 60, default 30).
pub const ENV_FPS: &str = "PLEOCHROMA_VIDEOS_FPS";
/// Environment variable that switches on debug mode: no video is kept, and each step leaves
/// before/after screenshots and a step log in `<out>/debug/<video-id>-<run-id>/`.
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
/// Argument after `--` that renders the vertical videos of the table again from their
/// recordings and logs, without a window (`crate::series::render_again`). It reads the
/// workspace's table as [`ARG_SERIES`] does.
pub const ARG_SERIES_RENDER: &str = "--series-render";
/// The tutorials that render on this computer even with [`ENV_REMOTE`] set: their export dialog
/// and Export Script show where a job renders, and the lessons say to keep This Computer.
const LOCAL_ONLY_TUTORIALS: [&str; 2] = ["output-render-jobs", "output-render-jobs-queue"];
/// The window's logical size.
pub const LOGICAL_SIZE: (u32, u32) = (1920, 1080);
/// The middle of the window, where the cursor starts (logical pixels).
pub const WINDOW_CENTER: (f32, f32) = (960.0, 540.0);
/// Physical pixels per logical pixel: the capture is 3840 x 2160, encoded down to 1920 x 1080.
pub const SCALE: f32 = 2.0;
/// The frame rate when [`ENV_FPS`] is not set.
pub const DEFAULT_FPS: u32 = 30;
/// The size of the encoded video.
const ENCODE_SIZE: (u32, u32) = (1920, 1080);

/// Everything the videos need from the environment.
pub struct Config {
    /// The folder the videos are written to (absolute).
    pub out_dir: PathBuf,
    /// The size ffmpeg scales the capture to, `None` to keep it.
    encode_size: Option<(u32, u32)>,
    /// Frames per second.
    pub fps: u32,
    /// [`ENV_INJECT`] was set; the run is refused.
    pub allow_inject: bool,
    /// [`ENV_DEBUG`] was set: debug mode.
    pub debug: bool,
    /// The library of the run.
    pub library: LibrarySource,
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
    /// [`ARG_SERIES_RENDER`] was given: render the design videos again, film nothing.
    pub series_render: bool,
}

impl Config {
    /// Uses the local fixture library and the debug driver in a reserved verification directory.
    pub fn verification(dir: &Path) -> Self {
        Self {
            out_dir: dir.to_path_buf(),
            encode_size: Some(ENCODE_SIZE),
            fps: DEFAULT_FPS,
            allow_inject: false,
            debug: true,
            library: LibrarySource::Fixtures,
            library_note: None,
            private_words: crate::support::privacy::owner_words("pleochroma-tutorial-videos"),
            remote: None,
            remote_note: Some("verification".to_owned()),
            series: None,
            series_render: false,
        }
    }

    /// Reads the environment. Call it before `Harness::run`, which moves the working directory
    /// and redirects `HOME`, `USERPROFILE` and the temp folder.
    ///
    /// # Errors
    ///
    /// The frame rate cannot be used.
    pub fn from_env() -> Result<Self, String> {
        let fps_text = std::env::var_os(ENV_FPS).map(|text| text.to_string_lossy().into_owned());
        let fps = frame_rate(fps_text.as_deref(), DEFAULT_FPS)?;
        let manifest = std::env::var_os("CARGO_MANIFEST_DIR")
            .map_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")), PathBuf::from);
        let wanted = std::env::var_os(ENV_OUT)
            .filter(|value| !value.is_empty())
            .map_or_else(
                || manifest.join("..").join("..").join("videos"),
                PathBuf::from,
            );
        // Created first; a failure leaves the path as given and the first write reports it. The
        // folder is made absolute without `fs::canonicalize`, which gives a `\\?\` verbatim
        // path on Windows that would then appear in ffmpeg's arguments, errors and the report.
        let _ = fs::create_dir_all(&wanted);
        let out_dir = if wanted.is_absolute() {
            wanted
        } else {
            std::env::current_dir().map_or_else(|_| wanted.clone(), |cwd| cwd.join(&wanted))
        };
        let (library, source_note) = configured_source();
        let mut private_words = crate::support::privacy::owner_words("pleochroma-tutorial-videos");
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
                    .any(|argument| argument == ARG_SERIES || argument == ARG_SERIES_RENDER)
                    .then(|| OsString::from("1"))
            })
            .map(|value| crate::series::load(&manifest, &value));
        let series_render = std::env::args_os()
            .skip(1)
            .any(|argument| argument == ARG_SERIES_RENDER);
        Ok(Self {
            out_dir,
            encode_size: (!flag(ENV_4K)).then_some(ENCODE_SIZE),
            fps,
            allow_inject: flag(ENV_INJECT),
            debug: flag(ENV_DEBUG),
            library,
            library_note: source_note,
            private_words,
            remote,
            remote_note,
            series,
            series_render,
        })
    }

    /// The folder the design videos are written to.
    #[must_use]
    pub fn series_dir(&self) -> PathBuf {
        self.out_dir.join("series")
    }

    /// The settings file tutorial `id` starts from: the existing install, plus the remote when
    /// one is configured and the tutorial is not one of [`LOCAL_ONLY_TUTORIALS`]. The optical
    /// lesson also starts with a small export size, so that its picture ends quickly.
    #[must_use]
    pub fn seed_for(&self, id: &str) -> SettingsSeed {
        let seed = RemoteSeed::seed_for(self.remote.as_ref(), LOCAL_ONLY_TUTORIALS.contains(&id));
        if id == "viewing-optical-diagnostics" {
            seed.with_table(SMALL_STILL)
        } else {
            seed
        }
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
    /// (`05-solving-and-checking/27-<id>.mp4`, see [`crate::video_numbering`]); the `.srt` and
    /// `.chapters.txt` take the same stem.
    #[must_use]
    pub fn video_path(&self, id: &str) -> PathBuf {
        self.out_dir
            .join(crate::video_numbering::relative_stem(id))
            .with_extension("mp4")
    }

    /// Which library the run uses, for the debug log (no path).
    #[must_use]
    pub const fn library_kind(&self) -> &'static str {
        match self.library {
            LibrarySource::Database(_) => "a copy of the configured library",
            LibrarySource::Fixtures => "the fixture library",
        }
    }

    /// The size ffmpeg scales the capture to, `None` to keep it.
    #[must_use]
    pub const fn encode_size(&self) -> Option<(u32, u32)> {
        self.encode_size
    }

    /// `text` for a diagnostic (a toast, a panic message, a picker failure, a path or a value read
    /// back from the screen): the text itself, or when it holds a private fragment the finding
    /// that names `place` only. Every echo of text the app or the OS produced goes through here
    /// before it reaches an error.
    #[must_use]
    pub fn safe_text(&self, text: &str, place: &str) -> String {
        privacy::safe_text(&self.private_words, text, place)
    }

    /// A line for the report about the library the run uses.
    #[must_use]
    pub fn library_line(&self) -> String {
        privacy::library_line(
            ENV_LIBRARY,
            matches!(self.library, LibrarySource::Database(_)),
            self.library_note.as_deref(),
        )
    }
}

/// Whether the environment variable is set to something other than empty, `0` or `false`.
fn flag(name: &str) -> bool {
    std::env::var(name).is_ok_and(|value| {
        let value = value.trim().to_lowercase();
        !(value.is_empty() || value == "0" || value == "false")
    })
}

