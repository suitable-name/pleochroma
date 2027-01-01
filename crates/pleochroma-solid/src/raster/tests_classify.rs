//! Regression tests of the per-frame work of the rasterizer: the one-time facet
//! classification draws the same pixels as the seven passes it replaced, and the scratch
//! buffers kept between frames never leak one frame into the next.

use super::{edge::EdgeDepth, *};
use crate::{
    edge_pass::{EdgePass, FacetMarks, Mark},
    mesh_cache::{CachedMesh, MeshCache},
};
use glam::Vec3;
use pleochroma::{geometry::cuts::StandardGemCuts, optics::raytracer::Camera};

const SIZE: (u32, u32) = (240, 180);

fn rbc_cache(cache: &mut MeshCache) -> &CachedMesh {
    let planes: Vec<(Vec3, f32)> = StandardGemCuts::standard_round_brilliant()
        .into_iter()
        .map(|plane| (Vec3::from(plane.normal), -plane.d))
        .collect();
    cache.get_or_build(&planes).expect("RBC-445 must close")
}

fn camera() -> Camera {
    Camera::new(0.6, 0.35, 3.0, 42.0).expect("a fixed pose is a valid camera")
}

/// A style with hover, selection, multi-selection, moved, provisional and the exact
/// facet all set at once, on overlapping facets: almost every combination of marks occurs.
fn crowded_style(facet_count: usize) -> SolidStyle {
    let ids = |step: usize, offset: usize| -> Vec<u32> {
        (offset..facet_count)
            .step_by(step)
            .map(|id| u32::try_from(id).expect("small"))
            .collect()
    };
    let table = |step: usize, offset: usize| -> Vec<bool> {
        (0..facet_count)
            .map(|id| id >= offset && (id - offset).is_multiple_of(step))
            .collect()
    };
    SolidStyle {
        show_orientation_marker: false,
        selected: table(5, 0),
        hovered: Some(3),
        selected_facet: Some(10),
        multi_selected: ids(4, 1),
        moved: ids(3, 0),
        provisional: ids(11, 4),
        ..SolidStyle::default()
    }
}

/// The edge pass as it was before the classification: seven passes over every facet, each
/// asking [`EdgePass::draws`] of the facet's marks again.
fn old_eight_pass_edges(rasterizer: &mut SolidRasterizer, style: &SolidStyle) {
    let ranges = rasterizer.edge_ranges.clone();
    let points = rasterizer.edge_points.clone();
    let hidden = rasterizer.edge_hidden.clone();
    let marks_of = |id: u32| {
        let facet_index = id as usize;
        FacetMarks::default()
            .with(
                Mark::Selected,
                style.selected.get(facet_index).copied().unwrap_or(false),
            )
            .with(Mark::Hovered, style.hovered == Some(id))
            .with(Mark::SelectedFacet, style.selected_facet == Some(id))
            .with(Mark::MultiSelected, style.multi_selected.contains(&id))
            .with(Mark::Moved, style.moved.contains(&id))
            .with(Mark::Provisional, style.provisional.contains(&id))
    };
    for pass in EdgePass::ORDER {
        let color = match pass {
            EdgePass::Ordinary => style.edge_color,
            EdgePass::Hovered => style.hover_color,
            EdgePass::Moved => style.moved_color,
            EdgePass::MultiSelected => style.multi_selected_color,
            EdgePass::Selected => style.selected_color,
            EdgePass::SelectedFacet => style.selected_facet_color,
            EdgePass::Provisional => style.provisional_color,
        };
        for range in &ranges {
            if !pass.draws(marks_of(range.facet_id)) {
                continue;
            }
            let pts = &points[range.start..range.start + range.count];
            for (i, &a) in pts.iter().enumerate() {
                if hidden.get(range.start + i).copied().unwrap_or(false) {
                    continue;
                }
                let b = pts[(i + 1) % range.count];
                rasterizer.draw_edge(
                    (a.0, a.1),
                    (b.0, b.1),
                    color,
                    pass.width(),
                    EdgeDepth::Plane(range.plane),
                );
            }
        }
    }
}

/// The facet classification draws exactly the pixels of the seven passes, for a frame with
/// hover, selection, multi-selection, moved and provisional facets at once.
///
/// The "before" frame is computed by the reference implementation above, which keeps the old
/// predicate order; it fails if the classification drops or reorders a pass.
#[test]
fn the_facet_classification_draws_the_pixels_of_the_seven_passes() {
    let mut cache = MeshCache::default();
    let prepared = rbc_cache(&mut cache);
    let style = crowded_style(prepared.facet_centroids.len());

    let mut classified = SolidRasterizer::new(SIZE.0, SIZE.1);
    classified.render_prepared(prepared, &camera(), &style);

    let mut reference = SolidRasterizer::new(SIZE.0, SIZE.1);
    reference.fill_rings(prepared, &camera(), &style);
    old_eight_pass_edges(&mut reference, &style);

    assert_eq!(classified.color(), reference.color());
    // The frame really exercises the passes: the plain edge color and at least five
    // highlight colors are in it.
    let colors = [
        style.edge_color,
        style.hover_color,
        style.moved_color,
        style.multi_selected_color,
        style.selected_color,
        style.selected_facet_color,
        style.provisional_color,
    ];
    let (pixels, _) = classified.color().as_chunks::<4>();
    let present = colors
        .iter()
        .filter(|color| pixels.iter().any(|pixel| pixel[..3] == color[..]))
        .count();
    assert!(
        present >= 6,
        "only {present} of the 7 edge colors are drawn"
    );
}

/// The scratch buffers kept between frames (rings, labels, classes) leave nothing of an
/// earlier frame: a rasterizer that drew another style and camera first draws the same
/// picture as a fresh one.
#[test]
fn a_reused_rasterizer_draws_like_a_fresh_one() {
    let mut cache = MeshCache::default();
    let prepared = rbc_cache(&mut cache);
    let facet_count = prepared.facet_centroids.len();
    let second = SolidStyle {
        facet_labels: vec!["7".to_string(); facet_count],
        ..crowded_style(facet_count)
    };
    let first_camera = Camera::new(2.0, -0.5, 2.5, 42.0).expect("a fixed pose is a valid camera");

    let mut reused = SolidRasterizer::new(SIZE.0, SIZE.1);
    reused.render_prepared(prepared, &first_camera, &SolidStyle::default());
    reused.render_prepared(prepared, &camera(), &second);

    let mut fresh = SolidRasterizer::new(SIZE.0, SIZE.1);
    fresh.render_prepared(prepared, &camera(), &second);

    assert_eq!(reused.color(), fresh.color());
    assert_eq!(reused.pick(), fresh.pick());
    assert_eq!(reused.depth(), fresh.depth());
}
