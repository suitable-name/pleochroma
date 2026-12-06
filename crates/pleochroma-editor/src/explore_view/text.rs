//! The words of Design Paths: sentences built from parts, never free text (blueprint 5.5).
//!
//! Everything a user reads in the Paths view is a finished string made here: the weakness
//! sentences (2.4), the one sentence of a path (5.5), the result texts of 4.4, the stage texts of
//! 4.6, the refusals of the manual commands (3.2) and the fixed lines of the screens. The texts are
//! the blueprint's own; where the blueprint gives a template and the data a number, the number is
//! put in. US spelling ("color") throughout. A path of several steps names its steps in its sentence,
//! and the stage text of a deep run says which step it is in.

use super::figures::{Direction, FigureSpec, target_figure};
use crate::live_deltas::signed;
use pleochroma_cut_core::{
    Design,
    explore::{
        BuildRefusal, Cost, ExploreProgress, ExploreResult, ExploreStage, FamilyTried, GateFailure,
        GateFailureKind, GuardedFigure, MoveFamily, MoveParams, NotTried, Path, PathFigures,
        Region, ScoredOn, TriedSummary, Weakness, WeaknessKind, WeaknessValue,
    },
};
use std::collections::BTreeSet;

/// The suffix of a percentage.
const PERCENT: &str = " %";

/// How close, in points, a share must be to a common fraction to be worded as that fraction.
const SHARE_TOLERANCE_POINTS: f32 = 3.0;

/// Below this value, in percent, a window or a dark patch is "closed".
const CLOSED_BELOW_PERCENT: f64 = 1.0;

/// The text of a path whose cost is below every free band.
pub const NOTHING_ELSE_TEXT: &str = "nothing else changes much";

/// The title of the first tile of the gallery.
pub const BASE_TILE_TITLE: &str = "Your design now";

/// The button before the first sensing.
pub const LOOK_BUTTON_TEXT: &str = "Look at This Design";

/// The line under that button.
pub const LOOK_NOTE_TEXT: &str = "Takes a few seconds. Rated under the grading tray.";

/// The weakness list when no detector fired.
pub const NO_WEAKNESS_TEXT: &str =
    "No weakness found. Explore anyway to see what else this design could be.";

/// The link on the weakness rows of S1, S3 and S9.
pub const SHOW_IN_LIVE_RENDER_TEXT: &str = "Show in Live Render";

/// The line the inspector shows while an inline gallery carries the run line.
pub const INSPECTOR_RUNNING_TEXT: &str = "Exploring. Progress and Cancel are above the cards.";

/// The pinned footer's first line.
pub const PICTURES_FOOTER_TEXT: &str =
    "Pictures use your current light. Figures are rated under the grading tray.";

/// The footer's button when the viewport's light changed since the run started.
pub const REFRESH_PICTURES_TEXT: &str = "Refresh Pictures";

/// The footer's left text when a render server scored the run (Advanced).
pub const SCORED_ON_SERVER_TEXT: &str = "Scored on Render Server";

/// The sentence above the bar after the render server failed and the run was scored again here.
pub const SERVER_FALLBACK_TEXT: &str = "Render Server did not answer. Scored on this computer.";

/// The tag of a picture that this computer is still tracing.
pub const PICTURE_TRACING_TAG: &str = "Tracing\u{2026}";

/// The tag of a picture that the render server is still tracing.
pub const PICTURE_SERVER_TAG: &str = "Render Server";

/// The label on the rocked picture while it shows the base design instead.
pub const HOVER_LABEL_TEXT: &str = "Your design, rocked 10\u{b0}";

/// The mark of a result that was cancelled.
pub const STOPPED_EARLY_TEXT: &str = "Stopped early";

/// The link after the held-back sentence.
pub const EXPLORE_WITHOUT_MEET_POINTS_TEXT: &str = "Explore Again Without Meet Points";

/// The tag of the one control that is admitted when nothing else is positive.
pub const ANGLES_ONLY_TEXT: &str = "Angles only";

/// The muted line of the rocked group of the detail page.
pub const ROCKED_NOTE: &str = "Pattern rows are rated table up and rocked under the grading tray.";

/// The line under the rated tilt group of the detail page.
pub const RATED_TILT_LINE: &str = "What this run rated the paths on.";

/// The same line when the display range is the run's range and the second group is not shown.
pub const RATED_TILT_LINE_SAME: &str =
    "What this run rated the paths on. Your Tilt Average Range is the same.";

/// The line under the displayed tilt group of the detail page.
pub const TILT_AVERAGE_LINE: &str =
    "Your Tilt Average Range in Preferences. Not used to rate the paths.";

/// The sentence of an empty result (blueprint 4.4).
pub const NO_PATH_TEXT: &str = "No path found. Every move type that was tried made the design worse than yours, could not be cut to meet points, or was too sensitive to cutting error.";

/// A result with fewer paths than this carries a short-result sentence.
pub const SHORT_RESULT_LIMIT: usize = 3;

/// The caption of the figure a run rated on: "Rated tilt, to ±30°".
#[must_use]
pub fn rated_tilt_caption(range_deg: u16) -> String {
    format!("Rated tilt, to \u{b1}{range_deg}\u{b0}")
}

/// The caption of the displayed tilt average: "Tilt average to ±90°".
#[must_use]
pub fn tilt_average_caption(range_deg: u16) -> String {
    format!("Tilt average to \u{b1}{range_deg}\u{b0}")
}

/// `text` with its first letter in capitals.
#[must_use]
pub fn upper_first(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// `text` with its first letter in lower case.
#[must_use]
pub fn lower_first(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_lowercase().chain(chars).collect()
    })
}

/// A count as a word up to twelve ("five", "ten"), else as digits.
#[must_use]
pub fn number_word(count: usize) -> String {
    const WORDS: [&str; 13] = [
        "no", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
        "eleven", "twelve",
    ];
    WORDS
        .get(count)
        .map_or_else(|| count.to_string(), |word| (*word).to_owned())
}

/// A value rounded to a whole number as text; a value that rounds to zero has no sign.
fn whole(value: f32) -> String {
    let rounded = value.round();
    if rounded == 0.0 {
        "0".to_owned()
    } else {
        format!("{rounded:.0}")
    }
}

// ---------------------------------------------------------------------------------------------
// Families
// ---------------------------------------------------------------------------------------------

/// The short title of a move family: "Culet facets". The title of a card and of a stage text.
#[must_use]
pub const fn family_title(family: MoveFamily) -> &'static str {
    match family {
        MoveFamily::Culet => "Culet facets",
        MoveFamily::Split => "Split tier",
        MoveFamily::Table => "Table size",
        MoveFamily::Star => "Star tier",
        MoveFamily::Crown => "Crown angles",
        MoveFamily::Pavilion => "Pavilion angles",
        MoveFamily::BreakFacets => "Break facets",
        MoveFamily::Girdle => "Girdle facets",
        MoveFamily::Merge => "Merged tiers",
        MoveFamily::Remove => "Removed tier",
        MoveFamily::Pair => "Tier pair",
        MoveFamily::Turn => "Index turn",
    }
}

/// What a move did, as a lower-case phrase for a chain: "smaller table", "culet facets".
#[must_use]
pub fn move_phrase(params: &MoveParams) -> String {
    match (params.family, params.amount) {
        (MoveFamily::Table, Some(change)) if change < 0.0 => "smaller table".to_owned(),
        (MoveFamily::Table, Some(_)) => "larger table".to_owned(),
        (MoveFamily::Crown, Some(factor)) if factor > 1.0 => "higher crown".to_owned(),
        (MoveFamily::Crown, Some(_)) => "lower crown".to_owned(),
        (MoveFamily::Pavilion, Some(factor)) if factor > 1.0 => "deeper pavilion".to_owned(),
        (MoveFamily::Pavilion, Some(_)) => "shallower pavilion".to_owned(),
        (family, _) => lower_first(family_title(family)),
    }
}

/// The title of a card: the family's title, or the chain of a second-level path
/// ("Culet facets, then smaller table").
#[must_use]
pub fn path_title(chain: &[MoveParams], family: MoveFamily) -> String {
    if chain.len() > 1 {
        let phrases: Vec<String> = chain.iter().map(move_phrase).collect();
        upper_first(&phrases.join(", then "))
    } else {
        family_title(family).to_owned()
    }
}

// ---------------------------------------------------------------------------------------------
// Weaknesses
// ---------------------------------------------------------------------------------------------

/// The region a detector is about when the result does not say.
#[must_use]
pub const fn default_region(kind: WeaknessKind) -> Region {
    match kind {
        WeaknessKind::ViewerReflection
        | WeaknessKind::OneNoteCenter
        | WeaknessKind::Static
        | WeaknessKind::CoarseCenter
        | WeaknessKind::DarkCenter => Region::Center,
        WeaknessKind::SmallTiltWindow
        | WeaknessKind::DarkPocket
        | WeaknessKind::LowContrast
        | WeaknessKind::WeakFire
        | WeaknessKind::WeakSparkle
        | WeaknessKind::YieldOrDepth
        | WeaknessKind::Cuttability => Region::Face,
    }
}

/// The weakness named in the "Addresses" line of a card: "viewer's reflection in the center".
#[must_use]
pub const fn weakness_name(kind: WeaknessKind, region: Region) -> &'static str {
    match kind {
        WeaknessKind::ViewerReflection => "viewer's reflection in the center",
        WeaknessKind::OneNoteCenter => "one-note center",
        WeaknessKind::Static if matches!(region, Region::Face) => "static stone",
        WeaknessKind::Static => "static center",
        WeaknessKind::CoarseCenter => "coarse center",
        WeaknessKind::SmallTiltWindow => "window at a small tilt",
        WeaknessKind::DarkPocket => "dark pocket",
        WeaknessKind::LowContrast => "low contrast",
        WeaknessKind::WeakFire => "weak fire",
        WeaknessKind::WeakSparkle => "weak sparkle",
        WeaknessKind::YieldOrDepth => "yield or depth",
        WeaknessKind::Cuttability => "cuttability",
        WeaknessKind::DarkCenter => "dark center",
    }
}

/// The number a weakness holds for `wanted`, when it holds one.
fn value_of(weakness: &Weakness, wanted: WeaknessValue) -> Option<f32> {
    weakness
        .values
        .iter()
        .find(|(value, _)| *value == wanted)
        .map(|(_, number)| *number)
}

/// A share worded as a common fraction when it is near one ("About a quarter"), else in percent.
fn share_phrase(percent: f32) -> String {
    const SHARES: [(f32, &str); 5] = [
        (10.0, "a tenth"),
        (20.0, "a fifth"),
        (25.0, "a quarter"),
        (100.0 / 3.0, "a third"),
        (50.0, "half"),
    ];
    let nearest = SHARES
        .iter()
        .min_by(|left, right| {
            (left.0 - percent)
                .abs()
                .total_cmp(&(right.0 - percent).abs())
        })
        .filter(|(fraction, _)| (fraction - percent).abs() <= SHARE_TOLERANCE_POINTS);
    nearest.map_or_else(
        || format!("About {}{PERCENT}", whole(percent)),
        |(_, word)| format!("About {word}"),
    )
}

/// The plain sentence of a weakness (blueprint 2.4), with its numbers put in.
#[must_use]
pub fn weakness_sentence(weakness: &Weakness) -> String {
    match weakness.kind {
        WeaknessKind::ViewerReflection => format!(
            "{} of the center mirrors the viewer, so it goes dark when you look straight down.",
            value_of(weakness, WeaknessValue::CenterObserverPct)
                .map_or_else(|| "Part".to_owned(), share_phrase)
        ),
        WeaknessKind::OneNoteCenter => "The center returns light from one direction only. It is bright, but there is little contrast between its facets.".to_owned(),
        WeaknessKind::Static if weakness.region == Region::Face => {
            "The stone changes little when it is rocked.".to_owned()
        }
        WeaknessKind::Static => "The center changes little when the stone is rocked.".to_owned(),
        WeaknessKind::CoarseCenter => "The center shows a few large reflections where the rest of the stone shows many small ones.".to_owned(),
        WeaknessKind::SmallTiltWindow => small_tilt_sentence(weakness),
        WeaknessKind::DarkPocket => format!(
            "A patch {} stays dark however the stone is rocked.",
            match weakness.region {
                Region::Center => "in the center",
                Region::Mid => "between the center and the rim",
                Region::Rim => "near the rim",
                Region::Face => "of the stone",
            }
        ),
        WeaknessKind::LowContrast => {
            "Light and dark are spread evenly; the pattern has little contrast.".to_owned()
        }
        WeaknessKind::WeakFire => "Little colored fire for this material.".to_owned(),
        WeaknessKind::WeakSparkle => {
            "Few facets switch on and off when the stone moves.".to_owned()
        }
        WeaknessKind::YieldOrDepth => yield_or_depth_sentence(weakness),
        WeaknessKind::Cuttability => "Some facets are hard to cut. The Checks name them.".to_owned(),
        WeaknessKind::DarkCenter => {
            "The center is darker than the rim because the light travels furthest there.".to_owned()
        }
    }
}

/// "Tilted by 10°, about 18 % of the stone becomes a window."
fn small_tilt_sentence(weakness: &Weakness) -> String {
    let tilt = value_of(weakness, WeaknessValue::TiltDegrees);
    let window = value_of(weakness, WeaknessValue::SmallTiltWindowingPct);
    tilt.zip(window).map_or_else(
        || "The window opens at a small tilt.".to_owned(),
        |(degrees, percent)| {
            format!(
                "Tilted by {}\u{b0}, about {}{PERCENT} of the stone becomes a window.",
                whole(degrees),
                whole(percent)
            )
        },
    )
}

/// "The stone keeps 21 % of the preform." or "Depth is 73 % of the width."
fn yield_or_depth_sentence(weakness: &Weakness) -> String {
    value_of(weakness, WeaknessValue::YieldPct).map_or_else(
        || {
            value_of(weakness, WeaknessValue::DepthPct).map_or_else(
                || "The yield or the depth is awkward.".to_owned(),
                |depth| format!("Depth is {}{PERCENT} of the width.", whole(depth)),
            )
        },
        |yield_pct| {
            format!(
                "The stone keeps {}{PERCENT} of the preform.",
                whole(yield_pct)
            )
        },
    )
}

/// Whether a weakness is only reported and not judged: S5's reading at 20 degrees, and S10 without
/// a preform (its depth). Such a row has a muted dot and no link (blueprint 6.2).
#[must_use]
pub fn weakness_is_reported_only(weakness: &Weakness) -> bool {
    match weakness.kind {
        WeaknessKind::SmallTiltWindow => {
            value_of(weakness, WeaknessValue::TiltDegrees).is_some_and(|tilt| tilt >= 20.0)
        }
        WeaknessKind::YieldOrDepth => value_of(weakness, WeaknessValue::YieldPct).is_none(),
        _ => false,
    }
}

/// The name, unit and decimals a measured value is printed with.
const fn describe_value(value: WeaknessValue) -> (&'static str, &'static str, usize) {
    match value {
        WeaknessValue::CenterObserverPct => ("Viewer's reflection, center", PERCENT, 0),
        WeaknessValue::FaceObserverPct => ("Viewer's reflection, face", PERCENT, 0),
        WeaknessValue::CenterZoneEvenness => ("Light mix, center", "", 0),
        WeaknessValue::LargestZonePct => ("Largest single zone, center", PERCENT, 0),
        WeaknessValue::CenterDarkPct => ("Dark, center", PERCENT, 0),
        WeaknessValue::CenterStaticPct => ("Static area, center", PERCENT, 0),
        WeaknessValue::FaceStaticPct => ("Static area, face", PERCENT, 0),
        WeaknessValue::CenterGrainPct => ("Pattern size, center", PERCENT, 1),
        WeaknessValue::MidGrainPct => ("Pattern size, mid", PERCENT, 1),
        WeaknessValue::CenterVirtualFacets => ("Reflections, center", "", 0),
        WeaknessValue::TiltDegrees => ("Tilt", "\u{b0}", 0),
        WeaknessValue::SmallTiltWindowingPct => ("Window at that tilt", PERCENT, 0),
        WeaknessValue::DarkPocketPct => ("Largest dark patch", PERCENT, 1),
        WeaknessValue::FaceContrast => ("Contrast, face", "", 0),
        WeaknessValue::RegionContrast => ("Contrast, region", "", 0),
        WeaknessValue::FireIndex => ("Fire", "", 2),
        WeaknessValue::FireFloor => ("Fire floor", "", 2),
        WeaknessValue::FaceEdgePct => ("Sparkle, face", PERCENT, 0),
        WeaknessValue::FaceFlipPct => ("Flashes when rocked, face", PERCENT, 0),
        WeaknessValue::YieldPct => ("Yield", PERCENT, 0),
        WeaknessValue::DepthPct => ("Depth", PERCENT, 0),
        WeaknessValue::SmallestFacetFraction => ("Smallest facet", "", 5),
        WeaknessValue::FacetCount => ("Facets", "", 0),
        WeaknessValue::CenterLightness => ("Lightness, center", "", 0),
        WeaknessValue::RimLightness => ("Lightness, rim", "", 0),
        WeaknessValue::Measured => ("Measured", "", 1),
        WeaknessValue::Limit => ("Limit", "", 1),
    }
}

/// The measured values of a weakness, one per line, for the tooltip of the Advanced interface.
#[must_use]
pub fn weakness_tooltip(weakness: &Weakness) -> String {
    let lines: Vec<String> = weakness
        .values
        .iter()
        .map(|&(value, number)| {
            let (label, suffix, decimals) = describe_value(value);
            let shown = if value == WeaknessValue::CenterZoneEvenness {
                number * 100.0
            } else {
                number
            };
            format!("{label}: {shown:.decimals$}{suffix}")
        })
        .collect();
    lines.join("\n")
}

// ---------------------------------------------------------------------------------------------
// Paths
// ---------------------------------------------------------------------------------------------

/// The value stored under `key` in the `extra` of a move's parameters.
fn extra_value(params: &MoveParams, key: &str) -> Option<f64> {
    params
        .extra
        .iter()
        .find(|(name, _)| *name == key)
        .map(|(_, value)| *value)
}

/// How many facets M1, M4 and M7 add, as a count in text and whether it is exactly one.
///
/// M1 puts the number of facets in `count_change`; M4 and M7 put it in `extra` under "facets"
/// (their `count_change` counts the one tier). The index set's length is the fallback.
fn facets_count(params: &MoveParams) -> (String, bool) {
    let named = match params.family {
        MoveFamily::Culet => params
            .count_change
            .filter(|count| *count > 0)
            .map(f64::from),
        _ => extra_value(params, "facets"),
    };
    named.map_or_else(
        || {
            let count = params.index_set.len();
            (count.to_string(), count == 1)
        },
        |count| (whole_f64(count.abs()), (count.abs() - 1.0).abs() < 0.5),
    )
}

/// " at 38.5°" when the move names an angle; the sign of a pavilion angle is not printed.
fn at_angle(params: &MoveParams) -> String {
    params
        .angle_deg
        .map_or_else(String::new, |angle| format!(" at {:.1}\u{b0}", angle.abs()))
}

/// "Adds 10 culet facets at 38.5°".
fn adds_text(params: &MoveParams, kind: &str) -> String {
    let (count, single) = facets_count(params);
    format!(
        "Adds {count} {kind} {}{}",
        if single { "facet" } else { "facets" },
        at_angle(params)
    )
}

/// A value that is not a float32 yet, rounded to a whole number as text.
fn whole_f64(value: f64) -> String {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the values are percentages of a change, far inside the float32 range"
    )]
    let narrow = value as f32;
    whole(narrow)
}

/// The percent a factor on tan(angle) raises or lowers, as a whole number.
fn factor_percent(factor: f64) -> String {
    whole_f64(((factor - 1.0) * 100.0).abs())
}

/// The code of the first tier a move names, or a plain word when it names none.
fn first_code(params: &MoveParams) -> String {
    params
        .tier_codes
        .first()
        .cloned()
        .unwrap_or_else(|| "the tier".to_owned())
}

/// M2: a tier is split into two narrower ones.
///
/// On a mirror axis no tier is added and the old tier holds the new facets (`count_change` 0, the
/// facets in `extra` under "`facets_added`"); otherwise a new tier is added (`count_change` 1) and
/// the first code is its own.
fn split_text(params: &MoveParams) -> String {
    let code = first_code(params);
    match extra_value(params, "facets_added") {
        Some(added) if added.abs() >= 0.5 => format!(
            "Splits tier {code} into narrower facets, {} more facets{}",
            whole_f64(added.abs()),
            at_angle(params)
        ),
        _ => format!("Splits tier {code} into two tiers{}", at_angle(params)),
    }
}

/// What a move does, as the first part of the sentence of a path (blueprint 5.5).
///
/// "Adds 10 culet facets at 38.5°", "Makes the table 15 % smaller", "Raises the crown by 8 %",
/// "Removes tier P3", "Merges C2 and C3". Reads only the fields of [`MoveParams`] that the family
/// documents; a family whose fields are missing gets a plain sentence that names the family.
#[must_use]
pub fn move_description(params: &MoveParams) -> String {
    match params.family {
        MoveFamily::Culet => adds_text(params, "culet"),
        MoveFamily::Star => adds_text(params, "star"),
        MoveFamily::BreakFacets => adds_text(params, "break"),
        MoveFamily::Split => split_text(params),
        MoveFamily::Table => match params.amount {
            Some(change) if change < 0.0 => {
                format!(
                    "Makes the table {}{PERCENT} smaller",
                    whole_f64(change.abs())
                )
            }
            Some(change) => {
                format!(
                    "Makes the table {}{PERCENT} larger",
                    whole_f64(change.abs())
                )
            }
            None => "Changes the table size".to_owned(),
        },
        MoveFamily::Crown => match params.amount {
            Some(factor) if factor > 1.0 => {
                format!("Raises the crown by {}{PERCENT}", factor_percent(factor))
            }
            Some(factor) => format!("Lowers the crown by {}{PERCENT}", factor_percent(factor)),
            None => "Changes the crown angles".to_owned(),
        },
        MoveFamily::Pavilion => match params.amount {
            Some(factor) if factor > 1.0 => {
                format!(
                    "Deepens the pavilion by {}{PERCENT}",
                    factor_percent(factor)
                )
            }
            Some(factor) => format!(
                "Makes the pavilion {}{PERCENT} shallower",
                factor_percent(factor)
            ),
            None => "Changes the pavilion angles".to_owned(),
        },
        _ => other_description(params),
    }
}

/// M8: girdle facets added or a tier removed (`count_change` counts tiers, `extra` "facets" facets).
fn girdle_text(params: &MoveParams) -> String {
    let facets = extra_value(params, "facets").map(f64::abs);
    match (params.count_change, facets) {
        (Some(change), Some(count)) if change > 0 => {
            format!("Adds {} girdle facets", whole_f64(count))
        }
        (Some(change), Some(count)) if change < 0 => {
            format!("Removes {} girdle facets", whole_f64(count))
        }
        (Some(change), None) if change > 0 => "Adds a girdle tier".to_owned(),
        (Some(change), None) if change < 0 => {
            format!("Removes girdle tier {}", first_code(params))
        }
        _ => "Changes the girdle facets".to_owned(),
    }
}

/// M11: the two shifts are in `extra`, crown first.
fn pair_text(params: &MoveParams) -> String {
    let shifts =
        extra_value(params, "crown_shift_deg").zip(extra_value(params, "pavilion_shift_deg"));
    match (params.tier_codes.as_slice(), shifts) {
        ([crown, pavilion, ..], Some((crown_shift, pavilion_shift))) => format!(
            "Shifts {crown} by {}\u{b0} and {pavilion} by {}\u{b0}",
            signed(crown_shift, 1),
            signed(pavilion_shift, 1)
        ),
        _ => "Shifts the angles of two tiers".to_owned(),
    }
}

/// The description of the families M8 to M12.
fn other_description(params: &MoveParams) -> String {
    match params.family {
        MoveFamily::Girdle => girdle_text(params),
        MoveFamily::Merge => match params.tier_codes.as_slice() {
            [first, second, ..] => format!("Merges {first} and {second}"),
            _ => "Merges two tiers".to_owned(),
        },
        MoveFamily::Remove => format!("Removes tier {}", first_code(params)),
        MoveFamily::Pair => pair_text(params),
        MoveFamily::Turn => params.teeth.map_or_else(
            || format!("Turns the indices of tier {}", first_code(params)),
            |teeth| {
                format!(
                    "Turns tier {} by {} {}",
                    first_code(params),
                    signed(f64::from(teeth), 0),
                    if teeth.unsigned_abs() == 1 {
                        "tooth"
                    } else {
                        "teeth"
                    }
                )
            },
        ),
        other => format!(
            "Changes the design with {}",
            lower_first(family_title(other))
        ),
    }
}

/// The verb of a change in a figure: "shrinks", "grows", "rises" or "drops".
fn change_verb(spec: &FigureSpec) -> &'static str {
    let rose = spec.change() > 0.0;
    match (spec.direction, rose) {
        (Direction::LowerBetter, false) => "shrinks",
        (Direction::LowerBetter, true) => "grows",
        (Direction::HigherBetter | Direction::Neutral, true) => "rises",
        (Direction::HigherBetter | Direction::Neutral, false) => "drops",
    }
}

/// The main effect of a path on the weakness it addresses, in the detector's "after" form.
///
/// "the viewer's reflection in the center shrinks from 27 % to 6 %", "the center now flashes when
/// the stone is rocked", "the window at 10° closes". Used with the figures worse as well: then the
/// verbs turn ("grows", "drops") and the sentence says what got worse.
#[must_use]
pub fn effect_sentence(
    kind: WeaknessKind,
    region: Region,
    base: &PathFigures,
    path: &PathFigures,
) -> String {
    let Some(spec) = target_figure(kind, region, base, path) else {
        return format!("{} changes", weakness_name(kind, region));
    };
    let better = spec.is_better();
    match kind {
        WeaknessKind::Static if better && region == Region::Face => {
            "the stone now flashes when it is rocked".to_owned()
        }
        WeaknessKind::Static if better => {
            "the center now flashes when the stone is rocked".to_owned()
        }
        WeaknessKind::WeakSparkle if better => {
            "more facets now switch on and off when the stone moves".to_owned()
        }
        WeaknessKind::SmallTiltWindow if better && spec.path < CLOSED_BELOW_PERCENT => {
            format!("{} closes", spec.noun)
        }
        WeaknessKind::DarkPocket if better && spec.path < CLOSED_BELOW_PERCENT => {
            "the dark patch disappears".to_owned()
        }
        _ => format!(
            "{} {} from {} to {}",
            spec.noun,
            if spec.is_same() {
                "changes"
            } else {
                change_verb(&spec)
            },
            spec.value_text(spec.base),
            spec.value_text(spec.path)
        ),
    }
}

/// The cost of a path with the largest cost above its free band, when there is one.
#[must_use]
pub fn largest_cost(costs: &[Cost]) -> Option<&Cost> {
    costs
        .iter()
        .filter(|cost| cost.cost > 0.0)
        .max_by(|left, right| left.cost.total_cmp(&right.cost))
}

/// A size in points as words: "1 point", "0.8 points", "2 points".
fn points_text(magnitude: f32) -> String {
    let rounded = (magnitude * 10.0).round() / 10.0;
    if (rounded - 1.0).abs() < 0.05 {
        "1 point".to_owned()
    } else if (rounded - rounded.round()).abs() < 0.05 {
        format!("{rounded:.0} points")
    } else {
        format!("{rounded:.1} points")
    }
}

/// What a worse figure of a guarded figure reads as, in a path's sentence.
///
/// "brilliance −1 point", "yield −3 %", "12 more facets to cut", and for another weakness that got
/// worse its own sentence ("the center is static over 41 % instead of 11 %").
#[must_use]
pub fn cost_phrase(cost: &Cost, base: &PathFigures, path: &PathFigures) -> String {
    let size = cost.worsening.abs();
    match cost.figure {
        GuardedFigure::TableUpBrilliance => format!("brilliance \u{2212}{}", points_text(size)),
        GuardedFigure::TableUpWindowing => format!("windowing +{}", points_text(size)),
        GuardedFigure::RatedTiltBrilliance => {
            format!("tilted brilliance \u{2212}{}", points_text(size))
        }
        GuardedFigure::RatedTiltWindowing => format!("tilted windowing +{}", points_text(size)),
        GuardedFigure::Yield => format!("yield \u{2212}{}{PERCENT}", whole(size)),
        GuardedFigure::FacetCount => {
            let count = whole(size);
            if count == "1" {
                "1 more facet to cut".to_owned()
            } else {
                format!("{count} more facets to cut")
            }
        }
        GuardedFigure::OtherWeakness(kind) => worse_sentence(kind, base, path),
    }
}

/// What got worse in another weakness, as the cost of a path.
fn worse_sentence(kind: WeaknessKind, base: &PathFigures, path: &PathFigures) -> String {
    let region = default_region(kind);
    if kind == WeaknessKind::Static
        && let Some(spec) = target_figure(kind, region, base, path)
    {
        return format!(
            "the center is static over {} instead of {}",
            spec.value_text(spec.path),
            spec.value_text(spec.base)
        );
    }
    effect_sentence(kind, region, base, path)
}

/// The one sentence of a path (blueprint 5.5): what changes, the main effect, the largest cost.
///
/// `<What changes>: <main effect>; <largest cost or "nothing else changes much">.` For example
/// "Adds 10 culet facets at 38.5°: the center now flashes when the stone is rocked; brilliance
/// −1 point."
///
/// A path of several steps names its steps instead: "3 steps: culet facets, smaller table,
/// deeper pavilion: <effect>; <cost>."
#[must_use]
pub fn path_sentence(path: &Path, region: Region) -> String {
    let effect = effect_sentence(path.addresses, region, &path.base_figures, &path.figures);
    let cost = largest_cost(&path.costs).map_or_else(
        || NOTHING_ELSE_TEXT.to_owned(),
        |cost| cost_phrase(cost, &path.base_figures, &path.figures),
    );
    let what = if path.steps.len() > 1 {
        let phrases: Vec<String> = path
            .steps
            .iter()
            .map(|step| move_phrase(&step.params))
            .collect();
        format!("{} steps: {}", path.steps.len(), phrases.join(", "))
    } else {
        move_description(&path.params)
    };
    format!("{what}: {effect}; {cost}.")
}

// ---------------------------------------------------------------------------------------------
// Results
// ---------------------------------------------------------------------------------------------

/// The sentence of a short or empty result (blueprint 4.4), or `None` for three paths or more.
///
/// "Two paths found. The other 9 of the 11 move types tried made the design worse or could not be
/// cut to meet points." The move types tried are the families that applied and emitted a seed
/// ([`TriedSummary::families_tried`]), never the constant 12; the others are those among them
/// that have no path in the result.
#[must_use]
pub fn result_notice(result: &ExploreResult) -> Option<String> {
    let shown = result.paths.len();
    if shown >= SHORT_RESULT_LIMIT {
        return None;
    }
    if shown == 0 {
        return Some(NO_PATH_TEXT.to_owned());
    }
    let tried = result.tried.families_tried();
    let with_path: BTreeSet<MoveFamily> = result.paths.iter().map(|path| path.family).collect();
    let others = tried.saturating_sub(with_path.len());
    let head = if shown == 1 {
        "One path found."
    } else {
        "Two paths found."
    };
    Some(format!(
        "{head} The other {others} of the {tried} move types tried made the design worse or could not be cut to meet points."
    ))
}

/// "31 could not be cut to meet points, 9 too sensitive to cutting error, 4 same as an earlier
/// design, 166 worse than your design, 8 shown", leaving out a part that is zero (the shown part is
/// always there).
fn counts_text(cut: usize, sensitive: usize, same: usize, worse: usize, shown: usize) -> String {
    let mut parts = Vec::new();
    if cut > 0 {
        parts.push(format!("{cut} could not be cut to meet points"));
    }
    if sensitive > 0 {
        parts.push(format!("{sensitive} too sensitive to cutting error"));
    }
    if same > 0 {
        parts.push(format!("{same} same as an earlier design"));
    }
    if worse > 0 {
        parts.push(format!("{worse} worse than your design"));
    }
    parts.push(format!("{shown} shown"));
    parts.join(", ")
}

/// "design" or "designs"; "move type" or "move types".
fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// The what-was-tried line, which always adds up (blueprint 4.4).
///
/// "11 move types, 214 designs tried: 31 could not be cut to meet points, 9 too sensitive to cutting
/// error, 166 worse than your design, 8 shown." The designs worse than the base are what is left
/// of the designs tried after the others are counted, so the parts sum to the whole. A run of
/// several steps adds "N same as an earlier design" for stones it met twice.
#[must_use]
pub fn tried_line(result: &ExploreResult) -> String {
    let designs = result.tried.designs_tried();
    if designs == 0 {
        return "No designs were tried.".to_owned();
    }
    let families = &result.tried.families;
    let cut: usize = families.iter().map(FamilyTried::gate_failure_count).sum();
    let sensitive: usize = families.iter().map(|tried| tried.too_sensitive).sum();
    let same: usize = families.iter().map(|tried| tried.same_as_earlier).sum();
    let shown = result.paths.len();
    let worse = designs.saturating_sub(cut + sensitive + same + shown);
    format!(
        "{}, {} tried: {}.",
        plural(result.tried.families_tried(), "move type", "move types"),
        plural(designs, "design", "designs"),
        counts_text(cut, sensitive, same, worse, shown)
    )
}

/// One family of the Advanced fold of the what-was-tried item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriedRowView {
    /// The family's title: "Girdle facets". The row reads "family: text".
    pub family: String,
    /// Whether the family was tried.
    pub tried: bool,
    /// What happened: "20 designs tried: ..." or "not tried, Keep the Outline is on".
    pub text: String,
}

/// Why a family was not tried, in the words of the option behind it.
const fn not_tried_reason(family: MoveFamily, why: NotTried) -> &'static str {
    match why {
        NotTried::OptionOff => match family {
            MoveFamily::Girdle => "Keep the Outline is on",
            MoveFamily::Culet | MoveFamily::Split | MoveFamily::Star | MoveFamily::BreakFacets => {
                "Add Facets is off"
            }
            MoveFamily::Merge | MoveFamily::Remove => "Remove or Merge Tiers is off",
            MoveFamily::Table => "Change the Table and Crown is off",
            MoveFamily::Crown | MoveFamily::Pavilion | MoveFamily::Pair | MoveFamily::Turn => {
                "an option is off"
            }
        },
        NotTried::NotRequested => "this run was limited to other moves",
        NotTried::NotApplicable => "this design has no place for it",
        NotTried::OverBudget => "the run size allows fewer move types",
    }
}

/// The rows of the Advanced fold: the count per move type, and the move types that were not tried
/// with their reason (blueprint 4.4 and 6.3).
#[must_use]
pub fn tried_rows(tried: &TriedSummary) -> Vec<TriedRowView> {
    tried
        .families
        .iter()
        .map(|family| {
            let title = family_title(family.family).to_owned();
            if let Some(why) = family.not_tried {
                return TriedRowView {
                    family: title,
                    tried: false,
                    text: format!("not tried, {}", not_tried_reason(family.family, why)),
                };
            }
            let cut = family.gate_failure_count();
            let same = family.same_as_earlier;
            let worse = family
                .seeds
                .saturating_sub(cut + family.too_sensitive + same + family.shown);
            TriedRowView {
                family: title,
                tried: true,
                text: if family.seeds == 0 {
                    "tried, no designs".to_owned()
                } else {
                    format!(
                        "{} tried: {}",
                        plural(family.seeds, "design", "designs"),
                        counts_text(cut, family.too_sensitive, same, worse, family.shown)
                    )
                },
            }
        })
        .collect()
}

/// The families that meet points held back (blueprint 6.3, `[F-M18]`).
///
/// A move type is held back when none of its seeds passed the gate and at least one failed at step
/// 3 (a floating tier) and at no other step.
#[must_use]
pub fn held_back_families(tried: &TriedSummary) -> Vec<MoveFamily> {
    tried
        .families
        .iter()
        .filter(|family| {
            family.not_tried.is_none()
                && family.seeds > 0
                && family.gate_failure_count() == family.seeds
                && family
                    .gate_failures
                    .iter()
                    .all(|(kind, count)| *count == 0 || *kind == GateFailureKind::MoreFloatingTiers)
        })
        .map(|family| family.family)
        .collect()
}

/// The sentence before the link: "Culet facets and break facets found no meet point."
#[must_use]
pub fn held_back_sentence(families: &[MoveFamily]) -> Option<String> {
    let titles: Vec<String> = families
        .iter()
        .enumerate()
        .map(|(position, family)| {
            let title = family_title(*family);
            if position == 0 {
                title.to_owned()
            } else {
                lower_first(title)
            }
        })
        .collect();
    let (last, rest) = titles.split_last()?;
    let names = if rest.is_empty() {
        last.clone()
    } else {
        format!("{} and {last}", rest.join(", "))
    };
    Some(format!("{names} found no meet point."))
}

/// The summary line of the gallery's header: "8 paths · Standard run · figures under the grading tray".
#[must_use]
pub fn gallery_summary(path_count: usize, size_label: &str, stopped_early: bool) -> String {
    let mut line = format!(
        "{} \u{b7} {size_label} run \u{b7} figures under the grading tray",
        plural(path_count, "path", "paths")
    );
    if stopped_early {
        line.push_str(" \u{b7} ");
        line.push_str(STOPPED_EARLY_TEXT);
    }
    line
}

/// The left text of the footer's second line: where the final scoring ran, or nothing.
#[must_use]
pub const fn scored_on_text(scored_on: &ScoredOn) -> &'static str {
    match scored_on {
        ScoredOn::ThisComputer => "",
        ScoredOn::Worker(_) => SCORED_ON_SERVER_TEXT,
    }
}

/// The counter of the detail page's head: "2 of 8".
#[must_use]
pub fn counter_text(position: usize, total: usize) -> String {
    format!("{position} of {total}")
}

// ---------------------------------------------------------------------------------------------
// Progress
// ---------------------------------------------------------------------------------------------

/// The stage text of the run line (blueprint 4.6).
///
/// "Looking at your design", "Trying moves: 86 of 240", "Refining 7 of 24: Culet facets", "Scoring
/// 5 of 24" (or "Scoring on Render Server: 5 of 24"), "Choosing paths". The totals are the run's
/// own. `scoring_on_server` is whether the final scoring runs on the render server. A run of more
/// than one step puts "Step 2 of 3: " before every stage but "Choosing paths".
#[must_use]
pub fn stage_text(progress: &ExploreProgress, scoring_on_server: bool) -> String {
    let text = stage_words(progress, scoring_on_server);
    if progress.steps > 1 && progress.stage != ExploreStage::Choosing {
        format!("Step {} of {}: {text}", progress.step, progress.steps)
    } else {
        text
    }
}

/// The stage text without the step prefix.
fn stage_words(progress: &ExploreProgress, scoring_on_server: bool) -> String {
    let (done, total) = (progress.done, progress.total);
    match progress.stage {
        ExploreStage::Sensing => "Looking at your design".to_owned(),
        ExploreStage::Trying => format!("Trying moves: {done} of {total}"),
        ExploreStage::Refining => progress.family.map_or_else(
            || format!("Refining {done} of {total}"),
            |family| format!("Refining {done} of {total}: {}", family_title(family)),
        ),
        ExploreStage::Scoring if scoring_on_server => {
            format!("Scoring on Render Server: {done} of {total}")
        }
        ExploreStage::Scoring => format!("Scoring {done} of {total}"),
        ExploreStage::Choosing => "Choosing paths".to_owned(),
    }
}

// ---------------------------------------------------------------------------------------------
// Refusals
// ---------------------------------------------------------------------------------------------

/// " (P4, P5)" for the tiers a failure names, "" when it names none.
///
/// `design` is the design the positions refer to: the candidate. A position past its last tier is
/// a new tier and reads "new tier".
fn tiers_text(design: &Design, tiers: &[usize]) -> String {
    if tiers.is_empty() {
        return String::new();
    }
    let codes = design.tier_codes();
    let names: Vec<String> = tiers
        .iter()
        .map(|&tier| {
            codes
                .flat
                .get(tier)
                .map_or_else(|| "new tier".to_owned(), |info| info.code.clone())
        })
        .collect();
    format!(" ({})", names.join(", "))
}

/// The sentence for one failure of the gate (blueprint 3.2, 3.3), with the tier codes it names.
///
/// `design` is the design the failure's tier positions refer to.
#[must_use]
pub fn gate_failure_sentence(failure: &GateFailure, design: &Design) -> String {
    let reason = match failure.kind {
        GateFailureKind::Solve => "The design does not solve with these facets",
        GateFailureKind::NotClosed => "The stone does not close with these facets",
        GateFailureKind::MoreFloatingTiers => "No meet point for these facets on the stone as cut",
        GateFailureKind::GirdleNotLevel => "The girdle would not stay level",
        GateFailureKind::GirdleBandThinner => "The girdle would get too thin",
        GateFailureKind::GirdleThinnestPoint => {
            "The girdle would be too thin at its thinnest point"
        }
        GateFailureKind::GirdleWallLost => "The girdle would lose a wall",
        GateFailureKind::OutlineChanged => "The outline of the girdle would change",
        GateFailureKind::UndersizedFacet => "A facet would be too small to polish",
        GateFailureKind::VanishedFacet => "A facet would vanish",
        GateFailureKind::OffGear => "An index would be off the gear",
        GateFailureKind::IncompleteOrbit => {
            "The index set would not repeat evenly around the stone"
        }
        GateFailureKind::UnsafeAngle => "This angle is not safe for the stone",
        GateFailureKind::BelowCriticalAngle => {
            "A pavilion facet must be at least 2\u{b0} above the critical angle"
        }
        GateFailureKind::OutOfOrder => "A tier would meet a tier that is cut later",
        GateFailureKind::Relations => "The tier relations would not hold",
        GateFailureKind::DuplicateName => "Two tiers would have the same name",
    };
    format!("{reason}{}", tiers_text(design, &failure.tiers))
}

/// The sentence for a refused manual command (blueprint 3.2), for the popover and the toast.
///
/// `design` is the design the refusal's tier positions refer to (the candidate when the caller has
/// it, else the open design; a position past its last tier reads "new tier").
#[must_use]
pub fn refusal_sentence(refusal: &BuildRefusal, design: &Design) -> String {
    match refusal {
        BuildRefusal::Gate(failure) => gate_failure_sentence(failure, design),
        BuildRefusal::NotApplicable => "This move does not apply to this design".to_owned(),
        BuildRefusal::NoIndexSet => "The gear offers no index set for these facets".to_owned(),
        BuildRefusal::NoCorner => "No corner on the stone as cut".to_owned(),
        BuildRefusal::AngleNotAllowed => "This angle is not allowed for this tier".to_owned(),
        BuildRefusal::NoMergePartner => {
            "No neighbouring tier of this block is within 2.5\u{b0} on interleaving indices."
                .to_owned()
        }
        BuildRefusal::EditRefused => "The design cannot take this change".to_owned(),
    }
}
