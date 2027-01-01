//! The Faceting Machine preference's values and its figure: the machine the renderer takes and
//! the plain path data of the drawing in a 200 by 200 box.

use std::fmt::Write as _;

use pleochroma::optics::raytracer::surface::{FacetingMachine, SweepPreset, SweepRange};

/// The centre of the drawing box, in its own units.
pub(super) const CENTRE: f32 = 100.0;

/// The lap's radius in the drawing box.
const LAP_UNITS: f32 = 90.0;

/// Half the length of a scratch tick in the drawing box.
pub(super) const TICK_HALF: f32 = 11.0;

/// How close two radii must be to count as the same, in millimetres.
const SAME_MM: f32 = 0.05;

/// The names of the sweep picker: 0 Narrow, 1 Typical, 2 Wide, 3 Custom.
pub(super) const PRESETS: [SweepPreset; 3] =
    [SweepPreset::Narrow, SweepPreset::Typical, SweepPreset::Wide];

/// The sweep picker entry that stands for a hand-set range.
pub const CUSTOM_PRESET: i32 = 3;

/// The mast distance and the radii that fit a lap: no radius beyond the rim, no arm line beside it.
///
/// The order of the radii stays. A lap that is no positive number bounds nothing, and a value that
/// is no number stays as it is.
#[must_use]
pub fn within_lap(
    lap_radius_mm: f32,
    mast_distance_mm: f32,
    radii_mm: [f32; 2],
) -> (f32, [f32; 2]) {
    if !(lap_radius_mm.is_finite() && lap_radius_mm > 0.0) {
        return (mast_distance_mm, radii_mm);
    }
    let bound = |value: f32, low: f32| {
        if value.is_finite() {
            value.clamp(low, lap_radius_mm)
        } else {
            value
        }
    };
    (
        bound(mast_distance_mm, -lap_radius_mm),
        radii_mm.map(|radius| bound(radius, 0.0)),
    )
}

/// The machine the renderer takes from its five values.
///
/// A hand-edited value that is not a number, a lap without a radius or a sweep that runs backwards
/// falls back to the default for that part, so a bad file never reaches the tracer. A sweep or a
/// mast beyond the lap ends at its rim.
#[must_use]
pub fn machine_from_values(
    arm_offset_deg: f32,
    lap_radius_mm: f32,
    mast_distance_mm: f32,
    sweep_inner_mm: f32,
    sweep_outer_mm: f32,
) -> FacetingMachine {
    let default = FacetingMachine::DEFAULT;
    let finite_or = |value: f32, fallback: f32| {
        if value.is_finite() { value } else { fallback }
    };
    let lap_radius_mm = finite_or(lap_radius_mm, default.lap_radius_mm);
    let lap_radius_mm = if lap_radius_mm > 0.0 {
        lap_radius_mm
    } else {
        default.lap_radius_mm
    };
    let inner = finite_or(sweep_inner_mm, default.sweep.inner_mm).max(0.0);
    let outer = finite_or(sweep_outer_mm, default.sweep.outer_mm).max(0.0);
    let (mast_distance_mm, [inner, outer]) = within_lap(
        lap_radius_mm,
        finite_or(mast_distance_mm, default.mast_distance_mm),
        [inner, outer],
    );
    FacetingMachine {
        arm_offset_deg: finite_or(arm_offset_deg, default.arm_offset_deg).clamp(-360.0, 360.0),
        lap_radius_mm,
        mast_distance_mm,
        sweep: SweepRange {
            inner_mm: inner.min(outer),
            outer_mm: inner.max(outer),
        },
    }
}

/// The path data of the drawing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MachineFigure {
    /// The lap circle.
    pub lap: String,
    /// The band between the two sweep circles.
    pub band: String,
    /// The dop arm.
    pub arm: String,
    /// The scratch ticks at the inner, middle and outer radius of the sweep.
    pub scratches: String,
}

/// A screen point of the drawing for the lap point `(x, y)` in millimetres (y up), given the scale
/// in drawing units per millimetre.
fn screen(x_mm: f32, y_mm: f32, units_per_mm: f32) -> (f32, f32) {
    (
        x_mm.mul_add(units_per_mm, CENTRE),
        (-y_mm).mul_add(units_per_mm, CENTRE),
    )
}

/// A full circle of `radius` drawing units about the centre, as two arcs.
fn circle(radius: f32) -> String {
    format!(
        "M {:.2} {CENTRE} A {radius:.2} {radius:.2} 0 1 0 {:.2} {CENTRE} A {radius:.2} {radius:.2} 0 1 0 {:.2} {CENTRE} Z",
        CENTRE - radius,
        CENTRE + radius,
        CENTRE - radius,
    )
}

/// The distance along the arm's line from the lap's tangent point to the contact point at radius
/// `radius_mm`: the contact point sits at `(d, y)` with `d² + y² = r²`.
fn contact_y(machine: &FacetingMachine, radius_mm: f32) -> f32 {
    let d = machine.mast_distance_mm;
    radius_mm.mul_add(radius_mm, -(d * d)).max(0.0).sqrt()
}

/// The scratch ticks as pairs of end points in the drawing box: one at the inner, middle and outer
/// radius of the sweep. The tick at radius `r` lies along the tangent of the circle through the
/// contact point, turned by the arm offset (the same angle the renderer draws,
/// [`FacetingMachine::angle_at_radius_deg`]).
pub(super) fn scratch_ticks(machine: &FacetingMachine) -> Vec<((f32, f32), (f32, f32))> {
    let units_per_mm = LAP_UNITS / machine.lap_radius_mm.max(1.0);
    let inner = machine.sweep.inner_mm;
    let outer = machine.sweep.outer_mm;
    [inner, f32::midpoint(inner, outer), outer]
        .into_iter()
        .map(|radius| {
            let centre = screen(
                machine.mast_distance_mm,
                contact_y(machine, radius),
                units_per_mm,
            );
            let theta = machine.angle_at_radius_deg(radius).to_radians();
            // On screen (y down) a scratch at `theta` clockwise from horizontal runs along
            // `(cos, sin)`.
            let (dx, dy) = (theta.cos() * TICK_HALF, theta.sin() * TICK_HALF);
            (
                (centre.0 - dx, centre.1 - dy),
                (centre.0 + dx, centre.1 + dy),
            )
        })
        .collect()
}

/// The drawing of `machine`.
#[must_use]
pub fn machine_figure(machine: &FacetingMachine) -> MachineFigure {
    let units_per_mm = LAP_UNITS / machine.lap_radius_mm.max(1.0);
    let inner = machine.sweep.inner_mm * units_per_mm;
    let outer = machine.sweep.outer_mm * units_per_mm;
    // The band between the two sweep circles; a zero inner radius leaves a filled disc.
    let mut band = circle(outer.max(0.5));
    if inner >= 0.5 {
        band.push(' ');
        band.push_str(&circle(inner));
    }
    // The dop arm: a line at distance `d` from the lap centre, running from below the lap to the
    // contact point at the outer radius of the sweep.
    let d = machine
        .mast_distance_mm
        .clamp(-machine.lap_radius_mm, machine.lap_radius_mm);
    let from = screen(d, -machine.lap_radius_mm, units_per_mm);
    let to = screen(d, contact_y(machine, machine.sweep.outer_mm), units_per_mm);
    let arm = format!("M {:.2} {:.2} L {:.2} {:.2}", from.0, from.1, to.0, to.1);
    let mut scratches = String::new();
    for (a, b) in scratch_ticks(machine) {
        // Writing to a `String` cannot fail.
        let _ = write!(
            scratches,
            "M {:.2} {:.2} L {:.2} {:.2} ",
            a.0, a.1, b.0, b.1
        );
    }
    MachineFigure {
        lap: circle(LAP_UNITS),
        band,
        arm,
        scratches: scratches.trim_end().to_owned(),
    }
}

/// `value` rounded to whole degrees, never `-0`.
fn degrees(value: f32) -> String {
    format!("{:.0}", value.round() + 0.0)
}

/// One plain sentence about the scratch angles the machine gives.
#[must_use]
pub fn machine_angles_text(machine: &FacetingMachine) -> String {
    let (low, high) = machine.angle_range_deg();
    if high - low < 0.5 {
        format!(
            "The scratches run {} degrees from the line parallel to the girdle.",
            degrees(low)
        )
    } else {
        format!(
            "The scratches fan out from {} to {} degrees from the line parallel to the girdle.",
            degrees(low),
            degrees(high)
        )
    }
}

/// The picker entry that matches `machine`'s sweep: Narrow, Typical or Wide when the range is that
/// preset's for the lap, else Custom.
#[must_use]
pub fn sweep_preset_index(machine: &FacetingMachine) -> i32 {
    PRESETS
        .iter()
        .position(|preset| {
            let range = preset.range(machine.lap_radius_mm);
            (range.inner_mm - machine.sweep.inner_mm).abs() < SAME_MM
                && (range.outer_mm - machine.sweep.outer_mm).abs() < SAME_MM
        })
        .and_then(|position| i32::try_from(position).ok())
        .unwrap_or(CUSTOM_PRESET)
}

/// The range picker entry `preset` stands for on a lap of `lap_radius_mm`; `None` for Custom (and
/// anything out of range), which keeps the radii as they are.
#[must_use]
pub fn sweep_range_of_preset(preset: i32, lap_radius_mm: f32) -> Option<SweepRange> {
    usize::try_from(preset)
        .ok()
        .and_then(|position| PRESETS.get(position))
        .map(|preset| preset.range(lap_radius_mm))
}
