//! Actual tool geometry reaches the tracer, rather than only a capability flag, and so does
//! the light of the built scene.
use super::{RenderView, scene};
use crate::{
    app_state::AppState,
    design_props::set_lighting,
    design_state::{begin_solve, install, run_solve},
    platform_mock::MockPlatform,
    viewport::RESET_VIEW,
};
use glam::Vec3;
use pleochroma::{
    optics::raytracer::LightingPreset,
    renderer::frame_scene::{PixelPartition, SampleRange},
};
use pleochroma_cut_core::{
    design::{ConcaveTier, ConcaveTool, ToolMotion},
    templates::TEMPLATES,
};
use pleochroma_editor::EditorSession;
use pleochroma_web_core::{render::handle_trace_chunk, scene::GeometrySceneSpec};
use std::sync::{Arc, atomic::AtomicBool};

/// The axis of the light the backends draw for the state's scene, after checking that both
/// frame accessors of the built scene carry the same one.
fn drawn_axis(state: &AppState) -> Vec3 {
    let view = RenderView {
        width: 16,
        height: 12,
    };
    let prepared = scene::prepare(state, view).expect("a solved design prepares");
    let built = GeometrySceneSpec {
        scene: prepared.key.spec.clone(),
        tools: prepared.key.tools.clone(),
    }
    .build(prepared.hdr)
    .expect("builds");
    let axis = built.frame_scene().environment.sky_axis();
    assert_eq!(built.ray_frame_scene().environment.sky_axis(), axis);
    axis
}

/// The unit direction from the stone to the eye of the Solid view's orbit, written from the
/// orbit's definition.
fn to_the_eye(state: &AppState) -> Vec3 {
    let pose = state.viewport.camera;
    Vec3::new(
        pose.pitch.cos() * pose.yaw.sin(),
        pose.pitch.sin(),
        pose.pitch.cos() * pose.yaw.cos(),
    )
}

/// The phone draws the web core's description, turned for its own camera. The camera
/// is moved by the viewport's own orbit and reset. Fails if the phone's scene keeps the light
/// over the table under a viewer lighting, keeps the axis of an earlier camera, or turns a
/// light that describes a room.
#[test]
fn the_phone_draws_the_web_cores_lighting() {
    let mut state = AppState::new(Arc::new(MockPlatform::default()));
    let template = &TEMPLATES[0];
    state.session = EditorSession::from_template(
        template.fresh_spec(template.default_material_selection()),
        1,
    );
    let job = begin_solve(&mut state).unwrap();
    let answer = run_solve(&job, &AtomicBool::new(false));
    install(
        &mut state,
        job.generation,
        answer,
        std::time::Duration::ZERO,
    );
    state.viewport.camera.yaw = 0.6;
    state.viewport.camera.pitch = std::f32::consts::FRAC_PI_2 - 40.0_f32.to_radians();

    for preset in [LightingPreset::IsoHemisphere, LightingPreset::Aset] {
        set_lighting(&mut state, preset.label()).expect("offered");
        let tilted = drawn_axis(&state);
        assert!((tilted - to_the_eye(&state)).length() < 1e-6, "{preset:?}");
        assert!((tilted - Vec3::Y).length() > 0.5, "{preset:?}: premise");

        let before = state.viewport.camera;
        state.viewport.orbit(30.0, 30.0);
        assert_ne!(state.viewport.camera, before, "premise: the orbit moved");
        let orbited = drawn_axis(&state);
        assert!((orbited - to_the_eye(&state)).length() < 1e-6, "{preset:?}");
        assert!((orbited - tilted).length() > 1e-3, "{preset:?}");

        state.viewport.set_standard_view(RESET_VIEW);
        let reset = drawn_axis(&state);
        assert!((reset - to_the_eye(&state)).length() < 1e-6, "{preset:?}");
        state.viewport.camera = before;
    }
    set_lighting(&mut state, LightingPreset::LightTent.label()).expect("offered");
    assert_eq!(drawn_axis(&state), Vec3::Y);
}

#[test]
fn concave_scene_traces_the_resolved_tools_and_tool_changes_change_identity() {
    let mut state = AppState::new(Arc::new(MockPlatform::default()));
    let template = &TEMPLATES[0];
    state.session = EditorSession::from_template(
        template.fresh_spec(template.default_material_selection()),
        1,
    );
    state.session.design.concave_tiers.push(ConcaveTier {
        name: "Dimple".into(),
        // A crown-side facet angle; the rule is 0 < |angle| < 90, so 0 cannot render.
        angle_deg: 40.0,
        indices: vec![0.0],
        instructions: String::new(),
        tool: ConcaveTool::Sphere,
        tool_azimuth_deg: 0.0,
        displacement: [0.0; 3],
        diameter_ratio: 0.8,
        tool_angle_deg: None,
        motion: ToolMotion::Plunge,
    });
    let job = begin_solve(&mut state).unwrap();
    let answer = run_solve(&job, &AtomicBool::new(false));
    install(
        &mut state,
        job.generation,
        answer,
        std::time::Duration::ZERO,
    );
    let view = RenderView {
        width: 16,
        height: 12,
    };
    let prepared = scene::prepare(&state, view).unwrap();
    assert_ne!(
        prepared.key.tools,
        [] as [pleochroma::geometry::tool::ToolPrimitive; 0]
    );
    // A catalogue material has no physics recipe, so there is nothing to fluoresce from.
    assert_eq!(
        prepared.key.customs,
        [] as [pleochroma_web_core::scene::CustomMaterialSpec; 0]
    );
    let geometry = GeometrySceneSpec {
        scene: prepared.key.spec.clone(),
        tools: prepared.key.tools.clone(),
    };
    let built = geometry.build(prepared.hdr).unwrap();
    let whole_frame = PixelPartition {
        first_pixel: 0,
        stride: 1,
    };
    let samples = SampleRange {
        offset: 0,
        count: 4,
    };
    let expected = pleochroma::renderer::cpu_frame::trace_pixels_interleaved_geom(
        &built.frame_scene(),
        &geometry.tools,
        built.fluorescence(),
        built.plane_soa(),
        whole_frame,
        samples,
    )
    .expect("a valid frame");
    assert_eq!(
        handle_trace_chunk(&built, built.plane_soa(), 0, 1, 0, 4),
        Ok(expected.clone())
    );
    let without_tools = pleochroma::renderer::cpu_frame::trace_pixels_interleaved_geom(
        &built.frame_scene(),
        &[],
        built.fluorescence(),
        built.plane_soa(),
        whole_frame,
        samples,
    )
    .expect("a valid frame");
    assert_ne!(
        expected, without_tools,
        "a concave render must differ from the uncut hull"
    );
    state.session.design.concave_tiers[0].diameter_ratio = 0.6;
    let changed = scene::prepare(&state, view).unwrap();
    assert_ne!(changed.key, prepared.key);
}
