//! Where the handles of a provisional slice tier sit while it is still at exact tangency.
//!
//! A fresh slice starts with its plane just touching the stone: the provisional facet has
//! no area yet, so the frame has no centroid for it. The handles still need a stable
//! point on that plane to let the cutter drag the tier into the stone: the mean of the
//! stone's corners the plane touches, moved onto the plane along its normal.

use super::{
    frame::FacetFrame,
    handles::{HandleLayout, handle_layout},
    projection::ScreenSize,
    target::{anchor_on_screen, drawn_frame_of, handle_length},
};
use glam::Vec3;
use pleochroma::optics::raytracer::Camera;
use pleochroma_cut_core::Design;
use pleochroma_solid::{facet_map::FacetMap, preview::FrameGeometry};

/// The point where a provisional tangent plane touches the existing stone.
///
/// At exact tangency the provisional facet has no area, so its mesh ring (and centroid) do not
/// exist yet. The handles still need a stable point on that plane to let the cutter drag it into
/// the stone. Contact corners are averaged, so no single arbitrary vertex is chosen when several
/// simplified-ring corners share the supporting plane.
fn tangent_contact_anchor(normal: Vec3, mast: f64, corners: &[Vec3]) -> Option<Vec3> {
    if !mast.is_finite() || !normal.is_finite() || normal.length_squared() < f32::EPSILON {
        return None;
    }
    let normal = normal.normalize();
    let finite: Vec<Vec3> = corners
        .iter()
        .copied()
        .filter(|point| point.is_finite())
        .collect();
    let scale = finite
        .iter()
        .map(|point| point.length())
        .fold(0.0_f32, f32::max);
    if finite.is_empty() || !scale.is_finite() || scale == 0.0 {
        return None;
    }
    let projections: Vec<f32> = finite.iter().map(|point| normal.dot(*point)).collect();
    let maximum = projections
        .iter()
        .copied()
        .fold(f32::NEG_INFINITY, f32::max);
    let tolerance = scale * 1.0e-6;
    let mut total = Vec3::ZERO;
    let mut count = 0_u32;
    for (&point, &projection) in finite.iter().zip(&projections) {
        if maximum - projection <= tolerance {
            total += point;
            count += 1;
        }
    }
    if count == 0 {
        return None;
    }
    let mean = total / count as f32;
    // A mast is a small model-unit length; the camera math is f32.
    let mast = pleochroma::cast::f64_to_f32(mast);
    if !mast.is_finite() {
        return None;
    }
    let anchor = mean + normal * (mast - normal.dot(mean));
    anchor.is_finite().then_some(anchor)
}

/// The handle target of the provisional tier `tier` at exact tangency: its handles sit on
/// the contact of its tangent plane with the stone.
///
/// The tier is a scale-reference tier with solved `mast`: for each of its facets in map
/// order the contact point of the plane `normal . p = mast` with the stone's corner
/// points is tried; the first facet whose contact point is in front of the camera and
/// projects inside the frame anchors the handles. That contact lies on the stone's outline
/// whether the tangent plane faces the camera (the line was drawn beside the stone, the
/// removed side holding no stone) or away from it (the line was drawn across the stone, so
/// the far outline touches first); the hint asks for this depth handle either way.
/// Returns that facet's id, its frame anchored at the contact point, and the layout in the
/// pick frame of the frame `geometry` describes. `None` when no facet of the tier gives
/// an anchor that projects on screen.
#[must_use]
pub(super) fn provisional_contact_target(
    geometry: &FrameGeometry,
    map: &FacetMap,
    design: &Design,
    tier: usize,
    mast: f64,
    camera: &Camera,
    size: ScreenSize,
) -> Option<(u32, FacetFrame, HandleLayout)> {
    let tier_data = design.tiers.get(tier)?;
    let length = handle_length(geometry.bounding_radius);
    for &facet_id in map.facets_of_tier(tier) {
        // The frame of the facet as it is drawn: the gear index offset and the cheater
        // offset turn its normal, and the contact anchor is found on that plane.
        let direction = drawn_frame_of(map, design, tier_data, facet_id, Vec3::ZERO);
        let Some(anchor) = tangent_contact_anchor(direction.normal, mast, &geometry.corner_points)
        else {
            continue;
        };
        // An anchor behind the camera or outside the frame has no handles on screen.
        if anchor_on_screen(camera, anchor, size).is_none() {
            continue;
        }
        let mut frame = direction;
        frame.centroid = anchor;
        let Some(layout) = handle_layout(&frame, camera, size, length) else {
            continue;
        };
        return Some((facet_id, frame, layout));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube_corners() -> Vec<Vec3> {
        let mut points = Vec::new();
        for x in [-0.5_f32, 0.5] {
            for y in [-0.5_f32, 0.5] {
                for z in [-0.5_f32, 0.5] {
                    points.push(Vec3::new(x, y, z));
                }
            }
        }
        points
    }

    #[test]
    fn the_contact_anchor_is_the_mean_of_the_touching_corners() {
        let corners = cube_corners();
        let anchor = tangent_contact_anchor(Vec3::X, 1.0, &corners).expect("the +X face touches");
        assert!(
            anchor.abs_diff_eq(Vec3::new(1.0, 0.0, 0.0), 1e-6),
            "anchor {anchor:?}"
        );
        // Every corner on the supporting plane is averaged in.
        let mut extra = cube_corners();
        extra.push(Vec3::new(0.5, 1.0, 0.0));
        let anchor = tangent_contact_anchor(Vec3::X, 1.0, &extra).expect("the +X face touches");
        assert!(
            anchor.abs_diff_eq(Vec3::new(1.0, 0.2, 0.0), 1e-6),
            "anchor {anchor:?}"
        );
        // A nonfinite mast or a zero normal has no contact point.
        assert_eq!(tangent_contact_anchor(Vec3::X, f64::NAN, &corners), None);
        assert_eq!(tangent_contact_anchor(Vec3::ZERO, 1.0, &corners), None);
    }
}
