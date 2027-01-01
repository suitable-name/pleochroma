//! What the caption bar of a design video says for each step of the lesson it films.
//!
//! The bar has two lines. For a tier they are the tier's name and what the learner types that
//! matters to a cutter: the angle and what the tier meets, or its depth. Pure text.

use pleochroma_editor::guide::{GuideStep, Perform, TierEntry};

/// The longest first line and the longest second line of the bar, in characters: what fits
/// the bar at its font sizes.
const TITLE_CHARS: usize = 34;
const DETAIL_CHARS: usize = 46;
/// The longest footer line, in characters, with the part in front of it.
pub const FOOTER_CHARS: usize = 60;
/// The size of the title above the window, on the canvas.
pub const HEADLINE_SIZE: usize = 84;
/// The smallest size a long title is written at.
const HEADLINE_MIN_SIZE: usize = 48;
/// What fits the canvas at the full size with a margin like the caption bar's, in tenths of an
/// average character of the bold font.
const HEADLINE_WIDTH: usize = 290;
/// The sign between the parts of a line.
const DOT: &str = " \u{b7} ";

/// The caption of one step.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cue {
    /// The bar's first line.
    pub title: String,
    /// The bar's second line; empty for none.
    pub detail: String,
    /// Whether the step cuts a crown tier or the table: where a design filmed in two parts is
    /// split.
    pub crown: bool,
    /// Whether the step works in the tier list and the tier form: the camera frames them when
    /// the step begins.
    pub tiers: bool,
}

/// `text` cut to `limit` characters, the last of them an ellipsis when something was cut.
fn fitted(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(limit.saturating_sub(1)).collect();
    cut.truncate(cut.trim_end().len());
    cut.push('\u{2026}');
    cut
}

/// The width of `text` in tenths of an average character; a capital is wider.
fn width_of(text: &str) -> usize {
    text.chars()
        .map(|letter| if letter.is_uppercase() { 13 } else { 10 })
        .sum()
}

/// `title` in two lines, broken at the space that makes the wider line narrowest; a title
/// without a space stays one line.
fn broken(title: &str) -> Vec<&str> {
    title
        .match_indices(' ')
        .map(|(at, _)| [title[..at].trim(), title[at..].trim()])
        .min_by_key(|[first, second]| width_of(first).max(width_of(second)))
        .map_or_else(|| vec![title], Vec::from)
}

/// `line` if it is no wider than `limit`, else its start with an ellipsis, no wider than that.
fn shortened(line: &str, limit: usize) -> String {
    const ELLIPSIS: &str = "\u{2026}";
    if width_of(line) <= limit {
        return line.to_owned();
    }
    let mut kept = line.to_owned();
    while kept.pop().is_some() {
        let rest = kept.trim_end();
        if width_of(rest) + width_of(ELLIPSIS) <= limit {
            return format!("{rest}{ELLIPSIS}");
        }
    }
    ELLIPSIS.to_owned()
}

/// The title as it stands above the window: one or two lines, and their size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Headline {
    /// The lines, from the top.
    pub lines: Vec<String>,
    /// The size they are written at.
    pub size: usize,
}

/// The lines and the size at which `title` fits the canvas.
///
/// A long title is broken into two lines, then made smaller, and only then shortened.
#[must_use]
pub fn headline(title: &str) -> Headline {
    let title = title.trim();
    let lines: Vec<String> = if width_of(title) <= HEADLINE_WIDTH {
        vec![title.to_owned()]
    } else {
        let limit = HEADLINE_WIDTH * HEADLINE_SIZE / HEADLINE_MIN_SIZE;
        broken(title)
            .into_iter()
            .map(|line| shortened(line, limit))
            .collect()
    };
    let widest = lines.iter().map(|line| width_of(line)).max();
    let size = HEADLINE_SIZE * HEADLINE_WIDTH / widest.unwrap_or_default().max(HEADLINE_WIDTH);
    Headline { lines, size }
}

/// The names of a Meets list as the bar shows them: a name that starts with a code and an
/// underscore (`P1_Five_broad_mains`) is shown by that code when the codes stay distinct.
fn short_names(list: &str) -> String {
    let names: Vec<&str> = list.split(',').map(str::trim).collect();
    let codes: Vec<&str> = names
        .iter()
        .map(|name| name.split_once('_').map_or(*name, |(code, _)| code))
        .collect();
    let distinct = codes
        .iter()
        .enumerate()
        .all(|(index, code)| !code.is_empty() && !codes[..index].contains(code));
    let shown = if distinct { codes } else { names };
    shown.join(", ")
}

/// What stands in the brackets at the end of a step's title (the tier's role), if anything.
fn role_of(title: &str) -> Option<&str> {
    let (_, tail) = title.rsplit_once('(')?;
    let role = tail.strip_suffix(')')?.trim();
    (!role.is_empty()).then_some(role)
}

/// Whether the step titled `title` adds a crown tier or the table (`Add C2 ...`, `Add T ...`).
fn adds_crown(title: &str) -> bool {
    let Some(code) = title
        .strip_prefix("Add ")
        .and_then(|rest| rest.split_whitespace().next())
    else {
        return false;
    };
    let digits = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
    code.strip_prefix('C')
        .is_some_and(|rest| !rest.is_empty() && digits(rest))
        || code.strip_prefix('T').is_some_and(digits)
}

/// The caption of the step that types `entry` into the tier form.
fn tier_cue(entry: &TierEntry, step_title: &str) -> (String, String) {
    let name = entry
        .name
        .as_deref()
        .map(|name| name.replace('_', " "))
        .filter(|name| !name.trim().is_empty());
    let title = match (name, role_of(step_title)) {
        // A name of one word says little: the role goes beside it.
        (Some(name), Some(role)) if !name.trim().contains(' ') => format!("{name}{DOT}{role}"),
        (Some(name), _) => name,
        (None, _) => step_title.to_owned(),
    };
    let mut parts: Vec<String> = Vec::new();
    if let Some(angle) = entry.angle.as_deref().filter(|angle| !angle.is_empty()) {
        parts.push(format!("{angle}\u{b0}"));
    }
    match &entry.meets {
        Some((1, list)) if !list.trim().is_empty() => {
            parts.push(format!("meets {}", short_names(list)));
        }
        Some((2, depth)) if !depth.trim().is_empty() => parts.push(format!("depth {depth}")),
        _ => {}
    }
    (title, parts.join(DOT))
}

/// The caption of `step`.
#[must_use]
pub fn cue(step: &GuideStep) -> Cue {
    let (title, detail) = match &step.perform {
        Some(Perform::NewDesign { spec, .. }) => (
            step.title.clone(),
            format!(
                "{} gear{DOT}{}-fold{}",
                spec.gear_teeth.unsigned_abs(),
                spec.symmetry_order,
                if spec.mirror { " mirror" } else { "" }
            ),
        ),
        Some(Perform::Tier(entry)) => tier_cue(entry, &step.title),
        _ => (step.title.clone(), String::new()),
    };
    Cue {
        title: fitted(title.trim(), TITLE_CHARS),
        detail: fitted(detail.trim(), DETAIL_CHARS),
        crown: adds_crown(&step.title),
        tiers: matches!(
            step.perform,
            Some(
                Perform::Tier(_)
                    | Perform::AddConcaveTier(_)
                    | Perform::EditConcaveTier { .. }
                    | Perform::Sequence(_)
            )
        ),
    }
}

/// The step a second part of a design video starts with: the first that adds a crown tier or the
/// table, when other steps come before it.
#[must_use]
pub fn first_crown(cues: &[Cue]) -> Option<usize> {
    cues.iter()
        .position(|cue| cue.crown)
        .filter(|&index| index > 0)
}

/// The step a second part of the video starts with: the first crown step of a design that is
/// filmed in parts.
#[must_use]
pub fn part_start(cues: &[Cue], split: bool) -> Option<usize> {
    if split { first_crown(cues) } else { None }
}

/// Whether a design video shows the stone after `step`: the step changed it.
#[must_use]
pub const fn changes_the_stone(step: &GuideStep) -> bool {
    matches!(
        step.perform,
        Some(
            Perform::NewDesign { .. }
                | Perform::Tier(_)
                | Perform::AddConcaveTier(_)
                | Perform::EditConcaveTier { .. }
                | Perform::Sequence(_)
        )
    )
}
