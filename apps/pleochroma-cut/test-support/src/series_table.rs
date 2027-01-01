//! The table of design videos: which designs the series films, as a TOML file.
//!
//! ```toml
//! # The line under the window while the whole window shows; optional, at most 46 characters.
//! footer = "pleochroma.com"
//! # The font family of the captions; optional.
//! font = "Segoe UI"
//!
//! [[episode]]
//! slug = "pentalume"                                   # the video's file name
//! design = "Pentalume_Sapphire/Pentalume_Sapphire.asc" # relative to the table's folder
//! title = "Pentalume Sapphire"                         # optional: the design's own title
//! split = false                                        # optional: one video per design
//! ```
//!
//! Pure text: the files the table names are read by the video harness
//! (`tests/tutorial_videos/series.rs` of the app).

use crate::series_captions::FOOTER_CHARS;
use serde::Deserialize;
use std::collections::BTreeMap;

/// What a scenario of a design video is called: `series:<slug>`.
pub const SCENARIO_PREFIX: &str = "series:";

/// The longest footer the table may give: [`FOOTER_CHARS`] without the 14 characters of
/// `Part 8 of 8 \u{b7} ` in front of it.
pub const FOOTER_TABLE_CHARS: usize = FOOTER_CHARS - 14;

/// The whole table.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Series {
    /// The line under the window while the whole window shows, for every episode.
    #[serde(default)]
    pub footer: String,
    /// The font family of the captions; empty for the default.
    #[serde(default)]
    pub font: String,
    /// The episodes, in the order of the file.
    #[serde(default, rename = "episode")]
    pub episodes: Vec<Episode>,
}

/// One design video.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Episode {
    /// The name of the video's files: lowercase letters, digits and dashes.
    pub slug: String,
    /// The design file (`.asc`), relative to the table's folder.
    pub design: String,
    /// The title above the window; empty for the design's own title.
    #[serde(default)]
    pub title: String,
    /// Whether the design gets one video per block (the pavilion with the girdle, then the
    /// crown) instead of one video.
    #[serde(default)]
    pub split: bool,
}

/// Reads the table.
///
/// # Errors
///
/// The text is not such a table, it lists no episode, the footer is too long for the canvas, or
/// an episode's slug is empty, repeated or has a character a file name of the series does not
/// take.
pub fn parse(text: &str) -> Result<Series, String> {
    let series: Series = toml::from_str(text).map_err(|error| error.to_string())?;
    if series.episodes.is_empty() {
        return Err("the table lists no [[episode]]".to_owned());
    }
    let footer_chars = series.footer.trim().chars().count();
    if footer_chars > FOOTER_TABLE_CHARS {
        return Err(format!(
            "the footer has {footer_chars} characters; at most {FOOTER_TABLE_CHARS} fit under \
             the window"
        ));
    }
    for (index, episode) in series.episodes.iter().enumerate() {
        let slug = episode.slug.as_str();
        // No leading dash: the slug starts a file name that is handed to ffmpeg, which would read
        // it as an option.
        let plain = !slug.is_empty()
            && !slug.starts_with('-')
            && slug
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
        if !plain {
            return Err(format!(
                "episode {}: the slug {slug:?} must be lowercase letters, digits and dashes, \
                 and must not start with a dash",
                index + 1
            ));
        }
        if series.episodes[..index]
            .iter()
            .any(|other| other.slug == slug)
        {
            return Err(format!("the slug {slug:?} is listed twice"));
        }
        if episode.design.trim().is_empty() {
            return Err(format!("episode {slug:?} names no design file"));
        }
    }
    reserve_episodes(&series.episodes)?;
    Ok(series)
}

/// The most parts one design is filmed in.
///
/// The run reserves the part files up to this number ([`episode_files`]), and the vertical pass
/// refuses a track with more parts, so no part file can lie outside the reservation.
pub const MAX_PARTS: usize = 8;

/// The files a video called `name` writes beside the master: its camera commands, captions and
/// video. The video is written into a stage file whose name starts with a dot, which no slug
/// gives, and a finished video that cannot be renamed stays as `<name>.new.mp4`, with a dot no
/// slug holds: neither can equal a file of another episode, so neither needs an entry.
fn video_files(name: &str) -> [String; 3] {
    [
        format!("{name}.cmd"),
        format!("{name}.ass"),
        format!("{name}.mp4"),
    ]
}

/// Every file the vertical pass of the episode `slug` may write in the series folder: the log
/// and the master, the files of the one video, and for a split episode those of every part.
#[must_use]
pub fn episode_files(slug: &str, split: bool) -> Vec<String> {
    let mut files = vec![
        format!("{slug}.track.json"),
        format!("{slug}.landscape.mp4"),
    ];
    files.extend(video_files(slug));
    if split {
        for number in 1..=MAX_PARTS {
            files.extend(video_files(&format!("{slug}-part{number}")));
        }
    }
    files
}

/// The run-wide reservation of file names.
///
/// Every episode reserves all the files it may write before anything is filmed or written; a
/// name another episode holds is refused. Names are compared without case, so a folder that
/// folds case gives the same answer.
#[derive(Debug, Default)]
pub struct Reservations {
    /// The file (lowercase) and the slug of the episode that holds it.
    owners: BTreeMap<String, String>,
}

impl Reservations {
    /// Reserves `files` for the episode `owner`, all or none.
    ///
    /// # Errors
    ///
    /// A file is held by another episode (or the same name is held twice).
    pub fn reserve(&mut self, owner: &str, files: &[String]) -> Result<(), String> {
        let mut fresh: Vec<String> = Vec::with_capacity(files.len());
        for file in files {
            let key = file.to_ascii_lowercase();
            if let Some(other) = self.owners.get(&key) {
                return Err(format!(
                    "episode {owner:?} and episode {other:?} would write the same file {file:?}"
                ));
            }
            if fresh.contains(&key) {
                return Err(format!("episode {owner:?} names the file {file:?} twice"));
            }
            fresh.push(key);
        }
        for key in fresh {
            self.owners.insert(key, owner.to_owned());
        }
        Ok(())
    }
}

/// Reserves the files of every episode of the table, in order.
///
/// # Errors
///
/// Two episodes would write the same file (a split episode `a` writes `a-part1.*`, which the
/// episode `a-part1` would write too).
pub fn reserve_episodes(episodes: &[Episode]) -> Result<Reservations, String> {
    let mut reservations = Reservations::default();
    for episode in episodes {
        reservations.reserve(&episode.slug, &episode_files(&episode.slug, episode.split))?;
    }
    Ok(reservations)
}

/// The scenario name of the episode `slug`.
#[must_use]
pub fn scenario_name(slug: &str) -> String {
    format!("{SCENARIO_PREFIX}{slug}")
}

/// The scenario name of the episode `slug` in a run with the arguments `wanted`.
///
/// `wanted` are the arguments after `--` that do not start with `-`. The name is
/// [`scenario_name`], followed by ` (<argument>)` for the first argument that names the episode
/// without being part of that name.
///
/// An argument names the episode when, compared without case and with letters and digits only,
/// it is part of the slug or of one of `names` (the title and the design file's name). The
/// harness picks scenarios by a part of their name, letter for letter, so this lets
/// `"Pentalume Sapphire"` or `pentalume_sapphire` pick the episode `pentalume`.
#[must_use]
pub fn scenario_name_for(slug: &str, names: &[&str], wanted: &[String]) -> String {
    let plain = scenario_name(slug);
    let fold = |text: &str| -> String {
        text.chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|letter| letter.to_ascii_lowercase())
            .collect()
    };
    let picked = wanted.iter().find(|argument| {
        let folded = fold(argument.as_str());
        !folded.is_empty()
            && !plain.contains(argument.as_str())
            && std::iter::once(slug)
                .chain(names.iter().copied())
                .any(|name| fold(name).contains(&folded))
    });
    match picked {
        Some(argument) => format!("{plain} ({argument})"),
        None => plain,
    }
}

/// Whether the arguments `wanted` select the episode.
///
/// It does when none is given, or one is part of its scenario name ([`scenario_name_for`]),
/// the rule by which the harness picks scenarios.
#[must_use]
pub fn is_wanted(slug: &str, names: &[&str], wanted: &[String]) -> bool {
    if wanted.is_empty() {
        return true;
    }
    let name = scenario_name_for(slug, names, wanted);
    wanted
        .iter()
        .any(|argument| name.contains(argument.as_str()))
}

/// The id of the episode `slug` where a tutorial's id would stand: in the report, and as the
/// name of its debug and failure folders (letters, digits and dashes only).
#[must_use]
pub fn file_id(slug: &str) -> String {
    format!("series-{slug}")
}
