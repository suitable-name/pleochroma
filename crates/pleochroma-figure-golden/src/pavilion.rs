//! The diagnostic sweep of the pavilion angle of one round brilliant: the standard
//! round brilliant of the library with its pavilion main angle changed, table-up Brilliance in
//! diamond.
//!
//! It is a plausibility check and pins no number. The reference is GIA 1998 (Hemphill and
//! others, "Modeling the appearance of the round brilliant cut diamond"), which sweeps the
//! pavilion from 38 to 43 degrees in steps of 0.25 and finds its brightness, under a white
//! hemisphere without a head, highest at about 40.7 degrees at crown 34 and table 56; its
//! proportions of a top grade lie between 40.2 and 41.3 degrees.

use glam::Vec3;
use pleochroma::{
    color::metrics::{FACE_GRID, FinishedStone, Head, STANDARD_HEAD_DEG, Sky, evaluate_pose_list},
    geometry::{GpuFacetPlane, StandardGemCuts, tool::StoneGeometry},
    optics::{materials::GemMaterial, raytracer::camera::FACE_UP_PITCH},
};

/// The first angle of the sweep, in degrees.
pub const FROM_DEG: f32 = 38.0;
/// The last angle of the sweep, in degrees.
pub const TO_DEG: f32 = 43.0;
/// The step of the sweep, in degrees.
pub const STEP_DEG: f32 = 0.25;
/// The range of the reference's top proportions, in degrees.
pub const REFERENCE_RANGE_DEG: (f32, f32) = (40.2, 41.3);
/// The pavilion main angle of the library's standard round brilliant, in degrees.
pub const STANDARD_PAVILION_DEG: f32 = 41.0;

/// The planes of the pavilion of the standard round brilliant: eight mains, sixteen lower
/// girdle facets and the culet. Every other plane is the crown, the table or the girdle.
pub const PAVILION_MAINS: std::ops::Range<usize> = 49..57;
/// The lower girdle facets.
pub const LOWER_GIRDLE: std::ops::Range<usize> = 57..73;
/// The culet.
pub const CULET: usize = 73;

/// The angles from `from` to `to` inclusive in steps of `step`; empty for a step that is not
/// above zero or an end below the start.
#[must_use]
pub fn angles(from: f32, to: f32, step: f32) -> Vec<f32> {
    if !(step > 0.0 && to >= from) {
        return Vec::new();
    }
    let steps = ((to - from) / step).round();
    (0_u16..=u16::MAX)
        .take_while(|&i| f32::from(i) <= steps)
        .map(|i| f32::from(i).mul_add(step, from))
        .collect()
}

/// The angle in degrees of a facet below the girdle from the girdle plane.
fn pavilion_angle(plane: &GpuFacetPlane) -> f32 {
    (-plane.normal[1]).clamp(-1.0, 1.0).acos().to_degrees()
}

/// `plane` turned to `angle_deg` about the line in which it meets the girdle cylinder of
/// radius 1 at its own azimuth.
fn turned(plane: GpuFacetPlane, angle_deg: f32) -> GpuFacetPlane {
    let [x, _, z] = plane.normal;
    let horizontal = Vec3::new(x, 0.0, z).normalize();
    let (old_sin, old_cos) = pavilion_angle(&plane).to_radians().sin_cos();
    // The height at which the plane reaches the radius 1: sin - cos * y = distance.
    let meet = (old_sin + plane.d) / old_cos;
    let (sin, cos) = angle_deg.to_radians().sin_cos();
    let normal = horizontal * sin - Vec3::Y * cos;
    GpuFacetPlane {
        normal: normal.to_array(),
        d: -cos.mul_add(-meet, sin),
    }
}

/// The standard round brilliant with the pavilion mains at `angle_deg`.
///
/// The lower girdle facets keep their difference to the mains, every facet keeps the height at
/// which it meets the girdle, and the culet keeps its cut below the point of the mains.
#[must_use]
pub fn round_brilliant_with_pavilion(angle_deg: f32) -> Vec<GpuFacetPlane> {
    let mut planes = StandardGemCuts::standard_round_brilliant();
    let point = |main: &GpuFacetPlane| main.d / pavilion_angle(main).to_radians().cos();
    let old_point = point(&planes[PAVILION_MAINS.start]);
    for index in PAVILION_MAINS.chain(LOWER_GIRDLE) {
        let old = planes[index];
        // The mains go to the asked angle itself, not to a rounded difference.
        let target = if PAVILION_MAINS.contains(&index) {
            angle_deg
        } else {
            angle_deg + pavilion_angle(&old) - STANDARD_PAVILION_DEG
        };
        planes[index] = turned(old, target);
    }
    // Both `d` are negative distances: the culet moves with the point of the mains.
    let moved = point(&planes[PAVILION_MAINS.start]) - old_point;
    planes[CULET].d += moved;
    planes
}

/// The maximum of a curve of angle and value.
#[derive(Clone, Debug, PartialEq)]
pub struct Maximum {
    /// The first angle with the largest value.
    pub angle_deg: f32,
    /// The largest value.
    pub value: f32,
    /// Every angle with that value, in the order of the curve.
    pub tied_deg: Vec<f32>,
}

/// The maximum of `curve`.
///
/// # Errors
///
/// An empty curve, or a value that is not finite.
pub fn maximum(curve: &[(f32, f32)]) -> Result<Maximum, String> {
    if let Some(&(angle, value)) = curve.iter().find(|(_, value)| !value.is_finite()) {
        return Err(format!("the value at {angle} is {value}"));
    }
    let value = curve
        .iter()
        .map(|&(_, value)| value)
        .reduce(f32::max)
        .ok_or_else(|| "the sweep is empty".to_owned())?;
    let tied_deg: Vec<f32> = curve
        .iter()
        .filter(|&&(_, v)| v == value)
        .map(|&(angle, _)| angle)
        .collect();
    let angle_deg = tied_deg.first().copied().unwrap_or(f32::NAN);
    Ok(Maximum {
        angle_deg,
        value,
        tied_deg,
    })
}

/// Table-up Brilliance in diamond under the standard sky and head at each of `angles_deg`.
///
/// # Errors
///
/// An angle whose view was not measured.
pub fn sweep(angles_deg: &[f32]) -> Result<Vec<(f32, f32)>, String> {
    let material = GemMaterial::diamond();
    let (sky, head) = (Sky::standard(), Head::soft(STANDARD_HEAD_DEG));
    angles_deg
        .iter()
        .map(|&angle| {
            let planes = round_brilliant_with_pavilion(angle);
            let stone = FinishedStone::polished(StoneGeometry::planes_only(&planes));
            let pose = [(0.0, FACE_UP_PITCH)];
            evaluate_pose_list(stone, &material, &pose, FACE_GRID, false, (&sky, head))
                .first()
                .and_then(|observed| observed.d_line.value)
                .map(|values| (angle, values.brilliance_pct))
                .ok_or_else(|| format!("no figures at {angle} degrees"))
        })
        .collect()
}
