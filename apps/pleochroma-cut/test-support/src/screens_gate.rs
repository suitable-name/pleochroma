//! The decisions of the screenshot run (`tests/ui_screens`) that no window is needed for.
//!
//! They are which texts the privacy rule reads, when a staged picture may be written, when a
//! design has landed in the editor, how long written rows are retried and whether the output
//! folder is usable.
//!
//! They are plain functions so that unit tests run them (the screenshot target has
//! `harness = false` and runs no `#[test]`); the target calls the same functions.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// The non-blank texts of `texts`, in order.
#[must_use]
pub fn non_blank(texts: impl IntoIterator<Item = String>) -> Vec<String> {
    texts
        .into_iter()
        .filter(|text| !text.trim().is_empty())
        .collect()
}

/// Every text the privacy rule reads for the window `window`.
///
/// That is what the element API reaches (`visible`) and, for the main window only, the model
/// strings that feed popups whose content the element API cannot reach (`model`, read only when
/// needed).
#[must_use]
pub fn texts_to_check(
    window: &str,
    visible: Vec<String>,
    model: impl FnOnce() -> Vec<String>,
) -> Vec<String> {
    let mut texts = visible;
    if window == "MainWindow" {
        texts.extend(non_blank(model()));
    }
    texts
}

/// Refuses a shot of `window` at the first text for which `finding` (the privacy finder: text
/// and place) names a problem.
///
/// # Errors
///
/// One of `texts` shows private text; the message names the window, never the text.
pub fn refuse_private(
    window: &str,
    texts: &[String],
    finding: impl Fn(&str, &str) -> Option<String>,
) -> Result<(), String> {
    let place = format!("the {window} window");
    for text in texts {
        if let Some(found) = finding(text, &place) {
            return Err(found);
        }
    }
    Ok(())
}

/// What a shot needs before its file is written: the picture was taken and the app was healthy
/// afterwards. Anything else leaves the existing asset as it was.
///
/// # Errors
///
/// The shot failed, or the health check found a problem.
pub fn publishable<T>(staged: Result<T, String>, healthy: bool) -> Result<T, String> {
    match staged {
        Ok(picture) if healthy => Ok(picture),
        Ok(_) => {
            Err("the health check found a problem; the existing asset is unchanged".to_owned())
        }
        Err(reason) => Err(reason),
    }
}

/// The library design a click is about to open in the editor.
///
/// It holds what the app showed before the click: the waits compare against it, so an older
/// design, a frame of the design before or an idle moment cannot stand for the new one.
#[derive(Clone, Copy, Debug)]
pub struct Opening {
    /// The design epoch the editor had before the click; `None` when no design was open.
    pub epoch_before: Option<u64>,
    /// The render generation (traced frames) before the click.
    pub frames_before: usize,
    /// The library entry the click selected.
    pub id: i32,
    /// Whether the click selects another entry than before, so the editor must replace its design.
    pub reopens: bool,
}

/// What the app shows now, for [`design_landed`].
#[derive(Clone, Copy, Debug)]
pub struct Landing {
    /// The library entry that is selected.
    pub selected_entry: i32,
    /// The editor's design epoch; `None` when no design is open.
    pub design_epoch: Option<u64>,
    /// Whether the view draws a traced picture. The Solid view and the Diagram trace nothing, so
    /// no traced frame follows a click there.
    pub traces: bool,
    /// The render generation (traced frames) now.
    pub frames: usize,
    /// The design generation the newest render job was requested for (`None` without a design).
    pub requested_generation: Option<u64>,
    /// The design generation of the newest frame that landed.
    pub delivered_generation: u64,
}

/// Whether the design a click opened has landed.
///
/// The editor holds a solved design and owns the picture (`settled`) and, when there is an
/// [`Opening`], the selected entry is the clicked one and a click that replaces the design shows
/// another design epoch than before and, in a view that traces, a frame traced after the click.
/// Re-selecting the entry
/// that is already selected reopens nothing, so no new frame is due: it has landed when the
/// design epoch is the one from before and no render is outstanding (the newest frame is of the
/// generation the newest render was requested for).
#[must_use]
pub fn design_landed(settled: bool, opening: Option<Opening>, now: Landing) -> bool {
    let Some(opening) = opening else {
        return settled;
    };
    if !settled || now.selected_entry != opening.id {
        return false;
    }
    if opening.reopens {
        now.design_epoch
            .is_some_and(|e| opening.epoch_before != Some(e))
            && (!now.traces || now.frames > opening.frames_before)
    } else {
        now.design_epoch == opening.epoch_before
            && now.requested_generation == Some(now.delivered_generation)
    }
}

/// Whether the editor comparison publishes a measured Brilliance value and its matching copy row.
#[must_use]
pub fn editor_card_measured(
    at_rest: bool,
    stale: bool,
    compared: bool,
    value: &str,
    copy: &str,
) -> bool {
    at_rest
        && !stale
        && compared
        && value
            .trim_end()
            .strip_suffix('%')
            .and_then(|percent| percent.trim().parse::<f64>().ok())
            .is_some_and(f64::is_finite)
        && copy
            .lines()
            .any(|line| line.strip_prefix("Brilliance ") == Some(value))
}

/// Whether the visible figure row carries the same value as its measured model row.
#[must_use]
pub fn displayed_brilliance(value: &str, spoken: &str) -> bool {
    spoken.strip_prefix("Brilliance ").is_some_and(|text| {
        text == value
            || text
                .strip_prefix(value)
                .is_some_and(|rest| rest.starts_with(", change "))
    })
}

/// Runs `attempt` (write the rows, let the app settle, say whether they stayed) up to `writes`
/// times.
///
/// # Errors
///
/// The written rows never stayed: the shot would show whatever the app held instead of
/// the written fixture, so it is refused.
pub fn feed_until_held(writes: u32, mut attempt: impl FnMut() -> bool) -> Result<(), String> {
    for _ in 0..writes {
        if attempt() {
            return Ok(());
        }
    }
    Err(format!(
        "the written Paths rows did not stay after {writes} writes"
    ))
}

/// The place of `wanted` in `names`, letter case ignored.
///
/// # Errors
///
/// No name equals `wanted`. The message says `what` was looked for and lists up to five names
/// that contain it.
pub fn exact_name(what: &str, names: &[String], wanted: &str) -> Result<usize, String> {
    names
        .iter()
        .position(|name| name.eq_ignore_ascii_case(wanted))
        .ok_or_else(|| {
            let low = wanted.to_ascii_lowercase();
            let similar: Vec<&str> = names
                .iter()
                .filter(|name| name.to_ascii_lowercase().contains(&low))
                .map(String::as_str)
                .take(5)
                .collect();
            if similar.is_empty() {
                format!("no {what} called {wanted:?}")
            } else {
                format!("no {what} called {wanted:?}; similar: {similar:?}")
            }
        })
}

/// The kind of design the studio picture can show.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StudioOwner {
    /// The editor's own design.
    Editor,
    /// A view-only library design.
    Library,
}

impl StudioOwner {
    /// Interprets the viewport's owner for a studio picture.
    ///
    /// # Errors
    ///
    /// Neither the editor nor a library design owns the view.
    pub fn from_code(owner: i32) -> Result<Self, String> {
        match owner {
            1 => Ok(Self::Editor),
            2 => Ok(Self::Library),
            _ => Err(format!(
                "the studio picture needs an editor or library design, got owner {owner}"
            )),
        }
    }
}

/// The material and light held by the picture when it is checked.
#[derive(Clone, Copy, Debug)]
pub struct StudioLook<'a> {
    /// The current viewport owner code.
    pub owner: i32,
    /// The material the picture actually traces.
    pub view_material: &'a str,
    /// The editor's own material, checked for an editor-owned picture.
    pub design_material: &'a str,
    /// The full name at the selected lighting rig's index, if there is one.
    pub lighting: Option<&'a str>,
}

impl StudioLook<'_> {
    /// Requires the studio subject, its exact material name and its actual selected light.
    ///
    /// # Errors
    ///
    /// The owner, material or light differs from the intended look.
    pub fn check(self, owner: StudioOwner, material: &str, lighting: &str) -> Result<(), String> {
        let actual_owner = StudioOwner::from_code(self.owner)?;
        if actual_owner != owner {
            return Err(format!(
                "the studio picture expected owner {owner:?}, got {actual_owner:?}"
            ));
        }
        if owner == StudioOwner::Editor {
            studio_name(
                "editor design material",
                Some(self.design_material),
                material,
            )?;
        }
        studio_name("viewport material", Some(self.view_material), material)?;
        studio_name("selected lighting rig", self.lighting, lighting)
    }
}

fn studio_name(what: &str, actual: Option<&str>, wanted: &str) -> Result<(), String> {
    match actual {
        Some(name) if name.eq_ignore_ascii_case(wanted) => Ok(()),
        Some(name) => Err(format!("studio {what}: expected {wanted:?}, got {name:?}")),
        None => Err(format!("studio {what}: expected {wanted:?}, no selection")),
    }
}

/// The actual result feeding a studio screenshot's figures card.
#[derive(Clone, Copy, Debug)]
pub enum StudioFigureState<'a> {
    /// The editor's independent Baseline scoring state for the open design.
    Editor {
        /// The row from which the editor's design was opened.
        entry: Option<i64>,
        /// The scoring worker has reached rest.
        at_rest: bool,
        /// The card still shows a previous version.
        stale: bool,
        /// The current editor generation and material have a successful rating.
        rated: bool,
    },
    /// The visible library design's viewport measurement.
    Library {
        /// The row the viewport actually holds.
        entry: Option<i64>,
        /// The stone, finishes, and material now held in the viewport.
        held: &'a str,
        /// The stone, finishes, and material that produced the card.
        measured_stone: &'a str,
        /// Whether a result was delivered.
        measured: bool,
        /// Whether white paper received no reference light.
        no_light: bool,
        /// Why the result failed, when supplied by the worker.
        failure: &'a str,
        /// Whether the result names the chosen lighting and the current pose class.
        matching_view: bool,
    },
}

impl StudioFigureState<'_> {
    /// Requires a successful current rating of the selected studio design.
    ///
    /// # Errors
    ///
    /// The entry or measurement does not match, or scoring has not succeeded.
    pub fn check(self, selected: i32) -> Result<(), &'static str> {
        let expected = Some(i64::from(selected));
        match self {
            Self::Editor { entry, .. } | Self::Library { entry, .. }
                if selected < 0 || entry != expected =>
            {
                Err("the figures belong to a different design")
            }
            Self::Editor {
                at_rest,
                stale,
                rated,
                ..
            } => {
                if at_rest && !stale && rated {
                    Ok(())
                } else {
                    Err("the current editor rating is pending, stale or unavailable")
                }
            }
            Self::Library {
                held,
                measured_stone,
                measured,
                no_light,
                failure,
                matching_view,
                ..
            } => {
                if !measured || no_light || !failure.is_empty() {
                    Err("the current viewport measurement is pending or unavailable")
                } else if held.is_empty() || held != measured_stone || !matching_view {
                    Err("the viewport reading belongs to a different stone, light or pose")
                } else {
                    Ok(())
                }
            }
        }
    }
}

/// Requires exactly one visible reading for each required figure, with the current model value.
///
/// # Errors
///
/// A measurement is absent, invalid, duplicated or differs from the displayed value.
pub fn check_studio_figure_values(
    expected: &[(&str, String)],
    labels: &[String],
    folded: bool,
) -> Result<(), String> {
    for (name, value) in expected {
        let numeric = value.strip_suffix('%').unwrap_or(value).trim();
        if !numeric
            .parse::<f64>()
            .is_ok_and(|number| number.is_finite() && number >= 0.0)
        {
            return Err(format!(
                "the studio reading of {name} has no measured value"
            ));
        }

        let name_prefix = format!("{name} ");
        let missing_prefix = format!("{name},");
        let mut rows = labels
            .iter()
            .filter(|label| label.starts_with(&name_prefix) || label.starts_with(&missing_prefix));
        let shown = format!("{name_prefix}{value}");
        let matches = rows.next().is_some_and(|label| {
            label == &shown
                || (!folded
                    && label
                        .strip_prefix(&shown)
                        .is_some_and(|rest| rest.starts_with(", change ")))
        });
        if !matches || rows.next().is_some() {
            return Err(format!(
                "the visible studio card does not show one measured {name} value"
            ));
        }
    }
    Ok(())
}

/// A planner entry without its " (SG 4.00)".
#[must_use]
pub fn without_gravity(entry: &str) -> &str {
    if !entry.ends_with(')') {
        return entry;
    }
    entry.rsplit_once(" (SG ").map_or(entry, |(name, _)| name)
}

/// How the run's log names the output folder `out_dir`.
///
/// A folder inside `workspace` is its path from there with `/` (`.` for the workspace itself).
/// Any other folder can hold the user's name, so the environment `variable` that chose it is
/// named instead. Both paths are canonical.
#[must_use]
pub fn shown_folder(out_dir: &Path, workspace: &Path, variable: &str) -> String {
    out_dir.strip_prefix(workspace).map_or_else(
        |_| format!("<{variable}>"),
        |inside| {
            let parts: Vec<String> = inside
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect();
            if parts.is_empty() {
                ".".to_owned()
            } else {
                parts.join("/")
            }
        },
    )
}

/// Creates `wanted` and resolves it; the error text when that fails, so a folder that cannot be
/// used is an error of the run and not a silent fallback.
#[must_use]
pub fn output_folder_error(wanted: &Path) -> Option<String> {
    let made: io::Result<PathBuf> =
        fs::create_dir_all(wanted).and_then(|()| fs::canonicalize(wanted));
    made.err()
        .map(|e| format!("cannot use the output folder {}: {e}", wanted.display()))
}
