//! Recalculate the detector results that appear in the six fixture reports.

use pleochroma::{cast::f64_to_f32, color::metrics::PatternFigures};

use crate::{
    design::CutMeet,
    explore::{Region, SenseInputs, Weakness, WeaknessKind, WeaknessValue},
    manufacturability::{DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2, ManufacturabilityWarning},
};

use WeaknessKind as Kind;
use WeaknessValue as Value;

pub(super) fn check(inputs: &SenseInputs, actual: &[Weakness], label: &str) {
    let mut expected = [
        Kind::ViewerReflection,
        Kind::OneNoteCenter,
        Kind::Static,
        Kind::CoarseCenter,
        Kind::SmallTiltWindow,
        Kind::YieldOrDepth,
        Kind::Cuttability,
    ].into_iter().filter_map(|kind| read(kind, inputs, &inputs.figures.pattern)).collect::<Vec<_>>();
    for weakness in &mut expected {
        weakness.severity = weakness.severity.min(1.0);
    }
    expected.sort_by(|first, second| {
        second.severity.total_cmp(&first.severity).then_with(|| first.kind.cmp(&second.kind))
    });
    assert_eq!(actual, expected.as_slice(), "{label}: independent detector arithmetic");
}

pub(super) fn excess(kind: Kind, inputs: &SenseInputs, pattern: &PatternFigures) -> f32 {
    read(kind, inputs, pattern).map_or(0.0, |reading| reading.severity)
}

fn read(kind: Kind, inputs: &SenseInputs, pattern: &PatternFigures) -> Option<Weakness> {
    let (region, amount, values) = match kind {
        Kind::ViewerReflection => reflection(pattern)?,
        Kind::OneNoteCenter => single_zone(pattern)?,
        Kind::Static => static_area(pattern)?,
        Kind::CoarseCenter => grain(pattern)?,
        Kind::SmallTiltWindow => opening_window(inputs)?,
        Kind::YieldOrDepth => yield_depth(inputs)?,
        Kind::Cuttability => cutting_checks(inputs)?,
        _ => panic!("no fixture reports a {kind:?} detector"),
    };
    Some(Weakness { kind, region, severity: amount.max(0.05), values })
}

type Reading = (Region, f32, Vec<(Value, f32)>);

fn reflection(pattern: &PatternFigures) -> Option<Reading> {
    let center = pattern.center.observer_pct;
    let face = pattern.face.observer_pct;
    let has_center = center >= 20.0 && center >= 2.0 * face;
    let has_face = face >= 50.0;
    (has_center || has_face).then(|| {
        let center_excess = if has_center { ((center - (2.0 * face).max(20.0)) / 30.0).max(0.0) } else { 0.0 };
        let face_excess = if has_face { (face - 50.0) / 30.0 } else { 0.0 };
        (
            if has_center { Region::Center } else { Region::Face },
            center_excess.max(face_excess),
            vec![(Value::CenterObserverPct, center), (Value::FaceObserverPct, face)],
        )
    })
}

fn single_zone(pattern: &PatternFigures) -> Option<Reading> {
    let center = &pattern.center;
    let largest = center.zone_pct.into_iter().fold(0.0, f32::max);
    let mix_shortfall = (0.45 - center.zone_evenness).max(0.0) / 0.3;
    let single = largest >= 70.0 && center.dark_pct < 3.0;
    let excess = if single { (largest - 70.0) / 30.0 } else { 0.0 };
    (mix_shortfall > 0.0 || single).then(|| {
        (Region::Center, mix_shortfall.max(excess), vec![
            (Value::CenterZoneEvenness, center.zone_evenness),
            (Value::LargestZonePct, largest),
            (Value::CenterDarkPct, center.dark_pct),
        ])
    })
}

fn static_area(pattern: &PatternFigures) -> Option<Reading> {
    let center = pattern.center.static_pct;
    let face = pattern.face.static_pct;
    let past_center = (center - 60.0) / 30.0;
    let past_face = (face - 55.0) / 30.0;
    (center >= 60.0 || face >= 55.0).then(|| {
        let (region, excess) = if past_face.min(1.0) > past_center.min(1.0) {
            (Region::Face, past_face)
        } else {
            (Region::Center, past_center)
        };
        (region, excess, vec![(Value::CenterStaticPct, center), (Value::FaceStaticPct, face)])
    })
}

fn grain(pattern: &PatternFigures) -> Option<Reading> {
    let center = pattern.center.grain_pct;
    let mid = pattern.mid.grain_pct;
    let facets = pattern.center.virtual_facets;
    let coarser = mid > 0.0 && center >= 2.5 * mid;
    let few = facets < 12;
    (coarser || few).then(|| {
        let ratio = if coarser { ((center / mid - 2.5) / 2.5).max(0.0) } else { 0.0 };
        let deficit = (12.0 - facets as f32).max(0.0) / 12.0;
        (Region::Center, ratio.max(deficit), vec![
            (Value::CenterGrainPct, center),
            (Value::MidGrainPct, mid),
            (Value::CenterVirtualFacets, facets as f32),
        ])
    })
}

fn opening_window(inputs: &SenseInputs) -> Option<Reading> {
    let [five, ten, fifteen, _] = inputs.figures.small_tilt_windowing_pct?;
    let (angle, amount) = [(5.0, five), (10.0, ten), (15.0, fifteen)].into_iter().reduce(
        |a, b| if b.1 > a.1 { b } else { a },
    )?;
    (inputs.figures.table_up.measured && inputs.figures.table_up.windowing_pct < 15.0
        && amount >= 16.0).then(|| {
        (Region::Face, (amount - 16.0) / 15.0, vec![
            (Value::TiltDegrees, angle),
            (Value::SmallTiltWindowingPct, amount),
        ])
    })
}

fn yield_depth(inputs: &SenseInputs) -> Option<Reading> {
    let shape = &inputs.figures.shape;
    let yield_pct = f64_to_f32(shape.volumetric_yield? * 100.0);
    let depth = f64_to_f32(shape.depth_pct?);
    let yield_loss = (25.0 - yield_pct).max(0.0) / 25.0;
    let depth_outside = (45.0 - depth).max(depth - 80.0).max(0.0) / 20.0;
    let excess = yield_loss.max(depth_outside);
    (excess > 0.0).then(|| {
        (Region::Face, excess, vec![(Value::YieldPct, yield_pct), (Value::DepthPct, depth)])
    })
}

fn cutting_checks(inputs: &SenseInputs) -> Option<Reading> {
    let shape = &inputs.figures.shape;
    let floating = inputs.cut_meets.tiers.iter().filter(|meet| matches!(meet, CutMeet::Floats { .. })).count();
    let flagged = inputs.warnings.iter().filter(|warning| matches!(
        warning,
        ManufacturabilityWarning::VanishingFacet { .. }
            | ManufacturabilityWarning::UndersizedFacet { .. }
            | ManufacturabilityWarning::FractionalIndex { .. }
            | ManufacturabilityWarning::OutOfOrderMeet { .. }
    )).count();
    let not_level = inputs.girdle_level.as_ref().is_some_and(|level| !level.is_level());
    let size_floor = 3.0 * DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2;
    let smallest = shape.smallest_facet_area_w2?;
    let issues = floating + flagged + usize::from(not_level)
        + usize::from(smallest < size_floor) + usize::from(shape.facet_count > 150);
    (issues > 0).then(|| {
        (Region::Face, 0.25 * issues as f32, vec![
            (Value::Measured, issues as f32),
            (Value::SmallestFacetFraction, f64_to_f32(smallest)),
            (Value::Limit, f64_to_f32(size_floor)),
            (Value::FacetCount, shape.facet_count as f32),
        ])
    })
}
