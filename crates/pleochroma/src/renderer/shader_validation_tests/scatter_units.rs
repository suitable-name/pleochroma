//! Pins of the storage of the scatter units (`08b`, `08b2`): private tables, no pointer into the ray.
//!
//! This is a child of `shader_validation_tests`.

/// The module-scope `var<private>` tables the scatter units keep their arrays in.
const SCATTER_TABLES: [&str; 5] = [
    "ZONE_SCATTER_SIGMA_S",
    "ZONE_SCATTER_DEPTH",
    "ZONE_SCATTER_SIGMA_T_LOCAL",
    "ZONE_FLIGHT_PREFIX",
    "ZONE_FLIGHT_PENDING",
];

/// The scatter units (`08b_extend_scatter.wgsl` and
/// `08b2_extend_scatter_commit.wgsl`) keep their arrays in module-scope `var<private>` tables
/// that one writer resets, read directly. The rule that no function holds, passes or returns an
/// array is `shader_array_rule_tests::no_function_holds_passes_or_returns_an_array`.
#[test]
fn the_scatter_units_keep_their_arrays_in_private_tables() {
    let scatter = super::perf_pins::code(concat!(
        include_str!("../shaders/transport_bounce/08b_extend_scatter.wgsl"),
        include_str!("../shaders/transport_bounce/08b2_extend_scatter_commit.wgsl"),
    ));
    for table in SCATTER_TABLES {
        assert!(
            scatter.contains(&format!("var<private> {table}: array<")),
            "the private table `{table}` is missing"
        );
    }
}

/// No scatter function passes a pointer into the ray itself
/// (`&(*s).stokes`) to a call. The naga 31 SPIR-V writer panics on such an argument ("Expression
/// [..] is not cached") once pipeline constants remove the branch that holds the call, which
/// failed every megakernel pipeline of an unoriented material class. The Stokes vectors and path
/// pdfs live in the private tables `RAY_STOKES` and `RAY_PATH_PDF`, so no callee takes them.
#[test]
fn no_scatter_call_takes_a_pointer_into_the_ray() {
    let scatter = super::perf_pins::code(concat!(
        include_str!("../shaders/transport_bounce/08b_extend_scatter.wgsl"),
        include_str!("../shaders/transport_bounce/08b2_extend_scatter_commit.wgsl"),
    ));
    let squashed: String = scatter.split_whitespace().collect();
    // A call argument follows `(` or `,`; `a && (*s).inside_gem` is a logical and, not a pointer.
    for opener in ['(', ','] {
        assert!(
            !squashed.contains(&format!("{opener}&(*s).")),
            "a call takes a pointer into the ray"
        );
        assert!(
            !squashed.contains(&format!("{opener}&(*h).")),
            "a call takes a pointer into the hit"
        );
    }
    // No caller copies the ray's arrays: the tables are read and written in place.
    assert!(!squashed.contains("local_stokes"));
    assert!(!squashed.contains("local_path_pdf"));
}
