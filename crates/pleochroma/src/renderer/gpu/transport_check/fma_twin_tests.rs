//! The fused (`mul_add`) sites of the transport checks. Declared from
//! `transport_check/mod.rs`.
//!
//! These sites stay fused. A site with a WGSL twin is the CPU half of a statement that the shader
//! writes with `fma`; unfusing one side moves the CPU reference frame against the shader's by one
//! rounding, so each such site is a text fact on both sides (table [`TWINS`]). A site without a
//! twin builds a case input on the host (a sweep value, a derived direction or index); the value
//! is uploaded as the case's field, so CPU and GPU read the same bits and the fusion only fixes
//! which bits the bank holds (table [`HOST_INPUTS`], one reason per row). Together the two tables
//! are the whole inventory of the folder: the count of `mul_add(` in the production part of every
//! file equals the rows of that file. The crate's shared fused/plain table
//! (`tests/rules/fused_inventory.rs`) lists the sites without a twin of the whole crate; this
//! folder keeps its own, because three of its sites do have a twin.

const FRAME_AND_TIR: &str = include_str!("frame_and_tir.rs");
const P2_UNIAXIAL: &str = include_str!("uniaxial_fresnel.rs");
const PRELUDE_WGSL: &str =
    include_str!("../../shaders/transport_physics/01_prelude_polarization.wgsl");

/// A fused CPU statement and the fused WGSL statement it twins, each inside its own function.
struct Twin {
    name: &'static str,
    /// The file key (see [`FILES`]) of the CPU statement.
    file: &'static str,
    cpu: &'static str,
    cpu_fn: &'static str,
    cpu_needle: &'static str,
    wgsl: &'static str,
    wgsl_fn: &'static str,
    wgsl_needle: &'static str,
}

// The entry and internal sin_i statements have no row. Both frames are built by
// `UniaxialFrame::build` / `uniaxial_frame_build`, which take `sin_i` as the length of the
// incidence cross product on both sides, so neither side holds a fused sin_i statement.
const TWINS: [Twin; 1] = [Twin {
    name: "TIR radicand",
    file: "frame_and_tir",
    cpu: FRAME_AND_TIR,
    cpu_fn: "tir_phase_delta_floor",
    cpu_needle: "(case.n1k * case.n1k * case.sin_i).mul_add(case.sin_i, -1.0)",
    wgsl: PRELUDE_WGSL,
    wgsl_fn: "tir_phase_delta",
    wgsl_needle: "fma(a, sin_i, -1.0)",
}];

/// Fused sites of one file that have no WGSL twin: how many, and why they stay fused.
struct HostInput {
    file: &'static str,
    sites: usize,
    reason: &'static str,
}

const SWEEP: &str =
    "a sweep value of the bank, uploaded as the case's field: CPU and GPU read the same bits";
const VARIED: &str = "a varied alpha, Stokes or pdf input of the bank, uploaded as the case's field: CPU and GPU read the same bits";
const DERIVED: &str = "a direction or index derived on the host, uploaded as the case's field: CPU and GPU read the same bits";

const SPECTRAL_BASES: &str = "the bank's wavelengths for the CPU reference's spectral bases, the same fused formula as the uploaded lambdas: both sides read the same bits";

const HOST_INPUTS: [HostInput; 27] = [
    HostInput {
        file: "scattering/hg_phase",
        sites: 1,
        reason: "the cos_theta sweep of the phase bank, uploaded as the case's cos_theta",
    },
    HostInput {
        file: "scattering",
        sites: 1,
        reason: "the u1 sweep of the sampler bank, uploaded as the case's u1",
    },
    HostInput {
        file: "scattering",
        sites: 3,
        reason: VARIED,
    },
    HostInput {
        file: "surface",
        sites: 1,
        reason: "the sine of the incident direction of the bank (the code says: the host builds these inputs, both sides read the same values)",
    },
    HostInput {
        file: "uniaxial_fresnel",
        sites: 2,
        reason: "the bank's n_mode_inc: the same expressions as the TIR energy test of uniaxial_fresnel, evaluated on the host and uploaded as the case's n_mode_inc",
    },
    HostInput {
        file: "uniaxial_fresnel",
        sites: 3,
        reason: "the pole-frame check's expected value, built on the host from the CPU solution (a comparison input, not a shader statement)",
    },
    HostInput {
        file: "eigenmodes_biaxial/eigen_polarization",
        sites: 2,
        reason: "the projector check's expected value and projection, built on the host from the readback eigenmodes (a comparison input, not a shader statement)",
    },
    HostInput {
        file: "oriented",
        sites: 3,
        reason: VARIED,
    },
    HostInput {
        file: "bragg",
        sites: 4,
        reason: VARIED,
    },
    HostInput {
        file: "exit_splitting",
        sites: 8,
        reason: "the host builds the case's cos_i, sin2_t and the hero's own Fresnel reflectance r_unpol, uploaded as case fields; the flux_tp field is a varied input",
    },
    HostInput {
        file: "eigenmodes_uniaxial",
        sites: 1,
        reason: "the ray direction of the bank: the same direction goes to both sides",
    },
    HostInput {
        file: "frame_and_tir",
        sites: 1,
        reason: "the psi sweep of the bank, uploaded as the case's psi",
    },
    HostInput {
        file: "absorption_pleochroism",
        sites: 1,
        reason: "the wavelength sweep of the bank, uploaded",
    },
    HostInput {
        file: "absorption_pleochroism",
        sites: 2,
        reason: "the band center and peak of the bank's synthetic absorption, uploaded",
    },
    HostInput {
        file: "dispersion",
        sites: 1,
        reason: "the wavelength sweep of the bank, uploaded",
    },
    HostInput {
        file: "fresnel",
        sites: 2,
        reason: "the r_s and r_p sweeps of the bank, uploaded",
    },
    HostInput {
        file: "fresnel",
        sites: 2,
        reason: "the transmission coefficients of the bank's cases, built on the host and uploaded",
    },
    HostInput {
        file: "nee/hg_scatter",
        sites: 5,
        reason: VARIED,
    },
    HostInput {
        file: "nee/hg_scatter",
        sites: 1,
        reason: SPECTRAL_BASES,
    },
    HostInput {
        file: "nee/ground",
        sites: 2,
        reason: "the sine of the incident direction and sin2_t of the bank's cases, built on the host and uploaded",
    },
    HostInput {
        file: "nee/ground",
        sites: 2,
        reason: VARIED,
    },
    HostInput {
        file: "nee/ground",
        sites: 1,
        reason: SPECTRAL_BASES,
    },
    HostInput {
        file: "nee/mod",
        sites: 3,
        reason: "the texels of the bank's environment map, uploaded",
    },
    HostInput {
        file: "nee/dist2d_sample",
        sites: 2,
        reason: SWEEP,
    },
    HostInput {
        file: "nee/dist2d_sample",
        sites: 6,
        reason: "the texels of the one-column and one-row maps, uploaded as the map: CPU and GPU read the same bits",
    },
    HostInput {
        file: "nee/dist1d",
        sites: 2,
        reason: "the weights of the bank's distribution, uploaded",
    },
    HostInput {
        file: "eigenmodes_biaxial/resolve_entry_mode",
        sites: 1,
        reason: DERIVED,
    },
];

/// Every file of the folder with its key and source. The key is the module path below
/// `transport_check` (`mod.rs` files are `<dir>/mod`).
const FILES: [(&str, &str); 31] = [
    ("mod", include_str!("mod.rs")),
    // No fused site (the file only runs the WGSL boundary probe).
    ("crystal_boundary", include_str!("crystal_boundary.rs")),
    (
        "absorption_pleochroism",
        include_str!("absorption_pleochroism.rs"),
    ),
    ("bragg", include_str!("bragg.rs")),
    ("dispersion", include_str!("dispersion.rs")),
    (
        "eigenmodes_uniaxial",
        include_str!("eigenmodes_uniaxial.rs"),
    ),
    ("frame_and_tir", FRAME_AND_TIR),
    ("fresnel", include_str!("fresnel.rs")),
    ("oriented", include_str!("oriented.rs")),
    ("uniaxial_fresnel", P2_UNIAXIAL),
    ("exit_splitting", include_str!("exit_splitting.rs")),
    ("scattering", include_str!("scattering.rs")),
    (
        "scattering/hg_phase",
        include_str!("scattering/hg_phase.rs"),
    ),
    ("surface", include_str!("surface.rs")),
    ("surface_tests", include_str!("surface/tests.rs")),
    ("nee/mod", include_str!("nee/mod.rs")),
    (
        "nee/balance_heuristic",
        include_str!("nee/balance_heuristic.rs"),
    ),
    ("nee/dist1d", include_str!("nee/dist1d.rs")),
    ("nee/dist2d_pdf", include_str!("nee/dist2d_pdf.rs")),
    ("nee/dist2d_sample", include_str!("nee/dist2d_sample.rs")),
    ("nee/ground", include_str!("nee/ground.rs")),
    ("nee/hg_scatter", include_str!("nee/hg_scatter.rs")),
    (
        "eigenmodes_biaxial/mod",
        include_str!("eigenmodes_biaxial/mod.rs"),
    ),
    (
        "eigenmodes_biaxial/assigned_mode_alpha",
        include_str!("eigenmodes_biaxial/assigned_mode_alpha.rs"),
    ),
    (
        "eigenmodes_biaxial/curves",
        include_str!("eigenmodes_biaxial/curves.rs"),
    ),
    (
        "eigenmodes_biaxial/eigen_polarization",
        include_str!("eigenmodes_biaxial/eigen_polarization.rs"),
    ),
    (
        "eigenmodes_biaxial/mode_poynting",
        include_str!("eigenmodes_biaxial/mode_poynting.rs"),
    ),
    // No fused site (the file only checks that a bank holds every required case).
    (
        "eigenmodes_biaxial/required_cases",
        include_str!("eigenmodes_biaxial/required_cases.rs"),
    ),
    (
        "eigenmodes_biaxial/resolve_entry_mode",
        include_str!("eigenmodes_biaxial/resolve_entry_mode.rs"),
    ),
    (
        "eigenmodes_biaxial/uniaxial_absorption",
        include_str!("eigenmodes_biaxial/uniaxial_absorption.rs"),
    ),
    (
        "eigenmodes_biaxial/wave_indices",
        include_str!("eigenmodes_biaxial/wave_indices.rs"),
    ),
];

/// The text of the function `name` in `source`: from its `fn` line to the next line that starts
/// with `}`.
fn fn_body<'a>(source: &'a str, name: &str) -> &'a str {
    let header = format!("fn {name}(");
    let start = source
        .find(&header)
        .unwrap_or_else(|| panic!("the source has no `{header}`"));
    let rest = &source[start..];
    let end = rest.find("\n}").map_or(rest.len(), |at| at + 2);
    &rest[..end]
}

/// The text of `source` before its first test module: the first `#[cfg(test)]` followed by a
/// `mod` item (or its `#[path]`). A test-only constant or function above it stays in the part.
fn production_part(source: &str) -> &str {
    source
        .match_indices("#[cfg(test)]")
        .find(|(at, attribute)| {
            let rest = source[at + attribute.len()..].trim_start();
            rest.starts_with("mod ") || rest.starts_with("#[path")
        })
        .map_or(source, |(at, _)| &source[..at])
}

/// The split stops at the test module, not at a test-only item above it.
#[test]
fn the_production_part_ends_at_the_test_module() {
    let source = "a\n#[cfg(test)]\nconst X: f32 = 1.0;\nb\n#[cfg(test)]\nmod tests;\nc\n";
    assert_eq!(
        production_part(source),
        "a\n#[cfg(test)]\nconst X: f32 = 1.0;\nb\n"
    );
    let pathed = "a\n#[cfg(test)]\n#[path = \"t.rs\"]\nmod t;\n";
    assert_eq!(production_part(pathed), "a\n");
    assert_eq!(production_part("a\n"), "a\n");
}

/// Every fused CPU statement that twins a shader statement is fused on both sides,
/// each inside its own function (and the TIR radicand's product is written as the CPU computes
/// it). Unfusing the CPU reference or the shader side alone fails here.
#[test]
fn the_fused_sites_of_the_transport_checks_match_their_wgsl_twins() {
    for twin in &TWINS {
        assert!(
            twin.cpu.contains(twin.cpu_needle),
            "{}: the CPU statement `{}` is gone",
            twin.name,
            twin.cpu_needle
        );
        assert!(
            fn_body(twin.cpu, twin.cpu_fn).contains(twin.cpu_needle),
            "{}: `{}` is not inside `{}`",
            twin.name,
            twin.cpu_needle,
            twin.cpu_fn
        );
        assert!(
            fn_body(twin.wgsl, twin.wgsl_fn).contains(twin.wgsl_needle),
            "{}: the WGSL twin `{}` is gone from `{}`",
            twin.name,
            twin.wgsl_needle,
            twin.wgsl_fn
        );
    }
    assert!(
        fn_body(PRELUDE_WGSL, "tir_phase_delta").contains("let a = n1k * n1k * sin_i;"),
        "TIR radicand: the WGSL product is not written as the CPU computes it"
    );
    let sample = "fn a() {\n x\n}\nfn b() {\n y\n}\n";
    assert!(fn_body(sample, "b").contains('y') && !fn_body(sample, "b").contains('x'));
}

/// The sites of the two tables are all of the folder's fused sites. For every file the
/// count of `mul_add(` in its production part equals the rows of the file, every module named
/// by a `mod.rs` of the folder is in [`FILES`], and every no-twin row names a reason.
#[test]
fn every_fused_site_of_the_transport_checks_is_listed() {
    for (key, source) in FILES {
        let counted = production_part(source).matches("mul_add(").count();
        let twins = TWINS.iter().filter(|t| t.file == key).count();
        let hosted: usize = HOST_INPUTS
            .iter()
            .filter(|row| row.file == key)
            .map(|row| row.sites)
            .sum();
        assert_eq!(
            counted,
            twins + hosted,
            "{key}: {counted} fused sites in the file, {twins} twin and {hosted} host-input rows"
        );
    }
    let known = |key: &str| FILES.iter().any(|(name, _)| *name == key);
    for row in &HOST_INPUTS {
        assert!(
            known(row.file),
            "{}: a row of a file not in FILES",
            row.file
        );
        assert!(
            !row.reason.trim().is_empty(),
            "{}: a row without a reason",
            row.file
        );
    }
    for twin in &TWINS {
        assert!(
            known(twin.file),
            "{}: a row of a file not in FILES",
            twin.name
        );
    }
    for (key, source) in FILES.iter().filter(|(key, _)| key.ends_with("mod")) {
        let dir = key.strip_suffix("mod").unwrap_or_default();
        for line in source.lines() {
            let line = line.trim();
            let Some(name) = line
                .strip_prefix("mod ")
                .or_else(|| line.strip_prefix("pub mod "))
                .and_then(|rest| rest.strip_suffix(';'))
            else {
                continue;
            };
            let named = format!("{dir}{name}");
            let in_files = known(&named) || known(&format!("{named}/mod"));
            assert!(
                in_files || name == "fma_twin_tests",
                "the module `{named}` is not in FILES: list its fused sites"
            );
        }
    }
}
