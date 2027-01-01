//! Facts the studio shader and the studio twin test state about themselves. Declared
//! from `whitted/mod.rs`.

const STUDIO_WGSL: &str = include_str!("../../shaders/whitted/20_studio.wgsl");
const TWIN_TESTS: &str = include_str!("tests_probes.rs");

/// The integer-power lobes of the studio shader are repeated multiplication, and the
/// twin test says so (it once claimed `exp2`/`log2` on the GPU).
#[test]
fn the_studio_powers_are_repeated_multiplication_as_the_twin_test_states() {
    assert!(STUDIO_WGSL.contains("result = result * b;"));
    assert!(STUDIO_WGSL.contains("b = b * b;"));
    for transcendental in ["exp2(", "log2(", "pow("] {
        assert!(
            !STUDIO_WGSL.contains(transcendental),
            "the studio shader uses `{transcendental}`"
        );
    }
    assert!(TWIN_TESTS.contains("`wt_powi_u`'s"));
    assert!(TWIN_TESTS.contains("repeated multiplication on the GPU"));
    assert!(!TWIN_TESTS.contains(&["exp2", "log2"].join("/")));
}

/// The three WGSL copies of the sun factor (the environment unit, the megakernel's lighting
/// presets and this Whitted studio) are one body, the smooth ramp over `key_dir.y` in `[0, 0.05]`
/// the CPU `sun_radiance_factor` reads, so a copy that keeps the hard step at the horizon fails.
#[test]
fn every_wgsl_sun_factor_is_the_smooth_ramp_over_the_key_height() {
    const ENVIRONMENT_WGSL: &str = include_str!("../../shaders/environment.wgsl");
    const PRESETS_WGSL: &str =
        include_str!("../../shaders/transport_physics/09_lighting_presets.wgsl");
    const SUN_CPU: &str = include_str!("../../../optics/raytracer/environment/rig.rs");
    for (name, source, header, ramp) in [
        (
            "environment.wgsl",
            ENVIRONMENT_WGSL,
            "fn daylight_sun_factor(key_dir: vec3<f32>) -> f32 {",
            "return SUN_RADIANCE * smoothstep_f32(0.0, 0.05, key_dir.y);",
        ),
        (
            "09_lighting_presets.wgsl",
            PRESETS_WGSL,
            "fn daylight_sun_factor(key_dir: vec3<f32>) -> f32 {",
            "return SUN_RADIANCE * smoothstep_f32(0.0, 0.05, key_dir.y);",
        ),
        (
            "20_studio.wgsl",
            STUDIO_WGSL,
            "fn wt_daylight_sun_factor(key_dir: vec3<f32>) -> f32 {",
            "return wt_SUN_RADIANCE * wt_smoothstep_f32(0.0, 0.05, key_dir.y);",
        ),
    ] {
        let start = source
            .find(header)
            .unwrap_or_else(|| panic!("{name}: {header}"));
        let body = &source[start..];
        let body = &body[..body.find('}').expect("the function closes")];
        assert!(
            body.contains(ramp),
            "{name}: the sun factor is not the ramp"
        );
    }
    assert!(
        SUN_CPU.contains("smoothstep(0.0, 0.05, key.y)"),
        "the CPU ramp moved"
    );
}

/// The studio shader carries no dead function, constant or parameter of this list,
/// and the dispatch has no arm for model 4 (ASET), which its own comment says never arrives.
#[test]
fn the_studio_shader_has_no_dead_code() {
    for dead in [
        "wt_studio_rig_key_dir",
        "wt_studio_rig_fill_dir",
        "wt_SUN_ONE_MINUS_COS",
        "wt_SUN_SOLID_ANGLE",
        "wt_aset_radiance",
    ] {
        assert!(!STUDIO_WGSL.contains(dead), "dead item `{dead}` is back");
    }
    assert!(STUDIO_WGSL.contains("fn wt_studio_rig_ring_dir(i: u32) -> vec3<f32>"));
    assert!(!STUDIO_WGSL.contains("case 4u:"));
    assert!(STUDIO_WGSL.contains("Model 4 (ASET) never reaches this function"));
}
