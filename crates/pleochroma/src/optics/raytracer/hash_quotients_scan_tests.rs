//! Source scan: no Rust source turns a hash into a draw by its own quotient.

use std::path::Path;

/// The divisions that turn a `u32` hash into a unit draw, with the spaces removed.
const QUOTIENTS: [&str; 4] = [
    "/4_294_967_295.0",
    "/4294967295.0",
    "/u32::MAXasf32",
    "/(u32::MAXasf32)",
];

/// The two files whose `u32::MAX` quotient maps an LCG state, not a hash, to `[-1, 1)` after
/// `mul_add`. Neither is a draw of the renderer. Every entry must still match a line, so a
/// removed site cannot stay listed.
const LCG_STATE_SITES: &[(&str, &str)] = &[
    ("src/simd/slab.rs", "a 64-bit LCG state, not a hash draw"),
    (
        "src/optics/raytracer/uniaxial_fresnel/tests.rs",
        "a 64-bit LCG state, not a hash draw",
    ),
];

/// The body of `unit_from_u32`, the one quotient of the Rust sources.
const HELPER_BODY: &str = "below_one((hasf32)/4_294_967_295.0)";

fn collect(dir: &Path, files: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let path = entry.expect("directory entry").path();
        if path.is_dir() {
            collect(&path, files);
        } else if path.extension().is_some_and(|e| e == "rs") {
            files.push(path);
        }
    }
}

/// Whether the (space-free) line divides by the maximum `u32`, outside a string literal: a match
/// after an odd number of quotes lies inside one.
fn holds_quotient(compact: &str) -> bool {
    QUOTIENTS.iter().any(|pattern| {
        compact
            .match_indices(pattern)
            .any(|(at, _)| compact[..at].matches('"').count() % 2 == 0)
    })
}

/// The string-literal rule: a quotient inside a literal is text, one after a closed literal is
/// code.
#[test]
fn a_quotient_inside_a_string_literal_is_not_a_division() {
    let (spelled, bare) = (QUOTIENTS[0], QUOTIENTS[1]);
    assert!(!holds_quotient(&format!(
        "constX:&str=\"f((h){spelled})\";"
    )));
    assert!(!holds_quotient(&format!("letp=\"{bare}\";")));
    assert!(holds_quotient(&format!("letx=f(\"a\"){bare};")));
    assert!(holds_quotient(&format!("letx=(hasf32){spelled};")));
}

/// Every draw goes through `unit_from_u32`; the clamp of the largest hashes is
/// in the helper only. The quotient stays out of tests too, where a copy once ended at exactly
/// `1.0` for the largest hash.
#[test]
fn no_rust_source_divides_a_hash_by_u32_max_outside_the_helper() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for sub in ["src", "tests", "examples", "benches"] {
        collect(&root.join(sub), &mut files);
    }
    files.push(root.join("README.md"));
    assert!(files.len() > 200, "the scan visited only {}", files.len());

    let mut listed_matched = vec![false; LCG_STATE_SITES.len()];
    let mut hits = Vec::new();
    for path in &files {
        let text = std::fs::read_to_string(path).expect("source file");
        let name = path
            .strip_prefix(root)
            .expect("inside the crate")
            .to_string_lossy()
            .replace('\\', "/");
        for (i, line) in text.lines().enumerate() {
            let compact: String = line.chars().filter(|c| !c.is_whitespace()).collect();
            if compact.starts_with("//") || !holds_quotient(&compact) {
                continue;
            }
            if name.ends_with("optics/raytracer/sampling.rs") && compact.contains(HELPER_BODY) {
                continue;
            }
            if let Some(slot) = LCG_STATE_SITES
                .iter()
                .position(|(suffix, _)| name == *suffix)
            {
                listed_matched[slot] = true;
            } else {
                hits.push(format!("{name}:{}: {}", i + 1, line.trim()));
            }
        }
    }
    assert!(
        hits.is_empty(),
        "bare hash quotients left:\n{}",
        hits.join("\n")
    );
    for (matched, (suffix, reason)) in listed_matched.iter().zip(LCG_STATE_SITES) {
        assert!(
            *matched,
            "{suffix} ({reason}) no longer holds a quotient: delist it"
        );
    }
}
