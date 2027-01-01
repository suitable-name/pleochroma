//! The view's figures follow the head and the table-up pose, say how
//! they were measured, and equal the desktop's call.

use pleochroma_cut_core::Design;

use super::*;

/// The template diamond under the Grading tray at `pitch`, with a head of `head` degrees.
fn tray_spec(pitch: f32, head: f32) -> (SceneSpec, Vec<GpuFacetPlane>) {
    let (mut spec, planes) = scene_of(&template_design(1), MaterialSpec::catalogue("Diamond"));
    spec.lighting.preset_index = LightingPreset::IsoHemisphere.index();
    spec.lighting.head_shadow_deg = head;
    spec.camera.pitch = pitch;
    (spec, planes)
}

fn view(spec: &SceneSpec) -> MetricsResultData {
    metrics_of(run_metrics(&mut None, &MetricsParams::from_scene(spec)))
}

/// The head of the scene reaches the figures: two heads give two Brilliances, and the
/// result names its head; a head that is off is none. Fails when the request drops the
/// angle or the Worker scores with the preset's own.
#[test]
fn the_view_figures_follow_the_head_slider() {
    let at = |head| view(&tray_spec(FACE_UP_PITCH, head).0);
    let narrow = at(10.0);
    let wide = at(30.0);
    assert_ne!(
        narrow.brilliance_pct.to_bits(),
        wide.brilliance_pct.to_bits()
    );
    assert_eq!(narrow.head_deg, Some(10.0));
    assert_eq!(wide.head_deg, Some(30.0));

    let off = at(0.0);
    assert_eq!(off.head_deg, None);
    // A measured zero, not an absence: the budget is there and the head takes nothing.
    let budget = off.budget.expect("the Grading tray splits the light");
    assert_eq!(budget.head_shadow_pct.to_bits(), 0.0_f32.to_bits());
}

/// A view within half a degree of table-up is rated at the pose of the ratings; a degree off
/// it is not. Fails when the Worker rates the camera's own pose, or snaps a tilted one.
#[test]
fn a_table_up_view_is_rated_at_the_ratings_pose() {
    let (mut spec, _) = tray_spec(FACE_UP_PITCH, 16.0);
    spec.camera.yaw = 0.7;
    let turned = view(&spec);
    spec.camera.yaw = 0.0;
    let straight = view(&spec);
    assert!(turned.table_up && straight.table_up);
    assert_eq!(turned, straight);

    spec.camera.pitch = FACE_UP_PITCH - 1.0_f32.to_radians();
    assert!(!view(&spec).table_up);
}

#[test]
fn the_tilt_note_names_the_rated_motion() {
    assert_eq!(
        tilt_lighting_note(),
        "Scored under the Grading tray with a 16\u{b0} head shadow, the stone rocked under a \
         light that stays with you, as Optimize and the desktop are. Your lighting, light \
         position and HDR map do not change these curves."
    );
}

#[test]
fn every_variant_has_its_label() {
    let preset = |preset: LightingPreset| ScoredUnder::Preset(preset.index());
    assert_eq!(
        preset(LightingPreset::IsoHemisphere).label(None),
        "the grading tray"
    );
    assert_eq!(preset(LightingPreset::Aset).label(None), "the grading tray");
    assert_eq!(
        preset(LightingPreset::LightTent).label(Some("loft.hdr")),
        "Light Tent"
    );
    assert_eq!(ScoredUnder::HdrMap(3).label(Some("loft.hdr")), "loft.hdr");
    assert_eq!(ScoredUnder::HdrMap(3).label(None), "the HDR map");
}

/// Every group of the Worker's result is the desktop call's: table-up and tilted, the head
/// off and at an angle that is no rung of the ladder, flat and with tools.
#[test]
fn the_worker_and_a_direct_call_agree_bit_for_bit() {
    let carved = Design::concave_fixture();
    let solved = carved.solve().expect("the fixture pins every mast");
    let carved_planes = design_to_gpu_planes_from_solved(&carved, &solved);
    let tools = carved.tools_for_scoring(&carved.planes_from_solved(&solved));
    assert!(!tools.is_empty(), "the fixture has tools");

    let material = GemMaterial::diamond();
    let mut ran = 0;
    for (pitch, head) in [(FACE_UP_PITCH, 16.0), (0.9, 16.0), (0.9, 0.0), (0.9, 23.0)] {
        let (mut spec, flat_planes) = tray_spec(pitch, head);
        spec.finishes = FinishSpec::AllPolished;
        for (planes, tools) in [(&flat_planes, &[][..]), (&carved_planes, &tools[..])] {
            spec.planes = planes_to_data(planes);
            let params = MetricsParams::from_scene(&spec);
            let got = metrics_of(run_metrics_with_geometry(&mut None, &params, None, tools));
            let yaw = if got.table_up { 0.0 } else { spec.camera.yaw };
            let direct = evaluate_gem_optical_metrics_finished(
                FinishedStone::polished(StoneGeometry { planes, tools }),
                &material,
                yaw,
                pitch,
                LightingPreset::IsoHemisphere
                    .studio(1.0, 0.84, 0.93)
                    .with_head_shadow(head),
            );
            assert_eq!(got.head_deg, (head > 0.0).then_some(head));
            assert_eq!(result_bits(&got), metric_bits(&direct));
            assert_eq!(got.measurement, MeasurementData::Measured);
            assert_eq!(
                got.active_energy.map(ActiveEnergyData::to_energy),
                direct.active_energy
            );
            assert_eq!(got.budget.map(LightBudgetData::to_budget), direct.budget);
            assert_eq!(
                got.appearance.map(FaceAppearanceData::to_appearance),
                direct.appearance
            );
            assert_eq!(got.ladder.map(HeadLadderData::to_ladder), direct.ladder);
            assert!(got.budget.is_some() && got.ladder.is_some());
            assert_eq!(got.fire_measured, direct.fire_measured);
            assert_eq!(
                got.scintillation_measured,
                direct.fire_and_scintillation_measured
            );
            ran += 1;
        }
    }
    assert_eq!(ran, 8);
}

/// A map without light after a good result reads as a missing reference with no group,
/// a map the Worker does not hold falls back to the preset, and a rig has no budget.
#[test]
fn incompatible_or_unavailable_data_cannot_be_measured() {
    let (mut spec, _) = tray_spec(0.9, 16.0);
    spec.hdr_id = Some(9);
    let params = MetricsParams::from_scene(&spec);
    let mut cache = None;
    let mut score = |held: Option<(u64, &EnvironmentMap)>| {
        metrics_of(run_metrics_with_map(&mut cache, &params, held))
    };

    let fallback = score(None);
    assert_eq!(
        fallback.scored_under,
        ScoredUnder::Preset(LightingPreset::IsoHemisphere.index())
    );
    assert_eq!(fallback.head_deg, Some(16.0));
    assert!(fallback.budget.is_some());
    // The fallback is the preset's view, that of a request without a map.
    let (plain, _) = tray_spec(0.9, 16.0);
    assert_eq!(fallback, view(&plain));

    let dark = EnvironmentMap::uniform(4, 2, [0.0; 3]);
    let none = score(Some((9, &dark)));
    assert_eq!(
        none.measurement,
        MeasurementData::Unavailable(ObservationReason::MissingReference)
    );
    assert_eq!(none.head_deg, None, "a map has no head");
    assert!(none.active_energy.is_none() && none.budget.is_none());
    assert!(none.appearance.is_none() && none.ladder.is_none());
    assert!(none.aset.is_none());
    assert_eq!(
        none.measurement.absence_text(),
        Some("this lighting gives white paper no light")
    );

    spec.hdr_id = None;
    spec.lighting.preset_index = LightingPreset::RingLights.index();
    let rig = view(&spec);
    assert!(rig.active_energy.is_some() && rig.budget.is_none());
}
