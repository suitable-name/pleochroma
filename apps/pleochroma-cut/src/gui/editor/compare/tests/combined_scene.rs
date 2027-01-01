//! The fully resolved comparison scene: frosted girdle, surface finish, play-of-color and the
//! material's physics color data, each alone and all together, through the production path of
//! one side (`origins::side`, `CompareSide`, `SideGeometry`).

use super::{
    super::{
        origins::{SideSources, request_side, side, side_sources},
        render::SideGeometry,
        session::CompareSide,
    },
    *,
};
use crate::{
    bridge::{
        export_thread::{SceneSnapshot, batch::render_batch},
        preview_render::{PREVIEW_LIGHT_PITCH, PREVIEW_LIGHT_YAW, PoseScene, PreviewOptics},
        render_effects::{design_scene_effects, surface_table, words_for_planes},
        render_thread::{PhysicsColors, PlanesOwner, RenderContext},
    },
    gui::{
        render::stone_effects::apply_effects_to_context, solid_preview::cut_slider::cut_geometry,
    },
};
use glam::Vec3;
use pleochroma::{
    optics::{
        absorption::AbsorptionBand,
        fluorescence::{EmissionBand, Fluorescence, FluorescentEmitter},
        inclusions::bragg::StructureSpec,
        materials::{AbsorptionUnit, GemMaterial},
        raytracer::{Camera, DEFAULT_FOV_DEG, LightingPreset, surface::FacetingMachine},
    },
    renderer::tonemap::tonemap_to_rgba,
};
use pleochroma_cut_core::{Edit, StructureEffects, SurfaceFinish, SurfaceGrade, TierSurface};
use pleochroma_net::scene::{effects::SceneEffects, material_inclusions::MaterialInclusions};
use std::sync::{Arc, Mutex};

/// The custom material both sides are cut in, and another one of the same catalogue.
///
/// It takes the name of a species with a play-of-color structure (a custom material comes
/// before the built-in of its name), because the design's structure choice applies by that
/// name alone.
const GLOW: &str = "Labradorite";
const OTHER: &str = "Other Stone";

/// One optical setting a design can have on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Setting {
    Girdle,
    Surface,
    Structure,
    Color,
    Haze,
    Rounding,
}

/// The settings a design has on.
#[derive(Clone, Copy, Debug, Default)]
struct Settings(&'static [Setting]);

impl Settings {
    fn has(self, setting: Setting) -> bool {
        self.0.contains(&setting)
    }
}

/// The physics color data of one emission wavelength.
fn emitter(peak_nm: f32) -> Arc<Fluorescence> {
    Arc::new(Fluorescence::new(vec![FluorescentEmitter {
        excitation: vec![AbsorptionBand::new(420.0, 40.0, 0.3)],
        emission: vec![EmissionBand::new(peak_nm, 25.0, 1.0)],
        quantum_yield: 0.9,
    }]))
}

/// The catalogue: two custom materials, with physics color data when `color` is on.
///
/// Their absorption is per millimetre, as a physics recipe leaves it: the tracer draws the
/// data of no other stone that is sized away from the calibration width.
fn sources(color: bool, own: &Arc<Fluorescence>, other: &Arc<Fluorescence>) -> SideSources {
    let custom = Arc::new(
        [GLOW, OTHER]
            .into_iter()
            .map(|name| {
                let mut material =
                    GemMaterial::diamond().with_absorption_unit(AbsorptionUnit::PerMm);
                material.name = name.into();
                material
            })
            .collect(),
    );
    let physics_colors = if color {
        PhysicsColors {
            recipes: Arc::new(vec![OTHER.to_owned(), GLOW.to_owned()]),
            emitters: Arc::new(vec![
                (OTHER.to_owned(), Arc::clone(other)),
                (GLOW.to_owned(), Arc::clone(own)),
            ]),
        }
    } else {
        PhysicsColors::default()
    };
    SideSources {
        custom,
        physics_colors,
        machine: FacetingMachine::DEFAULT,
    }
}

fn design(settings: Settings) -> Design {
    let mut design = round_brilliant();
    design.material.name = Some(GLOW.to_owned());
    design.render_effects.girdle_frosted = settings.has(Setting::Girdle);
    if settings.has(Setting::Haze) {
        design.render_effects.inclusion_sigma_s = 0.4;
    }
    if settings.has(Setting::Rounding) {
        design.render_effects.edge_rounding_radius = 0.03;
    }
    if settings.has(Setting::Structure) {
        design.render_effects.structure = Some(StructureEffects::from_spec(
            &StructureSpec::default_for("Labradorite").expect("Labradorite has a default"),
        ));
    }
    if settings.has(Setting::Surface) {
        design.ensure_tier_ids();
        let index = design
            .tiers
            .iter()
            .position(|tier| tier.name == "Pavilion Main")
            .expect("the standard round brilliant has a Pavilion Main tier");
        design
            .apply_edit(Edit::SetTierSurface {
                index,
                surface: Some(TierSurface::of_tier(SurfaceFinish::of_grade(
                    SurfaceGrade::Prepolish,
                ))),
            })
            .expect("the surface applies");
    }
    design
}

/// The lists of a comparison are the viewport's own, read under one lock and through a poison.
#[test]
fn opening_a_comparison_shares_the_materials() {
    let (own, other) = (emitter(615.0), emitter(520.0));
    let drawn = sources(true, &own, &other);
    let machine = FacetingMachine {
        arm_offset_deg: 2.0,
        ..FacetingMachine::DEFAULT
    };
    let ctx = Arc::new(Mutex::new(RenderContext {
        custom_materials: Arc::new(vec![GemMaterial::diamond()]),
        custom_material_physics: Arc::clone(&drawn.physics_colors.recipes),
        custom_material_fluorescence: Arc::clone(&drawn.physics_colors.emitters),
        faceting_machine: machine,
        ..RenderContext::default()
    }));
    let check = || {
        let got = side_sources(&ctx);
        let held = ctx.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(Arc::ptr_eq(&got.custom, &held.custom_materials));
        assert_eq!(got.machine, held.faceting_machine);
        assert!(Arc::ptr_eq(
            &got.physics_colors.recipes,
            &held.custom_material_physics
        ));
        assert!(Arc::ptr_eq(
            &got.physics_colors.emitters,
            &held.custom_material_fluorescence
        ));
        drop(held);
    };
    check();

    let poisoned = std::thread::scope(|scope| {
        scope
            .spawn(|| {
                let _held = ctx.lock();
                panic!("poison the render context");
            })
            .join()
            .is_err()
    });
    assert!(poisoned && ctx.is_poisoned());
    check();
}

/// A side is still resolved against the shared list, with its color data.
#[test]
fn a_side_is_resolved_against_the_shared_list() {
    let (own, other) = (emitter(615.0), emitter(520.0));
    let sources = sources(true, &own, &other);
    let named = |name: &str| {
        let mut design = design(Settings::default());
        design.material.name = Some(name.to_owned());
        design
    };

    let glow = side(named(GLOW), "x".to_owned(), &sources);
    assert_eq!(glow.material.expect("the custom one").name(), GLOW);
    assert!(
        glow.physics_color
            .is_some_and(|data| Arc::ptr_eq(&data, &own))
    );

    let diamond = side(named("Diamond"), "x".to_owned(), &sources);
    assert_eq!(diamond.material.expect("built in").name(), "Diamond");
    assert!(diamond.physics_color.is_none());

    let unknown = side(named("Unobtainium"), "x".to_owned(), &sources);
    let sentence = resolve_side_material(&named("Unobtainium"), &[]).expect_err("no material");
    assert_eq!(unknown.material.err(), Some(sentence));
    assert!(unknown.physics_color.is_none());
}

/// A side of a request is a design resolved against the sources, or only its words.
#[test]
fn a_missing_design_gives_words_and_no_input() {
    let drawn = sources(false, &emitter(615.0), &emitter(520.0));
    let wanted = design(Settings(&[]));

    let present = request_side(Some(wanted.clone()), "A".to_owned(), &drawn);
    assert_eq!(present.label(), "A");
    assert!(!present.is_absent());
    let input = present.into_input().expect("a design");
    assert_eq!((input.design, input.label.as_str()), (wanted, "A"));

    let waiting = "Waiting for an optimized candidate";
    let absent = request_side(None, waiting.to_owned(), &drawn);
    assert_eq!(absent.label(), waiting);
    assert!(absent.is_absent());
    assert!(absent.into_input().is_none());
}

/// One side as the window builds it, with what its traced render draws.
struct Built {
    side: CompareSide,
    geometry: SideGeometry,
    pose: CameraPose,
}

impl Built {
    fn new(settings: Settings, sources: &SideSources) -> Self {
        let side = CompareSide::build(side(design(settings), "side".to_owned(), sources));
        let geometry = SideGeometry::from_side(&side);
        let pose = CameraPose {
            pitch: -0.9,
            ..fitted_pose(START_POSE, side.bounding_radius.expect("the stone closes"))
        };
        Self {
            side,
            geometry,
            pose,
        }
    }

    fn scene(&self) -> PoseScene<'_> {
        let material = self.side.picture.as_ref().expect("the material resolves");
        self.geometry.pose_scene(material)
    }

    fn traced(&self, scene: &PoseScene<'_>) -> Vec<u8> {
        render_traced_rgba(
            scene,
            self.pose,
            (48, 48),
            8,
            PreviewOptics::current(),
            &|| false,
        )
            .expect("the side traces")
            .0
    }

    fn pixels(&self) -> Vec<u8> {
        self.traced(&self.scene())
    }
}

/// The effects the main render derives for `design` on the side's stone.
fn editor_effects(design: &Design, built: &Built) -> SceneEffects {
    let solved = design.solve().expect("the design solves");
    let material = built.side.material.as_ref().expect("the material resolves");
    let words = words_for_planes(
        &surface_table(design, Some(&solved)),
        &built.side.stone.planes,
    );
    let mut effects = design_scene_effects(
        &design.render_effects,
        Some(material),
        words,
        &FacetingMachine::DEFAULT,
    );
    effects.material_inclusions = MaterialInclusions::of_material(material);
    effects
}

/// The picture the editor viewport's own path makes of `authored`: the render context claimed
/// and given the design's effects as the editor does it, captured as an export captures it,
/// and traced on the CPU.
///
/// By design the two paths differ in light and camera only: Compare lights like a catalogue
/// preview (white tray, preview light pose, exposure 1, preview backdrop, 8 degree head
/// shadow) at its own orbit pose, the viewport with the cutter's choices. Both are set to
/// Compare's here; stone, material, finishes, effects and color data stay the capture's.
fn viewport_pixels(authored: &Design, sources: &SideSources, pose: CameraPose) -> Vec<u8> {
    let solved = authored.solve().expect("the design solves");
    let stone = cut_geometry(authored, Some(&solved), None);
    let mut ctx = RenderContext {
        material_name: GLOW.to_owned(),
        custom_materials: Arc::clone(&sources.custom),
        custom_material_physics: Arc::clone(&sources.physics_colors.recipes),
        custom_material_fluorescence: Arc::clone(&sources.physics_colors.emitters),
        ..RenderContext::default()
    };
    assert!(ctx.claim_active_geometry(
        Arc::new(stone.planes),
        Arc::new(stone.tools),
        stone.placements,
        stone.preform_plane_count,
        None,
        PlanesOwner::Editor { generation: 1 },
    ));
    ctx.claim_active_frosted(stone.frosted);
    ctx.claim_active_surfaces(surface_table(authored, Some(&solved)));
    apply_effects_to_context(&mut ctx, &authored.render_effects);
    let mut scene = SceneSnapshot::capture(&Mutex::new(ctx)).expect("the viewport captures");
    scene.yaw = pose.yaw;
    scene.pitch = pose.pitch;
    scene.distance = pose.distance;
    scene.camera_roll = pose.roll;
    scene.camera_pan = [0.0, 0.0];
    scene.light_yaw = PREVIEW_LIGHT_YAW;
    scene.light_pitch = PREVIEW_LIGHT_PITCH;
    scene.lighting_preset = LightingPreset::WhiteTray;
    scene.exposure = 1.0;
    scene.backdrop = PreviewOptics::current().radiance();
    scene.surface_glare = 1.0;
    scene.head_shadow_deg = 8.0;
    scene.set_tray_options(false, 0.0);
    // Compare's own bounce cap and sample count.
    scene.max_bounces = pleochroma::optics::raytracer::DEFAULT_MAX_BOUNCES;
    let camera = Camera::new(pose.yaw, pose.pitch, pose.distance, DEFAULT_FOV_DEG)
        .expect("the pose makes a camera")
        .with_roll(pose.roll);
    let mut accum = vec![Vec3::ZERO; 48 * 48];
    render_batch(48, 48, 8, 0, &camera, &scene, &mut accum).expect("the viewport traces");
    tonemap_to_rgba(&accum, 1.0 / 8.0)
}

/// The traced side is the picture the viewport makes of the same design,
/// material, pose, size and samples, for each setting alone and for all together. Fails when
/// Compare leaves out or changes any part of the viewport's scene (haze and rounded edges
/// were left out).
#[test]
fn a_traced_side_is_the_viewports_picture_of_the_same_design() {
    let (own, other) = (emitter(615.0), emitter(520.0));
    let all = Settings(&[
        Setting::Girdle,
        Setting::Surface,
        Setting::Structure,
        Setting::Color,
        Setting::Haze,
        Setting::Rounding,
    ]);
    for settings in ALONE.into_iter().chain([Settings::default(), all]) {
        let drawn = sources(settings.has(Setting::Color), &own, &other);
        let built = Built::new(settings, &drawn);
        assert!(
            built.pixels() == viewport_pixels(&design(settings), &drawn, built.pose),
            "{settings:?}: Compare and the viewport draw different pictures"
        );
    }
}

/// Every setting on its own.
const ALONE: [Settings; 6] = [
    Settings(&[Setting::Girdle]),
    Settings(&[Setting::Surface]),
    Settings(&[Setting::Structure]),
    Settings(&[Setting::Color]),
    Settings(&[Setting::Haze]),
    Settings(&[Setting::Rounding]),
];

/// Each setting alone reaches the resolved scene and the pixels, and only
/// that setting does. Fails when a traced side drops the design's effects or the material's
/// physics color data (the old sides traced neither).
#[test]
fn each_optical_setting_alone_reaches_the_traced_side() {
    let (own, other) = (emitter(615.0), emitter(520.0));
    let plain = Built::new(Settings::default(), &sources(false, &own, &other));
    let plain_pixels = plain.pixels();
    assert_eq!(plain.side.effects.facet_surfaces.len(), 0);
    assert!(plain.side.effects.structure.is_none());
    assert!(plain.side.physics_color.is_none());
    assert_eq!(
        plain.side.finishes(),
        [] as [pleochroma::optics::raytracer::FacetFinish; 0]
    );

    for settings in ALONE {
        let color = settings.has(Setting::Color);
        let girdle = settings.has(Setting::Girdle);
        let built = Built::new(settings, &sources(color, &own, &other));
        let authored = design(settings);
        assert_eq!(built.side.girdle_frosted, girdle, "{settings:?}");
        assert_eq!(!built.side.finishes().is_empty(), girdle, "{settings:?}");
        assert_eq!(
            !built.side.effects.facet_surfaces.is_empty(),
            settings.has(Setting::Surface),
            "{settings:?}"
        );
        assert_eq!(
            built.side.effects.structure,
            authored.render_effects.structure_spec(),
            "{settings:?}"
        );
        assert_eq!(built.side.physics_color.is_some(), color, "{settings:?}");
        assert_eq!(
            built.side.effects,
            editor_effects(&authored, &built),
            "{settings:?}"
        );
        assert_ne!(
            built.pixels(),
            plain_pixels,
            "{settings:?} does not reach the pixels"
        );
    }
}

/// All settings together. Fails when the physics color data comes from
/// another material while the frosting is right, or when any one part is lost in the
/// combination.
#[test]
fn all_optical_settings_together_keep_every_part_and_the_right_color_source() {
    let (own, other) = (emitter(615.0), emitter(520.0));
    let settings = Settings(&[
        Setting::Girdle,
        Setting::Surface,
        Setting::Structure,
        Setting::Color,
    ]);
    let built = Built::new(settings, &sources(true, &own, &other));
    let authored = design(settings);
    assert!(built.side.girdle_frosted);
    assert_eq!(built.side.effects, editor_effects(&authored, &built));
    assert!(
        built
            .side
            .physics_color
            .as_ref()
            .is_some_and(|data| Arc::ptr_eq(data, &own)),
        "the traced material's own data, not another material's"
    );

    let scene = built.scene();
    let all = built.pixels();
    let ungirdled = PoseScene {
        girdle_frosted: false,
        ..scene
    };
    let wrong_color = PoseScene {
        physics_color: Some(&other),
        ..scene
    };
    let mut without_surface = built.side.effects.clone();
    without_surface.facet_surfaces = Vec::new();
    let mut without_structure = built.side.effects.clone();
    without_structure.structure = None;
    for (part, changed) in [
        ("the girdle", ungirdled),
        ("the color source", wrong_color),
        (
            "the surface finish",
            PoseScene {
                effects: Some(&without_surface),
                ..scene
            },
        ),
        (
            "the structure",
            PoseScene {
                effects: Some(&without_structure),
                ..scene
            },
        ),
    ] {
        assert_ne!(
            all,
            built.traced(&changed),
            "{part} is lost in the combination"
        );
    }
}

/// Ray-Traced refuses a side with physics color data in its own words,
/// and otherwise names what it leaves out. Fails when it shows a substitute or says nothing.
#[test]
fn ray_traced_refuses_physics_color_and_names_what_it_leaves_out() {
    let (own, other) = (emitter(615.0), emitter(520.0));
    let ray = |built: &Built| {
        crate::bridge::preview_render::render_rgba_at_pose_ray(
            &built.scene(),
            (built.pose.yaw, built.pose.pitch, built.pose.distance, 0.0),
            (16, 16),
            (pleochroma::renderer::engine::RayOptions::default(), 16),
            PreviewOptics::current(),
            (1, &|| false),
        )
    };
    let glowing = Settings(&[Setting::Color]);
    let refused = ray(&Built::new(glowing, &sources(true, &own, &other)))
        .expect_err("physics color needs Path-Traced");
    assert_eq!(
        refused.to_string(),
        pleochroma::renderer::whitted::WhittedDecline::Fluorescence.message()
    );
    let finished = Settings(&[Setting::Surface, Setting::Structure]);
    let drawn = sources(false, &own, &other);
    ray(&Built::new(finished, &drawn)).expect("Ray-Traced draws the stone");
    let session = build_session(
        side(design(finished), "before".to_owned(), &drawn),
        side(design(Settings::default()), "after".to_owned(), &drawn),
        CompareOrigin::Snapshot,
        START_POSE,
    );
    let status = status_text(Some(&session), Renderer::Ray, TracedProgress::Done, 48);
    assert!(
        status.contains("Before: Ray-Traced leaves out") && status.contains("inclusions"),
        "{status}"
    );
    assert!(
        !status.contains("After:"),
        "a plain side has no notice: {status}"
    );
}
