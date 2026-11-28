//! Scene parity: [`OwnedScene::build`] against the desktop's own recipe, field by field.
//!
//! The desktop's builder is private (`apps/pleochroma-cut/src/bridge/render_thread`),
//! so [`desktop_recipe`] reproduces it with the same public `pleochroma` calls in the
//! same order: `resolve_material_with_override` (falling back to diamond, which the
//! desktop's suspension flag makes unreachable), the `StoneWidthCache` adapter's
//! `needs_model_width`-gated width measurement, `GirdleFinishCache`'s `girdle_facet_finishes`,
//! `Camera::new(yaw, pitch, distance, 42.0)` and the environment formula.

use super::*;
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::raytracer::build_plane_soa,
    render_setup::{MaterialOverrides, apply_material_overrides, needs_model_width},
    renderer::cpu_frame::trace_pixels_interleaved,
};
use pleochroma_cut_core::MaterialSelection;

/// One desktop settings combination, in the desktop's own types.
struct DesktopSettings {
    material_name: &'static str,
    custom_materials: Vec<GemMaterial>,
    /// `Some(selection)` = the viewport is linked to the design.
    linked_selection: Option<MaterialSelection>,
    overrides: MaterialOverrides,
    girdle_frosted: bool,
    yaw: f32,
    pitch: f32,
    distance: f32,
    preset: LightingPreset,
    exposure: f32,
    light_yaw: f32,
    light_pitch: f32,
    backdrop: Backdrop,
}

struct DesktopScene {
    material: GemMaterial,
    finishes: Vec<FacetFinish>,
    camera: Camera,
    environment: EnvironmentSource<'static>,
}

/// The desktop render loop's scene assembly for `s`, step for step.
fn desktop_recipe(s: &DesktopSettings, planes: &[GpuFacetPlane]) -> DesktopScene {
    let materials = GemMaterial::all_materials();
    // `inspector::sync_viewport_material_link`.
    let material_override = s.linked_selection.as_ref().and_then(|selection| {
        traced_gem_material_at_width(
            s.material_name,
            selection,
            &EditorMaterialLookup::new(&s.custom_materials),
            f64::from(s.overrides.stone_width_mm),
        )
    });
    // `context::materials::resolve_material_and_quality`.
    let material = resolve_material_with_override(
        &materials,
        &s.custom_materials,
        material_override.as_ref(),
        s.material_name,
    )
    .unwrap_or_else(GemMaterial::diamond);
    let model_width = if needs_model_width(&material) {
        measure_model_width(planes)
    } else {
        None
    };
    let mut material = apply_material_overrides(material, &s.overrides, model_width);
    pleochroma_cut_core::material::pattern::follow_noted_pattern(&mut material);
    let finishes = if s.girdle_frosted {
        girdle_facet_finishes(planes)
    } else {
        Vec::new()
    };
    let camera = Camera::new(s.yaw, s.pitch, s.distance, 42.0);
    // The desktop renders at the metered exposure (`RenderContext::effective_exposure`).
    let exposure = pleochroma::optics::raytracer::metered_exposure(
        s.exposure,
        s.preset,
        s.light_yaw,
        s.light_pitch,
    );
    let environment = s
        .preset
        .studio(exposure, s.light_yaw, s.light_pitch)
        .with_backdrop(s.backdrop.resolve(s.preset, s.light_yaw, s.light_pitch));
    DesktopScene {
        material,
        finishes,
        camera,
        environment,
    }
}

/// The web spec for the same settings.
fn web_spec(s: &DesktopSettings, planes: &[GpuFacetPlane], custom: Vec<GemMaterial>) -> SceneSpec {
    SceneSpec {
        planes: planes_to_data(planes),
        finishes: if s.girdle_frosted {
            FinishSpec::FrostedGirdle
        } else {
            FinishSpec::AllPolished
        },
        material: MaterialSpec {
            name: s.material_name.to_string(),
            custom_materials: custom,
            linked_design: s
                .linked_selection
                .as_ref()
                .map(DesignMaterialOverrides::from_selection),
            overrides: MaterialOverridesSpec {
                inclusion_sigma_s: s.overrides.inclusion_sigma_s,
                c_axis_override: s.overrides.c_axis_override.map(<[f32; 3]>::from),
                edge_rounding_radius: s.overrides.edge_rounding_radius,
                stone_width_mm: s.overrides.stone_width_mm,
                c_axis_second: s.overrides.alpha_axis_override.map(<[f32; 3]>::from),
            },
            custom_material_inclusions: Vec::new(),
        },
        camera: CameraSpec {
            yaw: s.yaw,
            pitch: s.pitch,
            distance: s.distance,
        },
        lighting: LightingSpec::new(
            s.preset,
            s.exposure,
            s.light_yaw,
            s.light_pitch,
            s.backdrop,
            16.0,
        ),
        max_bounces: 6,
        width: 12,
        height: 8,
        hdr_id: None,
    }
}

fn vec_bits(v: glam::Vec3) -> [u32; 3] {
    [v.x.to_bits(), v.y.to_bits(), v.z.to_bits()]
}

fn assert_camera_eq(a: &Camera, b: &Camera) {
    assert_eq!(vec_bits(a.origin), vec_bits(b.origin), "camera origin");
    assert_eq!(vec_bits(a.forward), vec_bits(b.forward), "camera forward");
    assert_eq!(vec_bits(a.right), vec_bits(b.right), "camera right");
    assert_eq!(vec_bits(a.up), vec_bits(b.up), "camera up");
    assert_eq!(a.fov_tan.to_bits(), b.fov_tan.to_bits(), "camera fov");
}

fn assert_environment_eq(a: EnvironmentSource<'_>, b: EnvironmentSource<'_>) {
    match (a, b) {
        (
            EnvironmentSource::Studio {
                preset: pa,
                exposure: ea,
                light_yaw: ya,
                light_pitch: qa,
                backdrop: ba,
                ..
            },
            EnvironmentSource::Studio {
                preset: pb,
                exposure: eb,
                light_yaw: yb,
                light_pitch: qb,
                backdrop: bb,
                ..
            },
        ) => {
            assert_eq!(pa, pb, "preset");
            assert_eq!(
                [ea, ya, qa, ba].map(f32::to_bits),
                [eb, yb, qb, bb].map(f32::to_bits),
                "exposure / light yaw / light pitch / backdrop"
            );
        }
        (
            EnvironmentSource::HdrMap {
                map: ma,
                exposure: ea,
                rotation: ra,
            },
            EnvironmentSource::HdrMap {
                map: mb,
                exposure: eb,
                rotation: rb,
            },
        ) => {
            assert!(std::ptr::eq(ma, mb), "different HDR maps");
            assert_eq!(ea.to_bits(), eb.to_bits(), "HDR exposure");
            assert_eq!(ra.bits(), rb.bits(), "HDR rotation");
        }
        _ => panic!("studio vs HDR environment"),
    }
}

fn trace_bits(scene: &FrameScene<'_>) -> Vec<[u32; 3]> {
    let soa = build_plane_soa(scene.planes);
    trace_pixels_interleaved(scene, &soa, 0, 1, 0, 2)
        .into_iter()
        .map(vec_bits)
        .collect()
}

/// Builds both sides and compares every field, then traces a tiny frame through both.
fn check_parity(s: &DesktopSettings, custom: Vec<GemMaterial>) {
    let planes = StandardGemCuts::standard_round_brilliant();
    let desktop = desktop_recipe(s, &planes);
    let spec = web_spec(s, &planes, custom);
    let web = OwnedScene::build(&spec, None).expect("the web scene builds");

    assert_eq!(web.material(), &desktop.material, "material");
    assert_eq!(
        format!("{:?}", web.material()),
        format!("{:?}", desktop.material),
        "material (debug dump)"
    );
    assert_eq!(web.finishes(), desktop.finishes.as_slice(), "finishes");
    assert_eq!(web.planes(), planes.as_slice(), "planes");
    assert_camera_eq(web.camera(), &desktop.camera);
    let web_frame = web.frame_scene();
    assert_environment_eq(web_frame.environment, desktop.environment);

    let desktop_frame = FrameScene {
        camera: &desktop.camera,
        width: spec.width,
        height: spec.height,
        planes: &planes,
        facet_finishes: &desktop.finishes,
        material: &desktop.material,
        max_bounces: spec.max_bounces,
        environment: desktop.environment,
    };
    assert_eq!(
        trace_bits(&web_frame),
        trace_bits(&desktop_frame),
        "traced pixels"
    );
}

fn no_overrides() -> MaterialOverrides {
    MaterialOverrides {
        inclusion_sigma_s: 0.0,
        c_axis_override: None,
        alpha_axis_override: None,
        edge_rounding_radius: 0.0,
        stone_width_mm: 0.0,
    }
}

#[test]
fn catalogue_diamond_under_the_default_light_tent_matches_the_desktop() {
    check_parity(
        &DesktopSettings {
            material_name: "Diamond",
            custom_materials: Vec::new(),
            linked_selection: None,
            overrides: no_overrides(),
            girdle_frosted: false,
            yaw: 0.6,
            pitch: 0.35,
            distance: 4.2,
            preset: LightingPreset::LightTent,
            exposure: 1.0,
            light_yaw: 0.4,
            light_pitch: 0.35,
            backdrop: Backdrop::Grey,
        },
        Vec::new(),
    );
}

#[test]
fn linked_sapphire_with_every_override_and_a_frosted_girdle_matches_the_desktop() {
    let selection = MaterialSelection {
        name: Some("Sapphire".to_string()),
        refractive_index_override: Some(1.77),
        body_color_override: Some([0.8, 0.6, 0.1]),
        ..MaterialSelection::default()
    };
    check_parity(
        &DesktopSettings {
            material_name: "Sapphire",
            custom_materials: Vec::new(),
            linked_selection: Some(selection),
            overrides: MaterialOverrides {
                inclusion_sigma_s: 0.3,
                c_axis_override: Some(glam::Vec3::new(0.0, 0.6, 0.8)),
                alpha_axis_override: None,
                edge_rounding_radius: 0.01,
                stone_width_mm: 6.5,
            },
            girdle_frosted: true,
            yaw: -1.1,
            pitch: 0.9,
            distance: 5.0,
            preset: LightingPreset::Daylight,
            exposure: 1.4,
            light_yaw: 1.2,
            light_pitch: 0.7,
            backdrop: Backdrop::White,
        },
        Vec::new(),
    );
}

#[test]
fn a_custom_material_wins_over_the_catalogue_like_the_desktop() {
    let spec = CustomMaterialSpec {
        name: "Garnet 1.74".to_string(),
        mean_ri: 1.74,
        dispersion_delta: 0.024,
        birefringence_delta: 0.0,
        absorption_rgb: None,
        color_recipe: None,
        absorption_bands: Vec::new(),
        crystal_system: String::new(),
        optical_character: String::new(),
        biaxial_delta_beta_alpha: None,
        absorption_ray_bands: None,
    };
    let desktop_custom = vec![spec.try_to_gem_material().expect("a usable snapshot")];
    let web_custom = desktop_custom.clone();
    check_parity(
        &DesktopSettings {
            material_name: "Garnet 1.74",
            custom_materials: desktop_custom,
            linked_selection: Some(MaterialSelection::default()),
            overrides: MaterialOverrides {
                c_axis_override: Some(glam::Vec3::X),
                ..no_overrides()
            },
            girdle_frosted: false,
            yaw: 2.0,
            pitch: -0.4,
            distance: 3.5,
            preset: LightingPreset::IsoHemisphere,
            exposure: 0.8,
            light_yaw: 0.0,
            light_pitch: 0.0,
            backdrop: Backdrop::AsLit,
        },
        web_custom,
    );
}

#[test]
fn a_custom_material_spec_keeps_its_snapshots_body_color() {
    let snapshot = CustomMaterialSnapshot::new(1.74, 0.024, 0.0, None, "Cubic", "Isotropic")
        .with_absorption_rgb(Some([0.25, 0.5, 1.5]));
    let spec = CustomMaterialSpec::from_snapshot("Garnet 1.74", &snapshot);
    assert_eq!(spec.absorption_rgb, Some([0.25, 0.5, 1.5]));
    let colored = spec.try_to_gem_material().expect("a usable snapshot");
    let expected = GemMaterial::new_custom("Garnet 1.74", 1.74, 0.024, 0.0, [0.25, 0.5, 1.5]);
    assert_eq!(colored.absorption, expected.absorption);
    let clear = CustomMaterialSpec {
        absorption_rgb: None,
        ..spec
    }
    .try_to_gem_material()
    .expect("a usable snapshot");
    assert_ne!(colored.absorption, clear.absorption);
}

#[test]
fn a_custom_material_spec_keeps_a_biaxial_snapshots_crystal_optics() {
    use pleochroma::optics::materials::{CrystalSystem, OpticalCharacter};

    let snapshot =
        CustomMaterialSnapshot::new(1.70, 0.02, 0.009, None, "Orthorhombic", "BiaxialPositive")
            .with_biaxial_delta(Some(0.004));
    let spec = CustomMaterialSpec::from_snapshot("Biaxial", &snapshot);
    assert_eq!(spec.crystal_system, "Orthorhombic");
    assert_eq!(spec.optical_character, "BiaxialPositive");
    assert_eq!(spec.biaxial_delta_beta_alpha, Some(0.004));

    // The three fields come back out of the spec's own snapshot ...
    let back = spec.to_snapshot();
    assert_eq!(back.crystal_system, "Orthorhombic");
    assert_eq!(back.optical_character, "BiaxialPositive");
    assert_eq!(back.biaxial_delta_beta_alpha, Some(0.004));

    // ... and the material built through the spec has the biaxial optics.
    let material = spec.try_to_gem_material().expect("a usable snapshot");
    assert_eq!(material.crystal_system, CrystalSystem::Orthorhombic);
    assert_eq!(
        material.optical_character,
        OpticalCharacter::BiaxialPositive
    );
    let delta = material
        .biaxial_delta_beta_alpha
        .expect("the biaxial delta is restored");
    assert!((f64::from(delta) - 0.004).abs() < 1e-6, "{delta}");

    // A spec with empty names and no delta (the shape of an older payload) infers the optics
    // from the birefringence.
    let inferred = CustomMaterialSpec {
        crystal_system: String::new(),
        optical_character: String::new(),
        biaxial_delta_beta_alpha: None,
        ..spec
    }
    .try_to_gem_material()
    .expect("a usable snapshot");
    assert_eq!(
        inferred.optical_character,
        OpticalCharacter::UniaxialPositive
    );
    assert_eq!(inferred.biaxial_delta_beta_alpha, None);
}

#[test]
fn a_custom_material_spec_keeps_a_per_ray_color_and_stays_pleochroic() {
    use pleochroma_formats::native::RayBandsTable;

    let table = RayBandsTable::from_rows(&[[520.0, 40.0, 0.3]], &[[430.0, 40.0, 0.1]], None);
    let snapshot =
        CustomMaterialSnapshot::new(1.76, 0.02, -0.008, None, "Trigonal", "UniaxialNegative")
            .with_absorption_ray_bands(Some(table.clone()));
    let spec = CustomMaterialSpec::from_snapshot("Pleo", &snapshot);
    let rows = spec
        .absorption_ray_bands
        .as_ref()
        .expect("the spec carries the rows");
    assert_eq!(rows.o, table.o);
    assert_eq!(rows.e, table.e);
    assert_eq!(rows.beta, None);

    // The material built through the spec colors each direction, like the desktop's.
    let material = spec.try_to_gem_material().expect("a usable snapshot");
    assert!(material.absorption.is_pleochroic);
    assert_eq!(
        material.absorption,
        try_gem_material_from_custom_snapshot("Pleo", &snapshot)
            .expect("a usable snapshot")
            .absorption
    );

    // The rows come back out of the spec's own snapshot, and over the wire.
    assert_eq!(spec.to_snapshot().absorption_ray_bands_per_mm, Some(table));
    let bytes = postcard::to_allocvec(&spec).expect("encodes");
    let back: CustomMaterialSpec = postcard::from_bytes(&bytes).expect("decodes");
    assert_eq!(back, spec);

    // Without the rows the spec is isotropic and its encoding ends in one `None` tag byte.
    let plain = CustomMaterialSpec {
        absorption_ray_bands: None,
        ..spec
    };
    assert!(
        !plain
            .try_to_gem_material()
            .expect("a usable snapshot")
            .absorption
            .is_pleochroic
    );
    let mut expected = postcard::to_allocvec(&plain).expect("encodes");
    assert_eq!(expected.pop(), Some(0), "the last byte is the None tag");
    let shorter = postcard::to_allocvec(&(
        &plain.name,
        plain.mean_ri,
        plain.dispersion_delta,
        plain.birefringence_delta,
        plain.absorption_rgb,
        &plain.color_recipe,
        &plain.absorption_bands,
        &plain.crystal_system,
        &plain.optical_character,
        plain.biaxial_delta_beta_alpha,
    ))
    .expect("encodes");
    assert_eq!(expected, shorter, "the older fields keep their bytes");
}

#[test]
fn an_hdr_scene_shares_the_map_and_needs_it() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let map = Arc::new(EnvironmentMap::uniform(8, 4, [0.5, 0.4, 0.3]));
    let mut spec = SceneSpec {
        planes: planes_to_data(&planes),
        finishes: FinishSpec::AllPolished,
        material: MaterialSpec::catalogue("Diamond"),
        camera: CameraSpec {
            yaw: 0.6,
            pitch: 0.35,
            distance: 4.2,
        },
        lighting: LightingSpec::new(
            LightingPreset::LightTent,
            1.0,
            0.4,
            0.35,
            Backdrop::Grey,
            16.0,
        ),
        max_bounces: 4,
        width: 4,
        height: 4,
        hdr_id: Some(7),
    };
    assert_eq!(
        OwnedScene::build(&spec, None).err(),
        Some(SceneError::MissingHdr { id: 7 })
    );
    let scene = OwnedScene::build(&spec, Some(Arc::clone(&map))).expect("builds with its map");
    assert_environment_eq(
        scene.frame_scene().environment,
        EnvironmentSource::hdr(&map),
    );

    // The map is lit at the spec's plain exposure (a map is its own light: never metered).
    spec.lighting.exposure = 2.5;
    let exposed = OwnedScene::build(&spec, Some(Arc::clone(&map))).expect("builds");
    assert_environment_eq(
        exposed.frame_scene().environment,
        EnvironmentSource::hdr_at(&map, 2.5),
    );

    // A map handed to a studio scene is ignored.
    spec.hdr_id = None;
    let studio = OwnedScene::build(&spec, Some(map)).expect("builds");
    assert_environment_eq(
        studio.frame_scene().environment,
        spec.lighting.studio_environment(),
    );
}

#[test]
fn bad_specs_are_errors_not_substitutions() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let good = SceneSpec {
        planes: planes_to_data(&planes),
        finishes: FinishSpec::AllPolished,
        material: MaterialSpec::catalogue("Diamond"),
        camera: CameraSpec {
            yaw: 0.0,
            pitch: 0.0,
            distance: 4.0,
        },
        lighting: LightingSpec::new(
            LightingPreset::LightTent,
            1.0,
            0.0,
            0.0,
            Backdrop::Grey,
            16.0,
        ),
        max_bounces: 4,
        width: 4,
        height: 4,
        hdr_id: None,
    };
    let unknown = SceneSpec {
        material: MaterialSpec::catalogue("Unobtainium"),
        ..good.clone()
    };
    assert_eq!(
        OwnedScene::build(&unknown, None).err(),
        Some(SceneError::UnknownMaterial {
            name: "Unobtainium".to_string()
        })
    );
    let empty = SceneSpec {
        planes: Vec::new(),
        ..good.clone()
    };
    assert_eq!(
        OwnedScene::build(&empty, None).err(),
        Some(SceneError::NoPlanes)
    );
    let zero = SceneSpec {
        width: 0,
        ..good.clone()
    };
    assert!(matches!(
        OwnedScene::build(&zero, None),
        Err(SceneError::BadFrameSize { .. })
    ));
    let too_many = SceneSpec {
        finishes: FinishSpec::PerFacet(vec![true; planes.len() + 1]),
        ..good
    };
    assert!(matches!(
        OwnedScene::build(&too_many, None),
        Err(SceneError::TooManyFinishes { .. })
    ));
}

/// At the default surface glare (`1.0`) the environment is the unscaled one, and a traced
/// frame matches it bit for bit.
#[test]
fn the_default_surface_glare_is_the_old_scene_bit_for_bit() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let spec = SceneSpec {
        planes: planes_to_data(&planes),
        finishes: FinishSpec::AllPolished,
        material: MaterialSpec::catalogue("Diamond"),
        camera: CameraSpec {
            yaw: 0.6,
            pitch: 0.35,
            distance: 4.2,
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
        width: 12,
        height: 8,
        hdr_id: None,
    };
    assert_eq!(spec.lighting.surface_glare.to_bits(), 1.0f32.to_bits());
    let new = OwnedScene::build(&spec, None).expect("builds");
    // The unscaled environment, at the metered exposure the spec renders with.
    let old_env = LightingPreset::LightTent
        .studio(spec.lighting.metered_exposure(), 0.4, 0.35)
        .with_backdrop(Backdrop::Grey.resolve(LightingPreset::LightTent, 0.4, 0.35))
        .with_head_shadow(16.0);
    assert_eq!(new.frame_scene().environment.surface_glare(), 1.0);
    let old_frame = FrameScene {
        environment: old_env,
        ..new.frame_scene()
    };
    assert_eq!(trace_bits(&new.frame_scene()), trace_bits(&old_frame));
}

/// A dialled-in glare reaches the built environment, clamped; 0 % differs from the
/// default; an HDR scene ignores it.
#[test]
fn the_surface_glare_reaches_the_environment() {
    let spec = |glare: f32| {
        LightingSpec::new(
            LightingPreset::LightTent,
            1.0,
            0.4,
            0.35,
            Backdrop::Grey,
            16.0,
        )
        .with_surface_glare(glare)
    };
    assert_eq!(spec(0.0).studio_environment().surface_glare(), 0.0);
    assert_eq!(spec(0.35).studio_environment().surface_glare(), 0.35);
    assert_eq!(spec(-4.0).studio_environment().surface_glare(), 0.0);
    assert_eq!(spec(9.0).studio_environment().surface_glare(), 1.0);
    assert_ne!(
        spec(0.0).studio_environment().surface_glare(),
        spec(1.0).studio_environment().surface_glare()
    );
    // The head shadow survives the glare call (the desktop's call order).
    let EnvironmentSource::Studio {
        surface_glare,
        head_shadow_deg,
        ..
    } = spec(0.5).studio_environment()
    else {
        panic!("a studio spec builds a studio environment");
    };
    assert_eq!(surface_glare, 0.5);
    assert_eq!(head_shadow_deg, 16.0);
}

#[test]
fn planes_survive_the_plain_data_round_trip_bit_for_bit() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let back: Vec<GpuFacetPlane> = planes_to_data(&planes)
        .into_iter()
        .map(Into::into)
        .collect();
    assert_eq!(back, planes);
}

#[test]
fn a_linked_designs_bands_reach_the_traced_material() {
    let selection = MaterialSelection::none().with_body_color_bands(
        Some([0.2, 0.4, 0.6]),
        Some(vec![[460.0, 45.0, 0.25]]),
        Some(2.0),
    );
    let linked = DesignMaterialOverrides::from_selection(&selection);
    assert_eq!(linked.body_color_bands, vec![[460.0, 45.0, 0.25]]);
    let spec = MaterialSpec {
        name: "Quartz".to_string(),
        custom_materials: Vec::new(),
        linked_design: Some(linked.clone()),
        overrides: MaterialOverridesSpec::default(),
        custom_material_inclusions: Vec::new(),
    };
    let traced = resolve_scene_material(&spec, &[]).expect("resolves");
    assert!((traced.absorption_path_scale - 2.0).abs() < 1e-6);

    // The same design without its bands is coloured by the triple alone.
    let triple_only = MaterialSpec {
        linked_design: Some(DesignMaterialOverrides {
            body_color_bands: Vec::new(),
            ..linked
        }),
        ..spec
    };
    let plain = resolve_scene_material(&triple_only, &[]).expect("resolves");
    assert_ne!(traced.absorption, plain.absorption);
}

#[test]
fn a_linked_designs_color_variant_reaches_the_traced_material_with_its_pleochroism() {
    use pleochroma::optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::AbsorptionUnit,
    };
    let variant = pleochroma_cut_core::material::VariantChoice {
        key: "sapphire.test".to_owned(),
        label: "Test Pink".to_owned(),
        absorption: AbsorptionTensor::uniaxial(
            vec![AbsorptionBand::energy(550.0, 1500.5, 0.35)],
            vec![AbsorptionBand::new(430.0, 40.0, 0.12)],
        ),
        unit: AbsorptionUnit::PerMm,
        reference_path_mm: 6.0,
    };
    let selection = MaterialSelection::none().with_color_variant(Some(variant.clone()));
    let linked = DesignMaterialOverrides::from_selection(&selection);
    assert_eq!(linked.color_variant.as_ref(), Some(&variant));
    let spec = MaterialSpec {
        name: "Sapphire".to_string(),
        custom_materials: Vec::new(),
        linked_design: Some(linked),
        overrides: MaterialOverridesSpec::default(),
        custom_material_inclusions: Vec::new(),
    };
    let traced = resolve_scene_material(&spec, &[]).expect("resolves");
    assert_eq!(traced.name, "Sapphire");
    assert!(traced.absorption.is_pleochroic);
    assert_eq!(traced.absorption.o_ray, variant.absorption.o_ray);
    assert_eq!(traced.absorption.e_ray, variant.absorption.e_ray);
    assert_eq!(traced.absorption_unit, AbsorptionUnit::PerMm);
    // The same design without its variant keeps the host's own color.
    let plain = MaterialSpec {
        linked_design: Some(DesignMaterialOverrides::default()),
        ..spec
    };
    let own = resolve_scene_material(&plain, &[]).expect("resolves");
    assert_ne!(traced.absorption, own.absorption);
}

#[test]
fn a_custom_materials_bands_colour_the_restored_material() {
    let spec = CustomMaterialSpec {
        name: "Banded".to_string(),
        mean_ri: 1.74,
        dispersion_delta: 0.024,
        birefringence_delta: 0.0,
        absorption_rgb: Some([0.25, 0.5, 1.5]),
        color_recipe: None,
        absorption_bands: vec![[460.0, 45.0, 0.25]],
        crystal_system: String::new(),
        optical_character: String::new(),
        biaxial_delta_beta_alpha: None,
        absorption_ray_bands: None,
    };
    let banded = spec.try_to_gem_material().expect("a usable snapshot");
    let triple_only = CustomMaterialSpec {
        absorption_bands: Vec::new(),
        ..spec
    }
    .try_to_gem_material()
    .expect("a usable snapshot");
    assert_ne!(banded.absorption, triple_only.absorption);
}

/// The tray the browser renders is lit by the spec's own preset and pose: the same
/// white backdrop carries a different radiance under a different rig, and As Lit
/// carries none.
#[test]
fn the_backdrop_follows_the_specs_preset_and_pose() {
    let radiance = |preset: LightingPreset, backdrop: Backdrop| {
        let EnvironmentSource::Studio { backdrop, .. } =
            LightingSpec::new(preset, 1.0, 0.4, 0.35, backdrop, 16.0).studio_environment()
        else {
            panic!("a studio environment");
        };
        backdrop
    };
    let tent = radiance(LightingPreset::LightTent, Backdrop::White);
    assert_eq!(
        tent.to_bits(),
        Backdrop::White
            .resolve(LightingPreset::LightTent, 0.4, 0.35)
            .to_bits()
    );
    assert!(tent > 0.0);
    assert_ne!(
        tent.to_bits(),
        radiance(LightingPreset::DaylightDome, Backdrop::White).to_bits()
    );
    assert_eq!(radiance(LightingPreset::LightTent, Backdrop::AsLit), 0.0);
}
