//! The design videos of a run: the table (`series_table`) and the design files it names, read
//! once before the throw-away profile moves the working directory.
//!
//! A design video is the vertical companion of the tutorial videos. It films the app's own
//! "Build this design" lesson for one design file, in the usual 1920 x 1080 window, and then
//! renders the vertical picture from that recording (`director::episode`, `series_plan`,
//! `series_render`). The run is switched to the design videos by `PLEOCHROMA_VIDEOS_SERIES`
//! (`crate::config::ENV_SERIES`): its value is the table file, or `1` for `designs/series.toml`
//! of the workspace. The argument `--series` (`crate::config::ARG_SERIES`, which the
//! `cargo tutorial-series` alias passes) stands for `1`.

use crate::{config::Config, series_render, series_table};
use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};
use uiprobe::recording::RecorderOptions;

/// The table of the workspace, relative to its root.
const DEFAULT_TABLE: &str = "designs/series.toml";

/// One design video, ready to film.
#[derive(Debug, Clone)]
pub struct Episode {
    /// Where a tutorial's id would stand: the report, the debug and the failure folders.
    pub id: String,
    /// The name of the video's files.
    pub slug: String,
    /// The title above the window; empty for the title the library gives the design.
    pub title: String,
    /// The design file's name without its folder and extension (`Pentalume_Sapphire`): with the
    /// title, what an argument may name the episode by (`series_table::scenario_name_for`).
    pub design_name: String,
    /// The line under the window while the whole window shows.
    pub footer: String,
    /// The font family of the captions.
    pub font: String,
    /// The name the design is stored under in the run's library.
    pub file_name: &'static str,
    /// The design file's text.
    pub asc: String,
    /// One video per block of the design instead of one video.
    pub split: bool,
}

/// The font the captions use when the table names none: the system's own interface font.
const fn default_font() -> &'static str {
    if cfg!(windows) {
        "Segoe UI"
    } else {
        "sans-serif"
    }
}

/// The table file `value` names: the file itself, or the workspace's table for `1`, `true`
/// and the like. `manifest` is the folder of the desktop app's manifest.
fn table_path(manifest: &Path, value: &OsStr) -> PathBuf {
    let text = value.to_string_lossy();
    let named = text.trim();
    if matches!(
        named.to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    ) {
        manifest.join("..").join("..").join(DEFAULT_TABLE)
    } else {
        PathBuf::from(named)
    }
}

/// Renders the vertical videos of the episodes that `wanted` selects again.
///
/// Each comes from its recording and log in the series folder; the texts are the table's.
/// Fails when an episode fails or none is selected.
pub fn render_again(config: &Config, episodes: &[Episode], wanted: &[String]) -> ExitCode {
    let ffmpeg = RecorderOptions::default().ffmpeg;
    let dir = config.series_dir();
    let chosen: Vec<&Episode> = episodes
        .iter()
        .filter(|episode| {
            series_table::is_wanted(
                &episode.slug,
                &[episode.title.as_str(), episode.design_name.as_str()],
                wanted,
            )
        })
        .collect();
    let outcome = series_render::render_each(
        &chosen,
        |episode| episode.slug.as_str(),
        |episode| {
            let wording = series_render::Wording {
                title: &episode.title,
                footer: &episode.footer,
                font: &episode.font,
            };
            let pass = series_render::render_again(
                &ffmpeg,
                &dir,
                &episode.slug,
                &wording,
                episode.split,
            )?;
            for line in pass.lines() {
                println!("{line}");
            }
            if let Some(note) = pass.captions_note(&episode.id) {
                println!("tutorial-videos: {note}");
            }
            Ok(())
        },
    );
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(problems) => {
            for problem in problems {
                eprintln!(
                    "tutorial-videos: {}",
                    config.safe_text(&problem, "the vertical pass")
                );
            }
            ExitCode::FAILURE
        }
    }
}

/// The episodes of the table `value` names (see [`table_path`]), with their design files read.
///
/// # Errors
///
/// The table or a design file cannot be read, or the table is not one (`series_table::parse`).
/// The message names the file by its last component only, so it can be printed anywhere.
pub fn load(manifest: &Path, value: &OsStr) -> Result<Vec<Episode>, String> {
    let path = table_path(manifest, value);
    let shown = |file: &Path| {
        file.file_name().map_or_else(
            || "?".to_owned(),
            |name| name.to_string_lossy().into_owned(),
        )
    };
    let text = fs::read_to_string(&path)
        .map_err(|error| format!("the table {} cannot be read: {error}", shown(&path)))?;
    let table = series_table::parse(&text)
        .map_err(|reason| format!("the table {}: {reason}", shown(&path)))?;
    let folder = path.parent().unwrap_or_else(|| Path::new("."));
    let font = if table.font.trim().is_empty() {
        default_font().to_owned()
    } else {
        table.font.trim().to_owned()
    };
    table
        .episodes
        .iter()
        .map(|episode| {
            let design = folder.join(&episode.design);
            let bytes = fs::read(&design).map_err(|error| {
                format!(
                    "episode {:?}: the design file {} cannot be read: {error}",
                    episode.slug,
                    shown(&design)
                )
            })?;
            // A stray byte of an old file must not stop the video: the library import reads
            // the text the same way.
            let asc = String::from_utf8_lossy(&bytes).into_owned();
            // The library fixtures take a name that lives as long as the run.
            let file_name: &'static str =
                Box::leak(format!("{}.asc", episode.slug).into_boxed_str());
            Ok(Episode {
                id: series_table::file_id(&episode.slug),
                slug: episode.slug.clone(),
                title: episode.title.trim().to_owned(),
                design_name: design
                    .file_stem()
                    .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned()),
                footer: table.footer.trim().to_owned(),
                font: font.clone(),
                file_name,
                asc,
                split: episode.split,
            })
        })
        .collect()
}
