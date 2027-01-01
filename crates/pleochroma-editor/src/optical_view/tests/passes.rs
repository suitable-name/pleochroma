use super::super::passes::{PASSES, merge_tiles, pass_extent, tile_rows};
use crate::solve_policy::design_to_gpu_planes_from_solved;
use pleochroma::{
    color::metrics::{
        OpticalImage, OpticalImageError, OpticalImageRequest, OpticalPixel, evaluate_optical_image,
    },
    geometry::tool::StoneGeometry,
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, DEFAULT_FOV_DEG},
    },
};
use pleochroma_cut_core::optimize::canonical_environment;

/// The pass size follows the frame by the longer edge, is never zero, and saturates instead of
/// wrapping at the type's edge.
#[test]
fn pass_extent_scales_the_longer_edge_and_saturates_at_the_edges() {
    assert_eq!(pass_extent(1920, 320, 1920), 320);
    assert_eq!(pass_extent(1080, 320, 1920), 180);
    assert_eq!(
        pass_extent(100, 320, 100),
        100,
        "never larger than the frame"
    );
    assert_eq!(pass_extent(0, 128, 100), 1, "never zero");
    assert_eq!(
        pass_extent(500, 0, 500),
        1,
        "a zero edge still draws one pixel"
    );
    assert_eq!(
        pass_extent(500, 128, 0),
        500,
        "a zero longest edge counts as one"
    );
    assert_eq!(
        pass_extent(u32::MAX, 320, 10),
        u32::MAX,
        "above the range saturates"
    );
}

/// The two passes are the single-sample draft and the refined four-sample pass.
#[test]
fn the_two_passes_are_a_draft_then_a_refinement() {
    assert_eq!(PASSES, [(128, 1, false), (320, 4, true)]);
}

#[test]
fn tile_rows_cut_the_frame_into_contiguous_bands() {
    assert_eq!(tile_rows(36, 3), vec![(0, 12), (12, 12), (24, 12)]);
    assert_eq!(tile_rows(10, 3), vec![(0, 4), (4, 3), (7, 3)]);
    assert_eq!(tile_rows(2, 4), vec![(0, 1), (1, 1)], "empty bands drop");
    assert_eq!(tile_rows(7, 0), vec![(0, 7)], "zero tiles is one band");
    assert_eq!(tile_rows(7, 1), vec![(0, 7)]);
    assert_eq!(tile_rows(0, 3), Vec::new(), "an empty frame has no bands");
    for (height, tiles) in [(1, 1), (5, 2), (17, 4), (36, 5), (100, 7), (9, 9), (3, 8)] {
        let bands = tile_rows(height, tiles);
        let rows: u32 = bands.iter().map(|&(_, rows)| rows).sum();
        assert_eq!(rows, height, "{height} rows in {tiles} tiles");
        let mut next = 0;
        for (first, rows) in bands {
            assert_eq!(first, next, "bands are contiguous");
            assert!(rows > 0, "every band has a row");
            next += rows;
        }
    }
}

/// An image of `width` by `height` filled with one pixel, placed at row `origin_y`.
fn filled(
    width: u32,
    height: u32,
    samples: u32,
    origin_y: u32,
    pixel: OpticalPixel,
) -> OpticalImage {
    OpticalImage {
        width,
        height,
        samples,
        fire_computed: false,
        scint_computed: false,
        energy_computed: true,
        origin: [0, origin_y],
        pixels: vec![pixel; (width * height) as usize],
        total: OpticalPixel::default(),
    }
}

#[test]
fn merge_tiles_refuses_tiles_that_do_not_form_the_frame() {
    let quiet = OpticalPixel {
        hits: 1,
        classes: [1, 0, 0, 0],
        ..OpticalPixel::default()
    };
    let top = filled(2, 1, 1, 0, quiet);
    let bottom = filled(2, 1, 1, 1, quiet);
    let merged = merge_tiles(2, 2, 1, vec![bottom, top]).expect("two rows form the frame");
    assert_eq!(merged.total.hits, 4);
    assert_eq!(merged.total.classes, [4, 0, 0, 0]);
    assert_eq!(merged.origin, [0, 0]);
    assert!(merged.pixels.iter().all(|p| p.hits == 1));

    let gap = merge_tiles(
        2,
        3,
        1,
        vec![filled(2, 1, 1, 0, quiet), filled(2, 1, 1, 2, quiet)],
    );
    assert_eq!(
        gap.unwrap_err(),
        OpticalImageError::InvalidInput,
        "a missing row"
    );
    let overlap = merge_tiles(
        2,
        2,
        1,
        vec![filled(2, 1, 1, 0, quiet), filled(2, 1, 1, 0, quiet)],
    );
    assert_eq!(
        overlap.unwrap_err(),
        OpticalImageError::InvalidInput,
        "a doubled row"
    );
    let narrow = merge_tiles(2, 1, 1, vec![filled(1, 1, 1, 0, quiet)]);
    assert_eq!(
        narrow.unwrap_err(),
        OpticalImageError::InvalidInput,
        "a narrow tile"
    );
    let sampled = merge_tiles(2, 1, 4, vec![filled(2, 1, 1, 0, quiet)]);
    assert_eq!(
        sampled.unwrap_err(),
        OpticalImageError::InvalidInput,
        "another sample count"
    );
    let mut other_layers = filled(2, 1, 1, 1, quiet);
    other_layers.scint_computed = true;
    let mixed = merge_tiles(2, 2, 1, vec![filled(2, 1, 1, 0, quiet), other_layers]);
    assert_eq!(
        mixed.unwrap_err(),
        OpticalImageError::InvalidInput,
        "another set of layers"
    );
    let shifted = merge_tiles(
        2,
        1,
        1,
        vec![OpticalImage {
            origin: [1, 0],
            ..filled(2, 1, 1, 0, quiet)
        }],
    );
    assert_eq!(
        shifted.unwrap_err(),
        OpticalImageError::InvalidInput,
        "not a row band"
    );
    let short = merge_tiles(2, 1, 1, vec![filled(2, 1, 1, 0, quiet)]);
    assert!(short.is_ok(), "one row is the frame");
    let empty = merge_tiles(0, 4, 1, Vec::new());
    assert_eq!(
        empty.unwrap_err(),
        OpticalImageError::ResourceLimit,
        "an empty pass"
    );
    let no_tiles = merge_tiles(2, 2, 1, Vec::new());
    assert_eq!(no_tiles.unwrap_err(), OpticalImageError::InvalidInput);
}

/// The total is summed in row-major order whatever order the tiles arrive in: the same fold
/// `evaluate_optical_image` performs over the whole pass.
#[test]
fn merge_tiles_sums_the_total_in_row_major_order() {
    let fire = |fire_sum_deg: f32| OpticalPixel {
        hits: 1,
        fire_sum_deg,
        ..OpticalPixel::default()
    };
    let top = OpticalImage {
        width: 2,
        height: 1,
        samples: 1,
        fire_computed: true,
        scint_computed: false,
        energy_computed: true,
        origin: [0, 0],
        pixels: vec![fire(1.0e8), fire(1.0)],
        total: OpticalPixel::default(),
    };
    let bottom = OpticalImage {
        width: 2,
        height: 1,
        samples: 1,
        fire_computed: true,
        scint_computed: false,
        energy_computed: true,
        origin: [0, 1],
        pixels: vec![fire(1.0), fire(-1.0e8)],
        total: OpticalPixel::default(),
    };
    let merged = merge_tiles(2, 2, 1, vec![bottom, top]).expect("the bands cover the frame");
    let mut expected = 0.0_f32;
    for value in [1.0e8_f32, 1.0, 1.0, -1.0e8] {
        expected += value;
    }
    assert_eq!(merged.total.fire_sum_deg.to_bits(), expected.to_bits());
    assert!(
        merged.total.fire_sum_deg == 0.0,
        "the row-major fold loses the two units, not the other order"
    );
}

/// A merged pass has its energies computed only when every tile does.
///
/// Fails when one tile without energies leaves the flag set.
#[test]
fn merge_tiles_keeps_energies_only_when_every_tile_has_them() {
    let quiet = OpticalPixel {
        hits: 1,
        energy_brilliance: 0.5,
        ..OpticalPixel::default()
    };
    let mut bare = filled(2, 1, 1, 1, quiet);
    bare.energy_computed = false;
    let merged = merge_tiles(2, 2, 1, vec![filled(2, 1, 1, 0, quiet), bare])
        .expect("two rows form the frame");
    assert!(!merged.energy_computed);

    let both = vec![filled(2, 1, 1, 0, quiet), filled(2, 1, 1, 1, quiet)];
    let merged = merge_tiles(2, 2, 1, both).expect("two rows form the frame");
    assert!(merged.energy_computed);
    // Four pixels of 0.5.
    assert_eq!(merged.total.energy_brilliance.to_bits(), 2.0_f32.to_bits());
}

/// The energies of tiles with different facets add up to those of the whole pass, bit for
/// bit, in row-major order.
///
/// Fails when the merge leaves out an energy field or sums in another order.
#[test]
fn the_energy_fields_add_up_over_tiles() {
    let session = crate::EditorSession::from_template(crate::guide::lesson_start_spec(5), 5);
    let design = &session.design;
    let solved = design.solve().expect("every template solves");
    let planes = design_to_gpu_planes_from_solved(design, &solved);
    let material = GemMaterial::diamond();
    let camera = Camera::new(0.61, 0.47, 2.4, DEFAULT_FOV_DEG).expect("a fixed pose is a camera");
    let pass = |height: u32, tile: Option<u32>| {
        evaluate_optical_image(
            &OpticalImageRequest {
                camera: &camera,
                width: 48,
                height,
                // The centre sample alone: its jitter of one half is exact in every tile.
                samples: 1,
                projection_size: tile.map(|_| [48, 36]),
                tile_origin: tile.map(|row| [0, row]),
                geometry: StoneGeometry {
                    planes: &planes,
                    tools: &[],
                },
                finishes: &[],
                material: &material,
                environment: canonical_environment(),
                want_fire: false,
                want_scintillation: false,
                pose: None,
            },
            || false,
        )
        .expect("the pass evaluates")
    };
    let whole = pass(36, None);
    let tiles = vec![pass(18, Some(0)), pass(18, Some(18))];
    // The second tile shows other facets than the first, so it has its own share to add.
    assert_ne!(tiles[0].total.classes, tiles[1].total.classes);
    assert!(tiles[1].total.energy_brilliance > 0.0 && tiles[1].total.energy_glare > 0.0);
    let merged = merge_tiles(48, 36, 1, tiles).expect("the tiles cover the frame");
    assert!(merged.energy_computed);
    assert_eq!(
        merged.total.energy_brilliance.to_bits(),
        whole.total.energy_brilliance.to_bits()
    );
    assert_eq!(
        merged.total.energy_glare.to_bits(),
        whole.total.energy_glare.to_bits()
    );
    for (index, (tile, row)) in merged.pixels.iter().zip(&whole.pixels).enumerate() {
        assert_eq!(
            tile.energy_brilliance.to_bits(),
            row.energy_brilliance.to_bits(),
            "pixel {index}"
        );
        assert_eq!(
            tile.energy_glare.to_bits(),
            row.energy_glare.to_bits(),
            "pixel {index}"
        );
    }
}

/// Tiling a pass into row bands gives the image the serial pass gives, pixel for pixel and in
/// the total.
#[test]
fn merged_tiles_equal_the_whole_pass() {
    let session = crate::EditorSession::from_template(crate::guide::lesson_start_spec(5), 5);
    let design = &session.design;
    let solved = design.solve().expect("every template solves");
    let planes = design_to_gpu_planes_from_solved(design, &solved);
    let material = GemMaterial::diamond();
    let pose = [0.61_f32, 0.47, 2.4];
    let camera =
        Camera::new(pose[0], pose[1], pose[2], DEFAULT_FOV_DEG).expect("a fixed pose is a camera");
    let geometry = StoneGeometry {
        planes: &planes,
        tools: &[],
    };
    let environment = canonical_environment();
    let (width, height, samples) = (48_u32, 36_u32, 1_u32);
    let whole = evaluate_optical_image(
        &OpticalImageRequest {
            camera: &camera,
            width,
            height,
            samples,
            projection_size: None,
            tile_origin: None,
            geometry,
            finishes: &[],
            material: &material,
            environment,
            want_fire: true,
            want_scintillation: true,
            pose: Some(pose),
        },
        || false,
    )
    .expect("the whole pass evaluates");
    let bands = tile_rows(height, 3);
    assert_eq!(bands, vec![(0, 12), (12, 12), (24, 12)]);
    let tiles: Vec<OpticalImage> = bands
        .iter()
        .map(|&(y0, rows)| {
            evaluate_optical_image(
                &OpticalImageRequest {
                    camera: &camera,
                    width,
                    height: rows,
                    samples,
                    projection_size: Some([width, height]),
                    tile_origin: Some([0, y0]),
                    geometry,
                    finishes: &[],
                    material: &material,
                    environment,
                    want_fire: true,
                    want_scintillation: true,
                    pose: Some(pose),
                },
                || false,
            )
            .expect("a tile evaluates")
        })
        .collect();
    let merged = merge_tiles(width, height, samples, tiles).expect("the tiles cover the frame");
    assert_eq!(
        (merged.width, merged.height, merged.samples),
        (width, height, samples)
    );
    assert_eq!(merged.origin, [0, 0]);
    assert!(merged.total.hits > 0, "the frame meets the stone");
    assert_eq!(merged.fire_computed, whole.fire_computed);
    assert_eq!(merged.scint_computed, whole.scint_computed);
    assert_eq!(merged.total.hits, whole.total.hits);
    assert_eq!(merged.total.classes, whole.total.classes);
    assert!(
        whole
            .pixels
            .iter()
            .any(|p| p.scint_poses == 5 && p.scint_swing > 0.0),
        "the stone scintillates"
    );
    assert_eq!(
        merged.scintillation_pct().map(f32::to_bits),
        whole.scintillation_pct().map(f32::to_bits)
    );
    assert_eq!(
        merged.total.fire_sum_deg.to_bits(),
        whole.total.fire_sum_deg.to_bits()
    );
    assert_eq!(merged.total.fire_qualified, whole.total.fire_qualified);
    assert_eq!(merged.total.fire_rejected, whole.total.fire_rejected);
    assert_same_pixels(&merged, &whole);
}

/// Every pixel of the merged tiles is the whole pass's pixel.
fn assert_same_pixels(merged: &OpticalImage, whole: &OpticalImage) {
    assert_eq!(merged.pixels.len(), whole.pixels.len());
    for (index, (tile, row)) in merged.pixels.iter().zip(&whole.pixels).enumerate() {
        assert_eq!(tile.hits, row.hits, "pixel {index} hits");
        assert_eq!(tile.classes, row.classes, "pixel {index} classes");
        assert_eq!(
            (tile.scint_poses, tile.scint_swing.to_bits()),
            (row.scint_poses, row.scint_swing.to_bits()),
            "pixel {index} scintillation"
        );
        assert_eq!(
            tile.fire_sum_deg.to_bits(),
            row.fire_sum_deg.to_bits(),
            "pixel {index} fire"
        );
        assert_eq!(
            tile.centre.entry_facet, row.centre.entry_facet,
            "pixel {index} entry facet"
        );
    }
}
