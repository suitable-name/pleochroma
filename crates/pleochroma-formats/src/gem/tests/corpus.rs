//! The `#[ignore]` corpus checks that read `PLEOCHROMA_FORMAT_CORPUS_DIR`.

use super::{gem_to_asc_schedule, parse_gem};

/// The corpus directory from `PLEOCHROMA_FORMAT_CORPUS_DIR`.
fn corpus_dir() -> std::path::PathBuf {
    std::env::var_os("PLEOCHROMA_FORMAT_CORPUS_DIR")
        .expect("set PLEOCHROMA_FORMAT_CORPUS_DIR to the fmt_probe directory")
        .into()
}

/// Every file in `dir` with extension `ext`, sorted by name.
fn corpus_files(dir: &std::path::Path, ext: &str) -> Vec<std::path::PathBuf> {
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .expect("corpus directory")
        .map(|entry| entry.expect("directory entry").path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)))
        .collect();
    files.sort();
    files
}

#[test]
#[ignore = "reads the .gem corpus from PLEOCHROMA_FORMAT_CORPUS_DIR"]
fn corpus_all_gem_files_parse() {
    let files = corpus_files(&corpus_dir().join("gem"), "gem");
    let (mut parsed, mut scaled, mut preforms, mut failures) = (0, 0, 0, Vec::new());
    for path in &files {
        match parse_gem(&std::fs::read(path).expect("read .gem")) {
            Ok(design) => {
                parsed += 1;
                scaled += usize::from((design.vertex_scale - 1.0).abs() > 1e-6);
                preforms += usize::from(design.preform.is_some());
            }
            Err(e) => failures.push(format!("{}: {e}", path.display())),
        }
    }
    println!(
        "gem corpus: {parsed}/{} parsed, {scaled} with vertex_scale != 1, {preforms} with a preform",
        files.len()
    );
    assert!(failures.is_empty(), "{failures:#?}");
    assert_ne!(files.len(), 0);
}

/// Compares a `.gem` against its exact `.asc` export tier by tier.
fn assert_matches_asc(gem_id: u32, asc_id: u32) {
    let dir = corpus_dir();
    let gem_bytes = std::fs::read(dir.join(format!("gem/{gem_id}.gem"))).expect("read .gem");
    let asc_bytes = std::fs::read(dir.join(format!("asc/{asc_id}.asc"))).expect("read .asc");
    let from_gem = gem_to_asc_schedule(&parse_gem(&gem_bytes).expect("parse .gem"));
    let asc = crate::asc::parse_asc_bytes(&asc_bytes).expect("parse .asc");
    assert_eq!(from_gem.gear_teeth, asc.gear_teeth, "{gem_id}: gear");
    assert_eq!(
        from_gem.tiers.len(),
        asc.tiers.len(),
        "{gem_id}: tier count"
    );
    let teeth = f64::from(asc.gear_teeth_abs());
    let norm = |i: f64| {
        let r = i.rem_euclid(teeth);
        if r < 1e-9 { teeth } else { r }
    };
    for (k, (g, a)) in from_gem.tiers.iter().zip(&asc.tiers).enumerate() {
        assert!(
            (g.angle_deg - a.angle_deg).abs() < 1e-6,
            "{gem_id} tier {k}: angle"
        );
        assert_eq!(
            g.angle_deg.is_sign_negative(),
            a.angle_deg.is_sign_negative(),
            "{gem_id} tier {k}: side"
        );
        assert!(
            (g.mast - a.mast.abs()).abs() < 1e-6,
            "{gem_id} tier {k}: mast"
        );
        let mut gem_indices: Vec<f64> = g.indices.iter().map(|&i| norm(i)).collect();
        let mut asc_indices: Vec<f64> = a.indices.iter().map(|&i| norm(i)).collect();
        gem_indices.sort_by(f64::total_cmp);
        asc_indices.sort_by(f64::total_cmp);
        assert_eq!(
            gem_indices.len(),
            asc_indices.len(),
            "{gem_id} tier {k}: index count"
        );
        for (x, y) in gem_indices.iter().zip(&asc_indices) {
            assert!(
                (x - y).abs() < 1e-6,
                "{gem_id} tier {k}: indices {gem_indices:?} vs {asc_indices:?}"
            );
        }
    }
    println!(
        "gem {gem_id} vs asc {asc_id}: {} tiers match",
        asc.tiers.len()
    );
}

#[test]
#[ignore = "reads the .gem/.asc corpus from PLEOCHROMA_FORMAT_CORPUS_DIR"]
fn corpus_gem_matches_exact_asc_exports() {
    assert_matches_asc(6095, 994);
    assert_matches_asc(6367, 2488);
    assert_matches_asc(6508, 158);
}
