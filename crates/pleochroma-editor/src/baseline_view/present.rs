//! What the Baseline strip shows: the label, the figure cells, the figures card and the
//! sentences.
//!
//! Everything here is Slint-free; front ends map these plain structs to their rows.

use crate::{
    figure_limits::{EXTINCTION_FLAG_PCT, WINDOWING_FLAG_PCT},
    live_deltas::{DeltaFigure, FigureDelta, figure_deltas},
    rating::{FigureReadout, GRADING_TRAY, scored_under_caption, scored_under_line},
    sweep::RowMetrics,
};
use pleochroma::color::metrics::STANDARD_HEAD_DEG;
use pleochroma_cut_core::MaterialSelection;

/// How the Baseline came to be, for the strip's label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// A design was opened (New, Open, Load Selected).
    Opened,
    /// An Optimize result was applied.
    Optimize,
    /// A Retarget was applied.
    Retarget,
    /// Set as Baseline: the cutter chose it.
    Set,
}

impl Origin {
    /// The word the label uses: `opened`, `after Optimize`, `after Retarget`, `set`.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Opened => "opened",
            Self::Optimize => "after Optimize",
            Self::Retarget => "after Retarget",
            Self::Set => "set",
        }
    }
}

/// The message shown when a Baseline is set: `Baseline set: "label".`
#[must_use]
pub fn set_text(label: &str) -> String {
    format!("Baseline set: \"{label}\".")
}

/// The note under the cells while the Baseline's figures are being scored.
pub const SCORING_BASELINE: &str = "Scoring the Baseline...";

/// The note under the cells while the Baseline is being scored again for `material`.
#[must_use]
pub fn scoring_baseline_for(material: &str) -> String {
    format!("Scoring the Baseline for {material}...")
}

/// The note under the cells once the Baseline was scored again for `material`.
#[must_use]
pub fn rescored_for(material: &str) -> String {
    format!("Baseline re-scored for {material}.")
}

/// The note under the cells when the Baseline gives no stone.
pub const BASELINE_NO_STONE: &str =
    "The Baseline gives no stone, so there is nothing to compare with.";

/// The note under the cells when the design now gives no stone.
pub const DESIGN_NO_STONE: &str = "This design gives no stone, so there are no figures.";

/// The note under the cells when the figures of the design could not be worked out.
pub const DESIGN_NOT_SCORED: &str = "The figures could not be worked out. Press Solve to try again.";

/// The note under the cells when the figures of the Baseline could not be worked out.
pub const BASELINE_NOT_SCORED: &str = "The Baseline's figures could not be worked out.";

/// The note under the cells when a tilt measurement died.
pub const TILT_NOT_MEASURED: &str =
    "The tilt could not be measured. Press Measure Tilt to try again.";

/// The note under the cells when Measure Tilt is pressed on an out-of-date design.
pub const SOLVE_FIRST_FOR_TILT: &str = "Solve the design first, then measure the tilt.";

/// One figure of the strip, as a front end's cell row takes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellView {
    /// Which figure the cell is: the typed id every pick goes by, never the display `name`.
    pub figure: DeltaFigure,
    /// The short name for a narrow strip ("Bril.").
    pub short_label: String,
    /// The current value and the signed change since the Baseline ("21.0 % +1.8").
    pub text: String,
    /// 0 about the same, 1 better, 2 worse.
    pub tone: i32,
    /// The Baseline and current values, or why the change is about the same.
    pub tooltip: String,
    /// The figure's full name ("Brilliance").
    pub name: String,
    /// The current value alone ("21.0 %").
    pub value: String,
    /// The signed change alone ("+1.8").
    pub delta: String,
    /// The value is outside the usual range (windowing above [`WINDOWING_FLAG_PCT`], extinction
    /// above [`EXTINCTION_FLAG_PCT`]).
    pub flag: bool,
}

/// Everything the strip shows at one moment.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct View {
    /// Whether a Baseline is held.
    pub has_baseline: bool,
    /// The strip's label ("Baseline: opened 4 min ago"), empty without a Baseline.
    pub label: String,
    /// The figure cells, in the face-up figures' order; empty while the design has no
    /// figures. Without a change while there is nothing to compare with.
    pub cells: Vec<CellView>,
    /// What the strip is doing.
    pub status: Status,
    /// The one sentence under the cells, when there is one.
    pub note: String,
    /// The sentence talks about the Baseline: the Simple interface, which shows none, leaves
    /// it out.
    pub note_names_baseline: bool,
    /// What the figures card says beside its rows, of the design now; empty without cells.
    pub readout: FigureReadout,
}

/// What the strip is doing: the figures describe an older design, figures are being worked
/// out, the tilt averages are being measured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Status {
    /// The figures describe an older design than the one open.
    pub stale: bool,
    /// Figures are being worked out.
    pub busy: bool,
    /// The tilt averages are being measured.
    pub measuring_tilt: bool,
}

/// How long ago, in words: `just now`, `4 min ago`, `2 h ago`.
#[must_use]
pub fn age_text(seconds: u64) -> String {
    match seconds {
        0..=59 => "just now".to_owned(),
        60..=3599 => format!("{} min ago", seconds / 60),
        _ => format!("{} h ago", seconds / 3600),
    }
}

/// The next age, in seconds, at which [`age_text`] reads otherwise than at `seconds`: the next
/// full minute below one hour, the next full hour above.
pub(super) const fn next_age_step(seconds: u64) -> u64 {
    let step = if seconds < 3600 { 60 } else { 3600 };
    (seconds / step + 1).saturating_mul(step)
}

/// The strip's label: `Baseline: opened 4 min ago`.
#[must_use]
pub fn label_text(origin: &str, seconds: u64) -> String {
    format!("Baseline: {origin} {}", age_text(seconds))
}

/// The place of a figure in the cells: the face-up figures' order (brilliance, fire, scintillation,
/// windowing, extinction), then Contrast, then the rest as `DeltaFigure::ALL` has them.
///
/// The remaining figures rank from 10 up (index 5 and above, plus 5), so Contrast's 5 sits
/// between.
#[must_use]
pub const fn display_rank(figure: DeltaFigure) -> usize {
    match figure {
        DeltaFigure::Brilliance => 0,
        DeltaFigure::Fire => 1,
        DeltaFigure::Scintillation => 2,
        DeltaFigure::Windowing => 3,
        DeltaFigure::Extinction => 4,
        DeltaFigure::Contrast => 5,
        other => 5 + other.index(),
    }
}

/// The value and the signed change of a strip text such as `21.0 % +1.8`.
#[must_use]
pub fn split_text(text: &str) -> (String, String) {
    text.rsplit_once(' ').map_or_else(
        || (text.to_owned(), String::new()),
        |(value, change)| (value.to_owned(), change.to_owned()),
    )
}

/// The cells of `deltas`, one per figure, in the face-up figures' order.
#[must_use]
pub fn cells_of(deltas: &[FigureDelta]) -> Vec<CellView> {
    let mut ordered: Vec<&FigureDelta> = deltas.iter().collect();
    ordered.sort_by_key(|delta| display_rank(delta.figure));
    ordered
        .into_iter()
        .map(|delta| {
            let (value, change) = split_text(&delta.text);
            CellView {
                figure: delta.figure,
                short_label: delta.figure.short_label().to_owned(),
                text: delta.text.clone(),
                tone: delta.tone.code(),
                tooltip: delta.tooltip.clone(),
                name: delta.figure.label().to_owned(),
                value,
                delta: change,
                flag: match delta.figure {
                    DeltaFigure::Windowing => delta.after > f64::from(WINDOWING_FLAG_PCT),
                    DeltaFigure::Extinction => delta.after > f64::from(EXTINCTION_FLAG_PCT),
                    _ => false,
                },
            }
        })
        .collect()
}

/// The cells of a design with nothing to compare with: the rows of [`cells_of`], with no
/// change, tone or tooltip.
#[must_use]
pub fn cells_alone(metrics: &RowMetrics) -> Vec<CellView> {
    cells_of(&figure_deltas(metrics, metrics))
        .into_iter()
        .map(|cell| CellView {
            text: cell.value.clone(),
            tone: 0,
            tooltip: String::new(),
            delta: String::new(),
            ..cell
        })
        .collect()
}

/// A material as a sentence names it: the picked name, `Custom RI`, or the design's own index.
#[must_use]
pub fn material_label(selection: &MaterialSelection) -> String {
    match (&selection.name, selection.refractive_index_override) {
        (Some(name), _) => name.clone(),
        (None, Some(_)) => "Custom RI".to_owned(),
        (None, None) => "the design's refractive index".to_owned(),
    }
}

/// One row of the figures card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardRow {
    /// The row's name: the full name in the open card, the short one folded.
    pub name: String,
    /// The current value ("21.0 %"), empty while nothing is scored: the card draws an
    /// empty value as not measured.
    pub value: String,
    /// The signed change alone ("+1.8").
    pub delta: String,
    /// 1 better, -1 worse, 0 about the same.
    pub trend: i32,
    /// The value is outside the usual range.
    pub flag: bool,
}

/// The figures card the cells make: every row in the cells' order, with the dividers, the tilt
/// caption and the copied text, all found from the typed figure ids.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    /// The line under the card's title: the standard the figures are rated under. It names
    /// no material: the card rates the design's own, also while the picture previews another.
    pub subtitle: String,
    /// One row per cell (the full names), or the five face-up names while nothing is scored.
    pub open: Vec<CardRow>,
    /// The five face-up figures with their short names (Bril, Wind, Ext, Fire, Scint).
    pub folded: Vec<CardRow>,
    /// The row after which the first divider sits (the last face-up figure, when more follow).
    pub divider_a: i32,
    /// The row before the first tilt average (divider and caption), or -1.
    pub divider_b: i32,
    /// Whether the cells hold tilt averages.
    pub has_tilt: bool,
    /// Whether the rows carry changes: the design is compared with a Baseline.
    pub compared: bool,
    /// The standard's line, the face-up figures with their names, Contrast when measured and
    /// the line "Light: ..." when the figures carry it; empty while nothing is scored.
    pub copy_text: String,
}

const FACE_UP: [DeltaFigure; 5] = [
    DeltaFigure::Brilliance,
    DeltaFigure::Fire,
    DeltaFigure::Scintillation,
    DeltaFigure::Windowing,
    DeltaFigure::Extinction,
];

/// The folded line's order and its names: the view-only card's.
const FOLDED: [(DeltaFigure, &str); 5] = [
    (DeltaFigure::Brilliance, "Bril"),
    (DeltaFigure::Windowing, "Wind"),
    (DeltaFigure::Extinction, "Ext"),
    (DeltaFigure::Fire, "Fire"),
    (DeltaFigure::Scintillation, "Scint"),
];

fn blank_row(name: &str) -> CardRow {
    CardRow {
        name: name.to_owned(),
        value: String::new(),
        delta: String::new(),
        trend: 0,
        flag: false,
    }
}

fn card_row(cell: &CellView, name: &str) -> CardRow {
    CardRow {
        name: name.to_owned(),
        value: cell.value.clone(),
        delta: cell.delta.clone(),
        trend: match cell.tone {
            1 => 1,
            2 => -1,
            _ => 0,
        },
        flag: cell.flag,
    }
}

fn row_index(position: usize) -> i32 {
    i32::try_from(position).unwrap_or(i32::MAX)
}

/// The line under the editor card's title, the same for every design and every state.
fn standard_subtitle() -> String {
    scored_under_caption(GRADING_TRAY, Some(STANDARD_HEAD_DEG))
}

/// The figures card of `cells`.
///
/// Rows, dividers, the caption and the copied text follow the typed figure of each cell
/// (never its display name), and every cell gets a row. `light_line` is the
/// [`FigureReadout::copy_light_line`] of the same figures; the copied text ends with it.
#[must_use]
pub fn card_of(cells: &[CellView], light_line: &str) -> Card {
    if cells.is_empty() {
        return Card {
            subtitle: standard_subtitle(),
            open: FACE_UP
                .iter()
                .map(|figure| blank_row(figure.label()))
                .collect(),
            folded: FOLDED.iter().map(|(_, short)| blank_row(short)).collect(),
            divider_a: -1,
            divider_b: -1,
            has_tilt: false,
            compared: false,
            copy_text: String::new(),
        };
    }
    let open = cells
        .iter()
        .map(|cell| card_row(cell, &cell.name))
        .collect();
    let folded = FOLDED
        .iter()
        .filter_map(|(figure, short)| {
            cells
                .iter()
                .find(|cell| cell.figure == *figure)
                .map(|cell| card_row(cell, short))
        })
        .collect();
    let last_face_up = cells
        .iter()
        .rposition(|cell| cell.figure == DeltaFigure::Contrast || FACE_UP.contains(&cell.figure));
    let first_tilt = cells.iter().position(|cell| cell.figure.is_tilt());
    let divider_a = last_face_up
        .filter(|at| at + 1 < cells.len())
        .map_or(-1, row_index);
    let divider_b = first_tilt
        .and_then(|at| at.checked_sub(1))
        .map_or(-1, row_index);
    let figures = cells
        .iter()
        .filter(|cell| cell.figure == DeltaFigure::Contrast || FACE_UP.contains(&cell.figure))
        .map(|cell| format!("{} {}", cell.name, cell.value));
    let scored = scored_under_line(GRADING_TRAY, Some(STANDARD_HEAD_DEG));
    let light = (!light_line.is_empty()).then(|| light_line.to_owned());
    let copy_text = std::iter::once(scored)
        .chain(figures)
        .chain(light)
        .collect::<Vec<_>>()
        .join("\n");
    Card {
        subtitle: standard_subtitle(),
        open,
        folded,
        divider_a,
        divider_b,
        has_tilt: first_tilt.is_some(),
        compared: cells.iter().any(|cell| !cell.delta.is_empty()),
        copy_text,
    }
}

#[cfg(test)]
mod tests {
    use super::{age_text, next_age_step};

    #[test]
    fn the_age_steps_at_full_minutes_and_hours() {
        for (seconds, step) in [
            (0, 60),
            (59, 60),
            (60, 120),
            (3599, 3600),
            (3600, 7200),
            (7199, 7200),
        ] {
            assert_eq!(next_age_step(seconds), step, "{seconds}");
            assert_eq!(age_text(step - 1), age_text(seconds), "{seconds}");
            assert_ne!(age_text(step), age_text(seconds), "{seconds}");
        }
    }
}
