//! What the comments of the transport check and of the CPU benchmark say about the uniaxial
//! boundary solvers: the render path solves 2x2, the 4x4 elimination is a test reference.

use super::perf_pins::code;

const BANK: &str = include_str!("../gpu/transport_check/uniaxial_fresnel.rs");
const ENTRY: &str = include_str!("../../optics/raytracer/uniaxial_fresnel/entry.rs");
const INTERNAL: &str = include_str!("../../optics/raytracer/uniaxial_fresnel/internal.rs");
const REFERENCE: &str = include_str!("../../optics/raytracer/uniaxial_fresnel/reference.rs");

/// The text of the CPU benchmark, read at run time: a literal include would make the benchmark
/// an input of the source hash.
fn bench_text() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("benches/tracer_cpu.rs");
    std::fs::read_to_string(path).expect("benches/tracer_cpu.rs")
}

/// The words that name the 4x4 implementation. "Four equations" and "a 4x4 system" are the
/// physics and name no code.
const IMPLEMENTATION: [&str; 4] = ["solve4", "4x4 solve", "4x4 solver", "4x4 elimination"];

/// The comment blocks of `source`: each run of `//` lines, split at empty comment lines, with
/// its words joined by single spaces.
fn paragraphs(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut words: Vec<&str> = Vec::new();
    for line in source.lines().chain([""]) {
        let comment = line.trim_start().strip_prefix("//");
        let text = comment.map(|text| text.trim_start_matches(['/', '!']).trim());
        match text {
            Some(text) if !text.is_empty() => words.extend(text.split_whitespace()),
            _ => {
                if !words.is_empty() {
                    out.push(words.join(" "));
                    words.clear();
                }
            }
        }
    }
    out
}

/// The clauses that name the 4x4 implementation without calling it a reference or a test, or
/// that put it on the render path.
fn stale_claims(source: &str) -> Vec<String> {
    let mut claims = Vec::new();
    for paragraph in paragraphs(source) {
        for clause in paragraph.split(". ").flat_map(|part| part.split("; ")) {
            let lower = clause.to_lowercase();
            if !IMPLEMENTATION.iter().any(|name| lower.contains(name)) {
                continue;
            }
            let denied = ["never", " not "].iter().any(|word| lower.contains(word));
            let on_path = ["render", "production", "every bounce", "per bounce"]
                .iter()
                .any(|word| lower.contains(word));
            let scoped = lower.contains("reference") || lower.contains("test");
            if !denied && (on_path || !scoped) {
                claims.push(clause.to_owned());
            }
        }
    }
    claims
}

/// The paragraph of `source` that holds `marker`.
fn paragraph_with(source: &str, marker: &str) -> String {
    let found: Vec<String> = paragraphs(source)
        .into_iter()
        .filter(|paragraph| paragraph.contains(marker))
        .collect();
    assert_eq!(found.len(), 1, "one paragraph holds `{marker}`: {found:?}");
    found.concat()
}

/// Fails when a comment of the bank or the benchmark puts the 4x4
/// solve on the render path, or the described roles stop matching the code.
#[test]
fn the_solver_comments_keep_the_reference_solve_off_the_render_path() {
    assert!(code(ENTRY).contains("solve2_two_rhs("));
    assert!(code(INTERNAL).contains("solve2("));
    assert!(!code(ENTRY).contains("solve4") && !code(INTERNAL).contains("solve4"));
    assert!(code(REFERENCE).contains("solve4("));

    let bank = paragraph_with(BANK, "Both functions solve");
    assert!(bank.contains("solve a 2x2 system (`solve2`)"), "{bank}");
    assert!(
        bank.contains("(`solve4`) is the test-only reference"),
        "{bank}"
    );
    let benchmark = bench_text();
    let bench = paragraph_with(&benchmark, "so `solve2`");
    assert!(bench.contains("2x2 complex solve"), "{bench}");

    for (name, source) in [("the bank", BANK), ("the benchmark", benchmark.as_str())] {
        assert_eq!(stale_claims(source), [] as [String; 0], "{name}");
    }
}

/// Fails when a stale claim in any one paragraph goes unnoticed because
/// another paragraph is right, or when reference and mathematical mentions are refused.
#[test]
fn a_stale_claim_in_any_one_paragraph_is_reported() {
    let benchmark = bench_text();
    for stale in [
        "`solve4` is the render solver",
        "Every internal bounce runs the 4x4 solve",
        "The production path uses the reference `solve4`",
        "The boundary solve is `solve4`",
    ] {
        for (source, marker) in [
            (BANK, "Both functions solve"),
            (BANK, "The cases mirror the sweeps"),
            (benchmark.as_str(), "Studio rig, uniaxial ruby"),
            (benchmark.as_str(), "The built-in `\"Zircon\"`"),
        ] {
            let at = source.find(marker).expect("the marker is in the source");
            // The marker opens its paragraph: the claim becomes that paragraph's first
            // sentence.
            let line = source[..at].rfind('\n').map_or(0, |n| n + 1);
            let mut changed = source.to_owned();
            changed.insert_str(line, &format!("/// {stale}.\n"));
            assert_eq!(stale_claims(&changed).len(), 1, "{marker}: {stale}");
        }
    }
    let fair = "//! `solve4` is the test-only reference. The four boundary conditions are a 4x4\n\
                //! system. The render path never calls `solve4`.\n";
    assert_eq!(stale_claims(fair), [] as [String; 0]);
}
