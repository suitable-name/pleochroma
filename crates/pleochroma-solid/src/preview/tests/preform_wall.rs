//! A cut that lies in a preform wall.
//!
//! End to end through the preview pipeline: the planner's facet map, the mesh the pipeline
//! builds, the pick buffer, the tables and the tint must all agree that the face is the
//! cut's. Filing the face under the preform wall (first plane wins) would leave the
//! wall id in the pick buffer, and the cut neither hovered nor selectable.

use super::*;

/// `PreformSpec::block(1.0, 1.0, 2.0)` bounds the stone at `x = 1`; the girdle tier at 90
/// degrees, index 0, mast 1.0 has the same plane.
fn wall_design() -> Design {
    wall_design_at(1.0)
}

/// [`wall_design`] with the wall and the girdle mast at `mast`. A mast the schedule's `f32`
/// plane cannot hold exactly (0.67) makes the cut plane differ from the `f64` wall by about
/// `1e-8`, so the pair is not an exact repeat and the mesh merges it as near-parallel.
fn wall_design_at(mast: f64) -> Design {
    Design::new(
        PreformSpec::block(mast, 1.0, 2.0),
        ScheduleMeta {
            gemcad_version: "GemCad 5.0".to_string(),
            gear_teeth: 96,
            gear_index_offset: 0.0,
            symmetry_order: 1,
            mirror: false,
            refractive_index: 1.54,
            headers: Vec::new(),
            footnotes: Vec::new(),
        },
        vec![rbc_tier("Wall", 90.0, &[0.0], mast)],
    )
}

/// The planning job for [`wall_design`] seen from `yaw`, with the preform tint on or off.
fn wall_job(tint_preform: bool, yaw: f32) -> PlanJob {
    wall_job_of(wall_design(), tint_preform, yaw)
}

/// The planning job for `design` seen from `yaw`.
fn wall_job_of(design: Design, tint_preform: bool, yaw: f32) -> PlanJob {
    let n_d = design.effective_refractive_index();
    let mut job = plan_job_for(Arc::new(design), BTreeSet::new(), None, n_d);
    job.size = (120, 120);
    job.camera = CameraPose {
        yaw,
        pitch: 0.45,
        distance: 6.0,
        ..PIN_CAMERA
    };
    job.tint_preform = tint_preform;
    job
}

/// A `Reproject` of the stone of `planes` that carries `preform` as its preform count.
fn counted_reproject(
    planes: &[(glam::Vec3, f32)],
    preform: usize,
    camera: CameraPose,
) -> RedrawRequest {
    RedrawRequest::Reproject {
        geometry: Arc::new(StoneGeometryBuf::from_halfspaces(planes).with_preform_planes(preform)),
        stone_generation: 0,
        camera,
        size: (120, 120),
        view_mode: ViewMode::Solid,
        gear: None,
        view_serial: ViewSerial::next(),
        overlay: None,
        echo: false,
    }
}

/// `(cut, wall, preform)`: the cut plane's id, the preform plane it coincides with, and
/// the number of preform planes.
fn wall_ids() -> (usize, usize, usize) {
    let design = wall_design();
    let solved = design.solve().expect("the tier is pinned");
    let planes = design.planes_from_solved(&solved);
    let preform = design.preform.plane_count();
    let cut = preform;
    let wall = (0..preform)
        .find(|&i| {
            (planes[i].0 - planes[cut].0).length() < 1e-6
                && (planes[i].1 - planes[cut].1).abs() < 1e-9
        })
        .expect("the cut plane lies in a preform wall");
    (cut, wall, preform)
}

/// The facet is selectable (the pick buffer holds the cut's id and never the wall's), hover
/// names the tier, the style does not tint it, and with the tint on its pixels are the same
/// as with the tint off while a real preform wall is tinted. Fails when the first plane
/// wins: the pick buffer then holds the wall id and no cut id.
#[test]
fn a_cut_in_a_preform_wall_is_picked_hovered_and_not_tinted_through_the_pipeline() {
    let (cut, wall, preform) = wall_ids();
    let cut_pick = u32::try_from(cut).expect("small") + 1;
    let wall_pick = u32::try_from(wall).expect("small") + 1;
    let mut saw_cut = false;
    let mut saw_tint = false;
    for turn in [0.0_f32, 1.0, 2.0, 3.0] {
        let yaw = std::f32::consts::FRAC_PI_2.mul_add(turn, 0.6);
        let mut tinted = PreviewPipeline::new();
        let frame = tinted.replan(wall_job(true, yaw)).expect("planned");
        let tinted_color = tinted.solid_rgba().to_vec();
        let mut untinted = PreviewPipeline::new();
        untinted.replan(wall_job(false, yaw)).expect("planned");
        let untinted_color = untinted.solid_rgba().to_vec();

        assert_eq!(
            frame.tables.facet_tier[cut],
            Some(0),
            "selectable as the tier"
        );
        assert!(
            frame.tables.hover_text[cut].contains("Wall"),
            "hover names the tier: {}",
            frame.tables.hover_text[cut]
        );
        let style = tinted.memory().style();
        assert!(!style.preform_facets.get(cut).copied().unwrap_or(false));
        assert!(style.preform_facets.get(wall).copied().unwrap_or(false));

        let pick = frame.pick.pick();
        assert!(
            !pick.contains(&wall_pick),
            "the wall id is never drawn (yaw {yaw})"
        );
        let same = |i: usize| tinted_color[4 * i..4 * i + 4] == untinted_color[4 * i..4 * i + 4];
        saw_tint |= pick.iter().enumerate().any(|(i, &id)| {
            id != 0 && usize::try_from(id - 1).is_ok_and(|facet| facet < preform) && !same(i)
        });
        let cut_pixels: Vec<usize> = pick
            .iter()
            .enumerate()
            .filter_map(|(i, &id)| (id == cut_pick).then_some(i))
            .collect();
        if cut_pixels.is_empty() {
            continue;
        }
        saw_cut = true;
        assert!(
            cut_pixels.iter().all(|&i| same(i)),
            "the cut's pixels are not tinted (yaw {yaw})"
        );

        // A camera follow keeps the cut: the pipeline's own stone and a `Reproject` that
        // carries the real count both draw it as the cut.
        let camera = CameraPose {
            yaw,
            pitch: 0.45,
            distance: 6.0,
            ..PIN_CAMERA
        };
        let moved = tinted
            .reproject(camera, (120, 120), ViewMode::Solid, None)
            .expect("reprojected");
        assert!(moved.pick.pick().contains(&cut_pick));
        let planes = remembered_planes(&tinted);
        let counted = tinted
            .render(counted_reproject(&planes, preform, camera))
            .expect("reprojected");
        assert!(
            counted.pick.pick().contains(&cut_pick),
            "the carried count draws the cut"
        );
        assert_eq!(
            tinted
                .memory()
                .geometry()
                .expect("held")
                .preform_plane_count,
            preform
        );
    }
    assert!(
        saw_cut,
        "some yaw shows the cut's face, filed under the cut"
    );
    assert!(
        saw_tint,
        "the tint is live: a preform wall pixel differs with it on"
    );
}

/// The same through the pipeline for a wall at mast 0.67, the way a real design meets it:
/// the cut plane's offset is the `f32` rounding of the wall's, so the face reaches the mesh's
/// near-parallel merge and not its exact-repeat test. Fails when that merge files the face
/// under the wall (the pick buffer then holds the wall id and never the cut's).
#[test]
fn a_cut_in_a_wall_at_a_rounded_mast_is_the_cuts_through_the_pipeline() {
    let mast = 0.67;
    let design = wall_design_at(mast);
    let solved = design.solve().expect("the tier is pinned");
    let planes = design.planes_from_solved(&solved);
    let preform = design.preform.plane_count();
    let cut = preform;
    let wall = (0..preform)
        .find(|&i| {
            (planes[i].0 - planes[cut].0).length() < 1e-6
                && (planes[i].1 - planes[cut].1).abs() < 1e-6
        })
        .expect("the cut plane lies in a preform wall");
    assert!(
        (planes[wall].1 - planes[cut].1).abs() > 1e-9 * mast,
        "not an exact repeat of the wall"
    );
    let cut_pick = u32::try_from(cut).expect("small") + 1;
    let wall_pick = u32::try_from(wall).expect("small") + 1;
    let mut saw_cut = false;
    for turn in [0.0_f32, 1.0, 2.0, 3.0] {
        let yaw = std::f32::consts::FRAC_PI_2.mul_add(turn, 0.6);
        let mut pipeline = PreviewPipeline::new();
        let frame = pipeline
            .replan(wall_job_of(wall_design_at(mast), true, yaw))
            .expect("planned");
        assert_eq!(frame.tables.facet_tier[cut], Some(0));
        assert!(frame.tables.hover_text[cut].contains("Wall"));
        let style = pipeline.memory().style();
        assert!(!style.preform_facets.get(cut).copied().unwrap_or(false));
        assert!(style.preform_facets.get(wall).copied().unwrap_or(false));
        let pick = frame.pick.pick();
        assert!(!pick.contains(&wall_pick), "the wall id is never drawn");
        saw_cut |= pick.contains(&cut_pick);
    }
    assert!(saw_cut, "some yaw shows the cut's face");
}

/// A `Reproject` that carries another preform count is another stone (the mesh differs);
/// one that carries the same count keeps the held stone. A count of 0 is a count like any
/// other: it is a different stone, not "unknown".
#[test]
fn a_reproject_with_another_preform_count_is_another_stone() {
    let (_, _, preform) = wall_ids();
    let mut pipeline = PreviewPipeline::new();
    pipeline.replan(wall_job(true, 0.6)).expect("planned");
    let planes = remembered_planes(&pipeline);
    let camera = CameraPose {
        yaw: 0.6,
        pitch: 0.45,
        distance: 6.0,
        ..PIN_CAMERA
    };
    let held = |pipeline: &PreviewPipeline| {
        pipeline
            .memory()
            .geometry()
            .expect("held")
            .preform_plane_count
    };

    pipeline
        .render(counted_reproject(&planes, preform, camera))
        .expect("reprojected");
    assert_eq!(held(&pipeline), preform, "the same count keeps the stone");

    for other in [preform - 1, 0] {
        pipeline
            .render(counted_reproject(&planes, other, camera))
            .expect("reprojected");
        assert_eq!(held(&pipeline), other, "count {other} is another stone");
        pipeline
            .render(counted_reproject(&planes, preform, camera))
            .expect("reprojected");
        assert_eq!(held(&pipeline), preform);
    }
}
