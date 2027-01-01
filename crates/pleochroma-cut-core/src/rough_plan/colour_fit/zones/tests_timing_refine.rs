//! Timing tools of the zone refinement.
//!
//! Nothing here asserts a time. Run with
//! `cargo test --release -p pleochroma-cut-core timing_zone_refine -- --ignored --nocapture` and
//! read the lines that start with `MEASURE`.

use std::{sync::atomic::AtomicBool, time::Instant};

use pleochroma::{cast::f64_to_f32, optics::zoning::ZonedAbsorption};

use super::{
    RefineOptions, ZoneLocks, ZoneParameter,
    edit::set_parameter_value,
    geometry::solve_linear,
    parameter_value,
    refine::{Evaluation, free_parameters},
    refine_zone_geometry,
};
use crate::rough_plan::colour_fit::{
    forward::SurfaceMap,
    solve::{FitConfig, FitInputs, fit_records_without_spread},
    test_timing::{
        Measure, RigScene, SAMPLES, banded, bicolour, ms, smooth_truth, synthetic_photos, time_mean,
    },
};

/// Working pixels across each view of the refinement runs.
const REFINE_PX: usize = 32;

/// The fit settings of one evaluation of the refinement (what `refine_zone_geometry` derives
/// from the wizard's settings).
fn evaluation_config() -> FitConfig {
    FitConfig {
        lovo: false,
        roughness: None,
        alignment: None,
        ..FitConfig::default()
    }
}

// ---------------------------------------------------------------------------------------------
// One evaluation, and a whole refinement
// ---------------------------------------------------------------------------------------------

/// One evaluation of the bicolor geometry at `px` pixels, split into the trace and the fit.
fn measure_evaluation(px: usize) {
    let cancel = AtomicBool::new(false);
    let scene = RigScene::new(px, SAMPLES, 0);
    let surfaces = SurfaceMap::polished();
    let truth_zoned = bicolour(0.3);
    let truth_records = scene.trace(&surfaces, Some(&truth_zoned));
    let photos = synthetic_photos(&truth_records, &*smooth_truth(2));
    let zoned = bicolour(0.0);
    let config = evaluation_config();
    let trace = time_mean(|| scene.trace(&surfaces, Some(&zoned)));
    let fit = time_mean(|| {
        fit_records_without_spread(&trace.last, &photos, &config, &cancel, &mut |_| {})
            .expect("the fit runs")
    });
    Measure::new("zone_refine")
        .with("case", format!("evaluation_{px}"))
        .with("px", px)
        .with("views", trace.last.views.len())
        .with("pixels", trace.last.valid_pixels())
        .with("free_params", 1)
        .ms("trace_ms", trace.mean_ms)
        .ms("fit_ms", fit.mean_ms)
        .ms("evaluation_ms", trace.mean_ms + fit.mean_ms)
        .num(
            "trace_share",
            trace.mean_ms / (trace.mean_ms + fit.mean_ms),
            3,
        )
        .num(
            "records_mb",
            trace.last.memory_bytes() as f64 / 1_048_576.0,
            3,
        )
        .with("reps", format!("{}/{}", trace.reps, fit.reps))
        .print();
}

/// One refinement from `start` towards the photos of `truth` (made with `zones` smooth zones).
fn measure_refinement(label: &str, truth: &ZonedAbsorption, start: &ZonedAbsorption, zones: usize) {
    let cancel = AtomicBool::new(false);
    let scene = RigScene::new(REFINE_PX, SAMPLES, 0);
    let surfaces = SurfaceMap::polished();
    let truth_records = scene.trace(&surfaces, Some(truth));
    let photos = synthetic_photos(&truth_records, &*smooth_truth(zones));
    let config = FitConfig::default();
    let inputs = FitInputs {
        forward: scene.input(&surfaces, None),
        observed: &photos,
        config: &config,
        surfaces_for_roughness: None,
    };
    let options = RefineOptions::default();
    let free = free_parameters(start, &ZoneLocks::new()).len();
    let mut reports = 0_usize;
    let started = Instant::now();
    let result = refine_zone_geometry(
        &inputs,
        start,
        &ZoneLocks::new(),
        &options,
        &cancel,
        &mut |_| {
            reports += 1;
        },
    )
    .expect("the refinement runs");
    let total_ms = ms(started.elapsed());
    let moved = result
        .moves
        .iter()
        .map(|m| (m.after - m.before).abs())
        .fold(0.0, f64::max);
    Measure::new("zone_refine")
        .with("case", label)
        .with("px", scene.working_px)
        .with("free_params", free)
        .with("evaluations", result.evaluations)
        .with("warm_fits", result.warm_fits)
        .with("progress_reports", reports)
        .with("most_evaluations", 1 + options.max_iterations * (free + 3))
        .with("accepted_steps", result.iterations)
        .ms("refinement_ms", total_ms)
        .ms(
            "ms_per_evaluation",
            total_ms / result.evaluations.max(1) as f64,
        )
        .num("largest_move_mm", moved, 3)
        .sci("chi2_before", result.chi2_before)
        .sci("chi2_after", result.chi2_after)
        .print();
}

/// What one evaluation of `refine_zone_geometry` costs (trace and fit apart), and how many
/// evaluations a refinement makes.
///
/// Fixture: a 10 mm cube, four orthographic cameras, 128 rays per pixel, the bicolor (two zones,
/// one free boundary parameter) and the banded stone (three zones, three free parameters), photos
/// made at a boundary 0.3 mm from the start. The evaluation is split at 32 and 64 pixels across
/// each view (the wizard works at up to 384; the fit grows with the pixel count). The
/// refinements run the default options (3 iterations) at 32 pixels. Estimated run time in a
/// release build: 2 to 4 minutes.
#[test]
#[ignore = "timing tool: measures one refinement evaluation split into trace and fit, and the evaluations of a refinement; run with --release -- --ignored --nocapture"]
fn timing_zone_refine_evaluation() {
    println!(
        "# zone_refine: trace_ms = trace_rig of one candidate geometry (no disk cache), fit_ms = \
         fit_records_without_spread on its records, trace_share = trace_ms / evaluation_ms; \
         refinement rows: evaluations = geometries evaluated by refine_zone_geometry, \
         warm_fits = evaluations fitted from the solution of their base, \
         most_evaluations = 1 + iterations * (free_params + 3), ms_per_evaluation = \
         refinement_ms / evaluations"
    );
    for px in [REFINE_PX, 2 * REFINE_PX] {
        measure_evaluation(px);
    }
    measure_refinement("bicolor_refinement", &bicolour(0.3), &bicolour(0.0), 2);
    measure_refinement(
        "banded_refinement",
        &banded(0.3, -1.5, 1.5),
        &banded(0.0, -2.0, 2.0),
        3,
    );
}

// ---------------------------------------------------------------------------------------------
// The Jacobian columns in f32
// ---------------------------------------------------------------------------------------------

/// The step of the finite differences, mm (`RefineOptions::default().step_mm`).
const STEP_MM: f64 = 0.15;
/// The pixels across each view the sizes of the Jacobian are stated for.
const JACOBIAN_SIZES: [usize; 2] = [64, 256];
/// The views of the rig.
const VIEWS: usize = 4;

/// `J^T J` (`p x p`, row-major) and `J^T r`.
struct Equations {
    jtj: Vec<f64>,
    jtr: Vec<f64>,
}

/// The normal equations as `refine` builds them: `f64` columns, `f64` sums.
fn normal_f64(jac: &[f64], r: &[f64], p: usize) -> Equations {
    let mut jtj = vec![0.0; p * p];
    let mut jtr = vec![0.0; p];
    for (row, &residual) in jac.chunks_exact(p).zip(r) {
        for a in 0..p {
            // Plain rounding: the reference mirrors the unfused sums of `refine`.
            let gradient_term = row[a] * residual;
            jtr[a] += gradient_term;
            for b in 0..p {
                let product = row[a] * row[b];
                jtj[a * p + b] += product;
            }
        }
    }
    Equations { jtj, jtr }
}

/// The columns stored as `f32`, widened for the sums.
fn normal_f32_columns(jac: &[f32], r: &[f64], p: usize) -> Equations {
    let mut jtj = vec![0.0; p * p];
    let mut jtr = vec![0.0; p];
    for (row, &residual) in jac.chunks_exact(p).zip(r) {
        for a in 0..p {
            // Plain rounding: the sums stay unfused like those of `refine`.
            let ra = f64::from(row[a]);
            let gradient_term = ra * residual;
            jtr[a] += gradient_term;
            for b in 0..p {
                let product = ra * f64::from(row[b]);
                jtj[a * p + b] += product;
            }
        }
    }
    Equations { jtj, jtr }
}

/// The columns and the residuals in `f32`, summed in `f32`.
fn normal_f32_all(jac: &[f32], r: &[f32], p: usize) -> Equations {
    let mut jtj = vec![0.0_f32; p * p];
    let mut jtr = vec![0.0_f32; p];
    for (row, &residual) in jac.chunks_exact(p).zip(r) {
        for a in 0..p {
            // Plain rounding: the sums stay unfused like those of `refine`.
            let gradient_term = row[a] * residual;
            jtr[a] += gradient_term;
            for b in 0..p {
                let product = row[a] * row[b];
                jtj[a * p + b] += product;
            }
        }
    }
    Equations {
        jtj: jtj.into_iter().map(f64::from).collect(),
        jtr: jtr.into_iter().map(f64::from).collect(),
    }
}

/// The damped Gauss-Newton step of `refine` (damping relative to the diagonal).
fn damped_step(eq: &Equations, p: usize, damping: f64) -> Vec<f64> {
    let mut m = eq.jtj.clone();
    for a in 0..p {
        // Plain rounding: `refine` adds the unfused damping term.
        let term = damping * eq.jtj[a * p + a].max(1e-12);
        m[a * p + a] += term;
    }
    let mut delta: Vec<f64> = eq.jtr.iter().map(|v| -v).collect();
    assert!(solve_linear(p, &mut m, &mut delta), "the system is regular");
    delta
}

/// The largest per-entry relative difference (entries below 1e-9 of the largest are skipped) and
/// the relative difference in the Euclidean norm.
fn relative(reference: &[f64], other: &[f64]) -> (f64, f64) {
    let scale = reference.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
    let per_entry = reference
        .iter()
        .zip(other)
        .filter(|(a, _)| a.abs() > 1e-9 * scale)
        .map(|(a, b)| ((a - b) / a).abs())
        .fold(0.0, f64::max);
    let difference = euclidean(reference.iter().zip(other).map(|(a, b)| a - b));
    let size = euclidean(reference.iter().copied());
    (per_entry, difference / size.max(1e-300))
}

/// The Euclidean norm of the values.
fn euclidean(values: impl Iterator<Item = f64>) -> f64 {
    values.map(|x| x * x).sum::<f64>().sqrt()
}

/// `rows` rows made of the rows of `jac` and `r` in turn.
fn tiled(jac: &[f64], r: &[f64], p: usize, rows: usize) -> (Vec<f64>, Vec<f64>) {
    let mut j = Vec::with_capacity(rows * p);
    let mut residuals = Vec::with_capacity(rows);
    for k in 0..rows {
        let source = k % r.len();
        j.extend_from_slice(&jac[source * p..(source + 1) * p]);
        residuals.push(r[source]);
    }
    (j, residuals)
}

/// The zoning with free parameter `j` moved by `step`.
fn shifted(
    start: &ZonedAbsorption,
    free: &[(usize, ZoneParameter)],
    j: usize,
    step: f64,
) -> ZonedAbsorption {
    let mut out = start.clone();
    let (zone, parameter) = free[j];
    let shape = &mut out.zones[zone - 1].shape;
    let value = parameter_value(shape, parameter).expect("a free parameter has a value") + step;
    assert!(
        set_parameter_value(shape, parameter, value),
        "the shifted zoning is valid"
    );
    out
}

/// The Jacobian the refinement would build at `start` (forward differences, the rows valid in the
/// base evaluation) with the residuals of the base evaluation, and the number of entries of the
/// residual vector.
fn real_jacobian(
    start: &ZonedAbsorption,
    truth: &ZonedAbsorption,
) -> (Vec<f64>, Vec<f64>, usize, usize) {
    let cancel = AtomicBool::new(false);
    let scene = RigScene::new(REFINE_PX, SAMPLES, 0);
    let surfaces = SurfaceMap::polished();
    let truth_records = scene.trace(&surfaces, Some(truth));
    let photos = synthetic_photos(&truth_records, &*smooth_truth(3));
    let config = evaluation_config();
    let evaluate = |zoned: &ZonedAbsorption| {
        let records = scene.trace(&surfaces, Some(zoned));
        Evaluation::from_fit(
            fit_records_without_spread(&records, &photos, &config, &cancel, &mut |_| {})
                .expect("the fit runs"),
        )
    };
    let free = free_parameters(start, &ZoneLocks::new());
    let p = free.len();
    let base = evaluate(start);
    let rows: Vec<usize> = (0..base.residuals.len())
        .filter(|&i| base.valid[i])
        .collect();
    let mut jac = vec![0.0; rows.len() * p];
    for j in 0..p {
        let ev = evaluate(&shifted(start, &free, j, STEP_MM));
        for (k, &i) in rows.iter().enumerate() {
            if ev.valid[i] {
                jac[k * p + j] = (ev.residuals[i] - base.residuals[i]) / STEP_MM;
            }
        }
    }
    let r: Vec<f64> = rows.iter().map(|&i| base.residuals[i]).collect();
    (jac, r, p, base.residuals.len())
}

/// Prints one line for the rows `jac`/`r` (`p` columns) at the size `case`.
fn print_jacobian_case(case: &str, px: usize, entries: usize, jac: &[f64], r: &[f64], p: usize) {
    const MIB: f64 = 1_048_576.0;
    let rows = r.len();
    let jac32: Vec<f32> = jac.iter().map(|&v| f64_to_f32(v)).collect();
    let r32: Vec<f32> = r.iter().map(|&v| f64_to_f32(v)).collect();
    let reference = normal_f64(jac, r, p);
    let columns = normal_f32_columns(&jac32, r, p);
    let all = normal_f32_all(&jac32, &r32, p);
    let step = damped_step(&reference, p, RefineOptions::default().damping);
    let step_error = |eq: &Equations| {
        let other = damped_step(eq, p, RefineOptions::default().damping);
        let largest = step.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
        let off = step
            .iter()
            .zip(&other)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f64::max);
        (off, off / largest.max(1e-300))
    };
    let (jtj_columns, _) = relative(&reference.jtj, &columns.jtj);
    let (rhs_columns, _) = relative(&reference.jtr, &columns.jtr);
    let (jtj_all, _) = relative(&reference.jtj, &all.jtj);
    let (rhs_all, _) = relative(&reference.jtr, &all.jtr);
    let (_, jtj_columns_norm) = relative(&reference.jtj, &columns.jtj);
    let (_, jtj_all_norm) = relative(&reference.jtj, &all.jtj);
    let (step_columns_mm, step_columns_rel) = step_error(&columns);
    let (step_all_mm, step_all_rel) = step_error(&all);
    let time_wide = time_mean(|| normal_f64(jac, r, p));
    let time_narrow = time_mean(|| normal_f32_columns(&jac32, r, p));
    let bytes = |width: usize, columns: usize| (rows * columns * width) as f64 / MIB;
    Measure::new("jacobian")
        .with("case", case)
        .with("px", px)
        .with("views", VIEWS)
        .with("entries", entries)
        .with("rows", rows)
        .with("free_params", p)
        .num("jacobian_mib_f64", bytes(8, p), 3)
        .num("jacobian_mib_f32", bytes(4, p), 3)
        .num("jacobian_mib_f64_p1", bytes(8, 1), 3)
        .num("jacobian_mib_f64_p6", bytes(8, 6), 3)
        .num("residual_vector_mib", (entries * 9) as f64 / MIB, 3)
        .sci("jtj_rel_max_f32_columns", jtj_columns)
        .sci("jtj_rel_norm_f32_columns", jtj_columns_norm)
        .sci("jtr_rel_max_f32_columns", rhs_columns)
        .sci("step_max_mm_f32_columns", step_columns_mm)
        .sci("step_rel_f32_columns", step_columns_rel)
        .sci("jtj_rel_max_f32_all", jtj_all)
        .sci("jtj_rel_norm_f32_all", jtj_all_norm)
        .sci("jtr_rel_max_f32_all", rhs_all)
        .sci("step_max_mm_f32_all", step_all_mm)
        .sci("step_rel_f32_all", step_all_rel)
        .ms("normal_f64_ms", time_wide.mean_ms)
        .ms("normal_f32_columns_ms", time_narrow.mean_ms)
        .print();
}

/// The bytes the refinement's Jacobian holds at 4 views of 64 x 64 and of 256 x 256
/// pixels, and how far the normal equations and the step move when the columns are stored as
/// `f32`.
///
/// The Jacobian is the real one of the banded stone (three free parameters) at 32 pixels across
/// each view: forward differences of the whitened residual of a refit, as `refine` builds them.
/// Its rows are cut and repeated to the number of rows a stone of 64 and of 256 pixels has (the
/// valid share of the 32 pixel run), so the sums run over the real count of terms; the repeated
/// rows make the `f32`-sum error a rough figure. `*_f32_columns` stores the columns in `f32` and
/// sums in `f64`; `*_f32_all` keeps columns, residuals and sums in `f32`. Estimated run time in a
/// release build: about a minute.
#[test]
#[ignore = "timing tool: measures the Jacobian's bytes and the f32 normal equations of the zone refinement; run with --release -- --ignored --nocapture"]
fn timing_zone_refine_jacobian() {
    println!(
        "# jacobian: rows = valid entries of the residual vector (3 per pixel per view), \
         jacobian_mib_* = rows * free_params * width, residual_vector_mib = one stored evaluation \
         (an f64 and a flag per entry); jtj_rel_* / jtr_rel_* = relative difference of J^T J and \
         J^T r against the f64 build (max = worst entry, norm = Euclidean), step_* = the damped \
         step's difference in mm and relative to the step; normal_*_ms = time to build the \
         equations from the rows. case real_32 is the real Jacobian, px64 and px256 repeat its rows"
    );
    let (jac, r, p, entries) = real_jacobian(&banded(0.0, -2.0, 2.0), &banded(0.3, -1.5, 1.5));
    let pixels = REFINE_PX * REFINE_PX;
    print_jacobian_case("real_32", REFINE_PX, entries, &jac, &r, p);
    for px in JACOBIAN_SIZES {
        let rows = r.len() * (px * px) / pixels;
        let (tiled_jac, tiled_r) = tiled(&jac, &r, p, rows);
        let entries_at = entries * (px * px) / pixels;
        print_jacobian_case(&format!("px{px}"), px, entries_at, &tiled_jac, &tiled_r, p);
    }
}
