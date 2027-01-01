//! The weakness sentences, their names and the tooltip of the measured values.

use super::{PERCENT, whole};
use pleochroma_cut_core::explore::{Region, Weakness, WeaknessKind, WeaknessValue};

/// How close, in points, a share must be to a common fraction to be worded as that fraction.
const SHARE_TOLERANCE_POINTS: f32 = 3.0;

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

/// The weakness of `kind` that fired on the result's base, when one did.
///
/// A path addresses a weakness; only a weakness listed in `weaknesses` fired on the base. A path
/// whose target did not fire has no region of its own and no "Addresses" line.
#[must_use]
pub fn fired(weaknesses: &[Weakness], kind: WeaknessKind) -> Option<&Weakness> {
    weaknesses.iter().find(|weakness| weakness.kind == kind)
}

/// The weakness named in the "Addresses" line of a card: "viewer's reflection in the center".
#[must_use]
pub const fn weakness_name(kind: WeaknessKind, region: Region) -> &'static str {
    match kind {
        WeaknessKind::ViewerReflection if matches!(region, Region::Face) => {
            "viewer's reflection over the stone"
        }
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

/// The plain sentence of a weakness, with its numbers put in.
#[must_use]
pub fn weakness_sentence(weakness: &Weakness) -> String {
    match weakness.kind {
        WeaknessKind::ViewerReflection if weakness.region == Region::Face => format!(
            "{} of the stone mirrors the viewer, so it goes dark when you look straight down.",
            value_of(weakness, WeaknessValue::FaceObserverPct)
                .map_or_else(|| "Part".to_owned(), share_phrase)
        ),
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
/// a preform (its depth). Such a row has a muted dot and no link.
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

/// The name, unit and decimals a measured value is printed with, or `None` for the values
/// [`tooltip_line`] words itself: the smallest facet, and `Measured` and `Limit` under
/// cuttability.
const fn describe_value(value: WeaknessValue) -> Option<(&'static str, &'static str, usize)> {
    Some(match value {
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
        WeaknessValue::FireIndex => ("Fire", PERCENT, 1),
        WeaknessValue::FireFloor => ("Fire floor", PERCENT, 1),
        WeaknessValue::FaceEdgePct => ("Sparkle, face", PERCENT, 0),
        WeaknessValue::FaceFlipPct => ("Flashes when rocked, face", PERCENT, 0),
        WeaknessValue::YieldPct => ("Yield", PERCENT, 0),
        WeaknessValue::DepthPct => ("Depth", PERCENT, 0),
        WeaknessValue::FacetCount => ("Facets", "", 0),
        WeaknessValue::CenterLightness => ("Lightness, center", "", 0),
        WeaknessValue::RimLightness => ("Lightness, rim", "", 0),
        WeaknessValue::SmallestFacetFraction | WeaknessValue::Measured | WeaknessValue::Limit => {
            return None;
        }
    })
}

/// The tooltip line of one measured value of `weakness`, or `None` when the value is not shown
/// on a line of its own.
///
/// Cuttability (S11) reads in plain units: its issue count is a whole number ("Cutting issues:
/// 2"), its smallest facet is a share of the comfortable size its limit sets ("Smallest facet:
/// 80 % of the comfortable size"), and that limit prints no line of its own. Without a limit the
/// smallest facet keeps its fraction. Under any other detector `Measured` and `Limit` print with
/// one decimal; every other value keeps its name, unit and decimals from [`describe_value`].
fn tooltip_line(weakness: &Weakness, value: WeaknessValue, number: f32) -> Option<String> {
    match value {
        WeaknessValue::Measured if weakness.kind == WeaknessKind::Cuttability => {
            Some(format!("Cutting issues: {}", whole(number)))
        }
        WeaknessValue::Limit if weakness.kind == WeaknessKind::Cuttability => None,
        WeaknessValue::SmallestFacetFraction => {
            Some(value_of(weakness, WeaknessValue::Limit).map_or_else(
                || format!("Smallest facet: {number:.5}"),
                |limit| {
                    format!(
                        "Smallest facet: {}{PERCENT} of the comfortable size",
                        whole(100.0 * number / limit)
                    )
                },
            ))
        }
        WeaknessValue::Measured => Some(format!("Measured: {number:.1}")),
        WeaknessValue::Limit => Some(format!("Limit: {number:.1}")),
        other => {
            let (label, suffix, decimals) = describe_value(other)?;
            let shown = if other == WeaknessValue::CenterZoneEvenness {
                number * 100.0
            } else {
                number
            };
            Some(format!("{label}: {shown:.decimals$}{suffix}"))
        }
    }
}

/// The measured values of a weakness, one per line, for the tooltip of the Advanced interface.
///
/// Each value keeps its own name, unit and precision ([`tooltip_line`]): S11's issue count is a
/// whole number ("Cutting issues: 2") and its smallest facet is shown against its limit
/// ("Smallest facet: 80 % of the comfortable size"); the limit prints no line of its own.
#[must_use]
pub fn weakness_tooltip(weakness: &Weakness) -> String {
    let lines: Vec<String> = weakness
        .values
        .iter()
        .filter_map(|&(value, number)| tooltip_line(weakness, value, number))
        .collect();
    lines.join("\n")
}
