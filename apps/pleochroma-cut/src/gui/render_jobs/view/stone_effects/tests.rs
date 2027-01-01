//! What a job's effects look like on the controls, and that an untouched view gives them back.

use super::split_effects;
use crate::{
    bridge::render_thread::RenderContext,
    gui::{
        optics::c_axis::angles_to_c_axis,
        render_jobs::view::{
            capture::capture_update,
            load::{apply_exact_light, apply_to_context, look_from_job},
            session::HdrState,
            tests_view::{job_from, lit_context, show_lighting},
        },
        view_modes::EditViewMode,
    },
};
use glam::Vec3;
use pleochroma::optics::{
    birefringence::alpha_axis_from_turn,
    inclusions::{bragg::StructureSpec, spec::InclusionSpec},
    materials::GemMaterial,
};
use pleochroma_cut_core::{
    CrystalAxis, EdgeAbrasionEffects, StoneRenderEffects, StructureEffects,
};
use pleochroma_net::scene::effects::{EdgeSpec, SceneEffects};
use std::sync::Mutex;

/// A built-in material.
fn built_in(name: &str) -> GemMaterial {
    GemMaterial::by_name(name).expect("a built-in material")
}

/// Splits a copy of `material` and returns it with the effects.
fn split(
    material: &GemMaterial,
    scene: &SceneEffects,
    frosted: bool,
) -> (GemMaterial, StoneRenderEffects) {
    let mut kept = material.clone();
    let effects = split_effects(&mut kept, scene, frosted);
    (kept, effects)
}

/// The direction the Crystal Axis of `material` is shown at.
fn line_of(material: &GemMaterial) -> Vec3 {
    CrystalAxis::from_direction(material.c_axis.as_dvec3())
        .direction()
        .as_vec3()
}

fn close(value: Option<f64>, wanted: f64) -> bool {
    value.is_some_and(|value| (value - wanted).abs() < 1e-3)
}

fn fine_silk(turn_deg: Option<f32>) -> InclusionSpec {
    InclusionSpec {
        preset: "Fine Silk".to_owned(),
        density: 0.35,
        turn_deg,
        sheen: None,
        color: None,
    }
}

#[test]
fn a_job_gives_its_effects_to_the_controls() {
    let plain = SceneEffects::default();
    let sapphire = built_in("Sapphire");

    // (1) Nothing but the material's own axis.
    let (kept, effects) = split(&sapphire, &plain, false);
    assert_eq!(kept, sapphire);
    let own = CrystalAxis::from_direction(sapphire.c_axis.as_dvec3());
    assert_eq!(
        effects,
        StoneRenderEffects {
            c_axis_tilt_deg: own.tilt_deg(),
            c_axis_azimuth_deg: own.azimuth_deg(),
            ..StoneRenderEffects::default()
        }
    );

    // (2) Haze of the slider and edge rounding move into the controls.
    let hazy = sapphire
        .clone()
        .with_scattering_amount(0.5)
        .with_edge_rounding(0.01);
    let (kept, effects) = split(&hazy, &plain, true);
    assert_eq!(effects.inclusion_sigma_s.to_bits(), f64::from(0.5_f32).to_bits());
    assert_eq!(
        effects.edge_rounding_radius.to_bits(),
        f64::from(0.01_f32).to_bits()
    );
    assert!(effects.girdle_frosted);
    assert_eq!(kept.scattering_sigma_s.to_bits(), 0.0_f32.to_bits());
    assert_eq!(kept.edge_rounding_radius.to_bits(), 0.0_f32.to_bits());

    // (3) A haze of the material's own stays.
    let own_haze = sapphire.clone().with_scattering(0.5, 0.7);
    let (kept, effects) = split(&own_haze, &plain, false);
    assert_eq!(effects.inclusion_sigma_s.to_bits(), 0.0_f64.to_bits());
    assert_eq!(kept.scattering_sigma_s.to_bits(), 0.5_f32.to_bits());
    assert_eq!(kept.scattering_g.to_bits(), 0.7_f32.to_bits());

    // (4) A turned axis is shown, and the override stays off.
    let mut turned = sapphire;
    turned.c_axis = angles_to_c_axis(30.0, 120.0);
    let (_, effects) = split(&turned, &plain, false);
    assert!(close(Some(effects.c_axis_tilt_deg), 30.0));
    assert!(close(Some(effects.c_axis_azimuth_deg), 120.0));
    assert!(!effects.c_axis_override_enabled);
    assert_eq!(effects.c_axis_second_azimuth_deg, None);

}

/// The silk, the structure, the abraded edges, and the axes of biaxial and isotropic stones.
#[test]
fn a_job_gives_its_silk_structure_and_axes_to_the_controls() {
    let plain = SceneEffects::default();
    let mut turned = built_in("Sapphire");
    turned.c_axis = angles_to_c_axis(30.0, 120.0);

    // (5) and (6): the turn of the silk, from the stored axis or from the spec.
    let silk = |turn_deg| SceneEffects {
        inclusions: Some(fine_silk(turn_deg)),
        inclusion_second_axis: Some(alpha_axis_from_turn(line_of(&turned), 40.0).to_array()),
        ..SceneEffects::default()
    };
    let (_, effects) = split(&turned, &silk(None), false);
    let chosen = effects.inclusions.expect("the silk");
    assert!(close(chosen.turn_deg, 40.0), "{:?}", chosen.turn_deg);
    let (_, effects) = split(&turned, &silk(Some(15.0)), false);
    assert_eq!(effects.inclusions.and_then(|chosen| chosen.turn_deg), Some(15.0));

    // (7) Play-of-color and abraded edges.
    let structure = StructureSpec::default_for("Labradorite").expect("known structure");
    let edge = EdgeSpec {
        width: 0.02,
        alpha: 0.4,
        halo_rq_nm: 25.0,
    };
    let scene = SceneEffects {
        structure: Some(structure),
        edge,
        ..SceneEffects::default()
    };
    let (_, effects) = split(&built_in("Sapphire"), &scene, false);
    assert_eq!(effects.structure, Some(StructureEffects::from_spec(&structure)));
    assert_eq!(
        effects.edge_abrasion,
        EdgeAbrasionEffects::from_abrasion(&edge.to_abrasion())
    );
    assert_eq!(effects.inclusions, None);

    // (8) The second direction of a biaxial material.
    let mut tanzanite = built_in("Tanzanite");
    tanzanite.alpha_axis = Some(alpha_axis_from_turn(line_of(&tanzanite), 70.0));
    let (_, effects) = split(&tanzanite, &plain, false);
    assert!(
        close(effects.c_axis_second_azimuth_deg, 70.0),
        "{:?}",
        effects.c_axis_second_azimuth_deg
    );

    // (9) An isotropic material has no axis.
    let (_, effects) = split(&built_in("Diamond"), &plain, false);
    assert_eq!(effects.c_axis_tilt_deg.to_bits(), 0.0_f64.to_bits());
    assert_eq!(effects.c_axis_azimuth_deg.to_bits(), 0.0_f64.to_bits());
    assert_eq!(effects.c_axis_second_azimuth_deg, None);
}

/// Shows `job` on a context of another stone, as Load Job View does.
fn view_of(job: &pleochroma_render_jobs::RenderJobFile) -> RenderContext {
    let look = look_from_job(job, 3);
    let mut ctx = lit_context("Ruby", 2.2);
    assert!(apply_to_context(&mut ctx, 3, job, &look));
    show_lighting(&mut ctx, &look.lighting);
    apply_exact_light(&mut ctx, &look);
    ctx
}

#[test]
fn an_untouched_view_gives_the_job_back() {
    let mut source = lit_context("Sapphire", 0.3);
    source.inclusion_sigma_s = 0.5;
    source.c_axis_override = Some(angles_to_c_axis(30.0, 120.0));
    source.scene_effects.inclusions = Some(fine_silk(None));
    let (job, _) = job_from(source);
    let ctx = view_of(&job);
    assert_eq!(ctx.inclusion_sigma_s.to_bits(), 0.5_f32.to_bits());
    let held = ctx.material_override.as_ref().expect("the job's material");
    assert_eq!(held.scattering_sigma_s.to_bits(), 0.0_f32.to_bits());

    let ctx = Mutex::new(ctx);
    let first = capture_update(&ctx, &job, HdrState::Studio, EditViewMode::PathTraced, 1024)
        .expect("the view captures");
    assert_eq!(first.scene, job.scene);
    assert_eq!(first.kind, job.kind);

    {
        let mut live = RenderContext::lock(&ctx);
        live.inclusion_sigma_s = 0.0;
        live.edge_rounding_radius = 0.0;
    }
    let second = capture_update(&ctx, &job, HdrState::Studio, EditViewMode::PathTraced, 1024)
        .expect("the view captures");
    let mut material = second.scene.material;
    assert_eq!(material.scattering_sigma_s.to_bits(), 0.0_f32.to_bits());
    assert_eq!(material.edge_rounding_radius.to_bits(), 0.0_f32.to_bits());
    material.scattering_sigma_s = job.scene.material.scattering_sigma_s;
    material.edge_rounding_radius = job.scene.material.edge_rounding_radius;
    assert_eq!(material, job.scene.material);
}
