//! The browser traces the physics color data of a library material in every
//! picture, and says where it cannot.

use super::*;
use crate::{
    custom_material_store::{STORED_CUSTOM_MATERIAL_VERSION, StoredCustomMaterial},
    gpu_admission::{REASON_FLUORESCENT, gpu_ineligibility_reason, whitted_ineligibility_reason},
    protocol::{ToWorker, decode_to_worker, encode_to_worker},
    render::handle_trace_chunk,
    settings::{RenderSettings, SceneInputs, render_material, scene_spec_with_frosting},
};
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{
        chromophore::{ChromophoreCatalogue, ColorRecipe, ResolvedBands, resolve},
        fluorescence::Fluorescence,
        materials::{AbsorptionUnit, GemMaterial},
    },
    renderer::{
        engine::{EngineSpec, RayOptions, RenderEngine},
        whitted::WhittedDecline,
    },
};
use pleochroma_cut_core::material::ColorMode;
use pleochroma_editor::{
    material_editor::LibraryMaterialRecord, optical_view::text::optical_limitations,
};

const GLOWING: &str = "Glow Ruby";
const PLAIN: &str = "Plain Stone";

fn stored(name: &str, color_recipe_json: Option<String>) -> StoredCustomMaterial {
    StoredCustomMaterial {
        version: STORED_CUSTOM_MATERIAL_VERSION,
        record: LibraryMaterialRecord {
            name: name.to_string(),
            color_recipe_json,
            ..LibraryMaterialRecord::default()
        },
        pattern_json: None,
        zoning_json: None,
        zoning_relative: false,
        updated_ms: 0.0,
    }
}

/// A library with a ruby recipe under [`GLOWING`] and no recipe under [`PLAIN`].
fn library() -> Vec<StoredCustomMaterial> {
    let catalogue = ChromophoreCatalogue::global();
    let mut recipe = ColorRecipe::new("corundum", catalogue.data_version);
    recipe.set_amount("Cr", 0.5);
    let (tensor, _) = resolve(&recipe, catalogue).expect("ruby resolves");
    recipe.resolved_bands = ResolvedBands::from_tensor(&tensor);
    let json = ColorMode::physics(recipe, [0.0; 3])
        .try_to_json()
        .expect("the recipe serialises");
    vec![stored(GLOWING, Some(json)), stored(PLAIN, None)]
}

/// The scene of the live view, the export and Compare: all three build it with this function.
fn page_scene(name: &str) -> SceneSpec {
    // Absorption per millimetre, as a physics recipe leaves it: the tracer draws the data of
    // no other stone that is sized away from the calibration width.
    let customs = [GLOWING, PLAIN].map(|name| {
        GemMaterial::new_custom(name, 1.76, 0.018, 0.0, [0.1, 0.4, 0.3])
            .with_absorption_unit(AbsorptionUnit::PerMm)
    });
    let settings = RenderSettings {
        material: name.to_string(),
        link_material: false,
        ..RenderSettings::default()
    };
    let material = render_material(&settings, None, &customs).expect("resolves");
    scene_spec_with_frosting(
        &settings,
        &SceneInputs {
            planes: &StandardGemCuts::standard_round_brilliant(),
            material: &material,
            custom_materials: &customs,
            library: &library(),
            width: 8,
            height: 8,
            hdr_id: None,
        },
        &[],
    )
}

/// Fails when the page's scene does not carry the data, or a render Worker does not trace it.
#[test]
fn the_page_scene_of_a_glowing_material_is_traced_with_its_data() {
    let sums = |spec: &SceneSpec| {
        let scene = OwnedScene::build(spec, None).expect("builds");
        let chunk = handle_trace_chunk(&scene, scene.plane_soa(), 0, 1, 0, 8).expect("a frame");
        (scene.fluorescence().is_empty(), chunk)
    };
    let glowing = page_scene(GLOWING);
    let (empty, with_glow) = sums(&glowing);
    assert!(!empty);
    let mut without = glowing;
    without.material.physics_color = Fluorescence::default();
    assert!(
        sums(&without).1 != with_glow,
        "the data changes the picture"
    );
    assert!(sums(&page_scene(PLAIN)).0, "control: an ordinary material");
}

/// Fails when the data is lost on the way to a Worker, planar or concave.
#[test]
fn the_data_reaches_the_workers_over_the_wire() {
    for (name, glows) in [(GLOWING, true), (PLAIN, false)] {
        let message = ToWorker::scene(1, page_scene(name), &[]);
        let bytes = encode_to_worker(&message).expect("encodes");
        let ToWorker::SetScene { spec, .. } = decode_to_worker(&bytes).expect("decodes") else {
            panic!("a planar scene");
        };
        assert_eq!(!spec.material.physics_color.is_empty(), glows);
        let concave = GeometrySceneSpec {
            scene: spec,
            tools: Vec::new(),
        };
        let built = concave.build(None).expect("builds");
        assert_eq!(!built.fluorescence().is_empty(), glows);
    }
}

/// Fails when a GPU kernel or the Ray-Traced engine would draw the stone without its data.
#[test]
fn the_gpu_and_the_ray_tracer_refuse_a_glowing_material() {
    let engine = |engine| EngineSpec {
        engine,
        ray: RayOptions::default(),
    };
    let ray = engine(RenderEngine::RayTraced);
    let (glowing, plain) = (page_scene(GLOWING), page_scene(PLAIN));
    for check in [
        gpu_ineligibility_reason(&glowing, 0, None, false),
        whitted_ineligibility_reason(&glowing, 0, 0, None, false),
    ] {
        assert_eq!(check, Some(REASON_FLUORESCENT));
    }
    assert_eq!(gpu_ineligibility_reason(&plain, 0, None, false), None);
    assert_eq!(
        whitted_ineligibility_reason(&plain, 0, 0, None, false),
        None
    );
    assert_eq!(
        ray_refusal_of_spec(ray, &glowing),
        Some(WhittedDecline::Fluorescence)
    );
    assert_eq!(ray_refusal_of_spec(ray, &plain), None);
    assert_eq!(
        ray_refusal_of_spec(engine(RenderEngine::default()), &glowing),
        None
    );
}

/// The browser's Optical Performance view tells the shared wording
/// whether the traced material glows, from the scene's physics color data. A glowing scattering
/// stone names the glow, a plain one only its scattering. Fails when a material without that
/// data is said to glow, or one with it is not.
#[test]
fn the_optical_limitations_name_the_glow_only_of_a_material_with_physics_color() {
    let mut milky = GemMaterial::new_custom("Milky", 1.76, 0.018, 0.0, [0.1, 0.4, 0.3]);
    milky.scattering_sigma_s = 0.5;
    let text = |name: &str| {
        let spec = page_scene(name);
        optical_limitations(
            &milky,
            spec.hdr_id.is_some(),
            spec.lighting.preset(),
            !spec.material.physics_color.is_empty(),
        )
    };
    let glowing = text(GLOWING);
    assert!(
        glowing.contains("Scattering and glow under its own emission are not included."),
        "{glowing}"
    );
    let plain = text(PLAIN);
    assert!(plain.contains("Scattering is not included."), "{plain}");
    assert!(!plain.contains("emission"), "{plain}");
}

/// Fails when the figures of the tilt dialog or Compare do not say that they leave the glow
/// out, or the Color Pattern stage's renamed material keeps the old data.
#[test]
fn the_figures_say_so_and_a_renamed_material_takes_its_own_data() {
    let library = library();
    assert_eq!(
        glow_figures_note(&library, [PLAIN, "glow ruby"]),
        Some(GLOW_FIGURES_NOTE)
    );
    assert_eq!(glow_figures_note(&library, [PLAIN, "Diamond"]), None);
    let mut spec = page_scene(GLOWING).material;
    spec.set_physics_color(&library, PLAIN);
    assert!(spec.physics_color.is_empty());
    spec.set_physics_color(&library, GLOWING);
    assert!(!spec.physics_color.is_empty());
}
