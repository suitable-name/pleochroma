//! Corpus checks over `PLEOCHROMA_FORMAT_CORPUS_DIR/gcs` (`#[ignore]`d without it).

use super::tier_mismatch;
use crate::gcs::{
    GcsDesign, gcs_to_asc_schedule, parse_gcs, parse_gcs_bytes, side_rule_index_angle,
    to_gcs_string,
};

/// Every `.gcs` file in `PLEOCHROMA_FORMAT_CORPUS_DIR/gcs`, sorted by name.
fn corpus_gcs_files() -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let dir = std::path::PathBuf::from(
        std::env::var_os("PLEOCHROMA_FORMAT_CORPUS_DIR")
            .expect("set PLEOCHROMA_FORMAT_CORPUS_DIR to the fmt_probe directory"),
    )
    .join("gcs");
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .expect("corpus directory")
        .map(|entry| entry.expect("directory entry").path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("gcs")))
        .collect();
    files.sort();
    files
        .into_iter()
        .map(|p| {
            let bytes = std::fs::read(&p).expect("read .gcs");
            (p, bytes)
        })
        .collect()
}

#[test]
#[ignore = "reads the .gcs corpus from PLEOCHROMA_FORMAT_CORPUS_DIR"]
fn corpus_all_gcs_files_parse() {
    let files = corpus_gcs_files();
    let (mut parsed, mut side_rule_ok, mut non_flat, mut failures) = (0, 0, 0, Vec::new());
    for (path, bytes) in &files {
        match parse_gcs_bytes(bytes) {
            Ok(design) => {
                parsed += 1;
                if !design.warnings.is_empty() {
                    failures.push(format!(
                        "{}: warnings {:?}",
                        path.display(),
                        design.warnings
                    ));
                }
                for facet in design.tiers.iter().flat_map(|t| &t.facets) {
                    if let Some(ia) = side_rule_index_angle(facet.normal) {
                        non_flat += 1;
                        let diff = (ia - facet.index_angle_deg).rem_euclid(360.0);
                        side_rule_ok += usize::from(diff.min(360.0 - diff) < 1e-6);
                    }
                }
            }
            Err(e) => failures.push(format!("{}: {e}", path.display())),
        }
    }
    println!(
        "gcs corpus: {parsed}/{} parsed; side rule holds on {side_rule_ok}/{non_flat} non-flat facets",
        files.len()
    );
    assert!(failures.is_empty(), "{failures:#?}");
    assert_eq!(side_rule_ok, non_flat);
    assert_ne!(files.len(), 0);
}

/// The largest distance of a stored vertex from its facet plane (`|n·v - depth|`).
fn own_vertex_residual(design: &GcsDesign) -> f64 {
    design
        .tiers
        .iter()
        .flat_map(|t| t.facets.iter().map(move |f| (t.depth, f)))
        .flat_map(|(depth, f)| {
            f.vertices.iter().map(move |v| {
                let n = f.normal;
                (n[2].mul_add(v.z, n[0].mul_add(v.x, n[1] * v.y)) - depth).abs()
            })
        })
        .fold(0.0, f64::max)
}

#[test]
#[ignore = "reads the .gcs corpus from PLEOCHROMA_FORMAT_CORPUS_DIR"]
fn corpus_gcs_writer_round_trip() {
    let files = corpus_gcs_files();
    let (mut passed, mut exact, mut worst, mut failures) = (0, 0, 0.0_f64, Vec::new());
    for (path, bytes) in &files {
        let design = parse_gcs_bytes(bytes).expect("corpus file parses");
        let reparsed = to_gcs_string(&gcs_to_asc_schedule(&design))
            .map_err(|e| e.to_string())
            .and_then(|text| parse_gcs(&text).map_err(|e| e.to_string()));
        match reparsed {
            Ok(again) => {
                // A file's depths cannot come back closer than its own vertices sit
                // to its planes: GCS normalised it by those vertices.
                let residual = own_vertex_residual(&design);
                let (mismatch, depth) = tier_mismatch(&design, &again, residual.max(1e-6));
                worst = worst.max(depth);
                exact += usize::from(depth <= 1e-6);
                match mismatch {
                    None => passed += 1,
                    Some(m) => failures.push(format!("{}: {m} (depth {depth:e})", path.display())),
                }
            }
            Err(e) => failures.push(format!("{}: {e}", path.display())),
        }
    }
    println!(
        "gcs writer round trip: {passed}/{} files equal (angle, index set, name to 1e-6; depth \
         to max(1e-6, the file's own vertex-to-plane residual)); {exact} with every depth \
         within 1e-6; worst depth difference {worst:e}",
        files.len()
    );
    assert!(failures.is_empty(), "{failures:#?}");
}
