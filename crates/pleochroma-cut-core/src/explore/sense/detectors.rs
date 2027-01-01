//! The twelve detectors S1 to S12 and their helpers: each reads figures and answers with a fired
//! weakness or nothing.

use super::thresholds::{
    FIRED_SEVERITY_FLOOR, S1_CENTER_OBSERVER_MIN_PCT, S1_FACE_OBSERVER_MIN_PCT, S1_FACE_RATIO_MIN,
    S1_SEVERITY_SCALE_PCT, S2_DARK_MAX_PCT, S2_EVENNESS_MAX, S2_EVENNESS_SCALE,
    S2_ONE_ZONE_MIN_PCT, S2_ONE_ZONE_SCALE_PCT, S3_CENTER_MIN_PCT, S3_FACE_MIN_PCT,
    S3_SEVERITY_SCALE_PCT, S4_GRAIN_RATIO_MIN, S4_MIN_VIRTUAL_FACETS, S4_RATIO_SCALE,
    S5_SEVERITY_SCALE_PCT, S5_TABLE_UP_LIMIT_PCT, S5_TILT_LIMIT_PCT, S6_MIN_POCKET_PCT,
    S6_SEVERITY_SCALE_PCT, S7_CONTRAST_FLOOR, S8_FIRE_FRACTION, S9_EDGE_BAND_MAX_PCT,
    S9_FLIP_BAND_MAX_PCT, S10_DEPTH_MAX_PCT, S10_DEPTH_MIN_PCT, S10_DEPTH_SCALE_PCT,
    S10_YIELD_FLOOR_PCT, S11_FACET_COUNT_MAX, S11_SEVERITY_PER_ISSUE, S11_SMALL_FACET_FACTOR,
    S12_LIGHTNESS_STEP, S12_SEVERITY_SCALE, SMALL_TILT_DEG,
};
use crate::{
    design::CutMeet,
    explore::types::{Region, SenseInputs, Weakness, WeaknessKind, WeaknessValue as Value},
    manufacturability::{DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2, ManufacturabilityWarning},
};
use pleochroma::color::metrics::{PatternFigures, RegionFigures};

/// How many of the small-tilt readings S5 judges: 5, 10 and 15 degrees.
const S5_JUDGED_READINGS: usize = 3;

// ---------------------------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------------------------

/// How far `value` is above `limit`, in units of `scale`, not below 0.
const fn above(value: f32, limit: f32, scale: f32) -> f32 {
    ((value - limit) / scale).max(0.0)
}

/// How far `value` is below `limit`, in units of `scale`, not below 0.
const fn below(value: f32, limit: f32, scale: f32) -> f32 {
    ((limit - value) / scale).max(0.0)
}

/// The severity of a fired detector from its excess: clamped, and never below the floor.
const fn fired(excess: f32) -> f32 {
    excess.clamp(0.0, 1.0).max(FIRED_SEVERITY_FLOOR)
}

/// A fired weakness of `excess`. Its severity still holds the whole excess;
/// [`super::detect`] and [`super::weakness_severity`] limit it to 1.
const fn weakness(
    kind: WeaknessKind,
    region: Region,
    excess: f32,
    values: Vec<(Value, f32)>,
) -> Weakness {
    Weakness {
        kind,
        region,
        severity: excess.max(FIRED_SEVERITY_FLOOR),
        values,
    }
}

/// Whether a region holds any cell: its three shares at table-up add up to about 100.
const fn has_cells(region: &RegionFigures) -> bool {
    region.lit_pct + region.observer_pct + region.dark_pct > 0.0
}

/// `value` narrowed to the `f32` the figures hold.
fn narrow(value: f64) -> f32 {
    pleochroma::cast::f64_to_f32(value)
}

// ---------------------------------------------------------------------------------------------
// S1 to S4, S9: the pattern detectors
// ---------------------------------------------------------------------------------------------

/// S1: the viewer's reflection fills the center, or most of the face.
///
/// The more severe of the two conditions sets the severity; the region is the center when the
/// center's condition holds, else the face.
pub(super) fn viewer_reflection(pattern: &PatternFigures) -> Option<Weakness> {
    let center = center_reflection(pattern);
    let face = face_reflection(pattern);
    match (center, face) {
        (Some(mut center), Some(face)) => {
            center.severity = center.severity.max(face.severity);
            Some(center)
        }
        (center, face) => center.or(face),
    }
}

/// The face condition of S1: at least [`S1_FACE_OBSERVER_MIN_PCT`] of the face.
fn face_reflection(pattern: &PatternFigures) -> Option<Weakness> {
    let face = pattern.face.observer_pct;
    if !has_cells(&pattern.face) || face < S1_FACE_OBSERVER_MIN_PCT {
        return None;
    }
    Some(weakness(
        WeaknessKind::ViewerReflection,
        Region::Face,
        above(face, S1_FACE_OBSERVER_MIN_PCT, S1_SEVERITY_SCALE_PCT),
        vec![
            (Value::CenterObserverPct, pattern.center.observer_pct),
            (Value::FaceObserverPct, face),
        ],
    ))
}

/// The center condition of S1.
///
/// The center share and the face share count together: the severity falls
/// when the face's share rises, so moving the reflection to the rim is no gain.
pub(super) fn center_reflection(pattern: &PatternFigures) -> Option<Weakness> {
    let center = pattern.center.observer_pct;
    let face = pattern.face.observer_pct;
    let ratio_limit = S1_FACE_RATIO_MIN * face;
    if !has_cells(&pattern.center) || center < S1_CENTER_OBSERVER_MIN_PCT || center < ratio_limit {
        return None;
    }
    let past_floor = above(center, S1_CENTER_OBSERVER_MIN_PCT, S1_SEVERITY_SCALE_PCT);
    let past_ratio = above(center, ratio_limit, S1_SEVERITY_SCALE_PCT);
    Some(weakness(
        WeaknessKind::ViewerReflection,
        Region::Center,
        past_floor.min(past_ratio),
        vec![
            (Value::CenterObserverPct, center),
            (Value::FaceObserverPct, face),
        ],
    ))
}

/// S2: the center returns light from one direction only.
pub(super) fn one_note_center(pattern: &PatternFigures) -> Option<Weakness> {
    let center = &pattern.center;
    if !has_cells(center) {
        return None;
    }
    let largest = center.zone_pct.iter().copied().fold(0.0_f32, f32::max);
    let uneven = center.zone_evenness < S2_EVENNESS_MAX;
    let single = largest >= S2_ONE_ZONE_MIN_PCT && center.dark_pct < S2_DARK_MAX_PCT;
    if !uneven && !single {
        return None;
    }
    let from_mix = if uneven {
        below(center.zone_evenness, S2_EVENNESS_MAX, S2_EVENNESS_SCALE)
    } else {
        0.0
    };
    let from_zone = if single {
        above(largest, S2_ONE_ZONE_MIN_PCT, S2_ONE_ZONE_SCALE_PCT)
    } else {
        0.0
    };
    Some(weakness(
        WeaknessKind::OneNoteCenter,
        Region::Center,
        from_mix.max(from_zone),
        vec![
            (Value::CenterZoneEvenness, center.zone_evenness),
            (Value::LargestZonePct, largest),
            (Value::CenterDarkPct, center.dark_pct),
        ],
    ))
}

/// S3: the center, or the whole face, changes little when the stone is rocked.
///
/// The region is the center when its clause fires, else the face; the more severe clause sets the
/// severity.
pub(super) fn static_pattern(pattern: &PatternFigures) -> Option<Weakness> {
    let (center, face) = (&pattern.center, &pattern.face);
    let center_excess = (has_cells(center) && center.static_pct >= S3_CENTER_MIN_PCT).then_some(
        above(center.static_pct, S3_CENTER_MIN_PCT, S3_SEVERITY_SCALE_PCT),
    );
    let face_excess = (has_cells(face) && face.static_pct >= S3_FACE_MIN_PCT).then_some(above(
        face.static_pct,
        S3_FACE_MIN_PCT,
        S3_SEVERITY_SCALE_PCT,
    ));
    let (region, excess) = match (center_excess, face_excess) {
        (None, None) => return None,
        (None, Some(from_face)) => (Region::Face, from_face),
        // Two readings of full severity are equally severe: the center names the weakness.
        (Some(from_center), Some(from_face)) if from_face.min(1.0) > from_center.min(1.0) => {
            (Region::Face, from_face)
        }
        (Some(from_center), None | Some(_)) => (Region::Center, from_center),
    };
    Some(weakness(
        WeaknessKind::Static,
        region,
        excess,
        vec![
            (Value::CenterStaticPct, center.static_pct),
            (Value::FaceStaticPct, face.static_pct),
        ],
    ))
}

/// S4: the center shows a few large reflections where the rest shows many small ones.
pub(super) fn coarse_center(pattern: &PatternFigures) -> Option<Weakness> {
    let (center, mid) = (&pattern.center, &pattern.mid);
    if !has_cells(center) {
        return None;
    }
    let ratio_hit = has_cells(mid)
        && mid.grain_pct > 0.0
        && center.grain_pct >= S4_GRAIN_RATIO_MIN * mid.grain_pct;
    let few_hit = center.virtual_facets < S4_MIN_VIRTUAL_FACETS;
    if !ratio_hit && !few_hit {
        return None;
    }
    let from_ratio = if ratio_hit {
        above(
            center.grain_pct / mid.grain_pct,
            S4_GRAIN_RATIO_MIN,
            S4_RATIO_SCALE,
        )
    } else {
        0.0
    };
    let from_count = if few_hit {
        let minimum = S4_MIN_VIRTUAL_FACETS as f32;
        below(center.virtual_facets as f32, minimum, minimum)
    } else {
        0.0
    };
    Some(weakness(
        WeaknessKind::CoarseCenter,
        Region::Center,
        from_ratio.max(from_count),
        vec![
            (Value::CenterGrainPct, center.grain_pct),
            (Value::MidGrainPct, mid.grain_pct),
            (Value::CenterVirtualFacets, center.virtual_facets as f32),
        ],
    ))
}

/// S9: few facets switch on and off when the stone moves.
pub(super) fn weak_sparkle(pattern: &PatternFigures) -> Option<Weakness> {
    let face = &pattern.face;
    if !has_cells(face)
        || face.edge_pct >= S9_EDGE_BAND_MAX_PCT
        || face.flip_pct >= S9_FLIP_BAND_MAX_PCT
    {
        return None;
    }
    let from_edge = below(face.edge_pct, S9_EDGE_BAND_MAX_PCT, S9_EDGE_BAND_MAX_PCT);
    let from_flip = below(face.flip_pct, S9_FLIP_BAND_MAX_PCT, S9_FLIP_BAND_MAX_PCT);
    Some(weakness(
        WeaknessKind::WeakSparkle,
        Region::Face,
        from_edge.min(from_flip),
        vec![
            (Value::FaceEdgePct, face.edge_pct),
            (Value::FaceFlipPct, face.flip_pct),
        ],
    ))
}

// ---------------------------------------------------------------------------------------------
// S5, S6: tilt and pocket
// ---------------------------------------------------------------------------------------------

/// The severity of the worst of the judged small-tilt readings, `None` when none reaches the limit.
pub(super) fn small_tilt_severity(readings: [f32; 4]) -> Option<f32> {
    let (_, worst) = worst_small_tilt(readings);
    (worst >= S5_TILT_LIMIT_PCT).then_some(fired(above(
        worst,
        S5_TILT_LIMIT_PCT,
        S5_SEVERITY_SCALE_PCT,
    )))
}

/// The tilt and the windowing of the worst of the judged small-tilt readings.
fn worst_small_tilt(readings: [f32; 4]) -> (f32, f32) {
    SMALL_TILT_DEG
        .iter()
        .zip(readings)
        .take(S5_JUDGED_READINGS)
        .fold((0.0, f32::NEG_INFINITY), |best, (&tilt, value)| {
            if value > best.1 { (tilt, value) } else { best }
        })
}

/// S5: the window opens at a small tilt while table-up is still closed.
pub(super) fn small_tilt_window(inputs: &SenseInputs) -> Option<Weakness> {
    let readings = inputs.figures.small_tilt_windowing_pct?;
    let table_up = &inputs.figures.table_up;
    if !table_up.measured || table_up.windowing_pct >= S5_TABLE_UP_LIMIT_PCT {
        return None;
    }
    let (tilt, worst) = worst_small_tilt(readings);
    if worst < S5_TILT_LIMIT_PCT {
        return None;
    }
    Some(weakness(
        WeaknessKind::SmallTiltWindow,
        Region::Face,
        above(worst, S5_TILT_LIMIT_PCT, S5_SEVERITY_SCALE_PCT),
        vec![
            (Value::TiltDegrees, tilt),
            (Value::SmallTiltWindowingPct, worst),
        ],
    ))
}

/// The severity of a dark pocket of `pocket` percent of the face, `None` when it is too small.
pub(super) fn pocket_severity(pocket: f32) -> Option<f32> {
    (pocket >= S6_MIN_POCKET_PCT).then_some(fired(above(
        pocket,
        S6_MIN_POCKET_PCT,
        S6_SEVERITY_SCALE_PCT,
    )))
}

/// S6: a patch stays dark however the stone is rocked.
pub(super) fn dark_pocket(inputs: &SenseInputs) -> Option<Weakness> {
    let pocket = inputs.figures.dark_pocket_pct;
    if pocket < S6_MIN_POCKET_PCT {
        return None;
    }
    Some(weakness(
        WeaknessKind::DarkPocket,
        Region::Face,
        above(pocket, S6_MIN_POCKET_PCT, S6_SEVERITY_SCALE_PCT),
        vec![(Value::DarkPocketPct, pocket)],
    ))
}

// ---------------------------------------------------------------------------------------------
// S7, S8: contrast and fire
// ---------------------------------------------------------------------------------------------

/// The region with the lowest overhead contrast among those that hold cells, and that contrast.
fn lowest_region_contrast(pattern: &PatternFigures) -> (Region, f32) {
    [
        (Region::Center, &pattern.center),
        (Region::Mid, &pattern.mid),
        (Region::Rim, &pattern.rim),
    ]
    .into_iter()
    .filter(|(_, figures)| has_cells(figures))
    .fold(
        None,
        |best: Option<(Region, f32)>, (region, figures)| match best {
            Some((_, held)) if held <= figures.overhead_contrast => best,
            _ => Some((region, figures.overhead_contrast)),
        },
    )
    .unwrap_or((Region::Face, pattern.face.overhead_contrast))
}

/// S7: light and dark are spread evenly; the pattern has little contrast.
pub(super) fn low_contrast(inputs: &SenseInputs, pattern: &PatternFigures) -> Option<Weakness> {
    let contrast = inputs.figures.table_up.contrast()?;
    if !contrast.is_finite() || contrast >= S7_CONTRAST_FLOOR {
        return None;
    }
    let (region, regional) = lowest_region_contrast(pattern);
    Some(weakness(
        WeaknessKind::LowContrast,
        region,
        below(contrast, S7_CONTRAST_FLOOR, S7_CONTRAST_FLOOR),
        vec![
            (Value::FaceContrast, contrast),
            (Value::RegionContrast, regional),
        ],
    ))
}

/// S8: little colored fire for this material.
pub(super) fn weak_fire(inputs: &SenseInputs) -> Option<Weakness> {
    let table_up = &inputs.figures.table_up;
    let reference = inputs.reference_fire_index?;
    if !table_up.fire_and_scintillation_measured || reference.is_nan() || reference <= 0.0 {
        return None;
    }
    let floor = S8_FIRE_FRACTION * reference;
    if table_up.fire_index.is_nan() || table_up.fire_index >= floor {
        return None;
    }
    Some(weakness(
        WeaknessKind::WeakFire,
        Region::Face,
        below(table_up.fire_index, floor, floor),
        vec![
            (Value::FireIndex, table_up.fire_index),
            (Value::FireFloor, floor),
        ],
    ))
}

// ---------------------------------------------------------------------------------------------
// S10 to S12: shape, cutting and depth
// ---------------------------------------------------------------------------------------------

/// S10: the stone keeps little of the preform, or its depth is awkward.
///
/// A design always has a preform, so the yield is judged whenever the report holds one.
pub(super) fn yield_or_depth(inputs: &SenseInputs) -> Option<Weakness> {
    let shape = &inputs.figures.shape;
    let yield_pct = shape
        .volumetric_yield
        .or(inputs.yield_report.volumetric_yield)
        .map(|share| narrow(100.0 * share));
    let depth_pct = shape.depth_pct.map(narrow);
    let low_yield = yield_pct.filter(|share| *share < S10_YIELD_FLOOR_PCT);
    let odd_depth =
        depth_pct.filter(|depth| *depth < S10_DEPTH_MIN_PCT || *depth > S10_DEPTH_MAX_PCT);
    if low_yield.is_none() && odd_depth.is_none() {
        return None;
    }
    let from_yield = low_yield.map_or(0.0, |share| {
        below(share, S10_YIELD_FLOOR_PCT, S10_YIELD_FLOOR_PCT)
    });
    let from_depth = odd_depth.map_or(0.0, |depth| {
        if depth < S10_DEPTH_MIN_PCT {
            below(depth, S10_DEPTH_MIN_PCT, S10_DEPTH_SCALE_PCT)
        } else {
            above(depth, S10_DEPTH_MAX_PCT, S10_DEPTH_SCALE_PCT)
        }
    });
    let mut values = Vec::new();
    if let Some(share) = yield_pct {
        values.push((Value::YieldPct, share));
    }
    if let Some(depth) = depth_pct {
        values.push((Value::DepthPct, depth));
    }
    Some(weakness(
        WeaknessKind::YieldOrDepth,
        Region::Face,
        from_yield.max(from_depth),
        values,
    ))
}

/// Whether a warning is one of the cutting Checks S11 counts: vanished, undersized, off the gear or
/// out of order.
const fn is_cutting_check(warning: &ManufacturabilityWarning) -> bool {
    matches!(
        warning,
        ManufacturabilityWarning::VanishingFacet { .. }
            | ManufacturabilityWarning::UndersizedFacet { .. }
            | ManufacturabilityWarning::FractionalIndex { .. }
            | ManufacturabilityWarning::OutOfOrderMeet { .. }
    )
}

/// S11: the design has Checks about cutting, or an awkward facet size or count.
pub(super) fn cuttability(inputs: &SenseInputs) -> Option<Weakness> {
    let shape = &inputs.figures.shape;
    let floating = inputs
        .cut_meets
        .tiers
        .iter()
        .filter(|meet| matches!(meet, CutMeet::Floats { .. }))
        .count();
    let not_level = inputs
        .girdle_level
        .as_ref()
        .is_some_and(|level| !level.is_level());
    let flagged = inputs
        .warnings
        .iter()
        .filter(|warning| is_cutting_check(warning))
        .count();
    let small_limit = DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2 * S11_SMALL_FACET_FACTOR;
    let small = shape
        .smallest_facet_area_w2
        .is_some_and(|fraction| fraction < small_limit);
    let many = shape.facet_count > S11_FACET_COUNT_MAX;
    let issues =
        floating + usize::from(not_level) + flagged + usize::from(small) + usize::from(many);
    if issues == 0 {
        return None;
    }
    let mut values = vec![(Value::Measured, issues as f32)];
    if let Some(fraction) = shape.smallest_facet_area_w2 {
        values.push((Value::SmallestFacetFraction, narrow(fraction)));
        values.push((Value::Limit, narrow(small_limit)));
    }
    values.push((Value::FacetCount, shape.facet_count as f32));
    Some(weakness(
        WeaknessKind::Cuttability,
        Region::Face,
        issues as f32 * S11_SEVERITY_PER_ISSUE,
        values,
    ))
}

/// S12: the center is darker than the rim because the light travels furthest there.
///
/// Only for an absorbing material, and only when the inputs hold the region lightness.
pub(super) fn dark_center(inputs: &SenseInputs) -> Option<Weakness> {
    if !inputs.material.absorbs {
        return None;
    }
    let [center, _, rim] = inputs.region_lightness?;
    let step = rim - center;
    if step.is_nan() || step <= S12_LIGHTNESS_STEP {
        return None;
    }
    Some(weakness(
        WeaknessKind::DarkCenter,
        Region::Center,
        above(step, S12_LIGHTNESS_STEP, S12_SEVERITY_SCALE),
        vec![(Value::CenterLightness, center), (Value::RimLightness, rim)],
    ))
}
