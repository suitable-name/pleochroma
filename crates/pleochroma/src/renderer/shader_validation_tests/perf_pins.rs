//! Text pins of the megakernel's work-sharing and mode-gate decisions.
//!
//! A performance fix cannot be timed in a test, so each pin holds the mechanism: where a value is
//! computed and how often. A change that undoes the sharing fails here.
//!
//! This is a child of `shader_validation_tests`.

const ORIENTED: &str = include_str!("../shaders/transport_physics/11_oriented_scattering.wgsl");
const NEE_SAMPLING: &str = include_str!("../shaders/transport_bounce/06_nee_sampling.wgsl");
const INDEX_SETUP: &str = include_str!("../shaders/transport_bounce/08a_index_setup.wgsl");
const EXTEND_SCATTER: &str = concat!(
    include_str!("../shaders/transport_bounce/08b_extend_scatter.wgsl"),
    include_str!("../shaders/transport_bounce/08b2_extend_scatter_commit.wgsl"),
);
const SURFACE: &str = include_str!("../shaders/transport_bounce/08c_surface.wgsl");
const ARMS_INTERNAL: &str =
    include_str!("../shaders/transport_bounce/08e_arms_uni_internal_generic.wgsl");
const RAY_GEN: &str = include_str!("../shaders/transport_bounce/09_finalize_and_ray_gen.wgsl");
const BRAGG: &str = include_str!("../shaders/transport_physics/12_bragg_domains.wgsl");
const ZONE_ABSORPTION: &str = include_str!("../shaders/zoning/03_zone_absorption.wgsl");
const EW_SURFACE: &str = include_str!("../shaders/event_wavefront/ew_surface.wgsl");
const STUDIO: &str = include_str!("../shaders/transport_bounce/04_studio_and_hdr_environment.wgsl");
const ENVIRONMENT_SRC: &str = include_str!("../shaders/environment.wgsl");
const STEP: &str = include_str!("../shaders/transport_bounce/08f_dispatch_split_tail_step.wgsl");
const TYPES: &str = include_str!("../shaders/transport_bounce/07b_bounce_phases_types.wgsl");

/// The source without `//` line comments and `/* */` block comments (nesting allowed). Line
/// breaks stay so the code keeps its shape.
pub(super) fn code(source: &str) -> String {
    let chars: Vec<char> = source.chars().collect();
    let mut out = String::with_capacity(source.len());
    let mut depth = 0usize;
    let mut i = 0;
    while i < chars.len() {
        let next = chars.get(i + 1).copied();
        if chars[i] == '/' && next == Some('*') {
            depth += 1;
            i += 2;
        } else if depth > 0 && chars[i] == '*' && next == Some('/') {
            depth -= 1;
            i += 2;
            // A comment separates tokens: `var/**/x` is `var x`.
            if depth == 0 {
                out.push(' ');
            }
        } else if depth == 0 && chars[i] == '/' && next == Some('/') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else {
            if depth == 0 || chars[i] == '\n' {
                out.push(chars[i]);
            }
            i += 1;
        }
    }
    out
}

/// The text with every whitespace run removed, so a pin does not depend on formatting.
fn squash(s: &str) -> String {
    s.split_whitespace().collect()
}

/// Whether the squashed haystack holds the squashed needle.
pub(super) fn has(haystack: &str, needle: &str) -> bool {
    squash(haystack).contains(&squash(needle))
}

/// How often the squashed needle occurs in the squashed haystack.
fn count(haystack: &str, needle: &str) -> usize {
    squash(haystack).matches(&squash(needle)).count()
}

/// The comment-free body of `fn name(`, from its opening brace to the matching one.
pub(super) fn body(source: &str, name: &str) -> String {
    let code = code(source);
    let start = code
        .find(&format!("fn {name}("))
        .unwrap_or_else(|| panic!("{name} is not defined in the unit"));
    let rest = &code[start..];
    let open = rest
        .find('{')
        .unwrap_or_else(|| panic!("{name} has no body"));
    let mut depth = 0usize;
    for (i, ch) in rest.char_indices().skip_while(|(i, _)| *i < open) {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return rest[open..=i].to_owned();
                }
            }
            _ => {}
        }
    }
    panic!("{name} has an unbalanced body");
}

/// The offset of the needle in the squashed haystack; offsets compare within one haystack.
fn position(haystack: &str, needle: &str) -> usize {
    squash(haystack)
        .find(&squash(needle))
        .unwrap_or_else(|| panic!("`{needle}` is missing"))
}

/// The commit takes the per-channel phases the scattering-point NEE left in
/// `ORI_PHASE`, and evaluates the mixture only when they are not current.
#[test]
fn the_scatter_commit_reuses_the_phases_of_the_nee_piece() {
    let nee = body(EXTEND_SCATTER, "bounce_scatter_nee");
    assert_eq!(count(&nee, "scatter_phases_evaluate("), 1);
    assert!(has(&nee, "scatter_phases_hero = mis_phase;"));
    assert!(has(&nee, "scatter_phases_valid = true;"));
    let commit = body(EXTEND_SCATTER, "bounce_scatter_commit");
    assert_eq!(count(&commit, "scatter_phases_evaluate("), 1);
    assert!(
        position(&commit, "if (!scatter_phases_valid)")
            < position(&commit, "scatter_phases_evaluate("),
        "the commit evaluates the mixture before it looks at the carried phases"
    );
    assert!(has(&commit, "scatter_phases_valid = false;"));
}

/// The random-needle phase makes one pass over the axes, each axis once, and
/// takes its weight total in the same pass.
#[test]
fn the_random_needle_phase_makes_one_pass_over_the_axes() {
    let phase = body(ORIENTED, "ori_random_needle_phase");
    assert_eq!(count(&phase, "ori_random_axis("), 1);
    assert!(!has(&phase, "ori_random_total("));
}

/// Inside the stone both biaxial wave directions are equal, so the index setup
/// makes the second `biaxial_wave_indices` call only outside it. The calls are counted inside the
/// body of `index_fill_biaxial`; an unguarded second call removes the `if (!inside_gem)` text
/// before the call and fails the order check.
#[test]
fn the_biaxial_index_setup_solves_once_inside_the_stone() {
    let setup = body(INDEX_SETUP, "index_fill_biaxial");
    assert_eq!(count(&setup, "biaxial_wave_indices("), 2);
    let reuse = position(&setup, "var ni_b = ni_a;");
    let guard = position(&setup, "if (!inside_gem) { ni_b = biaxial_wave_indices(");
    assert!(reuse < guard);
}

/// Rig geometry: the escape builds the rig geometry once for its direction and
/// each channel only replays the radiance chain, which holds no direction math. The copy in
/// `environment.wgsl` states the same two bodies.
#[test]
fn the_escape_builds_the_rig_geometry_once() {
    let extend = body(EXTEND_SCATTER, "bounce_extend");
    assert_eq!(count(&extend, "sample_environment_geometry("), 1);
    assert_eq!(count(&extend, "sample_environment_radiance("), 1);
    assert!(position(&extend, "sample_environment_geometry(") < position(&extend, "for (var k"));
    assert!(position(&extend, "sample_environment_radiance(") > position(&extend, "for (var k"));
    assert!(!has(&extend, "sample_environment_with_rig("));

    let radiance = body(STUDIO, "studio_rig_radiance");
    for geometry in ["studio_rig_ring_dir(", "sin(", "cos(", "normalize("] {
        assert_eq!(
            count(&radiance, geometry),
            0,
            "the channel step holds {geometry}"
        );
    }
    assert!(has(&radiance, "fma("));
    let geometry = body(STUDIO, "studio_rig_geometry");
    assert!(count(&geometry, "studio_rig_ring_dir(") >= 1);
    assert!(has(&geometry, "RIG_TERM_COUNT = 0u"));

    for name in [
        "studio_rig_radiance",
        "studio_rig_geometry",
        "light_tent_geometry",
    ] {
        assert_eq!(
            squash(&body(ENVIRONMENT_SRC, name)),
            squash(&body(STUDIO, name)),
            "{name} differs between environment.wgsl and the megakernel"
        );
    }
}

/// Parked bounce: the front half stores the scalar index setup it computed in
/// `park.idx` and `park.idx_valid`, the back half restores both into its hit record and makes
/// no `bounce_index_setup` call. The per-channel `IDX_` tables keep the parked bounce's values
/// (`bounce_index_setup` is their only writer), so no private copy of the setup exists.
#[test]
fn a_resumed_bounce_keeps_its_index_setup() {
    let back = body(STEP, "transport_bounce_back");
    assert!(has(&back, "h.idx = park.idx;"));
    assert!(has(&back, "h.idx_valid = park.idx_valid;"));
    assert_eq!(count(&back, "bounce_index_setup("), 0);
    let front = body(STEP, "transport_bounce_front");
    assert!(has(&front, "(*park).idx = h.idx;"));
    assert!(
        !has(&code(STEP), "PARK_INDEX"),
        "a private copy of the parked setup remains"
    );
    assert!(has(&front, "(*park).idx_valid = h.idx_valid;"));
    for text in [&front, &back] {
        assert!(!has(text, "IndexSetup()"), "a local holds the parked setup");
    }
    assert!(has(
        &body(INDEX_SETUP, "bounce_arm_index"),
        "if ((*h).idx_valid) { return (*h).idx; }"
    ));
    // No diagnostic of the equivalence folder compares a build that recomputes the arm setups:
    // the gated build restores the stored setup too, so such a frame would equal the plain one.
    let folder =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/renderer/gpu/frame/equivalence");
    let mut scanned = 0;
    for entry in std::fs::read_dir(&folder).expect("the equivalence folder") {
        let path = entry.expect("a directory entry").path();
        if path.extension().is_some_and(|extension| extension == "rs") {
            let text = std::fs::read_to_string(&path).expect("a readable source");
            assert!(
                !text.contains("recomputed arm setup"),
                "{} names a recomputed arm setup",
                path.display()
            );
            scanned += 1;
        }
    }
    assert!(scanned >= 3, "only {scanned} files scanned");
    let types = code(TYPES);
    let start = types.find("struct BouncePark").expect("BouncePark");
    let park = &types[start..start + types[start..].find('}').expect("end")];
    assert!(has(park, "idx_valid"));
    assert!(has(park, "idx: IndexSetup"));
}

/// The internal transmit branch tests a channel's critical angle before it solves
/// the 4x4 system, and the exit tests `sin2_t_k > 1.0` before the refraction.
#[test]
fn the_internal_transmit_tests_the_critical_angle_before_the_solve() {
    let arms = body(ARMS_INTERNAL, "uni_internal_channels");
    let squashed = squash(&arms);
    let loop_start = position(&arms, "var internal_r_branch");
    let tail = &squashed[loop_start..];
    let guard = position(
        tail,
        "if (k != 0u && !internal_reflects && n_inc_k * n_inc_k * fma(-cos_i, cos_i, 1.0) > 1.0)",
    );
    assert!(guard < position(tail, "internal_solve("));
}

/// The daylight sun's factor depends on the key direction only, so the ground NEE
/// evaluates it once, before the channel loop.
#[test]
fn the_ground_nee_evaluates_the_sun_factor_once() {
    let ground = body(NEE_SAMPLING, "nee_contribution_ground");
    assert_eq!(count(&ground, "daylight_sun_factor("), 1);
    assert!(position(&ground, "daylight_sun_factor(") < position(&ground, "for (var k"));
}

/// The Bragg domain lookup keeps the partial hash per loop level and the collision
/// loop takes the three seed hashes once.
#[test]
fn the_bragg_domain_lookup_shares_the_hash_prefixes() {
    let lookup = body(BRAGG, "bragg_domain_at_with");
    assert!(has(&lookup, "bragg_jitter_stage(jh, cx)"));
    assert!(has(&lookup, "bragg_jitter_stage(hx, cy)"));
    assert!(has(&lookup, "bragg_jitter_stage(hy, cz)"));
    assert!(!has(&lookup, "bragg_cell_hash("));
    let track = body(BRAGG, "bragg_track_hero");
    assert_eq!(count(&track, "bragg_jitter_hashes("), 1);
    assert!(position(&track, "bragg_jitter_hashes(") < position(&track, "for ("));
    assert!(has(&track, "bragg_domain_at_with(st, jitter_hashes"));
}

/// The zoned Bragg estimator builds the zone alphas, the full depth and the hero's
/// bisection once, and hands them to the zoned estimator on a pass (no second build).
#[test]
fn the_zoned_bragg_pass_reuses_the_alphas_depth_and_bisection() {
    let bragg = body(EXTEND_SCATTER, "bounce_scatter_sample_zoned_bragg");
    assert_eq!(count(&bragg, "zoned_scatter_zone_alphas("), 1);
    assert_eq!(count(&bragg, "zoned_hero_free_flight("), 1);
    assert_eq!(count(&bragg, "zoned_scatter_profile("), 1);
    assert_eq!(count(&bragg, "zoned_scatter_sigma_s("), 1);
    assert!(has(&bragg, "bounce_scatter_sample_zoned_from("));
    assert!(!has(&bragg, "bounce_scatter_sample_zoned("));
    let from = body(EXTEND_SCATTER, "bounce_scatter_sample_zoned_from");
    for rebuilt in [
        "zoned_scatter_zone_alphas(",
        "zoned_hero_free_flight(",
        "zoned_scatter_profile(",
        "zoned_scatter_sigma_s(",
    ] {
        assert_eq!(count(&from, rebuilt), 0, "the estimator rebuilds {rebuilt}");
    }
    let plain = body(EXTEND_SCATTER, "bounce_scatter_sample_zoned");
    assert!(has(&plain, "bounce_scatter_sample_zoned_from("));
    assert_eq!(count(&plain, "zoned_scatter_profile("), 1);
}

/// Every WGSL file of the megakernel, event wavefront and zoning shader folders, as
/// `(file name, text)`, read from the source tree.
fn mode_field_sources() -> Vec<(String, String)> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/renderer/shaders");
    let mut files = Vec::new();
    for folder in [
        "transport_bounce",
        "transport_physics",
        "event_wavefront",
        "zoning",
    ] {
        let entries = std::fs::read_dir(root.join(folder))
            .unwrap_or_else(|e| panic!("cannot list {folder}: {e}"));
        for entry in entries {
            let path = entry
                .unwrap_or_else(|e| panic!("cannot list {folder}: {e}"))
                .path();
            if path
                .extension()
                .is_some_and(|extension| extension == "wgsl")
            {
                let text = std::fs::read_to_string(&path)
                    .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
                files.push((
                    format!(
                        "{folder}/{}",
                        path.file_name()
                            .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
                    ),
                    text,
                ));
            }
        }
    }
    files
}

/// Biaxial fields follow the host's symmetry even when one tensor has no beta bands. All
/// absorption schedules use the same per-frame evaluator, including the independent GPU bank.
#[test]
fn the_mode_field_branch_has_one_body_that_the_probe_runs() {
    let sources = mode_field_sources();
    assert!(
        sources.len() >= 50,
        "only {} shader files read",
        sources.len()
    );
    let event_files = sources
        .iter()
        .filter(|(name, _)| name.starts_with("event_wavefront/"))
        .count();
    assert!(
        event_files >= 18,
        "only {event_files} event wavefront files read"
    );
    let calls = |fn_name| {
        sources
            .iter()
            .map(|(_, text)| super::constants::wgsl_calls_of(text, fn_name))
            .sum::<usize>()
    };
    // One absorption geometry evaluator plus the independent legacy scalar rule in the
    // standalone transport-functions bank. Surface and NEE kernels have no private field rule.
    assert_eq!(calls("biaxial_assigned_mode_e_field"), 2);
    assert_eq!(calls("assigned_mode_e_field_uniaxial"), 2);
    assert_eq!(calls("assigned_mode_alpha_biaxial"), 0);
    assert_eq!(calls("assigned_mode_alpha_uniaxial"), 0);
    let field = body(ZONE_ABSORPTION, "absorption_geometry");
    let frame = body(ZONE_ABSORPTION, "absorption_frame");
    assert!(has(&frame, "rc.is_anisotropic && rc.is_biaxial"));
    assert!(!has(&frame, "has_beta_ray"));
    assert_eq!(count(&field, "biaxial_assigned_mode_e_field("), 1);
    assert_eq!(count(&field, "assigned_mode_e_field_uniaxial("), 1);
    for (name, source, caller) in [
        ("homogeneous", EXTEND_SCATTER, "segment_alpha_values"),
        ("zoned scatter", EXTEND_SCATTER, "zoned_scatter_zone_alphas"),
        (
            "zoned surface",
            ZONE_ABSORPTION,
            "zoned_interior_absorption",
        ),
    ] {
        let caller = body(source, caller);
        assert!(has(&caller, "absorption_next_group("), "{name}");
        assert!(has(&caller, "absorption_group_alpha("), "{name}");
        assert!(!has(&caller, "biaxial_assigned_mode_e_field("), "{name}");
    }
    for (source, name) in [
        (SURFACE, "bounce_surface"),
        (EW_SURFACE, "ew_surface_event"),
    ] {
        let surface = body(source, name);
        assert_eq!(count(&surface, "segment_alphas("), 1, "{name}");
        for bypass in [
            "absorption_geometry(",
            "absorption_group_alpha(",
            "assigned_mode_alpha",
            "isotropic_channel_alpha(",
            "biaxial_assigned_mode_e_field(",
            "assigned_mode_e_field_uniaxial(",
        ] {
            assert!(!has(&surface, bypass), "{name}: {bypass}");
        }
    }
    for (name, text) in &sources {
        assert!(
            !has(&code(text), "is_biaxial && material.has_beta_ray"),
            "{name} gates the biaxial mode field on the beta band set"
        );
    }
    assert!(
        include_str!("../gpu/transport_check/eigenmodes_biaxial/uniaxial_absorption.rs")
            .contains("segment_alpha_values(c.k,")
    );
    assert!(has(
        &code(RAY_GEN),
        "HOIST_ALPHA_BETA[k] = HOIST_ALPHA_O[k];"
    ));
    assert!(has(&code(ZONE_ABSORPTION), "var a_beta: f32 = a_o;"));
    for (source, name) in [
        (ZONE_ABSORPTION, "zoned_interior_absorption"),
        (EXTEND_SCATTER, "zoned_scatter_zone_alphas"),
    ] {
        assert!(has(
            &body(source, name),
            "frame.biaxial && material.zones.absorption[zi].has_beta_ray != 0u"
        ));
    }
    let bands = body(ZONE_ABSORPTION, "zone_band_sums");
    assert!(has(&bands, "if (has_beta)"));
    assert!(position(&bands, "if (has_beta)") < position(&bands, ".beta_ray_bands["));
    assert!(has(&bands, "return vec3<f32>(a_o, a_e, a_beta);"));
}

/// The band loop of a crossed zone lives once: `zone_band_sums` holds the three
/// band evaluations (o, e and, on a biaxial host, beta) of one shaped zone, and
/// `zoned_interior_absorption` and the scatter pass's `zoned_scatter_zone_alphas` both call it
/// once, inside their per-zone loop, so zones 1..=4 are evaluated lazily per crossed zone and the
/// two hand copies cannot drift. The base zone goes through the hoisted arrays only.
#[test]
fn the_zoned_segment_evaluates_the_zone_bands_per_crossed_zone() {
    let helper = body(ZONE_ABSORPTION, "zone_band_sums");
    assert_eq!(count(&helper, "absorption_band_term("), 3);
    let segment = body(ZONE_ABSORPTION, "zoned_interior_absorption");
    let copy = body(EXTEND_SCATTER, "zoned_scatter_zone_alphas");
    for (name, caller) in [
        ("zoned_interior_absorption", &segment),
        ("zoned_scatter_zone_alphas", &copy),
    ] {
        assert_eq!(
            count(caller, "absorption_band_term("),
            0,
            "{name} has its own band loop"
        );
        assert_eq!(
            count(caller, "zone_band_sums("),
            1,
            "{name} does not call the helper once"
        );
        let loop_start = position(caller, "for (var zi");
        assert!(
            position(caller, "zone_band_sums(") > loop_start,
            "{name} evaluates a band sum outside the per-zone loop"
        );
    }
    assert_eq!(count(&segment, "base_absorption_coefficients(k)"), 1);
    let base = body(ZONE_ABSORPTION, "base_absorption_coefficients");
    assert_eq!(count(&base, "HOIST_ALPHA_O[k]"), 1);
    assert!(!has(&base, "absorption_band_term("));
}
