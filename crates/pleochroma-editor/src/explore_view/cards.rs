//! The cards of the gallery, the weakness rows and the whole result as view data.
//!
//! [`result_view`] turns an [`ExploreResult`] into everything the Paths view and the gallery print:
//! the weakness rows of screen A, the "Your design now" tile and the path cards of screen B, the
//! short-result sentence, the what-was-tried item and the footer lines. Every type holds plain
//! data (strings, numbers, flags, small enums), so the Slint model mirrors it field by field. A card
//! stands for one path, which holds one move or several steps; [`step_rows`] lists the steps.

use super::{
    figures::{
        FigureSpec, RockedPose, best_gain, brilliance_spec, cost_spec, rated_tilt_spec,
        rocked_pose, target_figure,
    },
    observations::{finalist_coverage_text, has_measured_base},
    text::{
        EXPLORE_WITHOUT_MEET_POINTS_TEXT, NO_WEAKNESS_TEXT,
        SHOW_LAYER_TEXT, TriedRowView, costs_by_size, fired, gallery_summary,
        held_back_families, held_back_sentence, number_word, path_sentence, path_title,
        rated_tilt_caption, result_notice, scored_on_text, tried_line, tried_rows,
        weakness_is_reported_only, weakness_name, weakness_sentence, weakness_tooltip,
    },
};
use crate::live_deltas::DeltaTone;
use pleochroma::observation::ObservationStatus;
use pleochroma_cut_core::{
    DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    explore::{
        BaseSummary, EXPLORE_MODEL_VERSION, ExploreObservations, ExploreResult, GirdleState, Path,
        PathFigures, ScoredOn, SenseResult, TriedSummary, Weakness, WeaknessKind,
    },
};

mod steps;

pub use steps::{StepRowView, step_rows};

/// The amber limit of the smallest-facet badge, as a multiple of the polishing floor.
pub const SMALLEST_FACET_WARN_FACTOR: f64 = 3.0;

/// The tone of a badge: its color on the card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadgeTone {
    /// Earned and good: "Meet-point", "Girdle level".
    Good,
    /// Plain information: "+12 facets", "Outline changed".
    Neutral,
    /// Worth a look, in the warning color: a tier without a meet point, "Girdle not level".
    Warning,
}

impl BadgeTone {
    /// The number the Slint side uses for the color: 0 neutral, 1 good, 2 warning.
    #[must_use]
    pub const fn code(self) -> i32 {
        match self {
            Self::Neutral => 0,
            Self::Good => 1,
            Self::Warning => 2,
        }
    }
}

/// One cuttability badge of a card, built from the gate's facts, never from intent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BadgeView {
    /// The badge's text: "Meet-point", "2 tiers without a meet point", "+12 facets".
    pub text: String,
    /// Its color.
    pub tone: BadgeTone,
    /// The tooltip; empty when the badge has none.
    pub tooltip: String,
}

/// One delta chip: a figure's value and its change against the base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChipView {
    /// The figure's caption: "Center reflection", "Rated tilt, to ±30°".
    pub label: String,
    /// The path's value with its unit: "6 %", "84.1".
    pub value: String,
    /// The signed change, or "same" inside the noise band; empty on the "Your design now" tile.
    pub change: String,
    /// The whole chip as one text: "Center reflection 6 % −31".
    pub text: String,
    /// Better, worse or same: the chip's color.
    pub tone: DeltaTone,
    /// The tooltip: both values, or the "about the same" sentence.
    pub tooltip: String,
}

/// The layer of Optical Diagnostics a weakness row links to ("Show in Path-Traced").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RockLayer {
    /// The row has no link.
    None,
    /// "Viewer's Reflection" (S1).
    ViewerReflection,
    /// "Static When Rocked" (S3 and S9).
    StaticWhenRocked,
}

impl RockLayer {
    /// The number the Slint side uses: 0 none, 1 viewer's reflection, 2 static when rocked.
    #[must_use]
    pub const fn code(self) -> i32 {
        match self {
            Self::None => 0,
            Self::ViewerReflection => 1,
            Self::StaticWhenRocked => 2,
        }
    }

    /// The layer's name on screen; empty for a row without a link.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "",
            Self::ViewerReflection => "Viewer's Reflection",
            Self::StaticWhenRocked => "Static When Rocked",
        }
    }

    /// The layer of a link's number; `None` for 0 (the row has no link) and for an unknown
    /// number.
    #[must_use]
    pub const fn from_code(code: i32) -> Option<Self> {
        match code {
            1 => Some(Self::ViewerReflection),
            2 => Some(Self::StaticWhenRocked),
            _ => None,
        }
    }
}

/// One row of "WHAT THE APP SEES" (screen A, sheets 2 and 3), one weakness.
#[derive(Debug, Clone, PartialEq)]
pub struct WeaknessRowView {
    /// The detector's id: "S1" to "S12".
    pub code: String,
    /// The plain sentence.
    pub sentence: String,
    /// The measured values, one per line, for the tooltip of the Advanced interface.
    pub tooltip: String,
    /// How far past its threshold, 0 to 1; the rows come most severe first.
    pub severity: f32,
    /// A reported-only row: a muted dot, secondary text and no link, after all fired rows.
    pub reported_only: bool,
    /// The link's text ("Show in Path-Traced"), empty when the row has none.
    pub link: String,
    /// The layer the link switches on, [`RockLayer::None`] without a link.
    pub layer: RockLayer,
}

/// One path card of the gallery (screen B, sheets 4 to 7 and 9 to 10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardView {
    /// The path's id within the result.
    pub id: u32,
    /// The title: "Culet facets", or "Culet facets, then smaller table" for a path explored further.
    pub title: String,
    /// The moves of this run in the path, at least 1; the card shows "N steps" above 1.
    pub steps: u32,
    /// The "Addresses" line: "Addresses: viewer's reflection in the center"; empty when the
    /// addressed weakness did not fire on the base.
    pub addresses: String,
    /// The one sentence of the path.
    pub sentence: String,
    /// The second line, the cutting status in words: "Cuts to meet points; the girdle stays level."
    pub status_line: String,
    /// The cuttability badges, in their card order.
    pub badges: Vec<BadgeView>,
    /// The delta chips, four at most: the target figure (or the figure the path improved most
    /// when the target did not fire), brilliance, the rated tilt, the largest cost.
    pub chips: Vec<ChipView>,
    /// Whether the move is a control: the card may carry the tag "Angles only".
    pub angles_only: bool,
    /// Whether a badge is in the warning color.
    pub has_warning: bool,
    /// The profile axis of the rocked picture, 0 to 3.
    pub rocked_axis: u32,
    /// The tilt of the rocked picture in degrees: -10 or +10.
    pub rocked_tilt_deg: i32,
}

/// The "Your design now" tile: the base design in the card's layout, without actions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaseTileView {
    /// "Your design now".
    pub title: String,
    /// The chips with values only: the first weakness's figure, brilliance, the rated tilt.
    pub chips: Vec<ChipView>,
    /// The profile axis of the rocked picture: the first axis.
    pub rocked_axis: u32,
    /// The tilt of the rocked picture in degrees.
    pub rocked_tilt_deg: i32,
}

/// Everything the Paths view and the gallery print for one result.
#[derive(Debug, Clone, PartialEq)]
pub struct ResultView {
    /// The weakness rows, fired rows by severity, then the reported-only rows.
    pub weaknesses: Vec<WeaknessRowView>,
    /// The line for an empty weakness list, empty otherwise.
    pub no_weakness_text: String,
    /// The first tile of the gallery.
    pub base_tile: BaseTileView,
    /// The path cards in the order shown.
    pub cards: Vec<CardView>,
    /// The outcome of a short or incomplete run and the finalist coverage.
    pub notice: String,
    /// The what-was-tried line.
    pub tried_line: String,
    /// The rows of the Advanced fold of the what-was-tried item.
    pub tried_rows: Vec<TriedRowView>,
    /// The sentence naming the move types that meet points held back, empty when none were.
    pub held_back: String,
    /// The link after it ("Explore Again Without Meet Points"), empty when `held_back` is.
    pub held_back_link: String,
    /// Whether the run was cancelled: the gallery marks "Stopped early".
    pub stopped_early: bool,
    /// The gallery header's summary line.
    pub summary: String,
    /// The footer's left text ("Scored on Render Server"), empty when this computer scored.
    pub scored_on: String,
    /// The caption of the rated tilt of this run: "Rated tilt, to ±30°".
    pub rated_tilt: String,
}

// ---------------------------------------------------------------------------------------------
// Weakness rows
// ---------------------------------------------------------------------------------------------

/// The layer a weakness row links to.
const fn layer_of(kind: WeaknessKind) -> RockLayer {
    match kind {
        WeaknessKind::ViewerReflection => RockLayer::ViewerReflection,
        WeaknessKind::Static | WeaknessKind::WeakSparkle => RockLayer::StaticWhenRocked,
        _ => RockLayer::None,
    }
}

/// The row of one weakness.
fn weakness_row(weakness: &Weakness) -> WeaknessRowView {
    let reported_only = weakness_is_reported_only(weakness);
    let layer = if reported_only {
        RockLayer::None
    } else {
        layer_of(weakness.kind)
    };
    WeaknessRowView {
        code: weakness.kind.code().to_owned(),
        sentence: weakness_sentence(weakness),
        tooltip: weakness_tooltip(weakness),
        severity: weakness.severity,
        reported_only,
        link: if layer == RockLayer::None {
            String::new()
        } else {
            SHOW_LAYER_TEXT.to_owned()
        },
        layer,
    }
}

/// The weakness rows of screen A: fired rows most severe first, reported-only rows after them.
#[must_use]
pub fn weakness_rows(weaknesses: &[Weakness]) -> Vec<WeaknessRowView> {
    let mut rows: Vec<WeaknessRowView> = weaknesses.iter().map(weakness_row).collect();
    rows.sort_by(|left, right| {
        left.reported_only
            .cmp(&right.reported_only)
            .then_with(|| right.severity.total_cmp(&left.severity))
    });
    rows
}

// ---------------------------------------------------------------------------------------------
// Chips
// ---------------------------------------------------------------------------------------------

/// The chip of a figure; `with_change` is false on the "Your design now" tile.
fn chip_from(spec: &FigureSpec, with_change: bool) -> ChipView {
    let value = spec.value_text(spec.path);
    let change = if with_change {
        spec.change_text()
    } else {
        String::new()
    };
    let text = if change.is_empty() {
        format!("{} {value}", spec.label)
    } else {
        format!("{} {value} {change}", spec.label)
    };
    ChipView {
        label: spec.label.clone(),
        value,
        change,
        text,
        tone: if with_change {
            spec.tone()
        } else {
            DeltaTone::Same
        },
        tooltip: if with_change {
            spec.tooltip()
        } else {
            String::new()
        },
    }
}

/// Whether both designs have a measured table-up pass and tilt poses. The figures of a stone with
/// no geometry are placeholders: no chip shows them and no change is formed from them.
pub(super) const fn both_measured(base: &PathFigures, path: &PathFigures) -> bool {
    base.table_up.measured && path.table_up.measured
}

/// The chips of a card: the target figure when the addressed weakness fired on the base (else the
/// figure the path improved most), brilliance, the rated tilt and the largest cost not already
/// shown whose figure is worse past its noise band.
fn card_chips(path: &Path, weaknesses: &[Weakness]) -> Vec<ChipView> {
    let (base, now) = (&path.base_figures, &path.figures);
    let mut specs: Vec<FigureSpec> = Vec::new();
    match fired(weaknesses, path.addresses) {
        Some(weakness) => specs.extend(target_figure(path.addresses, weakness.region, base, now)),
        None => specs.extend(best_gain(base, now)),
    }
    for spec in [brilliance_spec(base, now), rated_tilt_spec(base, now)]
        .into_iter()
        .flatten()
    {
        if !specs.iter().any(|shown| shown.label == spec.label) {
            specs.push(spec);
        }
    }
    for cost in costs_by_size(&path.costs) {
        if let Some(spec) = cost_spec(cost.figure, weaknesses, base, now)
            && spec.tone() == DeltaTone::Worse
            && !specs.iter().any(|shown| shown.label == spec.label)
        {
            specs.push(spec);
            break;
        }
    }
    specs.iter().map(|spec| chip_from(spec, true)).collect()
}

// ---------------------------------------------------------------------------------------------
// Badges and the status line
// ---------------------------------------------------------------------------------------------

/// The tooltip of the badge for floating tiers: one sentence per tier, one per line.
///
/// Each floating tier is named by its code and, when it has a name, by that name exactly as the
/// user wrote it, with its angle: "P4 (Culet Facets, 39.0°) has no meet point on the stone as
/// cut. Its depth is set by measurement on the sheet." A tier without a name reads
/// "P4 (39.0°) has no meet point ...".
fn floating_tooltip(path: &Path) -> String {
    let codes = path.design.tier_codes();
    let lines: Vec<String> = path
        .gated
        .floating
        .iter()
        .filter_map(|&tier| {
            let info = codes.flat.get(tier)?;
            let design_tier = path.design.tiers.get(tier)?;
            let name = design_tier.name.trim();
            let what = if name.is_empty() {
                String::new()
            } else {
                format!("{name}, ")
            };
            Some(format!(
                "{} ({what}{:.1}\u{b0}) has no meet point on the stone as cut. Its depth is set by measurement on the sheet.",
                info.code,
                design_tier.angle_deg.abs()
            ))
        })
        .collect();
    lines.join("\n")
}

/// A badge for the meet points of a path.
fn meet_badge(path: &Path, base: &BaseSummary) -> BadgeView {
    let floating = path.gated.floating.len();
    if floating == 0 {
        return BadgeView {
            text: "Meet-point".to_owned(),
            tone: BadgeTone::Good,
            tooltip: "Every depth is a point the cutter can cut to on the stone as cut.".to_owned(),
        };
    }
    BadgeView {
        text: format!(
            "{floating} {} without a meet point",
            if floating == 1 { "tier" } else { "tiers" }
        ),
        tone: if base.floating.is_empty() {
            BadgeTone::Warning
        } else {
            BadgeTone::Neutral
        },
        tooltip: floating_tooltip(path),
    }
}

/// The badge for the girdle, when the design has one.
fn girdle_badge(path: &Path, base: &BaseSummary) -> Option<BadgeView> {
    match path.gated.girdle {
        GirdleState::None => None,
        GirdleState::Level => Some(BadgeView {
            text: "Girdle level".to_owned(),
            tone: BadgeTone::Good,
            tooltip: String::new(),
        }),
        GirdleState::NotLevel => Some(BadgeView {
            text: "Girdle not level".to_owned(),
            tone: if base.girdle == GirdleState::Level {
                BadgeTone::Warning
            } else {
                BadgeTone::Neutral
            },
            tooltip: String::new(),
        }),
    }
}

/// "+12 facets" or "−5 facets" against the base; `None` when the count is the same.
fn count_badge(path: usize, base: usize, one: &str, many: &str) -> Option<BadgeView> {
    let (sign, difference) = match path.cmp(&base) {
        std::cmp::Ordering::Equal => return None,
        std::cmp::Ordering::Greater => ("+", path - base),
        std::cmp::Ordering::Less => ("\u{2212}", base - path),
    };
    Some(BadgeView {
        text: format!(
            "{sign}{difference} {}",
            if difference == 1 { one } else { many }
        ),
        tone: BadgeTone::Neutral,
        tooltip: String::new(),
    })
}

/// "Smallest facet 0.41 mm", in the warning color below three times the polishing floor; two
/// decimals, the same precision as the Stone row of the detail page.
fn smallest_facet_badge(path: &Path) -> Option<BadgeView> {
    let shape = &path.figures.shape;
    let millimetres = shape.smallest_facet_mm?;
    let small = shape.smallest_facet_area_w2.is_some_and(|area| {
        area < SMALLEST_FACET_WARN_FACTOR * DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2
    });
    Some(BadgeView {
        text: format!("Smallest facet {millimetres:.2} mm"),
        tone: if small {
            BadgeTone::Warning
        } else {
            BadgeTone::Neutral
        },
        tooltip: if small {
            "Close to the polishing limit.".to_owned()
        } else {
            String::new()
        },
    })
}

/// The cuttability badges of a path, in their card order.
fn card_badges(path: &Path, base: &BaseSummary) -> Vec<BadgeView> {
    let mut badges = vec![meet_badge(path, base)];
    if path.gated.table_set_by_size {
        badges.push(BadgeView {
            text: "Table set by size".to_owned(),
            tone: BadgeTone::Neutral,
            tooltip: String::new(),
        });
    }
    badges.extend(girdle_badge(path, base));
    if path.gated.outline_changed {
        badges.push(BadgeView {
            text: "Outline changed".to_owned(),
            tone: BadgeTone::Neutral,
            tooltip: String::new(),
        });
    }
    let (now, was) = (&path.figures.shape, &path.base_figures.shape);
    badges.extend(count_badge(
        now.facet_count,
        was.facet_count,
        "facet",
        "facets",
    ));
    badges.extend(count_badge(now.tier_count, was.tier_count, "tier", "tiers"));
    badges.extend(smallest_facet_badge(path));
    badges
}

/// The cutting status of a path in words, the second line of a card.
///
/// "Cuts to meet points; the girdle stays level." A path that needs a depth set by measurement
/// where the base had none says "This path needs one depth set by measurement".
fn status_line(path: &Path, base: &BaseSummary) -> String {
    let floating = path.gated.floating.len();
    let first = if floating == 0 {
        "Cuts to meet points".to_owned()
    } else if base.floating.is_empty() {
        format!(
            "This path needs {} set by measurement",
            if floating == 1 {
                "one depth".to_owned()
            } else {
                format!("{} depths", number_word(floating))
            }
        )
    } else {
        format!(
            "{} without a meet point, as before",
            if floating == 1 {
                "One tier is".to_owned()
            } else {
                format!("{} tiers are", number_word(floating))
            }
        )
    };
    let mut parts = vec![first];
    if path.gated.table_set_by_size {
        parts.push("the table is set by size".to_owned());
    }
    match (path.gated.girdle, base.girdle) {
        (GirdleState::Level, GirdleState::Level) => parts.push("the girdle stays level".to_owned()),
        (GirdleState::Level, _) => parts.push("the girdle is level".to_owned()),
        (GirdleState::NotLevel, GirdleState::Level) => {
            parts.push("the girdle is not level".to_owned());
        }
        (GirdleState::NotLevel, _) => {
            parts.push("the girdle is not level, as before".to_owned());
        }
        (GirdleState::None, _) => {}
    }
    if path.gated.outline_changed {
        parts.push("the outline changes".to_owned());
    }
    format!("{}.", parts.join("; "))
}

// ---------------------------------------------------------------------------------------------
// Cards and the result
// ---------------------------------------------------------------------------------------------

/// The card of one path of `result`.
#[must_use]
pub fn card_view(result: &ExploreResult, path: &Path) -> CardView {
    let target = fired(&result.weaknesses, path.addresses);
    let rocked = rocked_pose(&path.base_figures, &path.figures);
    let badges = card_badges(path, &result.base);
    CardView {
        id: path.id.0,
        title: path_title(&path.chain, path.family),
        steps: u32::try_from(path.steps.len().max(1)).unwrap_or(u32::MAX),
        addresses: target.map_or_else(String::new, |weakness| {
            format!(
                "Addresses: {}",
                weakness_name(path.addresses, weakness.region)
            )
        }),
        sentence: path_sentence(path, &result.weaknesses),
        status_line: status_line(path, &result.base),
        has_warning: badges.iter().any(|badge| badge.tone == BadgeTone::Warning),
        badges,
        chips: card_chips(path, &result.weaknesses),
        angles_only: path.family.is_control(),
        rocked_axis: rocked.axis,
        rocked_tilt_deg: rocked.tilt_deg,
    }
}

/// The cards of every path of `result`, in the order shown.
#[must_use]
pub fn card_views(result: &ExploreResult) -> Vec<CardView> {
    result
        .paths
        .iter()
        .map(|path| card_view(result, path))
        .collect()
}

/// A result with the base and no path, made from a sensing alone: what the "Your design now"
/// tile and the weakness rows need before any path exists. Its rating range is the one the look
/// was rated over.
#[must_use]
pub fn base_only_result(sense: &SenseResult) -> ExploreResult {
    let figures = &sense.inputs.figures;
    let shape = figures.shape;
    ExploreResult {
        observations: ExploreObservations {
            base: ObservationStatus::Measured,
            finalist_batches: Vec::new(),
        },
        base: BaseSummary {
            figures: figures.clone(),
            floating: Vec::new(),
            girdle: GirdleState::None,
            tier_count: shape.tier_count,
            facet_count: shape.facet_count,
        },
        weaknesses: sense.weaknesses.clone(),
        paths: Vec::new(),
        tried: TriedSummary::default(),
        stopped_early: false,
        model_version: EXPLORE_MODEL_VERSION,
        tilt_rating_range_deg: figures.tilt_rating_range_deg,
        scored_on: ScoredOn::ThisComputer,
    }
}

/// The first tile of `result`, under `title`.
#[must_use]
pub fn base_tile(result: &ExploreResult, title: &str) -> BaseTileView {
    let mut specs = Vec::new();
    if has_measured_base(result) {
        let figures = &result.base.figures;
        if let Some(first) = result.weaknesses.first() {
            specs.extend(target_figure(first.kind, first.region, figures, figures));
        }
        specs.extend(brilliance_spec(figures, figures));
        specs.extend(rated_tilt_spec(figures, figures));
    }
    let pose = RockedPose::FIRST;
    BaseTileView {
        title: title.to_owned(),
        chips: specs.iter().map(|spec| chip_from(spec, false)).collect(),
        rocked_axis: pose.axis,
        rocked_tilt_deg: pose.tilt_deg,
    }
}

/// Everything the Paths view and the gallery print for `result`.
///
/// `size_label` is the run size's word ("Standard"), which the result does not carry;
/// `base_title` is the title of the first tile.
#[must_use]
pub fn result_view(result: &ExploreResult, size_label: &str, base_title: &str) -> ResultView {
    let measured = has_measured_base(result);
    let held = held_back_families(&result.tried);
    let notice = result_notice(result)
        .into_iter()
        .chain(
            result
                .observations
                .finalist_batches
                .iter()
                .map(finalist_coverage_text),
        )
        .collect::<Vec<_>>()
        .join("\n");
    ResultView {
        weaknesses: if measured {
            weakness_rows(&result.weaknesses)
        } else {
            Vec::new()
        },
        no_weakness_text: if measured && result.weaknesses.is_empty() {
            NO_WEAKNESS_TEXT.to_owned()
        } else {
            String::new()
        },
        base_tile: base_tile(result, base_title),
        cards: if measured {
            card_views(result)
        } else {
            Vec::new()
        },
        notice,
        tried_line: tried_line(result),
        tried_rows: tried_rows(&result.tried),
        held_back: held_back_sentence(&held).unwrap_or_default(),
        held_back_link: if held.is_empty() {
            String::new()
        } else {
            EXPLORE_WITHOUT_MEET_POINTS_TEXT.to_owned()
        },
        stopped_early: result.stopped_early,
        summary: if measured {
            gallery_summary(result.paths.len(), size_label, result.stopped_early)
        } else {
            String::new()
        },
        scored_on: if measured {
            scored_on_text(&result.scored_on).to_owned()
        } else {
            String::new()
        },
        rated_tilt: rated_tilt_caption(result.tilt_rating_range_deg),
    }
}
