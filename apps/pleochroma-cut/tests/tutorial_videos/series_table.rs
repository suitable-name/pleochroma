//! The table of design videos: which designs the series films, as a TOML file.
//!
//! ```toml
//! # The line under the window while the whole window shows; optional.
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
//! Pure text: the files the table names are read by the harness (`crate::series`).

use serde::Deserialize;

/// What a scenario of a design video is called: `series:<slug>`.
pub const SCENARIO_PREFIX: &str = "series:";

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
/// The text is not such a table, it lists no episode, or an episode's slug is empty, repeated or
/// has a character a file name of the series does not take.
pub fn parse(text: &str) -> Result<Series, String> {
    let series: Series = toml::from_str(text).map_err(|error| error.to_string())?;
    if series.episodes.is_empty() {
        return Err("the table lists no [[episode]]".to_owned());
    }
    for (index, episode) in series.episodes.iter().enumerate() {
        let slug = episode.slug.as_str();
        let plain = !slug.is_empty()
            && slug
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
        if !plain {
            return Err(format!(
                "episode {}: the slug {slug:?} must be lowercase letters, digits and dashes",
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
    Ok(series)
}

/// The scenario name of the episode `slug`.
#[must_use]
pub fn scenario_name(slug: &str) -> String {
    format!("{SCENARIO_PREFIX}{slug}")
}

/// The scenario name of the episode `slug` in a run with the arguments `wanted` (those after
/// `--` that do not start with `-`): [`scenario_name`], followed by ` (<argument>)` for the first
/// argument that names the episode without being part of that name.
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

/// The id of the episode `slug` where a tutorial's id would stand: in the report, and as the
/// name of its debug and failure folders (letters, digits and dashes only).
#[must_use]
pub fn file_id(slug: &str) -> String {
    format!("series-{slug}")
}
