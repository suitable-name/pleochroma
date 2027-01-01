//! `gpu_golden_capture compare`: the checks of the two `meta.json` files, the comparison and its
//! report.
//!
//! [`run_compare`] writes to the writers it is given and returns the exit status, so the tests
//! read the report the command prints. Every report counts the listed, compared, missing and
//! failed scenes.

use std::{
    io::{self, Write},
    path::Path,
};

use pleochroma::renderer::golden_capture::compare_dirs::{self, CompareDirsError, MissingScene};

use crate::{
    compare::{ComparisonResult, Verdict, format_comparison_table},
    meta::{self, CaptureMeta, Waivers},
};

#[cfg(test)]
mod tests;

/// The exit status of a comparison in which every scene is EXACT or TOL.
const PASSED: u8 = 0;
/// The exit status of a FAIL or REVIEW result, a missing scene or a buffer that does not read.
const FAILED: u8 = 1;
/// The exit status of two captures that are not comparable.
const REFUSED: u8 = 2;

/// Reads both captures' `meta.json` and refuses a mismatch `waivers` do not accept (a missing
/// `meta.json` and different scenes are never accepted). Returns both captures' metadata, or the
/// exit status of the refusal.
fn check_meta(
    path_a: &Path,
    path_b: &Path,
    waivers: Waivers,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> io::Result<Result<(CaptureMeta, CaptureMeta), u8>> {
    let (dir_a, dir_b) = if path_a.is_dir() && path_b.is_dir() {
        (path_a, path_b)
    } else {
        // Two bare .f32 files: look next to them.
        let (Some(a), Some(b)) = (path_a.parent(), path_b.parent()) else {
            writeln!(
                err,
                "gpu_golden_capture: cannot find the directories of the two files"
            )?;
            return Ok(Err(REFUSED));
        };
        (a, b)
    };
    let (a, b) = match (meta::read_meta(dir_a), meta::read_meta(dir_b)) {
        (Ok(a), Ok(b)) => (a, b),
        (a, b) => {
            for message in [a.err(), b.err()].into_iter().flatten() {
                writeln!(err, "gpu_golden_capture: {message}")?;
            }
            writeln!(err, "  Refusing to compare without both meta.json files.")?;
            return Ok(Err(REFUSED));
        }
    };
    writeln!(
        out,
        "a: pipeline={} shader hash={} adapter={} driver={} build={}\nb: pipeline={} shader hash={} adapter={} driver={} build={}",
        a.pipeline,
        a.shader_hash,
        a.adapter,
        a.driver,
        a.build_id,
        b.pipeline,
        b.shader_hash,
        b.adapter,
        b.driver,
        b.build_id
    )?;
    let problems = meta::mismatches(&a, &b);
    if problems.is_empty() {
        return Ok(Ok((a, b)));
    }
    writeln!(
        err,
        "\n!!! gpu_golden_capture: THE TWO CAPTURES ARE NOT COMPARABLE !!!"
    )?;
    let mut refused = false;
    for p in &problems {
        let waived = p.waived_by(waivers);
        refused |= !waived;
        writeln!(
            err,
            "  - {}{}",
            p.text,
            if waived {
                "\n    (accepted by a flag)"
            } else {
                ""
            }
        )?;
    }
    if refused {
        writeln!(
            err,
            "  Refusing to compare. --allow-shader-change accepts a shader hash difference, \
             --allow-adapter-mismatch an adapter or driver difference; different scenes are never accepted."
        )?;
        writeln!(
            out,
            "gpu_golden_capture: {} scenes listed, 0 compared (the captures are not comparable)",
            a.scenes.len()
        )?;
        return Ok(Err(REFUSED));
    }
    writeln!(err)?;
    Ok(Ok((a, b)))
}

/// Compares two bare `.f32` files as one scene: each is looked up in the `meta.json` beside it
/// and read with that scene's own size and sample count; a file no manifest lists, two
/// files of different scenes or a buffer of another length is an error.
pub fn compare_files(
    (path_a, meta_a): (&Path, &CaptureMeta),
    (path_b, meta_b): (&Path, &CaptureMeta),
) -> Result<Vec<ComparisonResult>, CompareDirsError> {
    compare_dirs::compare_listed_files((path_a, meta_a), (path_b, meta_b))
        .map(|result| vec![result])
}

/// Prints the table, every verdict beyond a clean pass, the missing files and the totals.
/// Returns the exit status: 1 for a FAIL, a REVIEW awaiting a decision or a missing scene.
fn report(
    results: &[ComparisonResult],
    missing: &[MissingScene],
    listed: usize,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> io::Result<u8> {
    write!(out, "{}", format_comparison_table(results))?;

    let mut review = 0usize;
    let mut failed = 0usize;
    for r in results.iter().filter(|r| !r.verdict.is_pass()) {
        match r.verdict {
            // Filtered out above.
            Verdict::Exact | Verdict::Tol => {}
            Verdict::Review => {
                review += 1;
                writeln!(
                    out,
                    "REVIEW: {} had {} pixels with |z| > 3.0, cluster sizes: {:?}, mean z (X, Y, Z) = {:.3?}",
                    r.scene_name, r.stat_over_3_sigma, r.stat_cluster_sizes, r.stat_mean_z
                )?;
            }
            Verdict::Fail => {
                failed += 1;
                writeln!(
                    out,
                    "FAIL: {} had {} differing pixels (max abs: {:e}, max rel: {:e}), {} pixels with |z| > 3.0, clusters: {:?}, mean z (X, Y, Z) = {:.3?}",
                    r.scene_name,
                    r.differing_pixels,
                    r.max_abs_diff,
                    r.max_rel_diff,
                    r.stat_over_3_sigma,
                    r.stat_cluster_sizes,
                    r.stat_mean_z
                )?;
            }
        }
    }
    for scene in missing {
        for (capture, path) in &scene.files {
            writeln!(
                err,
                "gpu_golden_capture: scene {}: missing file in {}: {}",
                scene.scene,
                capture.label(),
                path.display()
            )?;
        }
    }

    writeln!(
        out,
        "\ngpu_golden_capture: {listed} scenes listed, {} compared, {} missing, {failed} failed, {review} to review",
        results.len(),
        missing.len()
    )?;
    if failed > 0 || !missing.is_empty() {
        writeln!(err, "gpu_golden_capture: comparison FAILED.")?;
        return Ok(FAILED);
    }
    if review > 0 {
        writeln!(
            out,
            "gpu_golden_capture: REVIEW results require human/owner review per §7.2."
        )?;
        return Ok(FAILED);
    }
    writeln!(
        out,
        "gpu_golden_capture: {} of {listed} scenes compared, all PASSED (EXACT or TOL).",
        results.len()
    )?;
    Ok(PASSED)
}

/// Compares two capture directories, or two `.f32` files of captures, and writes the report.
/// Returns the exit status.
///
/// # Errors
///
/// The failure of a write to `out` or `err`.
pub fn run_compare(
    path_a: &Path,
    path_b: &Path,
    waivers: Waivers,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> io::Result<u8> {
    let (meta, meta_b) = match check_meta(path_a, path_b, waivers, out, err)? {
        Ok(metas) => metas,
        Err(code) => return Ok(code),
    };

    let compared = if path_a.is_file() && path_b.is_file() {
        compare_files((path_a, &meta), (path_b, &meta_b)).map(|results| (results, Vec::new(), 1))
    } else if path_a.is_dir() && path_b.is_dir() {
        compare_dirs::compare_directories(path_a, path_b, &meta)
            .map(|done| (done.results, done.missing, done.listed))
    } else {
        writeln!(
            err,
            "gpu_golden_capture: arguments must be either two directories or two .f32 files"
        )?;
        return Ok(FAILED);
    };
    match compared {
        Ok((results, missing, listed)) => report(&results, &missing, listed, out, err),
        Err(error) => {
            writeln!(err, "gpu_golden_capture: {error}")?;
            Ok(FAILED)
        }
    }
}
