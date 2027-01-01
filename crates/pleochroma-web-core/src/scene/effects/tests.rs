//! The browser's effects record: round trips, validation, and that it changes the traced scene
//! only when set.

use super::*;

/// The facet word cap is the plane cap of the net crate's scene (a facet word needs a
/// plane), which this crate cannot depend on: both numbers are read from the source text, so
/// the two constants cannot drift apart unnoticed.
#[test]
fn the_facet_word_cap_is_the_net_crates_plane_cap() {
    let net = include_str!("../../../../pleochroma-net/src/scene/mod.rs");
    let stated = net
        .lines()
        .find_map(|line| line.trim().strip_prefix("pub const MAX_PLANES: usize = "))
        .and_then(|rest| {
            rest.trim_end_matches(';')
                .replace('_', "")
                .parse::<usize>()
                .ok()
        })
        .expect("the net crate declares MAX_PLANES");
    assert_eq!(MAX_FACET_SURFACES, stated);
}

use crate::{
    render::handle_trace_chunk,
    scene::{CameraSpec, FinishSpec, LightingSpec, MaterialSpec, SceneSpec, planes_to_data},
};
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{
        inclusions::bragg::{DEFAULT_SEED, StructurePattern},
        raytracer::{LightingPreset, surface::PolishPreset},
    },
    render_setup::Backdrop,
};

fn scene(material: &str) -> OwnedScene {
    OwnedScene::build(
        &SceneSpec {
            planes: planes_to_data(&StandardGemCuts::standard_round_brilliant()),
            finishes: FinishSpec::AllPolished,
            material: MaterialSpec::catalogue(material),
            camera: CameraSpec {
                yaw: 0.35,
                pitch: 0.28,
                distance: 5.0,
            },
            lighting: LightingSpec::new(
                LightingPreset::LightTent,
                1.0,
                0.4,
                0.35,
                Backdrop::Grey,
                16.0,
            ),
            max_bounces: 6,
            width: 16,
            height: 16,
            hdr_id: None,
        },
        None,
    )
    .expect("fixture scene builds")
}

fn silk() -> InclusionSpec {
    InclusionSpec {
        preset: "Fine Silk".to_owned(),
        density: 1.0,
        turn_deg: None,
        sheen: None,
        color: None,
    }
}

fn busy() -> EffectsSpec {
    EffectsSpec {
        inclusions: Some(silk()),
        inclusion_second_axis: Some([1.0, 0.0, 0.0]),
        structure: Some(StructureSpec {
            pattern: StructurePattern::Harlequin,
            seed: DEFAULT_SEED,
            size: None,
            color_low_nm: 440.0,
            color_high_nm: 680.0,
            purity: 0.05,
            coverage: 0.8,
        }),
        facet_surfaces: vec![
            FacetSurface::from_preset(PolishPreset::Commercial, 0.3).packed(),
            FacetSurface::ground(0.45, 1.0).packed(),
        ],
        machine: MachineSpec {
            arm_offset_deg: 10.0,
            lap_radius_mm: 125.0,
            mast_distance_mm: 40.0,
            sweep_inner_mm: 50.0,
            sweep_outer_mm: 100.0,
        },
        edge: EdgeSpec {
            width: 0.02,
            alpha: 0.3,
            halo_rq_nm: 8.0,
        },
    }
}

fn trace(scene: &OwnedScene) -> Vec<Vec3> {
    handle_trace_chunk(scene, scene.plane_soa(), 0, 1, 0, 4).expect("a valid frame")
}

#[test]
fn the_default_record_is_no_effects() {
    let none = EffectsSpec::default();
    assert!(none.is_none());
    assert!(!none.has_surface());
    assert!(none.validate(0).is_ok());
    assert_eq!(
        MachineSpec::default().to_machine(),
        FacetingMachine::DEFAULT
    );
}

#[test]
fn a_busy_record_round_trips_through_postcard() {
    let bytes = postcard::to_allocvec(&busy()).expect("encodes");
    assert_eq!(
        postcard::from_bytes::<EffectsSpec>(&bytes).expect("decodes"),
        busy()
    );
}

#[test]
fn malformed_records_are_refused() {
    assert!(busy().validate(2).is_ok());
    assert!(busy().validate(1).is_err(), "more words than planes");
    let bad = |edit: &dyn Fn(&mut EffectsSpec)| {
        let mut effects = busy();
        edit(&mut effects);
        effects.validate(2).is_err()
    };
    assert!(bad(&|e| e.inclusions.as_mut().unwrap().density = f32::NAN));
    assert!(bad(
        &|e| e.inclusions.as_mut().unwrap().preset = "x".repeat(65)
    ));
    assert!(bad(&|e| e.structure.as_mut().unwrap().coverage = 2.0));
    assert!(bad(&|e| e.machine.lap_radius_mm = 0.0));
    assert!(bad(&|e| e.edge.alpha = -1.0));
}

#[test]
fn no_effects_trace_bit_identically_to_a_scene_that_never_had_a_record() {
    let plain = scene("Sapphire");
    let mut with_none = scene("Sapphire");
    with_none
        .set_effects(EffectsSpec::default())
        .expect("applies");
    assert_eq!(trace(&plain), trace(&with_none));
    assert!(with_none.surface_scene().is_ideal());
}

#[test]
fn ground_facets_and_silk_change_the_trace() {
    let plain = scene("Sapphire");
    let mut ground = scene("Sapphire");
    ground
        .set_effects(EffectsSpec {
            facet_surfaces: vec![FacetSurface::ground(0.45, 1.0).packed(); 20],
            ..EffectsSpec::default()
        })
        .expect("applies");
    assert!(!ground.surface_scene().is_ideal());
    assert_ne!(trace(&plain), trace(&ground));

    let mut silky = scene("Sapphire");
    silky
        .set_effects(EffectsSpec {
            inclusions: Some(silk()),
            ..EffectsSpec::default()
        })
        .expect("applies");
    assert!(silky.material().inclusions.is_some());
    assert_ne!(trace(&plain), trace(&silky));
}

#[test]
fn a_second_record_replaces_the_first_and_none_restores_the_scene() {
    let plain = scene("Sapphire");
    let mut changed = scene("Sapphire");
    changed
        .set_effects(EffectsSpec {
            inclusions: Some(silk()),
            ..EffectsSpec::default()
        })
        .expect("applies");
    changed
        .set_effects(EffectsSpec::default())
        .expect("applies");
    assert!(changed.material().inclusions.is_none());
    assert_eq!(trace(&plain), trace(&changed));
}

/// A ground facet word of the effects record reaches the Ray-Traced preparation as a
/// frosted facet, and the prepared scene is rebuilt when the record changes.
#[test]
fn a_ground_surface_word_gives_the_ray_traced_scene_a_frosted_facet() {
    use pleochroma::renderer::engine::{EngineSpec, RayOptions, RenderEngine};
    let mut scene = scene("Sapphire");
    scene
        .set_engine(EngineSpec {
            engine: RenderEngine::RayTraced,
            ray: RayOptions {
                aa_taps: 1,
                fire: false,
            },
        })
        .expect("prepares");
    assert_eq!(
        scene.whitted_prep().expect("prep").frost,
        [] as [glam::Vec3; 0]
    );
    scene
        .set_effects(EffectsSpec {
            facet_surfaces: vec![FacetSurface::ground(0.45, 1.0).packed()],
            ..EffectsSpec::default()
        })
        .expect("applies");
    let planes = scene.planes().len();
    let frost = &scene.whitted_prep().expect("prep").frost;
    assert_eq!(frost.len(), planes, "the ground word is a frosted facet");
    assert_eq!(
        scene.ray_frame_scene().facet_finishes[0],
        pleochroma::optics::raytracer::FacetFinish::Frosted
    );
    assert!(
        scene.finishes().is_empty()
            || scene.finishes()[0] != pleochroma::optics::raytracer::FacetFinish::Frosted
    );
    scene.set_effects(EffectsSpec::default()).expect("applies");
    assert_eq!(
        scene.whitted_prep().expect("prep").frost,
        [] as [glam::Vec3; 0]
    );
}

#[test]
fn a_refused_record_leaves_the_scene_unchanged() {
    let mut scene = scene("Sapphire");
    let before = trace(&scene);
    let mut bad = busy();
    bad.edge.alpha = 5.0;
    assert!(scene.set_effects(bad).is_err());
    assert!(scene.effects().is_none());
    assert_eq!(trace(&scene), before);
}

/// The Faceting Machine preference changes the render only when a tier has a surface finish:
/// a machine-only difference between two records without one is the same trace.
#[test]
fn a_machine_only_change_gives_the_same_trace_without_a_surface_finish() {
    let plain = EffectsSpec::default();
    let turned = EffectsSpec {
        machine: MachineSpec {
            arm_offset_deg: 12.0,
            ..MachineSpec::default()
        },
        ..EffectsSpec::default()
    };
    assert_ne!(plain, turned, "the records differ in the machine");
    assert!(
        plain.same_trace(&turned),
        "no surface finish reads no machine"
    );

    // With a finish the machine decides the scratch direction, so it changes the trace.
    let finished = EffectsSpec {
        facet_surfaces: vec![FacetSurface::from_preset(PolishPreset::Prepolish, 0.3).packed()],
        ..turned
    };
    let other_machine = EffectsSpec {
        machine: MachineSpec::default(),
        ..finished.clone()
    };
    assert_ne!(finished, other_machine);
    assert!(!finished.same_trace(&other_machine));
    assert!(finished.same_trace(&finished));
}
