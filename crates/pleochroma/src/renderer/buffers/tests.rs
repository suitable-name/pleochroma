//! CPU-side pins for the WGSL layout invariants documented across this module tree, plus
//! the material/facet-finish encoding functions' mapping behaviour.

use core::mem::offset_of;

use crate::optics::materials::MaterialProblem;

use super::{
    DispersionParams, GpuAbsorptionBand, GpuGemMaterial, GpuTransportParams, GpuWavefrontParams,
    StudioLight, band_shape, encode_facet_finishes, facet_finish,
    material::{empty_bands, encode_bands},
};

/// The studio-rig uniform most layout tests start from: one pixel, one bounce, 6500 K.
fn studio_base() -> GpuTransportParams {
    GpuTransportParams::new(
        1,
        1,
        0,
        1,
        0.0,
        StudioLight::new(6500.0, 1.0, 1.0, 0.0, 0.0),
        [1.0; 3],
    )
}
use crate::optics::{absorption::AbsorptionBand, raytracer::FacetFinish};

/// A map reaches the GPU only through `EnvironmentMap::from_rgb`, which refuses a zero
/// width or height, so the texel helpers never see a zero size; and the one-texel map, the
/// smallest they do see, evaluates finite everywhere (its wrap and clamp stay in range).
#[test]
fn a_zero_sized_environment_map_is_refused_and_a_one_texel_map_evaluates() {
    use crate::renderer::env_map::{EnvMapError, EnvironmentMap};
    for (width, height) in [(0, 0), (0, 3), (3, 0)] {
        assert!(matches!(
            EnvironmentMap::from_rgb(width, height, Vec::new()),
            Err(EnvMapError::ZeroSized)
        ));
    }
    let map = EnvironmentMap::from_rgb(1, 1, vec![[0.5, 0.25, 0.125]]).expect("a one-texel map");
    for dir in [
        glam::Vec3::X,
        glam::Vec3::NEG_X,
        glam::Vec3::Y,
        glam::Vec3::NEG_Y,
        glam::Vec3::Z,
    ] {
        let rgb = map.radiance_rgb(dir);
        assert!(rgb.iter().all(|c| c.is_finite()), "{dir:?}: {rgb:?}");
    }
}

/// The docs name a function where it lives. `nee_contribution_hg_scatter` is in
/// `scattering/hg_nee.rs` (re-exported only under `gpu` test builds), so the frosted docs link the
/// module path, and the frame docs name `hg.rs` and `hg_nee.rs`, not a `scattering.rs`.
#[test]
fn docs_name_the_real_place_of_nee_contribution_hg_scatter() {
    let frosted_source = include_str!("../../optics/raytracer/scattering/frosted.rs");
    let frosted = pleochroma_rules::doc_block(
        frosted_source,
        "pub(crate) fn nee_contribution_frosted_exterior(",
    )
    .expect("the frosted exterior NEE has a doc block");
    assert!(!frosted.contains("(super::nee_contribution_hg_scatter)"));
    assert!(frosted.contains("(super::hg_nee::nee_contribution_hg_scatter)"));
    let frame = pleochroma_rules::module_doc(include_str!("../gpu/frame/mod.rs"))
        .expect("the frame module has a module doc");
    assert!(!frame.contains("(all in `scattering.rs`)"));
    assert!(frame.contains("`scattering/hg_nee.rs`"));
}

/// Step 02e of `scripts/retest.sh` runs the two CPU golden targets, and the shared
/// lib-test build before the 02 steps leaves 02e out (it has no lib binary), as its comment says.
#[test]
fn retest_step_02e_runs_the_two_cpu_golden_targets_without_the_lib_build() {
    // Read at run time: a literal include would make the script a source hash input.
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/retest.sh");
    let script = std::fs::read_to_string(path).expect("scripts/retest.sh");
    assert!(script.contains("step 02e-cpu-goldens cargo test --no-fail-fast -p pleochroma"));
    assert!(script.contains("--test raytracer_tests --test white_point"));
    assert!(script.contains("check_ran 02e-cpu-goldens"));
    assert!(
        script.contains(",02[bcxdgi]?,"),
        "the lib build pattern must not match 02e or 02h"
    );
}

/// `chunks_dispatched` (field, initialisers, counter bump and accessor) and the
/// `slots_under_settings` pair share one cfg, `any(test, feature = "gpu-self-test")` (and its
/// negation), so every feature set compiles with exactly one definition and no stray use. The
/// sorted plan is native only, so its pair adds `not(target_arch = "wasm32")` to both arms.
#[test]
fn the_self_test_only_items_of_the_gpu_frame_carry_one_cfg() {
    let gate = "#[cfg(any(test, feature = \"gpu-self-test\"))]\n";
    let native_gate =
        "#[cfg(all(any(test, feature = \"gpu-self-test\"), not(target_arch = \"wasm32\")))]\n";
    for (source, item, want) in [
        (
            include_str!("../gpu/frame/renderer.rs"),
            "pub(super) chunks_dispatched",
            gate,
        ),
        (
            include_str!("../gpu/frame/renderer.rs"),
            "chunks_dispatched: std::sync::atomic::AtomicUsize::new(0)",
            gate,
        ),
        (
            include_str!("../gpu/frame/async_impl.rs"),
            "chunks_dispatched: std::sync::atomic::AtomicUsize::new(0)",
            gate,
        ),
        (
            include_str!("../gpu/frame/sorted_plan.rs"),
            "pub(super) fn slots_under_settings",
            native_gate,
        ),
    ] {
        let at = source.find(item).expect("the item");
        let before = &source[..at];
        let line_start = before.rfind('\n').map_or(0, |i| i + 1);
        let head = &source[..line_start];
        assert!(head.ends_with(want), "{item} lost its self-test cfg");
    }
    let plan = include_str!("../gpu/frame/sorted_plan.rs");
    assert!(plan.contains(
        "#[cfg(all(not(any(test, feature = \"gpu-self-test\")), not(target_arch = \"wasm32\")))]\npub(super) const fn slots_under_settings"
    ));
}

/// `ColorVariant::validate_for` documents its band-bounds rule before `# Errors`, so
/// the Errors section is the list of problems alone.
#[test]
fn validate_for_keeps_the_band_bounds_note_out_of_its_errors_section() {
    let source = include_str!("../../optics/materials/variants/validate.rs");
    let block = pleochroma_rules::doc_block(source, "pub fn validate_for(")
        .expect("`validate_for` has a doc block");
    let bounds = block
        .find("The band bounds (centre within")
        .expect("the band-bounds note is in the doc block of `validate_for`");
    let errors = block
        .find("# Errors")
        .expect("the doc block has an Errors section");
    assert!(bounds < errors, "the note moved below `# Errors`");
    let section = &block[errors..];
    assert!(
        section.contains("The first [`VariantProblem`] found"),
        "the Errors section lists the problems: {section}"
    );
    assert!(
        !section.contains("The band bounds (centre within"),
        "the bounds note is inside the Errors section"
    );
}

/// The twin lookups state the same negated test and need no direction floor; the WGSL
/// tray lookups carry the same `!(dir.y < 0.0)` as `TrayShadowMap::plane_uv`.
#[test]
fn the_wgsl_tray_lookups_state_the_same_downward_test_as_the_cpu() {
    for source in [
        include_str!("../shaders/transport_bounce/tray_shadow.wgsl"),
        include_str!("../shaders/whitted/30_environment.wgsl"),
    ] {
        assert!(source.contains("!(dir.y < 0.0) || !(origin.y >"));
    }
}

/// `bytemuck::Pod` rules out uninitialized padding, not WGSL offset rules; the `offset_of!`
/// assertions in each sibling module check those. This pins the documented sizes as a `#[test]`.
#[test]
fn struct_sizes_match_documented_wgsl_layout() {
    assert_eq!(size_of::<DispersionParams>(), 112);
    assert_eq!(size_of::<GpuAbsorptionBand>(), 16);
    // The zone table, the biaxial curves (80) and the inclusion block (304) are appended
    // (see `renderer::buffers::zoning`, `material` and `inclusions`).
    assert_eq!(size_of::<GpuGemMaterial>(), 592 + 2576 + 80 + 304);
    assert_eq!(size_of::<GpuTransportParams>(), 144);
    assert_eq!(size_of::<GpuWavefrontParams>(), 16);
}

/// `GpuTransportParams::new`, the one place the bounce count is limited,
/// limits it to `MAX_TRACER_BOUNCES`; a request under the limit is kept as it is. The upload
/// builders of both engines are tested through their own `limit_the_bounce_count` tests.
#[test]
fn transport_params_max_bounces_is_limited_to_the_tracer_maximum() {
    use crate::optics::raytracer::MAX_TRACER_BOUNCES;
    let with_bounces = |requested: u32| {
        GpuTransportParams::new(
            1,
            requested,
            0,
            1,
            0.0,
            StudioLight::new(6500.0, 1.0, 1.0, 0.0, 0.0),
            [1.0; 3],
        )
        .max_bounces
    };
    assert_eq!(with_bounces(0), 0);
    assert_eq!(with_bounces(3), 3);
    assert_eq!(with_bounces(MAX_TRACER_BOUNCES), MAX_TRACER_BOUNCES);
    assert_eq!(with_bounces(MAX_TRACER_BOUNCES + 1), MAX_TRACER_BOUNCES);
    assert_eq!(with_bounces(u32::MAX), MAX_TRACER_BOUNCES);
}

/// The transport uniform's glare slot sits at offset 72, defaults to the neutral `1.0`
/// and clamps what a caller sets.
#[test]
fn transport_params_surface_glare_slot_defaults_to_one_and_clamps() {
    assert_eq!(offset_of!(GpuTransportParams, surface_glare), 72);
    let base = studio_base();
    assert_eq!(base.surface_glare.to_bits(), 1.0f32.to_bits());
    assert_eq!(
        base.with_surface_glare(0.4).surface_glare.to_bits(),
        0.4f32.to_bits()
    );
    assert_eq!(
        base.with_surface_glare(-1.0).surface_glare.to_bits(),
        0.0f32.to_bits()
    );
    assert_eq!(
        base.with_surface_glare(9.0).surface_glare.to_bits(),
        1.0f32.to_bits()
    );
}

/// The uniform's glare clamp and the environment's are one function, so the CPU and the
/// GPU slot give the same bits for every input, NaN and the infinities included.
#[test]
fn the_glare_clamp_of_the_uniform_is_the_environments_clamp() {
    let base = studio_base();
    for value in [
        -f32::INFINITY,
        -3.0,
        -0.0,
        0.0,
        0.25,
        1.0,
        7.0,
        f32::INFINITY,
        f32::NAN,
    ] {
        let env = crate::optics::raytracer::environment::clamp_surface_glare(value);
        assert_eq!(
            base.with_surface_glare(value).surface_glare.to_bits(),
            env.to_bits(),
            "glare {value}"
        );
    }
    let nan = base.with_surface_glare(f32::NAN).surface_glare;
    assert_eq!(nan.to_bits(), 1.0f32.to_bits(), "NaN means the neutral 1.0");
    // One body: the uniform setter calls the environment's function (equal copies would pass the
    // bit comparison above).
    assert!(
        include_str!("transport.rs").contains("self.surface_glare = clamp_surface_glare("),
        "with_surface_glare must call the environment's clamp_surface_glare"
    );
}

/// The CPU predicate and both GPU flags classify the same material for transport.
#[test]
fn the_uploaded_anisotropy_flag_is_the_one_rule() {
    use crate::optics::{
        dispersion::DispersionModel,
        materials::{CrystalSystem, GemMaterial, MaterialProblem, OpticalCharacter},
    };

    let verify = |case, material: &GemMaterial, (anisotropic, biaxial)| {
        assert_eq!(super::is_anisotropic(material), anisotropic, "{case}");
        let flags = GpuGemMaterial::encode(material).dispersion;
        assert_eq!(
            (flags.is_anisotropic, flags.has_biaxial_delta),
            (u32::from(anisotropic), u32::from(biaxial)),
            "{case}"
        );
    };
    verify("diamond", &GemMaterial::diamond(), (false, false));
    verify("sapphire", &GemMaterial::sapphire(), (true, false));

    let mut material = GemMaterial::sapphire();
    let curve = |a| DispersionModel::Cauchy { a, b: 0.01, c: 0.0 };
    material.dispersion = curve(1.50);
    material.uniaxial_extraordinary_dispersion = None;
    for delta in [-5e-5, 5e-5] {
        material.birefringence_delta = delta;
        material.optical_character = if delta < 0.0 {
            OpticalCharacter::UniaxialNegative
        } else {
            OpticalCharacter::UniaxialPositive
        };
        verify("weak uniaxial offset", &material, (true, false));
    }

    material.birefringence_delta = 0.0;
    verify("zero uniaxial offset", &material, (false, false));
    material.uniaxial_extraordinary_dispersion = Some(curve(1.51));
    verify("extraordinary curve", &material, (true, false));

    material.uniaxial_extraordinary_dispersion = None;
    material.crystal_system = CrystalSystem::Orthorhombic;
    material.optical_character = OpticalCharacter::BiaxialPositive;
    material.biaxial_delta_beta_alpha = Some(0.0);
    verify("zero biaxial offsets", &material, (false, false));

    material.biaxial_delta_beta_alpha = Some(5e-5);
    assert!(super::is_anisotropic(&material), "second offset alone");
    assert!(matches!(
        GpuGemMaterial::try_encode(&material),
        Err(super::GpuZoneDecline::InvalidMaterial(
            MaterialProblem::BiaxialOffsets
        ))
    ));

    material.birefringence_delta = 1e-4;
    verify("weak biaxial offsets", &material, (true, true));
    material.birefringence_delta = 0.0;
    material.biaxial_delta_beta_alpha = Some(0.0);
    material.biaxial_principal_dispersion = Some([curve(1.49), curve(1.52)]);
    verify("biaxial curves at zero offsets", &material, (true, true));
    material.biaxial_delta_beta_alpha = Some(5e-5);
    verify("biaxial curves with second offset", &material, (true, true));

    material.crystal_system = CrystalSystem::Cubic;
    material.birefringence_delta = 0.02;
    verify("cubic override", &material, (false, false));
}

/// `with_studio_use_d65` is documented for "Daylight and several other presets": more than
/// one preset uses the D65 curve, Daylight is one of them, and the slot carries the flag.
#[test]
fn several_presets_use_d65_and_the_slot_carries_the_flag() {
    use crate::optics::raytracer::LightingPreset;
    let base = studio_base();
    let d65: Vec<LightingPreset> = LightingPreset::ALL
        .into_iter()
        .filter(|preset| preset.uses_d65())
        .collect();
    assert!(d65.len() > 1, "{d65:?}");
    assert!(d65.contains(&LightingPreset::Daylight));
    for preset in LightingPreset::ALL {
        let flag = base.with_studio_use_d65(preset.uses_d65()).studio_use_d65;
        assert_eq!(flag, u32::from(preset.uses_d65()), "{preset:?}");
    }
}

/// The head-shadow cone slots sit at 76 / 80 and default to the 16 degree literals.
#[test]
fn transport_params_head_shadow_slots_default_to_the_16_degree_cone() {
    assert_eq!(offset_of!(GpuTransportParams, head_shadow_outer_cos), 76);
    assert_eq!(offset_of!(GpuTransportParams, head_shadow_inner_cos), 80);
    let base = studio_base();
    assert_eq!(
        base.head_shadow_outer_cos.to_bits(),
        0.951_056_5f32.to_bits()
    );
    assert_eq!(
        base.head_shadow_inner_cos.to_bits(),
        0.970_295_7f32.to_bits()
    );
    let wide = base.with_head_shadow([0.5, 0.75]);
    assert_eq!(wide.head_shadow_outer_cos.to_bits(), 0.5f32.to_bits());
    assert_eq!(wide.head_shadow_inner_cos.to_bits(), 0.75f32.to_bits());
}

/// The four light-tent slots sit at 96..112 and default to the light tent's own values
/// (the identity of the tent formula); `with_tent` / `with_tent_of` carry a preset's.
#[test]
fn transport_params_tent_slots_default_to_the_light_tent() {
    use crate::optics::raytracer::{LightingPreset, TentParams};

    assert_eq!(offset_of!(GpuTransportParams, tent_walls), 96);
    assert_eq!(offset_of!(GpuTransportParams, tent_cards), 100);
    assert_eq!(offset_of!(GpuTransportParams, tent_spark), 104);
    assert_eq!(offset_of!(GpuTransportParams, tent_ground), 108);
    let base = studio_base();
    assert_eq!(base.tent_walls.to_bits(), 1.0f32.to_bits());
    assert_eq!(base.tent_cards.to_bits(), 1.0f32.to_bits());
    assert_eq!(base.tent_spark.to_bits(), 1.0f32.to_bits());
    assert_eq!(base.tent_ground.to_bits(), 0.02f32.to_bits());
    assert_eq!(offset_of!(GpuTransportParams, tent_flat), 84);
    assert_eq!(base.tent_flat.to_bits(), 0.0f32.to_bits());
    let tray = base.with_tent_of(LightingPreset::WhiteTray.studio(1.0, 0.0, 0.0));
    let expected = LightingPreset::WhiteTray.params().tent;
    assert_eq!(tray.tent_walls.to_bits(), expected.walls.to_bits());
    assert_eq!(tray.tent_ground.to_bits(), expected.ground.to_bits());
    assert_eq!(tray.tent_flat.to_bits(), expected.flat.to_bits());
    // The light tent's own preset keeps the identity.
    let tent = base.with_tent_of(LightingPreset::LightTent.studio(1.0, 0.0, 0.0));
    assert_eq!(
        [
            tent.tent_walls,
            tent.tent_cards,
            tent.tent_spark,
            tent.tent_ground
        ],
        TentParams::DEFAULT.to_array()
    );
}

/// The HDR exposure slot sits at offset 92. It defaults to the `1.0` the shader skips, carries
/// an HDR source's exposure, and stays `1.0` for the analytic rig (whose exposure is
/// `studio_exposure`).
#[test]
fn transport_params_hdr_exposure_slot_defaults_to_one_and_follows_the_map() {
    use crate::{
        optics::raytracer::{EnvironmentSource, LightingPreset},
        renderer::env_map::EnvironmentMap,
    };

    assert_eq!(offset_of!(GpuTransportParams, hdr_exposure), 92);
    let base = GpuTransportParams::new(1, 1, 0, 2, 0.0, StudioLight::NONE, [1.0; 3]);
    assert_eq!(base.hdr_exposure.to_bits(), 1.0f32.to_bits());
    let map = EnvironmentMap::uniform(4, 2, [1.0, 1.0, 1.0]);
    let hdr = base.with_hdr_of(EnvironmentSource::hdr_at(&map, 2.5));
    assert_eq!(hdr.hdr_exposure.to_bits(), 2.5f32.to_bits());
    let unit = hdr.with_hdr_of(EnvironmentSource::hdr(&map));
    assert_eq!(unit.hdr_exposure.to_bits(), 1.0f32.to_bits());
    let studio = hdr.with_hdr_of(LightingPreset::Daylight.studio(3.0, 0.0, 0.0));
    assert_eq!(studio.hdr_exposure.to_bits(), 1.0f32.to_bits());
}

/// The HDR rotation row sits at 112..128, defaults to the identity `(1, 0)` with zero pads,
/// and `with_hdr_of` carries an HDR source's rotation (and resets it for the analytic rig).
#[test]
fn transport_params_hdr_rotation_row_defaults_to_identity_and_follows_the_map() {
    use crate::{
        optics::raytracer::{EnvironmentSource, LightingPreset},
        renderer::env_map::{EnvRotation, EnvironmentMap},
    };

    assert_eq!(offset_of!(GpuTransportParams, hdr_rot_cos), 112);
    assert_eq!(offset_of!(GpuTransportParams, hdr_rot_sin), 116);
    let base = GpuTransportParams::new(1, 1, 0, 2, 0.0, StudioLight::NONE, [1.0; 3]);
    assert_eq!(base.hdr_rot_cos.to_bits(), 1.0f32.to_bits());
    assert_eq!(base.hdr_rot_sin.to_bits(), 0.0f32.to_bits());
    let bytes = bytemuck::bytes_of(&base);
    assert!(bytes[120..128].iter().all(|&b| b == 0));
    let map = EnvironmentMap::uniform(4, 2, [1.0, 1.0, 1.0]);
    let turn = EnvRotation::from_yaw(0.7);
    let turned = base.with_hdr_of(EnvironmentSource::hdr_at(&map, 2.0).with_hdr_rotation(turn));
    assert_eq!(turned.hdr_rot_cos.to_bits(), turn.cos_sin()[0].to_bits());
    assert_eq!(turned.hdr_rot_sin.to_bits(), turn.cos_sin()[1].to_bits());
    assert_eq!(turned.hdr_exposure.to_bits(), 2.0f32.to_bits());
    let manual = base.with_hdr_rotation(turn);
    assert_eq!(manual.hdr_rot_cos.to_bits(), turned.hdr_rot_cos.to_bits());
    let unit = turned.with_hdr_of(EnvironmentSource::hdr(&map));
    assert_eq!(unit.hdr_rot_cos.to_bits(), 1.0f32.to_bits());
    assert_eq!(unit.hdr_rot_sin.to_bits(), 0.0f32.to_bits());
    let studio = turned.with_hdr_of(LightingPreset::Daylight.studio(3.0, 0.0, 0.0));
    assert_eq!(studio.hdr_rot_cos.to_bits(), 1.0f32.to_bits());
    assert_eq!(studio.hdr_rot_sin.to_bits(), 0.0f32.to_bits());
}

/// The sky axis is the row at 128..144, and `new` puts it over the table, `(0, 1, 0, 0)`,
/// whatever the environment mode. Fails if the row is left zero, moves or has another default.
#[test]
fn new_puts_the_sky_axis_over_the_table() {
    assert_eq!(offset_of!(GpuTransportParams, sky_axis), 128);
    // IEEE 754 single: 1.0 is 0x3f80_0000, the other three lanes are zero.
    let table_up: [u8; 16] = [0, 0, 0, 0, 0, 0, 0x80, 0x3f, 0, 0, 0, 0, 0, 0, 0, 0];
    for env_mode in [0, 1, 2] {
        let params = GpuTransportParams::new(1, 1, 0, env_mode, 0.0, StudioLight::NONE, [1.0; 3]);
        assert_eq!(
            bytemuck::bytes_of(&params)[128..144],
            table_up,
            "{env_mode}"
        );
    }
}

/// `with_sky_axis_of` carries the description's axis in `x, y, z` order with a zero
/// fourth lane, leaves every byte before it alone, and takes `+y` from an HDR map. Fails if the
/// lanes are swapped, the description is turned here, or a stale axis survives.
#[test]
fn with_sky_axis_of_takes_the_descriptions_axis() {
    use crate::{
        optics::raytracer::{EnvironmentSource, LightingPreset},
        renderer::env_map::EnvironmentMap,
    };

    let base = studio_base();
    let tray = LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95);
    // The axis of a camera looking along -(2, 3, 6)/7 is (2, 3, 6)/7: 4 + 9 + 36 = 49.
    let forward = -glam::Vec3::new(2.0, 3.0, 6.0) / 7.0;
    let turned = base.with_sky_axis_of(tray.for_viewer(forward));
    let bytes = bytemuck::bytes_of(&turned);
    let expected = [2.0_f32 / 7.0, 3.0 / 7.0, 6.0 / 7.0, 0.0];
    for (lane, want) in expected.into_iter().enumerate() {
        let at = 128 + 4 * lane;
        let got = f32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"));
        assert!(
            (got - want).abs() < 1e-6,
            "lane {lane}: {got} against {want}"
        );
    }
    assert_eq!(bytes[..128], bytemuck::bytes_of(&base)[..128]);
    let table_up = GpuTransportParams::TABLE_UP_SKY_AXIS;
    assert_eq!(turned.with_sky_axis_of(tray).sky_axis, table_up);
    // A lighting that does not stay with the viewer keeps the table's zenith.
    let tent = LightingPreset::LightTent.studio(1.0, 0.85, 0.95);
    assert_eq!(
        base.with_sky_axis_of(tent.for_viewer(forward)).sky_axis,
        table_up
    );
    let map = EnvironmentMap::uniform(4, 2, [1.0, 1.0, 1.0]);
    assert_eq!(
        turned
            .with_sky_axis_of(EnvironmentSource::hdr(&map))
            .sky_axis,
        table_up
    );
}

/// `offset_of!` pins for `GpuAbsorptionBand` and the band arrays of `GpuGemMaterial`. The GPU
/// side is `renderer::gpu::layout_check`; this is the CPU half, run by every `cargo test`.
#[test]
fn gpu_absorption_band_offsets_match_documented_wgsl_layout() {
    assert_eq!(offset_of!(GpuAbsorptionBand, center_nm), 0);
    assert_eq!(offset_of!(GpuAbsorptionBand, width_nm), 4);
    assert_eq!(offset_of!(GpuAbsorptionBand, peak), 8);
    assert_eq!(offset_of!(GpuAbsorptionBand, shape), 12);
}

#[test]
fn gpu_gem_material_band_array_offsets_match_documented_wgsl_layout() {
    assert_eq!(offset_of!(DispersionParams, a_axis_and_flag), 96);
    assert_eq!(offset_of!(GpuGemMaterial, o_ray_bands), 132);
    assert_eq!(offset_of!(GpuGemMaterial, e_ray_bands), 260);
    assert_eq!(offset_of!(GpuGemMaterial, scattering_sigma_s), 388);
    assert_eq!(offset_of!(GpuGemMaterial, beta_ray_bands), 408);
    assert_eq!(offset_of!(GpuGemMaterial, absorption_path_scale), 536);
}

/// `material::encode_bands` maps each [`crate::optics::absorption::BandShape`] variant to the
/// matching [`band_shape`] discriminant and leaves the other band fields alone. A shape that fell
/// back to the wavelength default would make energy-domain bands render differently on the GPU.
#[test]
fn encode_bands_maps_shape_correctly() {
    let bands = vec![
        AbsorptionBand::new(550.0, 20.0, 2.0),
        AbsorptionBand::energy(620.0, 200.0, 1.5),
    ];
    let (encoded, count) = encode_bands(&bands).expect("two bands fit");
    assert_eq!(count, 2);
    assert_eq!(encoded[0].shape, band_shape::GAUSSIAN_WAVELENGTH);
    assert_eq!(encoded[1].shape, band_shape::GAUSSIAN_ENERGY);
    // Untouched slots keep the wavelength-domain default.
    assert_eq!(encoded[2].shape, band_shape::GAUSSIAN_WAVELENGTH);

    let (empty, empty_count) = empty_bands();
    assert_eq!(empty_count, 0);
    assert!(
        empty
            .iter()
            .all(|b| b.shape == band_shape::GAUSSIAN_WAVELENGTH)
    );
}

/// [`encode_facet_finishes`]'s default-fallback semantics must match
/// `trace_spectral_ray_with_finish`'s lookup exactly: an empty slice, or one shorter
/// than `num_planes`, defaults every uncovered index to `facet_finish::POLISHED`.
#[test]
fn encode_facet_finishes_defaults_to_polished() {
    assert_eq!(encode_facet_finishes(&[], 4), vec![0, 0, 0, 0]);

    let finishes = vec![FacetFinish::Frosted, FacetFinish::Polished];
    assert_eq!(
        encode_facet_finishes(&finishes, 4),
        vec![
            facet_finish::FROSTED,
            facet_finish::POLISHED,
            facet_finish::POLISHED,
            facet_finish::POLISHED,
        ]
    );
}

/// The packed scattering coefficients are the clamped values the CPU reads, so every GPU engine
/// sees what the CPU tracer uses. A material the encoder refuses (`GemMaterial::validate`: a
/// non-finite or negative coefficient, `|g| >= 1`) never reaches the clamp (NaN,
/// infinity, `g = 1` and a negative coefficient are refused with the typed problem, and the
/// clamp is pinned on the valid values it acts on).
#[test]
fn scattering_coefficients_pack_as_the_cpu_clamps_them() {
    use crate::optics::materials::GemMaterial;
    let material = |sigma_s: f32, g: f32| {
        let mut material = GemMaterial::diamond();
        material.scattering_sigma_s = sigma_s;
        material.scattering_g = g;
        material
    };
    let packed = |sigma_s: f32, g: f32| {
        let gpu = GpuGemMaterial::encode(&material(sigma_s, g));
        (gpu.scattering_sigma_s, gpu.scattering_g)
    };
    assert_eq!(packed(0.5, 0.3), (0.5, 0.3));
    assert_eq!(packed(0.5, 0.9995), (0.5, 0.999));
    assert_eq!(packed(0.5, -0.9995), (0.5, -0.999));
    assert_eq!(packed(1.0e9, 0.3), (1.0e6, 0.3));
    for (sigma_s, g, problem) in [
        (0.5, 1.0, MaterialProblem::ScatteringAsymmetry),
        (0.5, -1.0, MaterialProblem::ScatteringAsymmetry),
        (0.5, f32::NAN, MaterialProblem::ScatteringAsymmetry),
        (-1.0, 0.3, MaterialProblem::ScatteringCoefficient),
        (f32::NAN, 0.3, MaterialProblem::ScatteringCoefficient),
        (f32::INFINITY, 0.3, MaterialProblem::ScatteringCoefficient),
    ] {
        assert!(
            matches!(
                GpuGemMaterial::try_encode(&material(sigma_s, g)),
                Err(super::GpuZoneDecline::InvalidMaterial(found)) if found == problem
            ),
            "sigma_s {sigma_s}, g {g}"
        );
    }
}

/// Exit collection is honoured only where the kernels and the CPU tracer run it, and its bit is
/// independent of the debug-write bit.
#[test]
fn the_collect_bit_is_set_only_where_exit_collection_runs() {
    use super::{studio_model, transport_env_mode};
    use crate::optics::raytracer::Estimator;
    let params = |env_mode: u32| {
        GpuTransportParams::new(
            1,
            8,
            0,
            env_mode,
            0.0,
            StudioLight::new(6500.0, 1.0, 1.0, 0.0, 0.0),
            [1.0; 3],
        )
    };
    let rig = params(transport_env_mode::STUDIO_RIG);
    assert_eq!(rig.estimator(), Estimator::Branching);
    let collect = rig.with_estimator(Estimator::ExitCollection, true);
    assert_eq!(collect.estimator(), Estimator::ExitCollection);
    assert_eq!(GpuTransportParams::COLLECT_BIT, 4);
    assert_eq!(
        collect.write_debug_buffers,
        GpuTransportParams::DEBUG_WRITES_BIT | GpuTransportParams::COLLECT_BIT
    );
    // The furnace has no light sampling either.
    assert_eq!(
        params(transport_env_mode::UNIFORM_FURNACE)
            .with_estimator(Estimator::ExitCollection, true)
            .estimator(),
        Estimator::ExitCollection
    );
    // A rough surface, a stone with tools, the sun, an HDR map, and the estimator taken back.
    for refused in [
        rig.with_estimator(Estimator::ExitCollection, false),
        rig.with_tool_count(1)
            .with_estimator(Estimator::ExitCollection, true),
        rig.with_studio_model(studio_model::DAYLIGHT_SUN)
            .with_estimator(Estimator::ExitCollection, true),
        params(transport_env_mode::HDR_MAP).with_estimator(Estimator::ExitCollection, true),
        collect.with_estimator(Estimator::Branching, true),
    ] {
        assert_eq!(refused.estimator(), Estimator::Branching);
        assert_eq!(
            refused.write_debug_buffers & GpuTransportParams::COLLECT_BIT,
            0
        );
    }
    assert_eq!(
        collect.with_debug_buffers_disabled().write_debug_buffers,
        GpuTransportParams::COLLECT_BIT
    );
}
