//! Pins of the WGSL text that exists more than once: functions defined in several pieces and
//! standalone check shaders, and the generated CIE tables.
//!
//! This is a child of `shader_validation_tests`, which holds the unit validation.

// ---------------------------------------------------------------------------------
// Duplicate-function coverage: `environment.wgsl` (the standalone environment-sampling
// self-test target) is a hand-maintained translation of several functions that ALSO
// live, under the identical name, in the megakernel's shared pieces
// (`transport_physics`/`transport_bounce`) -- e.g. `cie_1931_cmf`, `sample_studio_rig`,
// `studio_dispatch`. Pinning the copies textually equal means a fix applied to one copy
// cannot silently drift from the other (the standalone self-test would keep passing
// against its own stale copy).
// ---------------------------------------------------------------------------------

/// Every `transport_physics/*.wgsl` piece, by the name `build.rs`'s
/// `TRANSPORT_PHYSICS_PIECES` gives it.
pub(super) const TRANSPORT_PHYSICS_PIECE_SOURCES: &[(&str, &str)] = &[
    (
        "transport_physics/01_prelude_polarization.wgsl",
        include_str!("../shaders/transport_physics/01_prelude_polarization.wgsl"),
    ),
    (
        "transport_physics/02_biaxial_eigenmodes.wgsl",
        include_str!("../shaders/transport_physics/02_biaxial_eigenmodes.wgsl"),
    ),
    (
        "transport_physics/03_dispersion_absorption_frosted.wgsl",
        include_str!("../shaders/transport_physics/03_dispersion_absorption_frosted.wgsl"),
    ),
    (
        "transport_physics/04_scattering.wgsl",
        include_str!("../shaders/transport_physics/04_scattering.wgsl"),
    ),
    (
        "transport_physics/05_nee_env_sampling.wgsl",
        include_str!("../shaders/transport_physics/05_nee_env_sampling.wgsl"),
    ),
    (
        "transport_physics/06_uniaxial_fullwave_complex.wgsl",
        include_str!("../shaders/transport_physics/06_uniaxial_fullwave_complex.wgsl"),
    ),
    (
        "transport_physics/07_uniaxial_fullwave_solve.wgsl",
        include_str!("../shaders/transport_physics/07_uniaxial_fullwave_solve.wgsl"),
    ),
    (
        "transport_physics/08_exit_splitting.wgsl",
        include_str!("../shaders/transport_physics/08_exit_splitting.wgsl"),
    ),
    (
        "transport_physics/09_lighting_presets.wgsl",
        include_str!("../shaders/transport_physics/09_lighting_presets.wgsl"),
    ),
    (
        "transport_physics/10_concave_tools.wgsl",
        include_str!("../shaders/transport_physics/10_concave_tools.wgsl"),
    ),
    (
        "transport_physics/10b_concave_carve.wgsl",
        include_str!("../shaders/transport_physics/10b_concave_carve.wgsl"),
    ),
    (
        "transport_physics/11_oriented_scattering.wgsl",
        include_str!("../shaders/transport_physics/11_oriented_scattering.wgsl"),
    ),
    (
        "transport_physics/12_bragg_domains.wgsl",
        include_str!("../shaders/transport_physics/12_bragg_domains.wgsl"),
    ),
    (
        "transport_physics/13_surface_ggx.wgsl",
        include_str!("../shaders/transport_physics/13_surface_ggx.wgsl"),
    ),
];

/// Every `transport_bounce/*.wgsl` piece, by the name `build.rs`'s
/// `TRANSPORT_BOUNCE_PIECES` gives it.
pub(super) const TRANSPORT_BOUNCE_PIECE_SOURCES: &[(&str, &str)] = &[
    (
        "transport_bounce/01_header_and_constants.wgsl",
        include_str!("../shaders/transport_bounce/01_header_and_constants.wgsl"),
    ),
    (
        "transport_bounce/02_scene_bindings.wgsl",
        include_str!("../shaders/transport_bounce/02_scene_bindings.wgsl"),
    ),
    (
        "transport_bounce/03_rng_and_spectral_tables.wgsl",
        include_str!("../shaders/transport_bounce/03_rng_and_spectral_tables.wgsl"),
    ),
    (
        "transport_bounce/04_studio_and_hdr_environment.wgsl",
        include_str!("../shaders/transport_bounce/04_studio_and_hdr_environment.wgsl"),
    ),
    (
        "transport_bounce/05_intersect_and_edge_rounding.wgsl",
        include_str!("../shaders/transport_bounce/05_intersect_and_edge_rounding.wgsl"),
    ),
    (
        "transport_bounce/06_nee_sampling.wgsl",
        include_str!("../shaders/transport_bounce/06_nee_sampling.wgsl"),
    ),
    (
        "transport_bounce/07_camera_and_mode_selection.wgsl",
        include_str!("../shaders/transport_bounce/07_camera_and_mode_selection.wgsl"),
    ),
    (
        "transport_bounce/07b_bounce_phases_types.wgsl",
        include_str!("../shaders/transport_bounce/07b_bounce_phases_types.wgsl"),
    ),
    (
        "transport_bounce/08a_index_setup.wgsl",
        include_str!("../shaders/transport_bounce/08a_index_setup.wgsl"),
    ),
    (
        "transport_bounce/08b_extend_scatter.wgsl",
        include_str!("../shaders/transport_bounce/08b_extend_scatter.wgsl"),
    ),
    (
        "transport_bounce/08b2_extend_scatter_commit.wgsl",
        include_str!("../shaders/transport_bounce/08b2_extend_scatter_commit.wgsl"),
    ),
    (
        "transport_bounce/08c_surface.wgsl",
        include_str!("../shaders/transport_bounce/08c_surface.wgsl"),
    ),
    (
        "transport_bounce/08d_arms_frosted_tir_uni_entry.wgsl",
        include_str!("../shaders/transport_bounce/08d_arms_frosted_tir_uni_entry.wgsl"),
    ),
    (
        "transport_bounce/08e_arms_uni_internal_generic.wgsl",
        include_str!("../shaders/transport_bounce/08e_arms_uni_internal_generic.wgsl"),
    ),
    (
        "transport_bounce/08e1_generic_arm_core.wgsl",
        include_str!("../shaders/transport_bounce/08e1_generic_arm_core.wgsl"),
    ),
    (
        "transport_bounce/08f_dispatch_split_tail_step.wgsl",
        include_str!("../shaders/transport_bounce/08f_dispatch_split_tail_step.wgsl"),
    ),
    (
        "transport_bounce/09_finalize_and_ray_gen.wgsl",
        include_str!("../shaders/transport_bounce/09_finalize_and_ray_gen.wgsl"),
    ),
];

/// Every `transport_functions/*.wgsl` piece, by the name `build.rs`'s
/// `TRANSPORT_FUNCTIONS_PIECES` gives it.
const TRANSPORT_FUNCTIONS_PIECE_SOURCES: &[(&str, &str)] = &[
    (
        "transport_functions/01_polarization_fresnel_tir.wgsl",
        include_str!("../shaders/transport_functions/01_polarization_fresnel_tir.wgsl"),
    ),
    (
        "transport_functions/02_dispersion_absorption_uniaxial_index.wgsl",
        include_str!("../shaders/transport_functions/02_dispersion_absorption_uniaxial_index.wgsl"),
    ),
    (
        "transport_functions/03_frosted_and_scattering.wgsl",
        include_str!("../shaders/transport_functions/03_frosted_and_scattering.wgsl"),
    ),
    (
        "transport_functions/04_biaxial_and_scatter_extinguish.wgsl",
        include_str!("../shaders/transport_functions/04_biaxial_and_scatter_extinguish.wgsl"),
    ),
    (
        "transport_functions/05_uniaxial_fullwave_and_exit_splitting.wgsl",
        include_str!("../shaders/transport_functions/05_uniaxial_fullwave_and_exit_splitting.wgsl"),
    ),
    (
        "transport_functions/06_assigned_mode_and_balance.wgsl",
        include_str!("../shaders/transport_functions/06_assigned_mode_and_balance.wgsl"),
    ),
    (
        "transport_functions/09_oriented_scattering.wgsl",
        include_str!("../shaders/transport_functions/09_oriented_scattering.wgsl"),
    ),
    (
        "transport_functions/10_bragg.wgsl",
        include_str!("../shaders/transport_functions/10_bragg.wgsl"),
    ),
    (
        "transport_functions/11_surface.wgsl",
        include_str!("../shaders/transport_functions/11_surface.wgsl"),
    ),
];

/// `environment.wgsl`, `environment_sun.wgsl` and `environment_b.wgsl`, which concatenate to the
/// one standalone source.
const ENVIRONMENT_WGSL_SOURCE: &str = concat!(
    include_str!("../shaders/environment.wgsl"),
    include_str!("../shaders/environment_sun.wgsl"),
    include_str!("../shaders/environment_b.wgsl"),
);
const ENVIRONMENT_WGSL_ENTRY: (&str, &str) = ("environment.wgsl", ENVIRONMENT_WGSL_SOURCE);

/// The hand-written pieces of the Ray-Traced (Whitted) kernel, by file name (not `probe.wgsl`, a
/// test-only addition). Its own copies of `exp_poly` and `hdr_world_to_map` must match the
/// megakernel's; the concave-tool functions it uses are taken from
/// `transport_physics/10_concave_tools.wgsl` by `build.rs`, so they are not copies.
const WHITTED_PIECE_SOURCES: &[(&str, &str)] = &[
    (
        "whitted/00_bindings.wgsl",
        include_str!("../shaders/whitted/00_bindings.wgsl"),
    ),
    (
        "whitted/10_exp.wgsl",
        include_str!("../shaders/whitted/10_exp.wgsl"),
    ),
    (
        "whitted/20_studio.wgsl",
        include_str!("../shaders/whitted/20_studio.wgsl"),
    ),
    (
        "whitted/30_environment.wgsl",
        include_str!("../shaders/whitted/30_environment.wgsl"),
    ),
    (
        "whitted/40_intersect.wgsl",
        include_str!("../shaders/whitted/40_intersect.wgsl"),
    ),
    (
        "whitted/50_chain.wgsl",
        include_str!("../shaders/whitted/50_chain.wgsl"),
    ),
    (
        "whitted/60_frame.wgsl",
        include_str!("../shaders/whitted/60_frame.wgsl"),
    ),
];

/// The standalone check shaders that carry hand copies of megakernel functions: the
/// shading-normal, RNG, camera, furnace and determinism checks (`shading_normal_check`,
/// `rng_check`, `camera_check`, `furnace_check`, `determinism_check`). The polyhedron check has
/// no shader of its own: it runs the megakernel's `intersect_ray` through the tool probe.
///
/// A function they share a name with is pinned to the megakernel's body like the pieces above, so
/// those checks test the shipped function. Their entry points are all named `main` or end in
/// `_main` and are not compared. `camera_ray.wgsl` and `furnace.wgsl` hold the megakernel's
/// `generate_camera_ray` as a function, pinned here; the `main` of the camera check builds the
/// `camera` record that the megakernel reads from a uniform.
const STANDALONE_CHECK_SOURCES: &[(&str, &str)] = &[
    (
        "shading_normal.wgsl",
        include_str!("../shaders/shading_normal.wgsl"),
    ),
    (
        "rng_equivalence.wgsl",
        include_str!("../shaders/rng_equivalence.wgsl"),
    ),
    (
        "camera_ray.wgsl",
        include_str!("../shaders/camera_ray.wgsl"),
    ),
    ("furnace.wgsl", include_str!("../shaders/furnace.wgsl")),
    (
        "self_determinism.wgsl",
        include_str!("../shaders/self_determinism.wgsl"),
    ),
];

/// Deletes `// ...` line comments (this codebase's WGSL has no `/* */` block comments
/// and no string literals containing `//`, checked), so a comment-only edit to one copy
/// of a duplicated function never fails the identity check below.
fn strip_line_comments(src: &str) -> String {
    src.lines()
        .map(|line| line.find("//").map_or(line, |i| &line[..i]))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Lowercases WGSL hex-literal digits (`0x2545F491u` vs `0x2545f491u`) so the same
/// physics constant written with different literal case in two copies still compares
/// equal; every other character (including identifiers, which WGSL treats as
/// case-sensitive) is left untouched.
fn lowercase_hex_literals(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '0' && matches!(chars.peek(), Some('x' | 'X')) {
            chars.next();
            out.push('0');
            out.push('x');
            while let Some(&d) = chars.peek() {
                if d.is_ascii_hexdigit() {
                    out.push(d.to_ascii_lowercase());
                    chars.next();
                } else {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Comment-stripped, hex-lower-cased, trailing-whitespace-trimmed form of a `{ ... }`
/// function body without blank lines, so two copies that differ only in a comment (of any
/// length), a literal's hex case or trailing whitespace still compare equal. See
/// [`strip_line_comments`] and [`lowercase_hex_literals`] for what is (and, by omission, is
/// not) normalised away.
///
/// There is no alias table: `environment.wgsl` is compiled standalone and cannot reuse the
/// megakernel pieces' symbols, so it carries its own copies of e.g. `asymmetric_gaussian` and
/// `rgb_to_spectral_radiance`, under the same names as
/// `transport_physics/05_nee_env_sampling.wgsl`. The test
/// [`same_named_functions_agree_everywhere_they_are_defined`] compares the bodies, so a formula
/// change to one copy fails until the other is mirrored.
fn normalize_wgsl_body(body: &str) -> String {
    let stripped = strip_line_comments(body);
    let lowered = lowercase_hex_literals(&stripped);
    lowered
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

/// Extracts every top-level `fn NAME(...) { body }` from `src`, as `(name, normalized
/// signature and body)` pairs (the signature is compared too). Only matches a `fn` keyword
/// at column 0 (true of every function this crate's WGSL pieces define -- checked), and finds the body's opening brace as the
/// first `{` after the argument list's parentheses balance back to zero, then the
/// matching closing brace by counting `{`/`}` from there. Comments are stripped FIRST
/// (many of this codebase's header comments quote a `path::{a, b}`-style Rust import
/// list, whose braces would otherwise desync the brace count) -- see
/// [`strip_line_comments`]. WGSL has no block comments and no string literals
/// containing braces in this codebase, and no nested `fn`, so a plain brace count over
/// the comment-stripped text cannot be confused by either.
pub(super) fn extract_top_level_fns(src: &str) -> Vec<(String, String)> {
    let src = strip_line_comments(src);
    let padded = format!("\n{src}");
    let bytes = padded.as_bytes();
    let mut out = Vec::new();
    let mut pos = 0usize;
    while let Some(off) = padded[pos..].find("\nfn ") {
        let start = pos + off + 1;
        let name_start = start + 3;
        let Some(paren_rel) = padded[name_start..].find('(') else {
            break;
        };
        let name = padded[name_start..name_start + paren_rel]
            .trim()
            .to_string();
        let mut i = name_start + paren_rel;
        let mut paren_depth = 0i32;
        loop {
            match bytes[i] {
                b'(' => paren_depth += 1,
                b')' => {
                    paren_depth -= 1;
                    if paren_depth == 0 {
                        i += 1;
                        break;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        let Some(brace_rel) = padded[i..].find('{') else {
            break;
        };
        let body_start = i + brace_rel;
        let mut j = body_start;
        let mut brace_depth = 0i32;
        loop {
            match bytes[j] {
                b'{' => brace_depth += 1,
                b'}' => {
                    brace_depth -= 1;
                    if brace_depth == 0 {
                        j += 1;
                        break;
                    }
                }
                _ => {}
            }
            j += 1;
        }
        // The signature (whitespace removed, so a re-wrapped parameter list is no difference)
        // leads the body: two copies with different parameters or return types are not equal.
        let signature: String = padded[start..body_start]
            .split_whitespace()
            .collect::<Vec<_>>()
            .concat();
        out.push((
            name,
            format!(
                "{signature}\n{}",
                normalize_wgsl_body(&padded[body_start..j])
            ),
        ));
        pos = j;
    }
    out
}

/// Every top-level function defined across `transport_physics/*`, `transport_bounce/*`,
/// `transport_functions/*`, `environment.wgsl` and the Whitted pieces (`whitted/*`), as
/// `(function name, source label, normalized body)` -- the input population
/// [`same_named_functions_agree_everywhere_they_are_defined`] groups by name.
fn all_known_fn_definitions() -> Vec<(String, &'static str, String)> {
    let mut all = Vec::new();
    for &(label, src) in TRANSPORT_PHYSICS_PIECE_SOURCES
        .iter()
        .chain(TRANSPORT_BOUNCE_PIECE_SOURCES)
        .chain(TRANSPORT_FUNCTIONS_PIECE_SOURCES)
        .chain(std::iter::once(&ENVIRONMENT_WGSL_ENTRY))
        .chain(WHITTED_PIECE_SOURCES)
    {
        for (name, body) in extract_top_level_fns(src) {
            all.push((name, label, body));
        }
    }
    for &(label, src) in STANDALONE_CHECK_SOURCES {
        for (name, body) in extract_top_level_fns(src) {
            if name == "main" || name.ends_with("_main") {
                continue;
            }
            // The standalone shading-normal kernel has its own `planes` binding with no tool
            // records after the planes, so it reads the count where the megakernel calls the
            // helper that subtracts them; the body is otherwise the same.
            let body = if label == "shading_normal.wgsl" {
                body.replace("arrayLength(&planes)", "scene_plane_count()")
            } else {
                body
            };
            all.push((name, label, body));
        }
    }
    all
}

mod cie_tables;

mod consts;

/// Every function name defined in more than one WGSL piece, in name order. A name that joins or
/// leaves this list is a new or removed copy: update it on purpose.
const DUPLICATED_WGSL_FUNCTIONS: [&str; 50] = [
    "aset_band",
    "aset_radiance",
    "asymmetric_gaussian",
    "below_one",
    "blackbody_spectrum",
    "cie_1931_cmf",
    "cranley_patterson_rotate",
    "d65_divide",
    "d65_interpolate",
    "d65_relative_spectral_power",
    "daylight_sun_cone_direction",
    "daylight_sun_effective_mis",
    "daylight_sun_factor",
    "daylight_sun_nee_pdf",
    "daylight_sun_radiance",
    "exp_poly",
    "generate_camera_ray",
    "hash_u32",
    "hdr_clamp_y",
    "hdr_direction_to_uv",
    "hdr_env_radiance_at",
    "hdr_env_sample_bilinear",
    "hdr_rgb_at_exposure",
    "hdr_rot",
    "hdr_texel",
    "hdr_world_to_map",
    "hdr_wrap_x",
    "horizon_blend",
    "horizon_blend_cos",
    "light_tent_geometry",
    "low_discrepancy_base2",
    "normalize_or_zero",
    "observer_visibility",
    "powi_u",
    "radical_inverse_base",
    "rgb_to_spectral_radiance",
    "sample_daylight_dome",
    "sample_iso_hemisphere",
    "sample_light_tent",
    "sample_studio_rig",
    "shading_normal_near_edge",
    "smoothstep_f32",
    "studio_direction",
    "studio_dispatch",
    "studio_rig_fill_dir",
    "studio_rig_geometry",
    "studio_rig_key_dir",
    "studio_rig_radiance",
    "studio_rig_ring_dir",
    "unit_from_u32",
];

/// Pins every function name that is defined more than once across the WGSL pieces (see
/// [`all_known_fn_definitions`]) to one body, modulo comments, hex-literal case and trailing
/// whitespace. For example, `environment.wgsl`'s `sample_studio_rig` must match the megakernel
/// pieces' copy (see the duplicate-function note above), and the probe's `generate_camera_ray`
/// the megakernel's.
///
/// A name defined once is not compared and cannot fail this test. The list of duplicated names
/// is pinned ([`DUPLICATED_WGSL_FUNCTIONS`]), which also guards against the extraction matching
/// nothing.
#[test]
fn same_named_functions_agree_everywhere_they_are_defined() {
    let mut by_name: std::collections::BTreeMap<String, Vec<(&'static str, String)>> =
        std::collections::BTreeMap::new();
    for (name, label, body) in all_known_fn_definitions() {
        by_name.entry(name).or_default().push((label, body));
    }

    let mut duplicated_list: Vec<&str> = Vec::new();
    let mut failures = Vec::new();
    for (name, defs) in &by_name {
        if defs.len() < 2 {
            continue;
        }
        duplicated_list.push(name.as_str());
        let (first_label, first_body) = &defs[0];
        for (label, body) in &defs[1..] {
            if body != first_body {
                failures.push(format!(
                    "`{name}` differs between {first_label} and {label} (after \
                     stripping comments, lower-casing hex literals, and trimming \
                     trailing whitespace)"
                ));
            }
        }
    }
    assert_eq!(
        duplicated_list, DUPLICATED_WGSL_FUNCTIONS,
        "the set of WGSL functions defined in more than one piece changed; update \
         DUPLICATED_WGSL_FUNCTIONS on purpose (an empty list means `extract_top_level_fns` \
         stopped matching anything)"
    );
    assert!(
        failures.is_empty(),
        "duplicated WGSL functions drifted apart:
{}",
        failures.join("\n")
    );
    // The camera probe runs the megakernel's text, not a copy of it.
    assert!(
        by_name.get("generate_camera_ray").is_some_and(|defs| {
            defs.iter().any(|(label, _)| *label == "camera_ray.wgsl")
                && defs
                    .iter()
                    .any(|(label, _)| label.starts_with("transport_bounce/"))
        }),
        "`generate_camera_ray` must be defined in camera_ray.wgsl and in the megakernel"
    );
}

/// Tray variants intentionally change the two escapes, the three exit-split arms (Rule M: generic,
/// uniaxial and crystal, `crystal_apply_channel`) and entry
/// reachability; a live variant also changes ray generation. Every other function stays identical
/// to the corresponding shipped/table base. This separate comparison keeps the shipped-unit
/// cross-copy check above strict instead of globally excluding the routed functions.
#[cfg(feature = "gpu")]
#[test]
fn shadow_variants_change_only_the_routed_functions() {
    use crate::renderer::gpu::frame::{material_class, tray_shadow_source};
    use std::collections::BTreeMap;
    let mut shadow_functions = BTreeMap::new();
    for tables in [false, true] {
        let base_class = if tables {
            material_class::OPTICS_TABLES
        } else {
            0
        };
        let base = tray_shadow_source::megakernel_source_for(base_class).expect("base source");
        let base_functions: BTreeMap<_, _> = extract_top_level_fns(&base).into_iter().collect();
        let class = base_class | material_class::TRAY_SHADOW;
        let ordinary = tray_shadow_source::megakernel_source_for(class).expect("shadow source");
        let live =
            tray_shadow_source::megakernel_live_source_for(class).expect("live shadow source");
        for (is_live, source) in [(false, ordinary.as_ref()), (true, live)] {
            let definitions = extract_top_level_fns(source);
            let functions: BTreeMap<_, _> = definitions.iter().cloned().collect();
            assert_eq!(
                definitions.len(),
                functions.len(),
                "duplicate function in variant"
            );
            for (name, body) in &base_functions {
                let variant_body = functions.get(name).expect("base function preserved");
                if matches!(
                    name.as_str(),
                    "bounce_extend"
                        | "generic_refract_channels"
                        | "uni_internal_channels"
                        | "crystal_apply_channel"
                        | "try_split_exit_channel"
                        | "transport_main"
                ) || (is_live && name == "transport_generate_ray")
                {
                    assert_ne!(variant_body, body, "route did not alter {name}");
                } else {
                    assert_eq!(variant_body, body, "unexpected variant change to {name}");
                }
            }
            for (name, body) in functions
                .iter()
                .filter(|(name, _)| name.starts_with("ts_") || name.starts_with("tm_"))
            {
                if let Some(previous) = shadow_functions.insert(name.clone(), body.clone()) {
                    assert_eq!(
                        &previous, body,
                        "shadow helper {name} differs between variants"
                    );
                }
            }
            assert_eq!(
                functions.len(),
                base_functions.len() + shadow_functions.len()
            );
        }
    }
    assert!(shadow_functions.contains_key("ts_factor"));
    assert!(shadow_functions.contains_key("ts_studio_environment_tray"));
    // The Tray Reflection's helpers are defined once each in the tray variant (the
    // `functions.len()` equality above also fails on a duplicate or a stray `tm_` helper).
    for name in ["tm_floor", "tm_on", "tm_split_blocked", "tm_floor_bounce"] {
        assert!(shadow_functions.contains_key(name), "{name}");
    }
}

/// The pin of same-named functions compares the signature as well as the body. A copy with
/// another parameter type or return type is a different function, a re-wrapped parameter list is
/// not.
#[test]
fn the_copy_pin_compares_signatures_and_ignores_their_wrapping() {
    let functions = extract_top_level_fns;
    let base = functions("fn f(a: f32, b: u32) -> f32 {\n    return a;\n}\n");
    let wrapped = functions("fn f(\n    a: f32,\n    b: u32,\n) -> f32 {\n    return a;\n}\n");
    let other_type = functions("fn f(a: f32, b: i32) -> f32 {\n    return a;\n}\n");
    let other_return = functions("fn f(a: f32, b: u32) -> f32x {\n    return a;\n}\n");
    assert_eq!(base.len(), 1);
    // A trailing comma is part of the text, so only line breaks and indentation are ignored.
    let rewrapped = functions("fn f(a: f32,\n      b: u32) -> f32 {\n    return a;\n}\n");
    assert_eq!(base, rewrapped);
    assert_ne!(base, wrapped, "a trailing comma is a text difference");
    assert_ne!(base, other_type);
    assert_ne!(base, other_return);
}

/// A standalone check shader tests the shipped kernel only through a function the copy pin
/// compares, so each one carries at least one, and the furnace kernel takes its camera ray from
/// the megakernel's `generate_camera_ray`.
#[test]
fn every_standalone_check_shader_shares_a_pinned_function_with_the_megakernel() {
    let megakernel: std::collections::BTreeSet<String> = TRANSPORT_PHYSICS_PIECE_SOURCES
        .iter()
        .chain(TRANSPORT_BOUNCE_PIECE_SOURCES)
        .chain(TRANSPORT_FUNCTIONS_PIECE_SOURCES)
        .flat_map(|&(_, src)| extract_top_level_fns(src))
        .map(|(name, _)| name)
        .collect();
    assert!(STANDALONE_CHECK_SOURCES.len() >= 5, "the list shrank");
    for &(label, src) in STANDALONE_CHECK_SOURCES {
        assert_ne!(label, "intersect_polyhedron.wgsl", "that shader is gone");
        let shared = extract_top_level_fns(src)
            .iter()
            .filter(|(name, _)| name != "main" && !name.ends_with("_main"))
            .filter(|(name, _)| megakernel.contains(name))
            .count();
        assert!(
            shared > 0,
            "{label} has no function the megakernel pin compares"
        );
    }
    let furnace = STANDALONE_CHECK_SOURCES
        .iter()
        .find(|(label, _)| *label == "furnace.wgsl")
        .expect("the furnace shader is listed")
        .1;
    let functions = extract_top_level_fns(furnace);
    assert!(
        functions
            .iter()
            .any(|(name, _)| name == "generate_camera_ray")
    );
    let sample = &functions
        .iter()
        .find(|(name, _)| name == "furnace_sample_xyz")
        .expect("the furnace sample function")
        .1;
    assert!(sample.contains("generate_camera_ray("), "{sample}");
    assert!(!sample.contains("camera.fov_tan"), "{sample}");
}
