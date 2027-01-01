//! Scene parity: [`OwnedScene::build`] against the desktop's own recipe, field by field.
//!
//! The desktop's builder is private (`apps/pleochroma-cut/src/bridge/render_thread`),
//! so [`desktop_recipe`] reproduces it with the same public `pleochroma` calls in the
//! same order: the explicit material or `find_material` (falling back to diamond, which the
//! desktop's suspension flag makes unreachable), the `StoneWidthCache` adapter's
//! `needs_model_width`-gated width measurement, `GirdleFinishCache`'s `girdle_facet_finishes`,
//! `Camera::new(yaw, pitch, distance, 42.0)`, the environment formula and the turn of that
//! environment for the camera (`EnvironmentSource::for_viewer`).
//!
//! The child modules hold the custom material specs (`custom_materials`), the environment
//! and lighting (`lighting`), and the scene errors and material resolution (`resolution`).

use super::*;
use pleochroma::{
    geometry::{cuts::StandardGemCuts, girdle::girdle_facet_finishes},
    optics::raytracer::build_plane_soa,
    render_setup::{
        MaterialOverrides, apply_material_overrides, find_material, measure_model_width, needs_model_width,
    },
    renderer::{cpu_frame::trace_pixels_interleaved, frame_scene::FrameScene},
};
use pleochroma_cut_core::MaterialSelection;
use pleochroma_editor::material_lookup::{EditorMaterialLookup, resolve_stone_material};

mod custom_materials;
mod lighting;
mod resolution;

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
    // `inspector::sync_viewport_material_link`.
    let material_override = s.linked_selection.as_ref().and_then(|selection| {
        let named = MaterialSelection {
            name: Some(s.material_name.to_owned()),
            ..selection.clone()
        };
        resolve_stone_material(
            &named,
            f64::NAN,
            &EditorMaterialLookup::new(&s.custom_materials),
        )
        .ok()
        .map(|material| material.rendered(f64::from(s.overrides.stone_width_mm)))
    });
    let material = material_override
        .or_else(|| find_material(&s.custom_materials, s.material_name).cloned())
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
    let camera =
        Camera::new(s.yaw, s.pitch, s.distance, 42.0).expect("the test scene's camera is valid");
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
        .with_backdrop(s.backdrop.resolve(s.preset, s.light_yaw, s.light_pitch))
        .for_viewer(camera.forward);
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
            ..MaterialSpec::catalogue(s.material_name.to_string())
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
                surface_glare: ga,
                head_shadow_deg: ha,
                sky_axis: xa,
                tray_shadow: sa,
                tray_mirror: ma,
            },
            EnvironmentSource::Studio {
                preset: pb,
                exposure: eb,
                light_yaw: yb,
                light_pitch: qb,
                backdrop: bb,
                surface_glare: gb,
                head_shadow_deg: hb,
                sky_axis: xb,
                tray_shadow: sb,
                tray_mirror: mb,
            },
        ) => {
            assert_eq!(pa, pb, "preset");
            assert_eq!(
                [ea, ya, qa, ba, ga, ha].map(f32::to_bits),
                [eb, yb, qb, bb, gb, hb].map(f32::to_bits),
                "exposure / light yaw / light pitch / backdrop / glare / head shadow"
            );
            assert_eq!(vec_bits(xa), vec_bits(xb), "sky axis");
            assert_eq!(sa.is_some(), sb.is_some(), "tray shadow");
            assert!(ma == mb, "tray mirror");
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
        .expect("a valid frame")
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

/// Diamond with a camera 40 degrees from table up, under `preset`.
fn tilted_settings(preset: LightingPreset) -> DesktopSettings {
    DesktopSettings {
        material_name: "Diamond",
        custom_materials: Vec::new(),
        linked_selection: None,
        overrides: no_overrides(),
        girdle_frosted: false,
        yaw: 0.6,
        pitch: std::f32::consts::FRAC_PI_2 - 40.0_f32.to_radians(),
        distance: 4.2,
        preset,
        exposure: 1.0,
        light_yaw: 0.4,
        light_pitch: 0.35,
        backdrop: Backdrop::AsLit,
    }
}

/// A tilted camera under the two lightings that stay with the viewer. Fails if the
/// web scene and the desktop recipe turn their light differently.
#[test]
fn a_tilted_frame_under_a_viewer_lighting_matches_the_desktop() {
    check_parity(&tilted_settings(LightingPreset::IsoHemisphere), Vec::new());
    check_parity(&tilted_settings(LightingPreset::Aset), Vec::new());
}

/// The control of the comparison. A desktop side that drops the turned axis is
/// noticed by the field comparison, by name, and by the traced pixels.
#[test]
fn the_parity_comparison_notices_a_dropped_axis() {
    let s = tilted_settings(LightingPreset::IsoHemisphere);
    let planes = StandardGemCuts::standard_round_brilliant();
    let desktop = desktop_recipe(&s, &planes);
    let web = OwnedScene::build(&web_spec(&s, &planes, Vec::new()), None).expect("builds");
    let mut dropped = desktop.environment;
    if let EnvironmentSource::Studio {
        ref mut sky_axis, ..
    } = dropped
    {
        *sky_axis = glam::Vec3::Y;
    }
    let web_frame = web.frame_scene();
    let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        assert_environment_eq(web_frame.environment, dropped);
    }))
    .expect_err("a dropped axis must not compare equal");
    let message = refused.downcast_ref::<String>().expect("an assertion text");
    assert!(message.contains("sky axis"), "{message}");
    let dropped_frame = FrameScene {
        environment: dropped,
        ..web_frame
    };
    assert_ne!(trace_bits(&web_frame), trace_bits(&dropped_frame));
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

/// A still picture keeps the live scene's material and lighting (exposure and backdrop
/// included) and takes its own planes, camera pose and square frame.
#[test]
fn a_still_keeps_the_live_light_and_takes_its_own_pose_and_size() {
    let live_planes = StandardGemCuts::standard_round_brilliant();
    let live = SceneSpec {
        planes: planes_to_data(&live_planes),
        finishes: FinishSpec::FrostedGirdle,
        material: MaterialSpec::catalogue("Sapphire"),
        camera: CameraSpec {
            yaw: 0.6,
            pitch: 0.35,
            distance: 4.2,
        },
        lighting: LightingSpec::new(
            LightingPreset::LightTent,
            1.3,
            0.4,
            0.35,
            Backdrop::White,
            16.0,
        )
        .with_surface_glare(0.6)
        .with_hdr_turn(30.0, true),
        max_bounces: 8,
        width: 960,
        height: 540,
        hdr_id: Some(7),
    };
    let still_planes = planes_to_data(&StandardGemCuts::emerald_cut());
    let pose = CameraSpec {
        yaw: -0.5,
        pitch: 1.2,
        distance: 6.5,
    };
    let still = still_spec(&live, still_planes.clone(), pose, 256);
    assert_eq!((still.width, still.height), (256, 256));
    assert_eq!(still.camera, pose);
    assert_eq!(still.planes, still_planes);
    assert_eq!(still.material, live.material);
    assert_eq!(still.lighting, live.lighting);
    assert_eq!(
        still.lighting.exposure.to_bits(),
        live.lighting.exposure.to_bits()
    );
    assert_eq!(still.lighting.backdrop_index, live.lighting.backdrop_index);
    assert_eq!(still.finishes, live.finishes);
    assert_eq!(still.max_bounces, live.max_bounces);
    assert_eq!(still.hdr_id, live.hdr_id);
}
