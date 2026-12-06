//! The cards of the gallery, the weakness rows and the whole result as view data.
//!
//! [`result_view`] turns an [`ExploreResult`] into everything the Paths view and the gallery print:
//! the weakness rows of screen A, the "Your design now" tile and the path cards of screen B, the
//! short-result sentence, the what-was-tried item and the footer lines. Every type holds plain
//! data (strings, numbers, flags, small enums), so the Slint model mirrors it field by field. A card
//! stands for one path, which holds one move or several steps; [`step_rows`] lists the steps.

use super::{
    figures::{
        Direction, FigureSpec, NOISE_TABLE_UP_POINTS, NOISE_TILT_POINTS, RockedPose, rocked_pose,
        target_figure,
    },
    text::{
        BASE_TILE_TITLE, EXPLORE_WITHOUT_MEET_POINTS_TEXT, NO_WEAKNESS_TEXT,
        SHOW_IN_LIVE_RENDER_TEXT, TriedRowView, default_region, family_title, gallery_summary,
        held_back_families, held_back_sentence, lower_first, move_phrase, number_word,
        path_sentence, path_title, rated_tilt_caption, result_notice, scored_on_text, tried_line,
        tried_rows, upper_first, weakness_is_reported_only, weakness_name, weakness_sentence,
        weakness_tooltip,
    },
};
use crate::live_deltas::DeltaTone;
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{
    DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    explore::{
        BaseAnalysis, BaseSummary, Cost, ExploreResult, GirdleState, GuardedFigure, Path,
        PathFigures, Region, SenseInputs, SenseResult, Weakness, WeaknessKind,
    },
};

/// The amber limit of the smallest-facet badge, as a multiple of the polishing floor (blueprint 5.6).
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

/// One cuttability badge of a card (blueprint 5.6), built from the gate's facts, never from intent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BadgeView {
    /// The badge's text: "Meet-point", "2 tiers without a meet point", "+12 facets".
    pub text: String,
    /// Its color.
    pub tone: BadgeTone,
    /// The tooltip; empty when the badge has none.
    pub tooltip: String,
}

/// One delta chip: a figure's value and its change against the base (blueprint 6.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChipView {
    /// The figure's caption: "Center reflection", "Rated tilt, to ±30°".
    pub label: String,
    /// The path's value with its unit: "6 %", "84.1".
    pub value: String,
    /// The signed change, or "same" inside the noise band; empty on the "Your design now" tile.
    pub change: String,
    /// The whole chip as one text: "Center reflection 6 % −21".
    pub text: String,
    /// Better, worse or same: the chip's color.
    pub tone: DeltaTone,
    /// The tooltip: both values, or the "about the same" sentence.
    pub tooltip: String,
}

/// The layer of Optical Diagnostics a weakness row links to ("Show in Live Render").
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
    /// The link's text ("Show in Live Render"), empty when the row has none.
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
    /// The "Addresses" line: "Addresses: viewer's reflection in the center".
    pub addresses: String,
    /// The one sentence of the path (5.5).
    pub sentence: String,
    /// The second line, the cutting status in words (5.6): "Cuts to meet points; the girdle stays level."
    pub status_line: String,
    /// The cuttability badges, in the order of 5.6.
    pub badges: Vec<BadgeView>,
    /// The delta chips, four at most: the target figure, brilliance, the rated tilt, the largest cost.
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
    /// The sentence of a short or empty result, empty for three paths or more.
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
            SHOW_IN_LIVE_RENDER_TEXT.to_owned()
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

/// The region the result gives a weakness of `kind`, else the detector's usual region.
fn weakness_region(weaknesses: &[Weakness], kind: WeaknessKind) -> Region {
    weaknesses
        .iter()
        .find(|weakness| weakness.kind == kind)
        .map_or_else(|| default_region(kind), |weakness| weakness.region)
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

/// Table-up brilliance, the second chip of every card.
fn brilliance_spec(base: &PathFigures, path: &PathFigures) -> FigureSpec {
    FigureSpec::new(
        "Brilliance",
        f64::from(base.table_up.brilliance_pct),
        f64::from(path.table_up.brilliance_pct),
        Direction::HigherBetter,
        NOISE_TABLE_UP_POINTS,
    )
}

/// The rated tilt's brilliance, the third chip: "Rated tilt, to ±30° 71.6 +0.4".
fn rated_tilt_spec(base: &PathFigures, path: &PathFigures) -> FigureSpec {
    FigureSpec::new(
        &rated_tilt_caption(path.tilt_rating_range_deg),
        f64::from(base.tilt_means.brilliance),
        f64::from(path.tilt_means.brilliance),
        Direction::HigherBetter,
        NOISE_TILT_POINTS,
    )
}

/// The figure a guarded figure's cost is about, for the card's fourth chip.
fn cost_spec(figure: GuardedFigure, base: &PathFigures, path: &PathFigures) -> Option<FigureSpec> {
    match figure {
        GuardedFigure::TableUpBrilliance => Some(brilliance_spec(base, path)),
        GuardedFigure::TableUpWindowing => Some(FigureSpec::new(
            "Windowing",
            f64::from(base.table_up.windowing_pct),
            f64::from(path.table_up.windowing_pct),
            Direction::LowerBetter,
            NOISE_TABLE_UP_POINTS,
        )),
        GuardedFigure::RatedTiltBrilliance => Some(rated_tilt_spec(base, path)),
        GuardedFigure::RatedTiltWindowing => Some(FigureSpec::new(
            &format!(
                "{} windowing",
                rated_tilt_caption(path.tilt_rating_range_deg)
            ),
            f64::from(base.tilt_means.windowing),
            f64::from(path.tilt_means.windowing),
            Direction::LowerBetter,
            NOISE_TILT_POINTS,
        )),
        GuardedFigure::OtherWeakness(kind) => target_figure(kind, default_region(kind), base, path),
        GuardedFigure::Yield => target_figure(WeaknessKind::YieldOrDepth, Region::Face, base, path),
        GuardedFigure::FacetCount => {
            target_figure(WeaknessKind::Cuttability, Region::Face, base, path)
        }
    }
}

/// The chips of a card: the target figure, brilliance, the rated tilt and the largest cost that is
/// not one of those (blueprint 6.3).
fn card_chips(path: &Path, region: Region) -> Vec<ChipView> {
    let (base, now) = (&path.base_figures, &path.figures);
    let mut specs: Vec<FigureSpec> = Vec::new();
    specs.extend(target_figure(path.addresses, region, base, now));
    specs.push(brilliance_spec(base, now));
    specs.push(rated_tilt_spec(base, now));
    let mut costs: Vec<&Cost> = path.costs.iter().filter(|cost| cost.cost > 0.0).collect();
    costs.sort_by(|left, right| right.cost.total_cmp(&left.cost));
    for cost in costs {
        if let Some(spec) = cost_spec(cost.figure, base, now)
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
/// "P4 (culet facets, 39.0°) has no meet point on the stone as cut. Its depth is set by
/// measurement on the sheet."
fn floating_tooltip(path: &Path) -> String {
    let codes = path.design.tier_codes();
    let lines: Vec<String> = path
        .gated
        .floating
        .iter()
        .filter_map(|&tier| {
            let info = codes.flat.get(tier)?;
            let design_tier = path.design.tiers.get(tier)?;
            let what = if path.params.tier_codes.contains(&info.code) {
                lower_first(family_title(path.family))
            } else {
                lower_first(&design_tier.name)
            };
            Some(format!(
                "{} ({what}, {:.1}\u{b0}) has no meet point on the stone as cut. Its depth is set by measurement on the sheet.",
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

/// "Smallest facet 0.4 mm", in the warning color below three times the polishing floor.
fn smallest_facet_badge(path: &Path) -> Option<BadgeView> {
    let shape = &path.figures.shape;
    let millimetres = shape.smallest_facet_mm?;
    let small = shape.smallest_facet_area_w2.is_some_and(|area| {
        area < SMALLEST_FACET_WARN_FACTOR * DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2
    });
    Some(BadgeView {
        text: format!("Smallest facet {millimetres:.1} mm"),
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

/// The cuttability badges of a path, in the order of blueprint 5.6.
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

/// The cutting status of a path in words (blueprint 5.6), the second line of a card.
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
            "{} without a meet point, as in your design",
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
            parts.push("the girdle is not level, as in your design".to_owned());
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
    let region = weakness_region(&result.weaknesses, path.addresses);
    let rocked = rocked_pose(&path.base_figures, &path.figures);
    let badges = card_badges(path, &result.base);
    CardView {
        id: path.id.0,
        title: path_title(&path.chain, path.family),
        steps: u32::try_from(path.steps.len().max(1)).unwrap_or(u32::MAX),
        addresses: format!("Addresses: {}", weakness_name(path.addresses, region)),
        sentence: path_sentence(path, region),
        status_line: status_line(path, &result.base),
        has_warning: badges.iter().any(|badge| badge.tone == BadgeTone::Warning),
        badges,
        chips: card_chips(path, region),
        angles_only: path.family.is_control(),
        rocked_axis: rocked.axis,
        rocked_tilt_deg: rocked.tilt_deg,
    }
}

/// One row of the detail page's Steps section: a step of a path and what it changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepRowView {
    /// The step's number within the path, from 1.
    pub number: u32,
    /// The move as a phrase with a capital: "Smaller table".
    pub phrase: String,
    /// What this step changed: the figure the path addresses, then brilliance or the rated tilt
    /// when that one got worse. Empty when a step has no figures.
    pub chips: Vec<ChipView>,
    /// Whether this is the path's own last step.
    pub last: bool,
}

/// The chips of one step: the addressed figure and the first of brilliance and the rated tilt that
/// got worse, each against the design before the step.
fn step_chips(
    kind: WeaknessKind,
    region: Region,
    before: &PathFigures,
    after: &PathFigures,
) -> Vec<ChipView> {
    let mut specs: Vec<FigureSpec> = Vec::new();
    specs.extend(target_figure(kind, region, before, after));
    let worse = [
        brilliance_spec(before, after),
        rated_tilt_spec(before, after),
    ]
    .into_iter()
    .find(|spec| spec.tone() == DeltaTone::Worse);
    if let Some(spec) = worse
        && !specs.iter().any(|shown| shown.label == spec.label)
    {
        specs.push(spec);
    }
    specs.iter().map(|spec| chip_from(spec, true)).collect()
}

/// The rows of the Steps section of `path`: one per step of this run, in order.
///
/// Each row's chips compare the step's figures with those of the step before (the first step with
/// the base's), so a row shows what that step changed. A step without figures has no chips.
#[must_use]
pub fn step_rows(result: &ExploreResult, path: &Path) -> Vec<StepRowView> {
    let region = weakness_region(&result.weaknesses, path.addresses);
    let mut before = Some(&path.base_figures);
    let mut rows = Vec::with_capacity(path.steps.len());
    for (index, step) in path.steps.iter().enumerate() {
        let after = step.figures.as_ref();
        let chips = before.zip(after).map_or_else(Vec::new, |(was, now)| {
            step_chips(path.addresses, region, was, now)
        });
        before = after;
        rows.push(StepRowView {
            number: u32::try_from(index + 1).unwrap_or(u32::MAX),
            phrase: upper_first(&move_phrase(&step.params)),
            chips,
            last: index + 1 == path.steps.len(),
        });
    }
    rows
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

/// The "Your design now" tile of `result`.
#[must_use]
pub fn base_tile(result: &ExploreResult) -> BaseTileView {
    let figures = &result.base.figures;
    let mut specs: Vec<FigureSpec> = Vec::new();
    if let Some(first) = result.weaknesses.first() {
        specs.extend(target_figure(first.kind, first.region, figures, figures));
    }
    specs.push(brilliance_spec(figures, figures));
    specs.push(rated_tilt_spec(figures, figures));
    let pose = RockedPose::FIRST;
    BaseTileView {
        title: BASE_TILE_TITLE.to_owned(),
        chips: specs.iter().map(|spec| chip_from(spec, false)).collect(),
        rocked_axis: pose.axis,
        rocked_tilt_deg: pose.tilt_deg,
    }
}

/// Everything the Paths view and the gallery print for `result`.
///
/// `size_label` is the run size's word ("Standard"), which the result does not carry.
#[must_use]
pub fn result_view(result: &ExploreResult, size_label: &str) -> ResultView {
    let held = held_back_families(&result.tried);
    ResultView {
        weaknesses: weakness_rows(&result.weaknesses),
        no_weakness_text: if result.weaknesses.is_empty() {
            NO_WEAKNESS_TEXT.to_owned()
        } else {
            String::new()
        },
        base_tile: base_tile(result),
        cards: card_views(result),
        notice: result_notice(result).unwrap_or_default(),
        tried_line: tried_line(result),
        tried_rows: tried_rows(&result.tried),
        held_back: held_back_sentence(&held).unwrap_or_default(),
        held_back_link: if held.is_empty() {
            String::new()
        } else {
            EXPLORE_WITHOUT_MEET_POINTS_TEXT.to_owned()
        },
        stopped_early: result.stopped_early,
        summary: gallery_summary(result.paths.len(), size_label, result.stopped_early),
        scored_on: scored_on_text(&result.scored_on).to_owned(),
        rated_tilt: rated_tilt_caption(result.tilt_rating_range_deg),
    }
}

// ---------------------------------------------------------------------------------------------
// Explore further
// ---------------------------------------------------------------------------------------------

/// The detectors' inputs for a path, so "Explore Further" shows the path's own weaknesses at once
/// (blueprint 4.8, `[F-M19]`).
///
/// The figures are the path's stored figures; the warnings, meets, girdle level, yield report and
/// material facts come from analysing the path's design (one solve and one meet walk, no optics).
/// The fire reference carries over from `earlier`, the inputs of the base the run started from,
/// because the material is the same. The region lightness (S12) is not stored per path, so it is
/// `None` and S12 cannot fire. `None` when the path's design does not analyse.
#[must_use]
pub fn further_inputs(
    path: &Path,
    material: &GemMaterial,
    earlier: &SenseInputs,
) -> Option<SenseInputs> {
    let analysis = BaseAnalysis::build(&path.design, material)?;
    Some(SenseInputs {
        figures: path.figures.clone(),
        warnings: analysis.warnings,
        cut_meets: analysis.cut_meets,
        girdle_level: analysis.girdle_level,
        yield_report: analysis.yield_report,
        material: analysis.material,
        reference_fire_index: earlier.reference_fire_index,
        region_lightness: None,
    })
}

/// The weaknesses of a path, found by running the detectors on its stored figures.
///
/// `detect` is `pleochroma_cut_core::explore::sense::detect`: it is handed in so that this module
/// calls no detector itself. `None` when [`further_inputs`] is.
#[must_use]
pub fn further_weaknesses(
    path: &Path,
    material: &GemMaterial,
    earlier: &SenseInputs,
    detect: impl Fn(&SenseInputs) -> Vec<Weakness>,
) -> Option<SenseResult> {
    let inputs = further_inputs(path, material, earlier)?;
    let weaknesses = detect(&inputs);
    Some(SenseResult { inputs, weaknesses })
}
