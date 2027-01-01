//! Settings persistence and the settings-to-scene conversion.

use super::*;
use crate::{display::MAX_EXPORT_COLOR_SPACE_INDEX, scene::OwnedScene};
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    render_setup::{MaterialOverrides, apply_material_overrides, find_material, measure_model_width},
};
use pleochroma_cut_core::MaterialSelection;
use pleochroma_editor::material_lookup::{EditorMaterialLookup, resolve_stone_material};

/// A payload with only the first web build's keys (no link, denoise, HDR or auto-solve fields).
const FIRST_BUILD_PAYLOAD: &str = r#"{"render":{"material":"Sapphire","lighting":"Light tent + black cards","exposure":1.25,"light_yaw_deg":30.0,"light_pitch_deg":60.0,"backdrop_index":2,"max_bounces":16,"target_spp":512,"camera_yaw":0.7,"camera_pitch":0.3,"camera_distance":3.0,"view_tab":1},"design_name":"round.asc","design_unsaved":true}"#;

#[test]
fn a_first_build_payload_still_loads_with_the_same_values() {
    let payload = SessionPayload::from_json(FIRST_BUILD_PAYLOAD).expect("parses");
    let r = &payload.render;
    assert_eq!(r.material, "Sapphire");
    assert_eq!(r.lighting, "Light tent + black cards");
    assert_eq!(r.exposure, 1.25);
    assert_eq!((r.light_yaw_deg, r.light_pitch_deg), (30.0, 60.0));
    assert_eq!(r.backdrop_index, 2);
    assert_eq!((r.max_bounces, r.target_spp), (16, 512));
    assert_eq!(
        (r.camera_yaw, r.camera_pitch, r.camera_distance),
        (0.7, 0.3, 3.0)
    );
    assert_eq!(r.view_tab, 1);
    assert_eq!(payload.design_name.as_deref(), Some("round.asc"));
    assert!(payload.design_unsaved);
    // Fields the first build did not write take the desktop defaults.
    let defaults = RenderSettings::default();
    assert!(r.link_material && r.denoise && r.light.use_hdr);
    // GPU rendering is on by default.
    assert!(!r.axis.c_axis_override && r.gpu_enabled);
    assert_eq!(r.export, defaults.export);
    // Sanitising changes nothing that was in range.
    assert_eq!(&r.clone().sanitized(), r);

    // Written back, every original key keeps its value.
    let original: serde_json::Value = serde_json::from_str(FIRST_BUILD_PAYLOAD).expect("json");
    let written: serde_json::Value =
        serde_json::from_str(&payload.to_json().expect("writes")).expect("json");
    for (key, value) in original["render"].as_object().expect("object") {
        assert_eq!(&written["render"][key], value, "render.{key}");
    }
    assert_eq!(written["design_name"], original["design_name"]);
    assert_eq!(written["design_unsaved"], original["design_unsaved"]);
    assert_eq!(
        SessionPayload::from_json(&payload.to_json().expect("writes")),
        Ok(payload)
    );
}

#[test]
fn empty_partial_and_out_of_range_payloads_are_repaired() {
    assert_eq!(
        SessionPayload::from_json("{}"),
        Ok(SessionPayload::default())
    );
    assert!(SessionPayload::from_json("not json").is_err());
    let wild = SessionPayload::from_json(
        r#"{"render":{"exposure":99.0,"max_bounces":1,"target_spp":100000,"lighting":"nope",
            "backdrop_index":9,"head_shadow_deg":80.0,"frosted_girdle":true,"inclusion_position":0.5,
            "inclusion_sigma_s":-1.0,"edge_rounding_radius":1.0,
            "stone_width_mm":50.0,"c_axis_tilt_deg":400.0,"view_tab":7,
            "export":{"long_edge":99999,"spp":1,"color_space":5}}}"#,
    )
    .expect("parses")
    .render
    .sanitized();
    assert_eq!(wild.exposure, EXPOSURE_RANGE.1);
    assert_eq!(wild.max_bounces, BOUNCE_RANGE.0);
    assert_eq!(wild.target_spp, LIVE_SPP_RANGE.1);
    assert_eq!(wild.lighting_preset(), LightingPreset::LightTent);
    assert_eq!(wild.backdrop_index, Backdrop::from_index(9).index());
    assert_eq!(wild.backdrop_index, Backdrop::White.index());
    assert_eq!(wild.head_shadow_deg, HEAD_SHADOW_RANGE.1);
    // The stone effects are the design's now: the old per-browser keys load without error
    // and are ignored, and a stored payload keeps no copy of them.
    let written = serde_json::to_value(&wild).expect("json");
    for gone in [
        "frosted_girdle",
        "inclusion_sigma_s",
        "edge_rounding_radius",
    ] {
        assert!(
            written.get(gone).is_none(),
            "RenderSettings still stores {gone:?}"
        );
    }
    assert_eq!(wild.stone_width_mm, STONE_WIDTH_RANGE.1);
    assert_eq!(wild.c_axis_tilt_deg, 90.0);
    assert_eq!(wild.view_tab, 2);
    assert_eq!(wild.export.long_edge, MAX_EXPORT_EDGE);
    assert_eq!(wild.export.spp, EXPORT_MIN_SPP);
    assert_eq!(wild.export.color_space, MAX_EXPORT_COLOR_SPACE_INDEX);
    assert_eq!(wild.export.color_space, 2, "Rec.2020 is the last space");
    let nan = RenderSettings {
        exposure: f32::NAN,
        camera_distance: f32::INFINITY,
        ..RenderSettings::default()
    }
    .sanitized();
    assert_eq!(nan.exposure, 1.0);
    let nan_shadow = RenderSettings {
        head_shadow_deg: f32::NAN,
        ..RenderSettings::default()
    }
    .sanitized();
    assert_eq!(nan_shadow.head_shadow_deg, DEFAULT_HEAD_SHADOW_DEG);
    assert_eq!(
        RenderSettings::default().lighting_spec().head_shadow_deg,
        16.0
    );
    assert_eq!(nan.camera_distance, 2.4, "non-finite takes the default");
}

/// An old payload (no `surface_glare` key) loads the unscaled `1.0`; a dialled-in value
/// round-trips, an out-of-range one is limited and NaN reads as the default.
#[test]
fn surface_glare_defaults_round_trips_and_is_limited() {
    let old = SessionPayload::from_json(FIRST_BUILD_PAYLOAD).expect("parses");
    assert_eq!(old.render.surface_glare.to_bits(), 1.0f32.to_bits());
    assert_eq!(
        old.render.lighting_spec().surface_glare.to_bits(),
        1.0f32.to_bits()
    );

    let mut payload = SessionPayload::default();
    payload.render.surface_glare = 0.4;
    let back = SessionPayload::from_json(&payload.to_json().expect("writes")).expect("parses");
    assert_eq!(back.render.surface_glare.to_bits(), 0.4f32.to_bits());
    assert_eq!(
        back.render.lighting_spec().surface_glare.to_bits(),
        0.4f32.to_bits()
    );

    for (written, expected) in [(-0.5_f32, 0.0_f32), (3.0, 1.0), (f32::NAN, 1.0)] {
        let settings = RenderSettings {
            surface_glare: written,
            ..RenderSettings::default()
        }
        .sanitized();
        assert_eq!(settings.surface_glare.to_bits(), expected.to_bits());
    }
    let wild = SessionPayload::from_json(r#"{"render":{"surface_glare":-2.0}}"#)
        .expect("parses")
        .render
        .sanitized();
    assert_eq!(wild.surface_glare.to_bits(), 0.0f32.to_bits());
}

/// The slider's percent maps like the desktop's (`surface_glare_from_percent` and its inverse).
#[test]
fn the_glare_slider_percent_snaps_to_five() {
    assert_eq!(
        surface_glare_from_percent(100.0).to_bits(),
        1.0f32.to_bits()
    );
    assert_eq!(surface_glare_from_percent(0.0).to_bits(), 0.0f32.to_bits());
    assert_eq!(surface_glare_from_percent(52.0).to_bits(), 0.5f32.to_bits());
    assert_eq!(surface_glare_from_percent(-9.0).to_bits(), 0.0f32.to_bits());
    assert_eq!(
        surface_glare_from_percent(180.0).to_bits(),
        1.0f32.to_bits()
    );
    assert_eq!(
        surface_glare_from_percent(f32::NAN).to_bits(),
        1.0f32.to_bits()
    );
    assert_eq!(percent_from_surface_glare(0.5).to_bits(), 50.0f32.to_bits());
    assert_eq!(
        percent_from_surface_glare(2.0).to_bits(),
        100.0f32.to_bits()
    );
    let half = RenderSettings {
        surface_glare: 0.5,
        ..RenderSettings::default()
    };
    assert_eq!(half.surface_glare_percent().to_bits(), 50.0f32.to_bits());
}

#[test]
fn the_auto_solve_budget_defaults_round_trips_and_is_capped() {
    // A payload without the budget takes the desktop's 300 ms.
    let old = SessionPayload::from_json(FIRST_BUILD_PAYLOAD).expect("parses");
    assert_eq!(old.auto_solve_budget_ms, DEFAULT_AUTO_SOLVE_BUDGET_MS);
    assert_eq!(old.auto_solve_budget(), 300);
    // Off (0) is a real choice and survives the round trip.
    let off = SessionPayload {
        auto_solve_budget_ms: 0,
        ..SessionPayload::default()
    };
    let back = SessionPayload::from_json(&off.to_json().expect("writes")).expect("parses");
    assert_eq!(back.auto_solve_budget(), 0);
    let wild = SessionPayload::from_json(r#"{"auto_solve_budget_ms":99999999}"#).expect("parses");
    assert_eq!(wild.auto_solve_budget(), 60_000);
    // The combo's five entries, and the desktop's "anything else reads 3 s".
    assert_eq!(AUTO_SOLVE_BUDGETS_MS, [0, 150, 300, 1000, 3000]);
    assert_eq!(auto_solve_budget_index(0), 0);
    assert_eq!(auto_solve_budget_index(300), 2);
    assert_eq!(auto_solve_budget_index(1000), 3);
    assert_eq!(auto_solve_budget_index(777), 4);
}

#[test]
fn the_c_axis_matches_the_desktop_angles() {
    let close = |a: Vec3, b: Vec3| (a - b).length() < 1e-6;
    assert!(close(c_axis_from_angles(0.0, 0.0), Vec3::Y));
    assert!(close(c_axis_from_angles(90.0, 0.0), Vec3::X));
    assert!(close(c_axis_from_angles(90.0, 90.0), Vec3::Z));
    // An off-axis pair against hand-computed values (tilt 37 degrees from +Y, azimuth
    // 211 degrees): x = sin 37 * cos 211, y = cos 37, z = sin 37 * sin 211.
    let axis = c_axis_from_angles(37.0, 211.0);
    assert!(
        (axis - Vec3::new(-0.515_856, 0.798_636, -0.309_958)).length() < 1e-5,
        "{axis:?}"
    );
    assert!((axis.length() - 1.0).abs() < 1e-6, "a unit vector");
}

fn linked_design() -> Design {
    let mut design = pleochroma_editor::EditorSession::fresh().design;
    design.material = MaterialSelection {
        name: Some("Sapphire".to_string()),
        refractive_index_override: Some(1.765),
        body_color_override: Some([0.2, 0.3, 0.9]),
        ..MaterialSelection::default()
    };
    design.girdle_diameter_mm = Some(6.5);
    design
}

/// The desktop's render context for the same settings, built with its own
/// conversions, against the web spec: field by field, then the built scene.
#[test]
fn a_linked_scene_matches_the_desktop_render_context() {
    let settings = RenderSettings {
        material: "Diamond".to_string(),
        lighting: LightingPreset::DaylightDome.label().to_string(),
        exposure: 1.3,
        light_yaw_deg: 200.0,
        light_pitch_deg: 89.9,
        backdrop_index: Backdrop::White.index(),
        max_bounces: 9,
        axis: AxisSwitches {
            c_axis_override: true,
            ..AxisSwitches::default()
        },
        c_axis_tilt_deg: 30.0,
        c_axis_azimuth_deg: 45.0,
        stone_width_mm: 3.0,
        ..RenderSettings::default()
    };
    // The linked design's own axis and stone effects are the ones traced and drawn (the
    // per-user 30/45 above is ignored while linked; here the design holds the same angles, so
    // the desktop comparison below still reads the same vector).
    let mut design = linked_design();
    design.render_effects = StoneRenderEffects {
        c_axis_override_enabled: true,
        c_axis_tilt_deg: 30.0,
        c_axis_azimuth_deg: 45.0,
        inclusion_sigma_s: 0.4,
        girdle_frosted: true,
        edge_rounding_radius: 0.01,
        ..StoneRenderEffects::default()
    };
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = render_material(&settings, Some(&design), &[]).expect("resolves");
    assert_eq!(material.name, "Sapphire");
    assert_eq!(
        material.stone_width_mm, 6.5,
        "the design's girdle, not the slider"
    );
    let spec = scene_spec(
        &settings,
        &SceneInputs {
            planes: &planes,
            material: &material,
            custom_materials: &[],
            library: &[],
            width: 10,
            height: 7,
            hdr_id: None,
        },
    );

    // The desktop's `RenderContext` fields for these settings.
    let light_yaw = 200.0_f32.to_radians();
    let light_pitch = 89.9_f32.to_radians().clamp(0.15, 1.55);
    assert_eq!(spec.lighting.light_yaw.to_bits(), light_yaw.to_bits());
    assert_eq!(spec.lighting.light_pitch.to_bits(), light_pitch.to_bits());
    assert_eq!(spec.lighting.preset(), LightingPreset::DaylightDome);
    assert_eq!(spec.lighting.backdrop(), Backdrop::White);
    assert_eq!(spec.lighting.exposure, 1.3);
    assert_eq!(spec.finishes, FinishSpec::FrostedGirdle);
    assert_eq!(spec.max_bounces, 9);
    assert_eq!(
        (spec.camera.yaw, spec.camera.pitch, spec.camera.distance),
        (0.35, 1.15, 2.4)
    );
    let overrides = MaterialOverrides {
        inclusion_sigma_s: 0.4,
        c_axis_override: Some(c_axis_from_angles(30.0, 45.0)),
        alpha_axis_override: None,
        edge_rounding_radius: 0.01,
        stone_width_mm: 6.5,
    };
    let web = spec.material.overrides.to_overrides();
    assert_eq!(web.inclusion_sigma_s, overrides.inclusion_sigma_s);
    assert_eq!(web.c_axis_override, overrides.c_axis_override);
    assert_eq!(web.edge_rounding_radius, overrides.edge_rounding_radius);
    assert_eq!(web.stone_width_mm, overrides.stone_width_mm);

    // The desktop's material: `sync_viewport_material_link`'s override, then
    // `resolve_material_and_quality` and `apply_material_overrides`.
    let named = pleochroma_cut_core::MaterialSelection {
        name: Some("Sapphire".to_owned()),
        ..design.material
    };
    let material_override =
        resolve_stone_material(&named, f64::NAN, &EditorMaterialLookup::new(&[]))
            .ok()
            .map(|material| material.rendered(f64::from(overrides.stone_width_mm)));
    let desktop_material = apply_material_overrides(
        material_override
            .or_else(|| find_material(&[], "Sapphire").cloned())
            .expect("resolves"),
        &overrides,
        measure_model_width(&planes),
    );
    let scene = OwnedScene::build(&spec, None).expect("builds");
    assert_eq!(scene.material(), &desktop_material);
}

/// The design's stone effects reach the scene through `render_material`, linked or not.
///
/// A design with haze, edge rounding and a frosted girdle gives the scene those overrides
/// and `FinishSpec::FrostedGirdle` with `link_material` true and false; without a design
/// everything is off.
#[test]
fn the_design_effects_reach_the_scene_linked_or_not() {
    let effects = StoneRenderEffects {
        inclusion_sigma_s: 0.4,
        edge_rounding_radius: 0.01,
        girdle_frosted: true,
        ..StoneRenderEffects::default()
    };
    let mut design = linked_design();
    design.render_effects = effects;
    let planes = StandardGemCuts::standard_round_brilliant();
    for link_material in [true, false] {
        let settings = RenderSettings {
            link_material,
            ..RenderSettings::default()
        };
        let material = render_material(&settings, Some(&design), &[]).expect("resolves");
        assert_eq!(material.design_effects, Some(effects));
        let spec = scene_spec(
            &settings,
            &SceneInputs {
                planes: &planes,
                material: &material,
                custom_materials: &[],
                library: &[],
                width: 10,
                height: 7,
                hdr_id: None,
            },
        );
        assert_eq!(
            spec.material.overrides.inclusion_sigma_s.to_bits(),
            0.4_f32.to_bits(),
            "haze, linked {link_material}"
        );
        assert_eq!(
            spec.material.overrides.edge_rounding_radius.to_bits(),
            0.01_f32.to_bits(),
            "edge rounding, linked {link_material}"
        );
        assert_eq!(
            spec.finishes,
            FinishSpec::FrostedGirdle,
            "frosted girdle, linked {link_material}"
        );
    }
    // Without a design the effects are off, even while the settings ask to link.
    let settings = RenderSettings::default();
    let material = render_material(&settings, None, &[]).expect("resolves");
    assert_eq!(material.design_effects, None);
    let spec = scene_spec(
        &settings,
        &SceneInputs {
            planes: &planes,
            material: &material,
            custom_materials: &[],
            library: &[],
            width: 10,
            height: 7,
            hdr_id: None,
        },
    );
    assert_eq!(
        spec.material.overrides.inclusion_sigma_s.to_bits(),
        0.0_f32.to_bits()
    );
    assert_eq!(
        spec.material.overrides.edge_rounding_radius.to_bits(),
        0.0_f32.to_bits()
    );
    assert_eq!(spec.finishes, FinishSpec::AllPolished);
}

#[test]
fn unlinked_uses_the_header_material_and_the_stone_width_control() {
    let settings = RenderSettings {
        material: "Spinel".to_string(),
        link_material: false,
        stone_width_mm: 4.0,
        ..RenderSettings::default()
    };
    let material = render_material(&settings, Some(&linked_design()), &[]).expect("resolves");
    assert_eq!(
        material,
        RenderMaterial {
            name: "Spinel".to_string(),
            typed_index: None,
            linked_design: None,
            linked_effects: None,
            design_effects: Some(linked_design().render_effects),
            stone_width_mm: 4.0,
        }
    );
    // No design: the header material even while linked.
    let linked = RenderSettings::default();
    assert_eq!(
        render_material(&linked, None, &[]).expect("resolves").name,
        "Diamond"
    );
    // A linked design naming a material nobody has is refused, not substituted.
    let mut design = linked_design();
    design.material.name = Some("Unobtainium".to_string());
    let reason = render_material(&linked, Some(&design), &[]).expect_err("refused");
    assert!(
        reason.contains("Unobtainium") && reason.contains("not in the library"),
        "{reason}"
    );
}

/// finding: a linked design that names no material is rendered as the built-in its refractive
/// index matches, or refused with the catalog's sentence; a typed index alone keeps its flat
/// index as the scene material.
#[test]
fn a_linked_nameless_design_resolves_by_index_or_is_refused() {
    let linked = RenderSettings::default();
    let mut design = linked_design();
    design.material = MaterialSelection::default();
    design.meta.refractive_index = 2.417;
    let guessed = render_material(&linked, Some(&design), &[]).expect("guessed");
    assert_eq!(guessed.name, "Diamond");
    assert_eq!(guessed.typed_index, None);

    design.meta.refractive_index = 1.2;
    let reason = render_material(&linked, Some(&design), &[]).expect_err("no match");
    assert!(reason.contains("matches no listed material"), "{reason}");

    design.material.refractive_index_override = Some(1.6);
    let typed = render_material(&linked, Some(&design), &[]).expect("typed");
    let flat = crate::scene::linked_override(
        &typed.name,
        &design.material,
        &[],
        f64::from(typed.stone_width_mm),
    )
    .expect("the typed index stands in for the unlisted name");
    assert!((flat.dispersion.n_d() - 1.6).abs() < 1e-6);
}

const TYPED_RI_TITLE: &str = "Custom RI 1.7600";

fn namesake_physics_color() -> crate::custom_material_store::StoredCustomMaterial {
    use crate::custom_material_store::{STORED_CUSTOM_MATERIAL_VERSION, StoredCustomMaterial};
    use pleochroma::optics::chromophore::{
        ChromophoreCatalogue, ColorRecipe, ResolvedBands, resolve,
    };
    use pleochroma_cut_core::material::ColorMode;
    use pleochroma_editor::material_editor::LibraryMaterialRecord;

    let catalogue = ChromophoreCatalogue::global();
    let mut recipe = ColorRecipe::new("corundum", catalogue.data_version);
    recipe.set_amount("Cr", 0.5);
    let (tensor, _) = resolve(&recipe, catalogue).expect("a ruby recipe");
    recipe.resolved_bands = ResolvedBands::from_tensor(&tensor);
    let json = ColorMode::physics(recipe, [0.0; 3])
        .try_to_json()
        .expect("the recipe serialises");
    StoredCustomMaterial {
        version: STORED_CUSTOM_MATERIAL_VERSION,
        record: LibraryMaterialRecord {
            name: TYPED_RI_TITLE.to_owned(),
            color_recipe_json: Some(json),
            ..LibraryMaterialRecord::default()
        },
        pattern_json: None,
        zoning_json: None,
        zoning_relative: false,
        updated_ms: 0.0,
    }
}

fn namesake_materials() -> [GemMaterial; 4] {
    use glam::Vec3;
    use pleochroma::optics::inclusions::{CrystalDir, CrystalFrame, Family, FamilyKind};

    let custom = |name| GemMaterial::new_custom(name, 1.9, 0.014, 0.0, [0.0; 3]);
    let silk = CrystalFrame::new(Vec3::Y, None).resolve(&[Family {
        kind: FamilyKind::Needle,
        dir: CrystalDir::AlongC,
        sigma: 0.2,
        p: 2,
        lobe: 0.05,
        rho: 0.0,
    }]);
    let mut zoned = GemMaterial::ametrine().with_inclusions(silk);
    zoned.name = "My zoned gem".to_owned();
    [
        custom(TYPED_RI_TITLE).with_inclusions(silk),
        custom("My plain gem"),
        custom("custom ri 1.7600"),
        zoned,
    ]
}

#[test]
fn a_linked_typed_index_bypasses_library_aliases_in_the_worker_scene() {
    use crate::scene::{MaterialSpec, resolve_scene_material};
    use pleochroma::optics::dispersion::DispersionModel;

    let mut design = linked_design();
    design.material = MaterialSelection {
        refractive_index_override: Some(1.76),
        ..MaterialSelection::default()
    };
    let settings = RenderSettings::default();
    let customs = namesake_materials();
    let library = [namesake_physics_color()];
    let planes = StandardGemCuts::standard_round_brilliant();
    let scene = |settings: &RenderSettings, material: &RenderMaterial| {
        scene_spec(
            settings,
            &SceneInputs {
                planes: &planes,
                material,
                custom_materials: &customs,
                library: &library,
                width: 8,
                height: 8,
                hdr_id: None,
            },
        )
        .material
    };

    let typed = render_material(&settings, Some(&design), &customs).expect("typed");
    assert_eq!(typed.name, TYPED_RI_TITLE);
    assert_eq!(typed.typed_index.map(f64::to_bits), Some(1.76_f64.to_bits()));
    let encoded = postcard::to_allocvec(&scene(&settings, &typed)).expect("encode material");
    let received: MaterialSpec = postcard::from_bytes(&encoded).expect("decode material");
    assert_eq!(
        received
            .custom_materials
            .iter()
            .map(|gem| gem.name.as_str())
            .collect::<Vec<_>>(),
        ["My plain gem", "My zoned gem"]
    );
    let [None, Some(_)] = received.custom_material_inclusions.as_slice() else {
        panic!("only the retained zoned gem carries inclusions");
    };
    assert_eq!(received.custom_material_zoning, [None, customs[3].zoning.clone()]);
    assert!(received.physics_color.is_empty());
    let resolved = resolve_scene_material(&received, &planes).expect("trace the typed index");
    assert_eq!(
        resolved.dispersion,
        DispersionModel::Cauchy {
            a: 1.76,
            b: 0.0,
            c: 0.0,
        }
    );

    design.material.name = Some(TYPED_RI_TITLE.to_owned());
    let named = render_material(&settings, Some(&design), &customs).expect("catalog host");
    assert_eq!(named.typed_index, None);
    let named_scene = scene(&settings, &named);
    assert_eq!(named_scene.custom_materials.len(), customs.len());
    assert!(!named_scene.physics_color.is_empty());
    let resolved_named = resolve_scene_material(&named_scene, &planes).expect("trace the host");
    assert!((resolved_named.dispersion.n_d() - 1.76).abs() < 1e-6);
    assert_ne!(resolved_named.dispersion, resolved.dispersion);

    let own = RenderSettings {
        material: TYPED_RI_TITLE.to_owned(),
        link_material: false,
        ..settings
    };
    let unlinked = render_material(&own, Some(&design), &customs).expect("own material");
    assert_eq!(unlinked.typed_index, None);
    let own_scene = scene(&own, &unlinked);
    assert!(own_scene.linked_design.is_none());
    assert!(!own_scene.physics_color.is_empty());
    let resolved_own = resolve_scene_material(&own_scene, &planes).expect("own catalog entry");
    assert_eq!(resolved_own.dispersion, customs[0].dispersion);
}

#[test]
fn the_option_lists_match_the_desktop() {
    let options = material_options(&[]);
    assert_eq!(options.len(), GemMaterial::all_materials().len());
    assert!(
        options
            .windows(2)
            .all(|w| w[0].to_ascii_lowercase() <= w[1].to_ascii_lowercase())
    );
    let custom = GemMaterial::new_custom("Zz custom", 1.6, 0.01, 0.0, [0.0; 3]);
    assert_eq!(
        material_options(&[custom]).last().map(String::as_str),
        Some("Zz custom")
    );
    // A custom material is listed among the built-ins by its name, not appended: the whole
    // list stays alphabetical.
    let middle = GemMaterial::new_custom("mid custom", 1.6, 0.01, 0.0, [0.0; 3]);
    let mixed = material_options(&[middle]);
    assert!(
        mixed
            .windows(2)
            .all(|w| w[0].to_lowercase() <= w[1].to_lowercase()),
        "{mixed:?}"
    );
    let at = mixed
        .iter()
        .position(|n| n == "mid custom")
        .expect("listed");
    assert_ne!(at, mixed.len() - 1);
    assert_eq!(lighting_options()[0], LightingPreset::LightTent.title());
    assert_eq!(lighting_options()[1], LightingPreset::IsoHemisphere.title());
    assert_eq!(lighting_options()[2], LightingPreset::WhiteTray.title());
    assert_eq!(lighting_options()[5], LightingPreset::DaylightDome.title());
    assert_eq!(lighting_options().len(), 13, "no UV lamp is offered");
    let uv = RenderSettings {
        lighting: LightingPreset::UvLamp365.label().to_string(),
        ..RenderSettings::default()
    };
    assert_eq!(uv.lighting_preset(), LightingPreset::default());
    assert_eq!(uv.sanitized().lighting, LightingPreset::default().label());
}

#[test]
fn gpu_enabled_defaults_to_true_and_round_trips() {
    // GPU rendering is on by default.
    assert!(RenderSettings::default().gpu_enabled);
    let payload = SessionPayload::from_json(FIRST_BUILD_PAYLOAD).expect("parses");
    assert!(payload.render.gpu_enabled);

    let mut updated = payload;
    updated.render.gpu_enabled = false;
    let json = updated.to_json().expect("writes");
    assert!(json.contains("\"gpu_enabled\":false"));

    let back = SessionPayload::from_json(&json).expect("parses");
    assert!(!back.render.gpu_enabled);
    assert_eq!(back, updated);
}

/// A record from before settings version 1: GPU rendering explicitly off, no `settings_version`.
const PRE_MIGRATION_OFF: &str =
    r#"{"render":{"material":"Sapphire","gpu_enabled":false,"target_spp":512},"design_name":null}"#;

#[test]
fn an_old_record_with_the_gpu_off_is_switched_on_once() {
    let old = SessionPayload::from_json(PRE_MIGRATION_OFF).expect("parses");
    assert!(!old.render.gpu_enabled, "the stored value is read as it is");
    assert_eq!(old.settings_version, 0);

    let migrated = old.migrated();
    assert!(migrated.render.gpu_enabled);
    assert_eq!(migrated.settings_version, CURRENT_SETTINGS_VERSION);
    // Nothing else of the record changed.
    assert_eq!(migrated.render.material, "Sapphire");
    assert_eq!(migrated.render.target_spp, 512);
}

#[test]
fn a_record_without_the_flag_is_on_after_the_migration() {
    let old = SessionPayload::from_json(FIRST_BUILD_PAYLOAD).expect("parses");
    assert!(old.migrated().render.gpu_enabled);
}

#[test]
fn no_record_gives_the_gpu_on_and_the_current_version() {
    let fresh = SessionPayload::default().migrated();
    assert!(fresh.render.gpu_enabled);
    assert_eq!(fresh.settings_version, CURRENT_SETTINGS_VERSION);
}

#[test]
fn a_user_who_switched_it_off_after_the_migration_stays_off() {
    // First load of the old record: migrated, then the user switches the GPU off and the page
    // saves (the page always writes `CURRENT_SETTINGS_VERSION`).
    let mut payload = SessionPayload::from_json(PRE_MIGRATION_OFF)
        .expect("parses")
        .migrated();
    payload.render.gpu_enabled = false;
    let stored = payload.to_json().expect("writes");
    assert!(stored.contains("\"settings_version\":2"), "{stored}");

    // Every later load: parse, migrate. The off stays off, however many times it loads.
    let mut loaded = SessionPayload::from_json(&stored)
        .expect("parses")
        .migrated();
    assert!(!loaded.render.gpu_enabled);
    loaded = loaded.migrated();
    assert!(!loaded.render.gpu_enabled);
    assert_eq!(loaded, payload);
}

#[test]
fn the_migration_runs_once() {
    let once = SessionPayload::from_json(PRE_MIGRATION_OFF)
        .expect("parses")
        .migrated();
    // A second run is a no-op, even over a hand-edited off.
    let mut edited = once.clone();
    edited.render.gpu_enabled = false;
    assert_eq!(edited.clone().migrated(), edited);
    assert_eq!(once.clone().migrated(), once);
}

#[test]
fn a_record_from_a_newer_build_keeps_its_version_and_its_value() {
    let newer = SessionPayload {
        render: RenderSettings {
            gpu_enabled: false,
            ..RenderSettings::default()
        },
        settings_version: CURRENT_SETTINGS_VERSION + 1,
        ..SessionPayload::default()
    };
    let after = newer.clone().migrated();
    assert_eq!(after, newer);
}

#[test]
fn a_payload_without_the_axis_toggle_loads_the_default() {
    // A payload written before the Crystal Axis toggle existed loads the desktop preference's
    // default: off.
    let payload = SessionPayload::from_json(FIRST_BUILD_PAYLOAD).expect("parses");
    assert!(!RenderSettings::default().axis.show_crystal_axis);
    assert!(!payload.render.axis.show_crystal_axis);
    // Sanitising keeps it, and a partial payload without the field is off too.
    assert!(!payload.render.sanitized().axis.show_crystal_axis);
    let partial =
        SessionPayload::from_json(r#"{"render":{"material":"Sapphire"}}"#).expect("parses");
    assert!(!partial.render.axis.show_crystal_axis);
}

#[test]
fn the_axis_toggle_round_trips() {
    let payload = SessionPayload {
        render: RenderSettings {
            axis: AxisSwitches {
                show_crystal_axis: true,
                ..AxisSwitches::default()
            },
            ..RenderSettings::default()
        },
        ..SessionPayload::default()
    };
    let json = payload.to_json().expect("writes");
    assert!(json.contains("\"show_crystal_axis\":true"), "{json}");
    let back = SessionPayload::from_json(&json).expect("parses");
    assert!(back.render.axis.show_crystal_axis);
    assert_eq!(back, payload);

    let off = SessionPayload {
        render: RenderSettings {
            axis: AxisSwitches::default(),
            ..RenderSettings::default()
        },
        ..SessionPayload::default()
    };
    let json = off.to_json().expect("writes");
    assert!(json.contains("\"show_crystal_axis\":false"), "{json}");
    let back = SessionPayload::from_json(&json).expect("parses");
    assert!(!back.render.axis.show_crystal_axis);
    assert_eq!(back, off);
}
