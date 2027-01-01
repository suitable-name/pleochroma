//! Text pins of the megakernel shaders' guards, comments and dead-code decisions.
//!
//! Each pin states the behaviour or fact the corrected text carries, in the shader that ships it.
//!
//! This is a child of `shader_validation_tests`.

use super::perf_pins::{body, code, has};
use glam::Vec3;

const CONCAVE: &str = include_str!("../shaders/transport_physics/10_concave_tools.wgsl");
const SCENE_BINDINGS: &str = include_str!("../shaders/transport_bounce/02_scene_bindings.wgsl");
const DISPERSION: &str =
    include_str!("../shaders/transport_physics/03_dispersion_absorption_frosted.wgsl");
const NEE_ENV: &str = include_str!("../shaders/transport_physics/05_nee_env_sampling.wgsl");
const ENVIRONMENT: &str = concat!(
    include_str!("../shaders/environment.wgsl"),
    include_str!("../shaders/environment_sun.wgsl"),
    include_str!("../shaders/environment_b.wgsl"),
);
const TRAY_SHADOW: &str = include_str!("../shaders/transport_bounce/tray_shadow.wgsl");
const NEE_SAMPLING: &str = include_str!("../shaders/transport_bounce/06_nee_sampling.wgsl");
const SCATTERING: &str = include_str!("../shaders/transport_physics/04_scattering.wgsl");
const PRELUDE: &str = include_str!("../shaders/transport_physics/01_prelude_polarization.wgsl");
const HEADER: &str = include_str!("../shaders/transport_bounce/01_header_and_constants.wgsl");
const ORIENTED: &str = include_str!("../shaders/transport_physics/11_oriented_scattering.wgsl");
const BRAGG_WGSL: &str = include_str!("../shaders/transport_physics/12_bragg_domains.wgsl");
const BRAGG_RS: &str = include_str!("../../optics/inclusions/bragg.rs");
const EXIT_SPLITTING: &str = include_str!("../shaders/transport_physics/08_exit_splitting.wgsl");
const ARMS_ENTRY: &str =
    include_str!("../shaders/transport_bounce/08d_arms_frosted_tir_uni_entry.wgsl");
const TF_DISPERSION: &str =
    include_str!("../shaders/transport_functions/02_dispersion_absorption_uniaxial_index.wgsl");

const LIGHTING_PRESETS: &str =
    include_str!("../shaders/transport_physics/09_lighting_presets.wgsl");

/// The run of consecutive `//` lines directly above `fn <fn_name>(`, joined with single spaces,
/// comment markers and extra spaces removed. Empty when the function has no doc block.
fn doc_block(source: &str, fn_name: &str) -> String {
    let lines: Vec<&str> = source.lines().collect();
    let needle = format!("fn {fn_name}(");
    let at = lines
        .iter()
        .position(|line| line.starts_with(&needle))
        .unwrap_or_else(|| panic!("`{fn_name}` is not defined in the unit"));
    let mut doc: Vec<&str> = lines[..at]
        .iter()
        .rev()
        .map_while(|line| line.trim_start().strip_prefix("//"))
        .collect();
    doc.reverse();
    doc.iter()
        .flat_map(|line| line.split_whitespace())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The doc block of `surf_quantise` states that its `floor(x + 0.5)` differs from
/// `round`, and the doc blocks of both `daylight_sun_cone_direction` copies state the two
/// uniform randoms; each beside the code fact it describes.
#[test]
fn the_quantiser_and_sun_cone_comments_state_what_the_code_does() {
    let quantise_doc = doc_block(SURFACE_GGX, "surf_quantise");
    assert!(!quantise_doc.is_empty(), "surf_quantise has no doc block");
    assert!(quantise_doc.contains("as `floor(x + 0.5)`"));
    assert!(quantise_doc.contains("differs from `round` for an `x` just below a half"));
    assert!(quantise_doc.contains("negative half, which the clamp sends to 0"));
    let quantise = body(SURFACE_GGX, "surf_quantise");
    assert!(has(&quantise, "floor("));
    assert!(!has(&quantise, "round("));

    for (label, source) in [
        ("environment.wgsl", ENVIRONMENT),
        ("09_lighting_presets.wgsl", LIGHTING_PRESETS),
    ] {
        let doc = doc_block(source, "daylight_sun_cone_direction");
        assert!(!doc.is_empty(), "{label}: the sun cone has no doc block");
        assert!(doc.contains("from two uniform [0, 1] randoms"), "{label}");
        assert!(doc.contains("equal-area cone sampling"), "{label}");
        // The signature is `(key_dir: vec3<f32>, u0: f32, u1: f32)`: two f32 randoms.
        let start = source
            .find("fn daylight_sun_cone_direction(")
            .unwrap_or_else(|| panic!("{label}: no sun cone"));
        let params = &source[start..start + source[start..].find(')').expect("signature")];
        assert_eq!(params.matches(": f32").count(), 2, "{label}: {params}");
    }
}

/// The WGSL formula of `ct_any_orthonormal` and `bm_key_orthonormal`, in Rust.
fn wgsl_any_orthonormal(v: Vec3) -> Vec3 {
    let sgn = 1.0_f32.copysign(v.z);
    let a = -1.0 / (sgn + v.z);
    let b = v.x * v.y * a;
    let y_term = v.y * v.y * a;
    Vec3::new(b, sgn + y_term, -v.y)
}

/// Unit axes, signed zeros and oblique unit vectors in both hemispheres.
fn orthonormal_arguments() -> [Vec3; 16] {
    [
        Vec3::new(0.6, 0.0, 0.8),
        Vec3::new(0.0, 0.6, 0.8),
        Vec3::new(0.48, 0.64, -0.6),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(-1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(0.0, -1.0, 0.0),
        Vec3::new(0.0, 0.0, 1.0),
        Vec3::new(0.0, 0.0, -1.0),
        Vec3::new(-0.0, 0.6, 0.8),
        Vec3::new(0.6, -0.0, -0.8),
        Vec3::new(0.6, 0.8, -0.0),
        Vec3::new(-0.0, -0.0, -1.0),
        Vec3::new(1.0, 2.0, 3.0).normalize(),
        Vec3::new(-3.0, 1.0, -2.0).normalize(),
        Vec3::new(0.3, -0.7, 0.2).normalize(),
    ]
}

/// The first argument for which `twin` differs from glam's `any_orthonormal_vector` in any bit
/// of any component.
fn twin_difference(twin: impl Fn(Vec3) -> Vec3) -> Option<Vec3> {
    let bits = |v: Vec3| v.to_array().map(f32::to_bits);
    orthonormal_arguments()
        .into_iter()
        .find(|&v| bits(twin(v)) != bits(v.any_orthonormal_vector()))
}

/// The orthonormal vector the shaders return is perpendicular to its argument and
/// glam's own (`any_orthonormal_vector`) bit for bit, also for the argument that exposed the
/// typo (`v = (0.6, 0, 0.8)`, where a `v.x` in the second component gives dot -0.48). The Rust
/// function above is a copy of the formula, so the test also holds the shader body to the
/// same two intermediate lines (`a` and `b`); with the return line of
/// `the_shader_orthonormal_copy_uses_the_y_component` the whole formula is bound to the shader.
/// Fails when the copy is off by one bit.
#[test]
fn any_orthonormal_is_perpendicular_and_glam_s() {
    let concave = body(CONCAVE, "ct_any_orthonormal");
    assert!(has(&concave, "let a = -1.0 / (sgn + v.z);"));
    assert!(has(&concave, "let b = v.x * v.y * a;"));
    for v in orthonormal_arguments() {
        let o = wgsl_any_orthonormal(v);
        assert!(o.dot(v).abs() < 1e-6, "{v:?}: dot {}", o.dot(v));
        assert!(
            (o.length() - 1.0).abs() < 1e-6,
            "{v:?}: length {}",
            o.length()
        );
    }
    assert_eq!(twin_difference(wgsl_any_orthonormal), None);

    // One mantissa bit on an oblique argument, far inside any tolerance, is seen.
    let oblique = Vec3::new(1.0, 2.0, 3.0).normalize();
    let nudged = |v: Vec3| {
        let mut o = wgsl_any_orthonormal(v);
        if v == oblique {
            o.x = f32::from_bits(o.x.to_bits() ^ 1);
        }
        o
    };
    assert!((nudged(oblique) - wgsl_any_orthonormal(oblique)).length() < 1e-6);
    assert_eq!(twin_difference(nudged), Some(oblique));
}

/// The shader copy uses `v.y` in the second component and in the third.
#[test]
fn the_shader_orthonormal_copy_uses_the_y_component() {
    let concave = body(CONCAVE, "ct_any_orthonormal");
    assert!(has(
        &concave,
        "return vec3<f32>(b, sgn + v.y * v.y * a, -v.y);"
    ));
}

/// The HDR wrap and clamp and the shadow map take a floor of one cell. (The plane
/// count, the band count, the stroke and the asymmetry have GPU value cases: see
/// `transport_check` (`absorption_band_count_above_eight_passes`, `scatter_or_extinguish_bank_passes`)
/// and `tool_check::tests`.) Each pin reads the body of the function that carries the floor, so
/// removing a `max(.., 1)` fails the matching assertion. The behaviour twin of the HDR floor on
/// `environment.wgsl` is `environment_check::hdr_env::a_zero_width_hdr_map_reads_column_zero_like_the_cpu`.
#[test]
fn host_trusted_sizes_are_floored_in_the_shaders() {
    for (name, source) in [
        ("05_nee_env_sampling", NEE_ENV),
        ("environment", ENVIRONMENT),
    ] {
        let wrap = body(source, "hdr_wrap_x");
        assert!(
            has(&wrap, "let w = max(width, 1);"),
            "{name} wraps by an unguarded width"
        );
        let clamp = body(source, "hdr_clamp_y");
        assert!(
            has(&clamp, "max(height, 1) - 1"),
            "{name} clamps by an unguarded height"
        );
    }
    let tray = body(TRAY_SHADOW, "ts_factor");
    assert!(has(&tray, "let n = max(u32(tray_shadow[2]), 1u);"));
}

/// The scattering-point NEE refraction normalises with `normalize_or_zero`, the
/// CPU's choice. The pin reads the body of `nee_contribution_hg_scatter` only, so a
/// `normalize_or_zero` elsewhere in the unit cannot satisfy it; replacing the call by `normalize(`
/// removes the positive text and fails the first assertion.
#[test]
fn the_nee_refraction_normalises_with_normalize_or_zero() {
    // The shadow refraction lives in `hg_shadow_exit` (the twin of the CPU's
    // `normalize_or_zero` in `scattering/hg_nee.rs::transmit`).
    let scatter = body(NEE_SAMPLING, "hg_shadow_exit");
    assert!(has(&scatter, "dir = normalize_or_zero(eta * dir"));
    assert!(
        !has(&scatter, "dir = normalize("),
        "the refraction direction is normalised without the zero guard"
    );
}

mod zero_inputs;

/// The `var` declarations (`var name ...;`, not `var<...>`) of comment-free text that carry no
/// initial value, each with its whitespace squeezed to single spaces. A declaration runs to its
/// `;`, so one split over several lines and a `for` initialiser are read whole.
fn vars_without_value(text: &str) -> Vec<String> {
    let mut missing = Vec::new();
    for (at, _) in text.match_indices("var ") {
        let word_start = text[..at]
            .chars()
            .next_back()
            .is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
        let end = text[at..]
            .find(';')
            .map_or(text.len(), |offset| at + offset);
        if word_start && !text[at..end].contains('=') {
            missing.push(
                text[at..end]
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        }
    }
    missing
}

/// A comment that says every function-scope `var` is initialised explicitly is
/// true: no `var` of the Bragg or oriented unit is declared without a value. The scan reads
/// declarations to their `;`, so a declaration split over lines is checked as well; adding
/// `var x: f32;` to either unit fails the final assertion.
#[test]
fn the_oriented_and_bragg_units_initialise_every_var() {
    assert_eq!(
        vars_without_value("var a: f32;\nvar b: f32\n  = 1.0;\nxvar c: f32;\nvar<private> d: f32;"),
        ["var a: f32"],
        "the scan misses a valueless declaration or flags a valued one"
    );
    for (name, source) in [("11", ORIENTED), ("12", BRAGG_WGSL)] {
        assert_eq!(
            vars_without_value(&code(source)),
            Vec::<String>::new(),
            "{name}: a `var` has no initial value"
        );
    }
}

/// The Bragg header claims a bit-for-bit rebuild only for what is bit for bit (the
/// cell choice, the jitter and the active flag), and `bragg.rs` says a zoned host shows the
/// structure (the zoned estimator composes it, in WGSL as well).
#[test]
fn the_bragg_comments_state_what_the_code_does() {
    assert!(has(
        &BRAGG_WGSL.replace("\n// ", " "),
        "the cell choice, the jitter and the active flag are rebuilt here bit for bit"
    ));
    assert!(!BRAGG_RS.contains("never shows"));
    assert!(BRAGG_RS.contains("A zoned host shows the structure too"));
    let zoned = include_str!("../shaders/transport_bounce/08b_extend_scatter.wgsl");
    assert!(has(&code(zoned), "fn bounce_scatter_sample_zoned_bragg("));
}

/// The exit splitting has no unreachable `b == 0u` branch (`b > a >= 0`), the
/// entry arms keep no debug-named live variables, `apply_frosted_bounce` is not described as a
/// shipped path in the headers, and the biaxial note of the Tier 2 file is gone.
#[test]
fn the_comments_and_names_of_dead_branches_are_gone() {
    assert!(!has(&code(EXIT_SPLITTING), "else if (b == 0u)"));
    // The positive half: the pair loop keeps its `b > a` guard, and the entry arm keeps the
    // live variables under their descriptive names.
    assert!(has(&body(EXIT_SPLITTING, "narrow_compat"), "if (b > a) {"));
    let arms = code(ARMS_ENTRY);
    assert!(has(&arms, "var n2k_dir = n_o_k;"));
    assert!(!arms.contains("n2k_dbg") && !arms.contains("etak_dbg"));
    for (name, source) in [("02", SCENE_BINDINGS), ("03", DISPERSION), ("01", HEADER)] {
        assert!(
            !source.contains("apply_frosted_bounce"),
            "{name} names `apply_frosted_bounce`, which no kernel contains"
        );
    }
    assert!(!SCATTERING.contains("apply_frosted_bounce"));
    assert!(!TF_DISPERSION.contains("never biaxial"));
}

/// The dead frosted bounce is out of the shaders, the extraordinary dispersion is
/// the one `dispersion_evaluate` body, and the perpendicular basis is built in one place.
#[test]
fn the_dead_and_duplicated_shader_code_is_one_body() {
    let dispersion = code(DISPERSION);
    assert!(!dispersion.contains("fn apply_frosted_bounce("));
    assert!(!dispersion.contains("fn cosine_weighted_hemisphere("));
    let extraordinary = body(DISPERSION, "extraordinary_dispersion_evaluate");
    assert!(has(
        &extraordinary,
        "return dispersion_evaluate(model_type, param_a, param_b, lambda_nm);"
    ));
    assert!(!dispersion.contains("> 0.9"));
    assert!(!code(ORIENTED).contains("> 0.9"));
    assert_eq!(code(PRELUDE).matches("> 0.9").count(), 1);
    assert!(has(
        &body(DISPERSION, "frosted_orthonormal_basis"),
        "let t = arbitrary_perpendicular(n);"
    ));
    // The positive half: each surviving body is defined once and the frosted basis is called.
    assert_eq!(dispersion.matches("fn dispersion_evaluate(").count(), 1);
    assert_eq!(
        dispersion
            .matches("fn extraordinary_dispersion_evaluate(")
            .count(),
        1
    );
    assert_eq!(
        dispersion.matches("fn frosted_orthonormal_basis(").count(),
        1
    );
    assert_eq!(
        code(PRELUDE).matches("fn arbitrary_perpendicular(").count(),
        1
    );
    assert!(has(&code(SCATTERING), "frosted_orthonormal_basis("));
}

const TF_PIECES_RS: &str = include_str!("../../../build.rs");
const TF_ORIENTED: &str =
    include_str!("../shaders/transport_functions/09_oriented_scattering.wgsl");
const TF_SURFACE: &str = include_str!("../shaders/transport_functions/11_surface.wgsl");
const SURFACE_GGX: &str = include_str!("../shaders/transport_physics/13_surface_ggx.wgsl");
const NEE_PROBE: &str = include_str!("../shaders/nee_probe.wgsl");

/// The comment-free text of every `.wgsl` file directly inside `src/renderer/shaders/<folder>`,
/// read from the source tree.
fn folder_units(folder: &str) -> Vec<(String, String)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/renderer/shaders")
        .join(folder);
    let entries = std::fs::read_dir(&dir)
        .unwrap_or_else(|error| panic!("cannot list {}: {error}", dir.display()));
    let mut units = Vec::new();
    for entry in entries {
        let path = entry.expect("a directory entry").path();
        if path
            .extension()
            .is_some_and(|extension| extension == "wgsl")
        {
            let text = std::fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
            units.push((path.display().to_string(), code(&text)));
        }
    }
    units
}

/// The names of the module-scope functions the comment-free text defines (`fn name(` at the start
/// of a line).
fn defined_fns(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| line.strip_prefix("fn "))
        .filter_map(|rest| rest.split('(').next())
        .map(|name| name.trim().to_owned())
        .collect()
}

/// The Tier 2 environment and NEE units hold no `tf_*` copy
/// of a shipped function
/// (the probe calls the megakernel's own), the two probe units share no binding number, and the
/// frosted-finish verdict has one definition.
#[test]
fn the_tier_two_nee_units_hold_no_copy_of_a_shipped_function() {
    assert!(
        !TF_PIECES_RS.contains("07_env_distribution_sampling")
            && !TF_PIECES_RS.contains("08_nee_and_intersect"),
        "build.rs lists a deleted Tier 2 NEE piece again"
    );
    for call in [
        "dist1d_find_bucket(",
        "dist2d_sample(",
        "dist2d_pdf(",
        "nee_contribution_hg_scatter(",
    ] {
        assert!(
            has(&code(NEE_PROBE), call),
            "the probe does not call `{call}`"
        );
    }
    assert!(!code(NEE_PROBE).contains("tf_"));

    // The Tier 2 units are listed from the directory, not typed: apart from its `_main` kernel
    // entries, a Tier 2 unit defines no function that a shipped unit defines too.
    let shipped: Vec<String> = ["transport_physics", "transport_bounce"]
        .into_iter()
        .flat_map(folder_units)
        .flat_map(|(_, text)| defined_fns(&text))
        .collect();
    assert!(
        shipped.len() > 200,
        "only {} shipped functions read",
        shipped.len()
    );
    let mut tier_two = folder_units("transport_functions");
    assert!(
        tier_two.len() >= 12,
        "only {} Tier 2 files read",
        tier_two.len()
    );
    tier_two.push(("nee_probe.wgsl".to_owned(), code(NEE_PROBE)));
    for (file, text) in &tier_two {
        for name in defined_fns(text)
            .iter()
            .filter(|name| !name.ends_with("_main"))
        {
            assert!(
                !shipped.contains(name),
                "{file} copies the shipped function `{name}`"
            );
        }
    }

    // 110 and 111 are the surface unit's alone; the oriented unit uses 102 and 103.
    for binding in ["@binding(110)", "@binding(111)"] {
        assert!(has(&code(TF_SURFACE), binding));
        assert!(
            !has(&code(TF_ORIENTED), binding),
            "{binding} is shared again"
        );
    }

    // One definition of the frosted verdict, in the physics unit the Tier 2 unit shares.
    for (name, source) in [
        ("02_scene_bindings", SCENE_BINDINGS),
        ("13_surface_ggx", SURFACE_GGX),
    ] {
        assert!(
            !code(source).contains("FACET_FINISH_FROSTED"),
            "{name} names the unused FACET_FINISH_FROSTED"
        );
    }
    assert_eq!(
        code(SURFACE_GGX)
            .matches("const FACET_FINISH_KIND_MASK")
            .count(),
        1
    );
    assert!(!code(SCENE_BINDINGS).contains("const FACET_FINISH_KIND_MASK"));
    assert!(has(
        &body(SURFACE_GGX, "surf_kind"),
        "return word & FACET_FINISH_KIND_MASK;"
    ));
}
