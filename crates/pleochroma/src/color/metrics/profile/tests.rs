use super::{
    angular_profile_figures_prepared, evaluate_angular_profile,
    evaluate_angular_profile_at_azimuth, evaluate_angular_profile_at_azimuth_finished,
    evaluate_angular_profile_at_azimuth_finished_stepped, evaluate_angular_profile_at_azimuth_geom,
    evaluate_angular_profile_at_azimuth_geom_stepped, evaluate_angular_profile_finished,
    evaluate_angular_profile_finished_stepped, evaluate_angular_profile_geom,
    evaluate_angular_profile_geom_stepped, evaluate_full_axis_profile_at_azimuth_finished_threaded,
};
use crate::{
    color::metrics::{
        FinishedStone, Head, MetricsWanted, PROFILE_ANGLES_DEG, PoseFrame, Sky,
        canonical_environment, evaluate_all_axes_profiles, evaluate_gem_optical_metrics_core_observed,
        ledger::{metric_sky, poses_on_this_thread},
        prepared::{PREPARES, PreparedEval},
    },
    geometry::{
        cuts::StandardGemCuts,
        girdle_facet_finishes,
        tool::{StoneGeometry, ToolPrimitive},
    },
    optics::{
        materials::GemMaterial,
        raytracer::{EnvironmentSource, FacetFinish, LightingPreset, camera::FACE_UP_PITCH},
    },
};
use glam::Vec3;

/// One call of the per-axis family traces the 181 poses of its axis, and index 90 has the
/// same bits whatever the azimuth, those of index 90 of the all-axes family. Fails when the
/// pole is traced at the axis's own yaw, or a pose is traced twice.
#[test]
fn a_per_axis_call_traces_its_181_poses() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let stone = FinishedStone::polished(StoneGeometry::planes_only(&planes));
    let at = |azimuth: f32| {
        let before = poses_on_this_thread();
        let curves = evaluate_full_axis_profile_at_azimuth_finished_threaded(
            stone,
            &material,
            azimuth,
            Some(1),
        );
        assert_eq!(poses_on_this_thread() - before, 181, "azimuth {azimuth}");
        [curves.0[90], curves.1[90], curves.2[90]].map(f32::to_bits)
    };
    let first = at(0.0);
    assert_eq!(first, at(45.0));
    let all = evaluate_all_axes_profiles(&planes, &material);
    for axis in &all {
        let pole = [axis.brilliance[90], axis.extinction[90], axis.windowing[90]];
        assert_eq!(pole.map(f32::to_bits), first);
    }
}

type CompactCurves = ([f32; 19], [f32; 19], [f32; 19]);

fn compact_bits(curves: &CompactCurves) -> [[u32; 19]; 3] {
    [
        curves.0.map(f32::to_bits),
        curves.1.map(f32::to_bits),
        curves.2.map(f32::to_bits),
    ]
}

fn compact_entry(curves: &CompactCurves, slot: usize) -> [u32; 3] {
    [curves.0[slot], curves.1[slot], curves.2[slot]].map(f32::to_bits)
}

fn pose_entry(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    yaw: f32,
    pitch: f32,
    environment: EnvironmentSource<'_>,
) -> [u32; 3] {
    let pose =
        evaluate_gem_optical_metrics_core_observed(stone, material, yaw, pitch, environment);
    let shown = pose.into_display();
    [shown.brilliance_pct, shown.extinction_pct, shown.windowing_pct].map(f32::to_bits)
}

const fn ring_lights() -> EnvironmentSource<'static> {
    LightingPreset::RingLights.studio(1.0, 0.85, 0.95)
}

/// The compact profile takes the 19 elevation poses in order. The pose entry point supplies
/// the expected figures independently of the profile sampler.
#[test]
fn the_compact_profile_is_19_poses_and_ends_on_the_rating_pose() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let stone = FinishedStone::polished(StoneGeometry::planes_only(&planes));
    let yaw = 0.7;
    let before = poses_on_this_thread();
    let profile = evaluate_angular_profile_at_azimuth(&planes, &material, yaw, ring_lights());
    assert_eq!(poses_on_this_thread() - before, 19);

    let mut differs_under_standard = false;
    for slot in 0_u8..19 {
        let pitch_deg = 5.0 * f32::from(slot);
        let index = usize::from(slot);
        assert_eq!(PROFILE_ANGLES_DEG[index].to_bits(), pitch_deg.to_bits());
        let (pose_yaw, pitch) = if slot == 18 {
            (0.0, FACE_UP_PITCH)
        } else {
            (yaw, pitch_deg.to_radians())
        };
        let observed = compact_entry(&profile, index);
        assert_eq!(
            observed,
            pose_entry(stone, &material, pose_yaw, pitch, ring_lights()),
            "elevation {pitch_deg} degrees"
        );
        differs_under_standard |= observed
            != pose_entry(stone, &material, pose_yaw, pitch, canonical_environment());
    }

    assert!(
        (1..18).any(|slot| compact_entry(&profile, slot) != compact_entry(&profile, 0)),
        "the lit fixture has a nonconstant curve"
    );
    assert!(
        differs_under_standard,
        "using the Standard instead of the Ring Lights must change a measured pose"
    );
}

/// The request probe checks the actual pose sequence even when two poses could report the same
/// figures. Use a reduced test grid here since the public path checks the figures at full size.
#[test]
fn the_compact_profile_requests_each_pose_in_order() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let stone = FinishedStone::polished(StoneGeometry::planes_only(&planes));
    let eval = PreparedEval::new_finished(stone, &material).expect("the fixture has planes");
    let yaw = 0.7;
    let sky = Sky::standard();
    let count = angular_profile_figures_prepared(
        eval.stone(),
        &eval,
        yaw,
        8,
        &sky,
        Head::soft(16.0),
        MetricsWanted::CONSUMED_ONLY,
    )
    .count();
    assert_eq!(count, 19);
    let requests = eval.pose_probe().requests();
    assert_eq!(requests.len(), 19);
    for slot in 0_u8..18 {
        let pitch = (5.0 * f32::from(slot)).to_radians();
        assert_eq!(
            requests[usize::from(slot)],
            PoseFrame::of(yaw, pitch),
            "slot {slot}"
        );
    }
    assert_eq!(requests[18], PoseFrame::of(0.0, FACE_UP_PITCH));
}

/// Check the zero-azimuth wrappers and the planes, geometry and finished forms on the same
/// measured stone. The machined groove makes dropping the tools observable.
#[test]
fn the_compact_profile_wrappers_keep_yaw_and_tools() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let light = ring_lights();
    let planar = evaluate_angular_profile(&planes, &material, light);
    assert_eq!(
        compact_bits(&planar),
        compact_bits(&evaluate_angular_profile_at_azimuth(
            &planes, &material, 0.0, light,
        ))
    );

    let tools = [ToolPrimitive::cylinder(
        Vec3::new(0.0, 0.44, 0.0),
        Vec3::X,
        0.3,
        2.0,
    )];
    let geom = StoneGeometry {
        planes: &planes,
        tools: &tools,
    };
    let grooved = evaluate_angular_profile_geom(geom, &material, light);
    let grooved_bits = compact_bits(&grooved);
    assert_ne!(
        grooved_bits,
        compact_bits(&planar),
        "the groove affects the profile"
    );
    let polished = vec![FacetFinish::Polished; planes.len() + tools.len()];
    let stone = FinishedStone::new(geom, &polished);
    assert_eq!(
        grooved_bits,
        compact_bits(&evaluate_angular_profile_finished(stone, &material, light))
    );
    let zero = evaluate_angular_profile_finished_stepped(stone, &material, light, &mut || true)
        .expect("an agreeing hook completes");
    assert_eq!(grooved_bits, compact_bits(&zero));

    let at_yaw = evaluate_angular_profile_at_azimuth_geom(geom, &material, 0.7, light);
    assert_eq!(
        compact_bits(&at_yaw),
        compact_bits(&evaluate_angular_profile_at_azimuth_finished(
            stone, &material, 0.7, light,
        ))
    );
    assert_ne!(
        compact_bits(&at_yaw),
        grooved_bits,
        "off-axis yaw changes the grooved profile"
    );
}

/// A frosted profile measures the finished stone and stays reproducible in both entry modes.
#[test]
fn the_frosted_compact_profile_agrees_with_the_finished_pose() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let geom = StoneGeometry::planes_only(&planes);
    let finishes = girdle_facet_finishes(&planes);
    assert!(finishes.contains(&FacetFinish::Frosted));
    let stone = FinishedStone::new(geom, &finishes);
    let light = ring_lights();

    let frosted = evaluate_angular_profile_at_azimuth_finished(stone, &material, 0.7, light);
    let polished = evaluate_angular_profile_at_azimuth_geom(geom, &material, 0.7, light);
    assert_ne!(compact_bits(&frosted), compact_bits(&polished));
    let stepped =
        evaluate_angular_profile_at_azimuth_finished_stepped(stone, &material, 0.7, light, &mut || {
            true
        })
        .expect("an agreeing hook completes");
    assert_eq!(compact_bits(&frosted), compact_bits(&stepped));

    for (slot, (yaw, pitch)) in [(6, (0.7, 30.0_f32.to_radians())), (18, (0.0, FACE_UP_PITCH))] {
        assert_eq!(
            compact_entry(&frosted, slot),
            pose_entry(stone, &material, yaw, pitch, light),
            "frosted slot {slot}"
        );
    }
}

/// Each hook runs before its own trace, including the canonical pole.
#[test]
fn the_stepped_profile_equals_the_plain_profile() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let geom = StoneGeometry::planes_only(&planes);
    let plain = evaluate_angular_profile_at_azimuth_geom(geom, &material, 0.7, ring_lights());
    let before = poses_on_this_thread();
    let mut asked = 0;
    let stepped = evaluate_angular_profile_at_azimuth_geom_stepped(
        geom,
        &material,
        0.7,
        ring_lights(),
        &mut || {
            assert_eq!(poses_on_this_thread() - before, asked, "hook before trace");
            asked += 1;
            true
        },
    )
    .expect("an agreeing hook completes");

    assert_eq!(asked, 19);
    assert_eq!(poses_on_this_thread() - before, 19);
    assert_eq!(compact_bits(&plain), compact_bits(&stepped));
}

#[test]
fn a_refusing_hook_stops_the_profile_sweep() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let geom = StoneGeometry::planes_only(&planes);
    let before = poses_on_this_thread();
    let mut asked = 0;
    let rejected = evaluate_angular_profile_geom_stepped(geom, &material, ring_lights(), &mut || {
        assert_eq!(poses_on_this_thread() - before, asked, "hook before trace");
        asked += 1;
        asked < 5
    });
    assert!(rejected.is_none());
    assert_eq!(asked, 5);
    assert_eq!(poses_on_this_thread() - before, 4);
}

#[test]
fn a_profile_without_white_paper_traces_nothing() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let light = LightingPreset::UvLamp365.studio(1.0, 0.85, 0.95);
    let geom = StoneGeometry::planes_only(&planes);
    assert!(metric_sky(&light).is_none());
    let before = poses_on_this_thread();
    let prepared = PREPARES.with(std::cell::Cell::get);
    let plain = evaluate_angular_profile_at_azimuth(&planes, &material, 0.3, light);
    let mut asked = 0;
    let stepped = evaluate_angular_profile_geom_stepped(geom, &material, light, &mut || {
        asked += 1;
        true
    })
    .expect("an agreeing hook completes");
    assert_eq!(asked, 19);
    let display = pose_entry(FinishedStone::polished(geom), &material, 0.3, 0.4, light);
    assert_eq!(display, [85.0_f32, 5.0, 5.0].map(f32::to_bits));
    assert_eq!(compact_bits(&plain), display.map(|value| [value; 19]));
    assert_eq!(compact_bits(&stepped), display.map(|value| [value; 19]));
    assert_eq!(poses_on_this_thread(), before);
    assert_eq!(PREPARES.with(std::cell::Cell::get), prepared);
}

