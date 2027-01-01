//! The measurement of one design: its rows, one for each target material and mode.
//!
//! A shift row runs the Retarget dialog's own check (`run_check`, the gate under
//! `PreservationPolicy::RETARGET`) and reads its verdict. The raw shape deltas are measured on
//! the check's candidate when it is valid. When the check refuses, the census reproduces the
//! check's anchored seed with `anchored_candidate_for`, projects it with the report function
//! and measures the projection's result, or its last refused probe, which it also gives to the
//! branch diagnosis. That seed is the plain anchored one: a refit attempt the check may have
//! preferred is not reproduced, so the diagnosis is of the refusal of the seed. An optimize row
//! runs the dialog's search and measures its best option. Nothing here writes to the design or
//! to the library.
//!
//! The result of a Valid row is also compared with the look of the design it started from
//! (`set_look`): each facet row's share of its zone and the order of the rows, by the guard of
//! Optimize's "Keep the Design's Look". Retarget has no such gate; the columns say what one
//! would see.
//!
//! Every row runs the Shift's own plan: the pavilion moves only as far as safety asks. With
//! `--shift-part` it runs the plan that moves the pavilion by that part of the whole change of
//! the critical angle instead ([`shift_plan`]; 1 is the whole change, the Shift before it
//! stopped at the floor): an experiment on how the verdicts and the brilliance move with the
//! size of the Shift. The product's plan is not changed by it.

#[cfg(test)]
mod look_tests;
mod report;
#[cfg(test)]
mod validation;

use super::{
    load::{Subject, design_text},
    rows::{Cell, Row},
};
use crate::{
    args::{CensusArgs, Mode},
    materials::{Catalogue, Scoring, current_gem, resolve_scoring},
    stone::analyze as analyze_stone,
};
use pleochroma::geometry::meet_solver::{Block, MeetConstraint, SolveControl};
use pleochroma_cut_core::{
    Design, Edit, History, LookBaseline, LookReport, MaterialSelection, ObjectivePreset,
    OptimizeOptions,
    meet_preservation::{
        BranchDiagnosis, GateObjection, MeetMisses, MeetPreservationBaseline, PreservationPolicy,
    },
    optimize::project_preserved_design_report,
};
use pleochroma_editor::{
    EditorSession,
    material_lookup::StoneMaterial,
    retarget::{
        PlanRow, RetargetError, RetargetPlan,
        anchors::anchored_candidate_for,
        apply_with_anchors, build_shift_plan,
        check::{AnalysisResult, CheckInputs, MetricsRequest, run_check},
        plan::build_plan_at,
        search::{SearchInputs, SearchSettings, run_search},
        validity::{StoneAnalysis, ValidityStatus, analyze},
    },
};
use report::{
    look_report, reason_texts, set_branch, set_deltas, set_facts, set_look, set_timings,
    set_verdict,
};
use std::{
    sync::{Arc, atomic::AtomicBool},
    time::Instant,
};

/// A target whose index is this close to the design's own gets no row.
const RI_EPS: f64 = 0.005;

/// What the census was asked for.
pub(super) struct Context<'a> {
    pub args: &'a CensusArgs,
    pub catalogue: &'a Catalogue,
}

/// The rows of one design and the stones to write for its Valid rows.
#[derive(Default)]
pub(super) struct Output {
    pub rows: Vec<Row>,
    /// `(file name, text)` of every retargeted stone, when `--out-dir` is given.
    pub files: Vec<(String, String)>,
}

/// Everything one row of one design needs.
struct Job<'a> {
    ctx: &'a Context<'a>,
    subject: &'a Subject,
    design: &'a Design,
    stone: &'a StoneAnalysis,
    analysis: &'a Arc<AnalysisResult>,
    baseline: &'a Arc<MeetPreservationBaseline>,
    /// The look of `design`; `None` when it has no measurable one.
    look: Option<&'a LookBaseline>,
    plan: &'a RetargetPlan,
    scoring: &'a Scoring,
    current: Option<&'a StoneMaterial>,
    capture_ms: f64,
}

fn subject_row(subject: &Subject) -> Row {
    let mut row = Row::new();
    row.set("source", Cell::text(subject.source));
    row.set("key", Cell::text(subject.key.as_str()));
    row.set("title", Cell::text(subject.title.as_str()));
    if let Ok(design) = &subject.design {
        row.set(
            "gemcad_version",
            Cell::text(design.meta.gemcad_version.as_str()),
        );
    }
    if let Some(decimals) = subject.mast_decimals {
        row.set("mast_decimals", Cell::int(decimals));
    }
    row
}

/// The row of a design whose measurement panicked: the panic text is its `capture`.
pub(super) fn panicked(subject: &Subject, payload: &(dyn std::any::Any + Send)) -> Output {
    let why = payload
        .downcast_ref::<&str>()
        .map(ToString::to_string)
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".to_string());
    let mut row = subject_row(subject);
    row.set("capture", Cell::text(format!("panic: {why}")));
    row.set("status", Cell::text("unchecked"));
    Output {
        rows: vec![row],
        files: Vec::new(),
    }
}

fn fill_counts(row: &mut Row, design: &Design) {
    let count = |wanted: fn(&MeetConstraint) -> bool| {
        design
            .tiers
            .iter()
            .filter(|tier| wanted(&tier.constraint))
            .count()
    };
    row.set("tiers", Cell::int(design.tiers.len()));
    row.set(
        "pinned",
        Cell::int(count(|c| matches!(c, MeetConstraint::ScaleReference(_)))),
    );
    row.set(
        "meet_derived",
        Cell::int(count(|c| {
            matches!(
                c,
                MeetConstraint::MeetExisting | MeetConstraint::MeetNamed(_)
            )
        })),
    );
    row.set(
        "named",
        Cell::int(count(|c| matches!(c, MeetConstraint::MeetNamed(_)))),
    );
    row.set("relations", Cell::int(design.tier_relations.len()));
    row.set("targets", Cell::int(design.tier_targets.len()));
    row.set("concave_tiers", Cell::int(design.concave_tiers.len()));
    row.set(
        "placements",
        Cell::int(
            design
                .concave_tiers
                .iter()
                .map(|tier| tier.indices.len())
                .sum(),
        ),
    );
    row.set("gear", Cell::Int(u64::from(design.meta.gear_teeth_abs())));
    row.set(
        "symmetry",
        Cell::text(format!(
            "{}{}",
            design.meta.symmetry_order,
            if design.meta.mirror { "m" } else { "" }
        )),
    );
}

/// The captured network's shape: faces, mean valence `2E/V`, the split ratio `V/(F-2)` and
/// the largest slack and the shortest edge in millionths of the stone (see
/// [`super::rows::COLUMNS`]).
fn set_network_shape(row: &mut Row, baseline: &MeetPreservationBaseline) {
    let structure = baseline.structure();
    let count = |n: usize| f64::from(u32::try_from(n).unwrap_or(u32::MAX));
    let (vertices, edges, faces) = (
        count(structure.junctions),
        count(structure.edges),
        count(structure.faces),
    );
    row.set("faces", Cell::int(structure.faces));
    if vertices > 0.0 {
        row.set("valence", Cell::num(2.0 * edges / vertices));
    }
    if faces > 2.0 {
        row.set("split_ratio", Cell::num(vertices / (faces - 2.0)));
    }
    row.set("max_slack_ppm", Cell::num(baseline.max_slack() * 1e6));
    row.set("min_edge_ppm", Cell::num(baseline.shortest_edge() * 1e6));
    row.set("identify_ppm", Cell::num(baseline.identify_radius() * 1e6));
}

fn crown_label(args: &CensusArgs) -> String {
    let crown = args.crown;
    if crown.scale_by_ratio {
        "ratio".to_string()
    } else if crown.follow_pavilion {
        "follow".to_string()
    } else if crown.fraction.to_bits() == 0.0_f64.to_bits() {
        "fixed".to_string()
    } else {
        format!("fraction={}", crown.fraction)
    }
}

/// The plan the rows of one target run: the Shift's own (the pavilion moves only as far as
/// safety asks, `build_shift_plan`), or with `--shift-part` the plan that moves the pavilion by
/// that part of the whole change of the critical angle, whatever the Shift's rule asks for
/// (`build_plan_at`; a part of 1 is the whole change).
///
/// # Errors
///
/// Returns [`RetargetError`] if the design cannot supply a source index or the experimental
/// shift part is unusable.
fn shift_plan(
    design: &Design,
    target: &StoneMaterial,
    ctx: &Context<'_>,
) -> Result<RetargetPlan, RetargetError> {
    let custom = ctx.catalogue.custom();
    // The Shift's own plan validates the "from" index; `--shift-part` reuses that index.
    let shift = build_shift_plan(design, target, ctx.args.crown, custom)
        .map_err(RetargetError::Material)?;
    match ctx.args.shift_part {
        None => Ok(shift),
        Some(part) => build_plan_at(design, shift.n_from(), target, ctx.args.crown, part),
    }
}

/// The shallowest of the pavilion angles `plan` moves, as a magnitude in degrees, each read by
/// `angle_of`. `None` when the plan moves no pavilion tier.
fn shallowest_pavilion(
    plan: &RetargetPlan,
    angle_of: impl Fn(&PlanRow) -> Option<f64>,
) -> Option<f64> {
    plan.rows
        .iter()
        .filter(|planned| planned.moves && planned.block == Block::Pavilion)
        .filter_map(angle_of)
        .map(f64::abs)
        .min_by(f64::total_cmp)
}

/// A row with the cells every row of one target shares: the two indices, the target's name, the
/// crown rule, the part of the Shift change the plan is, and the pavilion angle in the design
/// and in the plan.
fn target_row(base: &Row, job: &Job<'_>) -> Row {
    let mut row = base.clone();
    row.set("ri_from", Cell::num(job.plan.n_from()));
    row.set("target", Cell::text(job.scoring.label.as_str()));
    row.set("ri_to", Cell::num(job.plan.n_to()));
    row.set("crown_mode", Cell::text(crown_label(job.ctx.args)));
    row.set("shift_part", Cell::num(job.plan.part));
    row.set(
        "pavilion_deg",
        Cell::opt(shallowest_pavilion(job.plan, |planned| {
            Some(planned.old_angle)
        })),
    );
    row.set(
        "pavilion_plan_deg",
        Cell::opt(shallowest_pavilion(job.plan, |planned| {
            Some(planned.new_angle)
        })),
    );
    row
}

/// Fills `pavilion_after_deg` from `result`, the design a Valid row's verdict is about.
fn set_pavilion_after(row: &mut Row, job: &Job<'_>, result: Option<&Design>) {
    let after = result.and_then(|design| {
        shallowest_pavilion(job.plan, |planned| {
            design
                .tiers
                .get(planned.tier_index)
                .map(|tier| tier.angle_deg)
        })
    });
    row.set("pavilion_after_deg", Cell::opt(after));
}

/// The rows of `subject`: one row when it cannot be measured at all, else one for each target
/// that differs from the design's own index and each mode.
///
/// With `--identify-ppm` every capture made for the subject identifies its meets at that
/// radius; the captures are made on this thread, and the radius ends with the call.
pub(super) fn process(subject: &Subject, ctx: &Context<'_>) -> Output {
    ctx.args.identify_ppm.map_or_else(
        || process_at(subject, ctx),
        |ppm| {
            MeetPreservationBaseline::with_identify_radius(ppm * 1e-6, || process_at(subject, ctx))
        },
    )
}

/// [`process`] at the identification radius the thread has.
fn process_at(subject: &Subject, ctx: &Context<'_>) -> Output {
    let mut out = Output::default();
    let mut base = subject_row(subject);
    let design = match &subject.design {
        Ok(design) => design,
        Err(why) => {
            base.set("capture", Cell::text(why.as_str()));
            out.rows.push(base);
            return out;
        }
    };
    fill_counts(&mut base, design);
    let started = Instant::now();
    let analysis: Arc<AnalysisResult> = Arc::new(analyze(design, true));
    let capture_ms = started.elapsed().as_secs_f64() * 1000.0;
    let unchecked = |mut row: Row, why: String| {
        row.set("capture", Cell::text(why));
        row.set("status", Cell::text("unchecked"));
        row
    };
    let stone = match analysis.as_ref() {
        Ok(stone) => stone,
        Err(reason) => {
            out.rows.push(unchecked(base, reason.message()));
            return out;
        }
    };
    let Some(baseline) = stone.preservation.clone() else {
        out.rows
            .push(unchecked(base, "no meet baseline was captured".to_string()));
        return out;
    };
    base.set("capture", Cell::text("ok"));
    base.set("planes", Cell::int(stone.planes.len()));
    let structure = baseline.structure();
    base.set("junctions", Cell::int(structure.junctions));
    base.set("edges", Cell::int(structure.edges));
    base.set("live_facets", Cell::int(structure.live_facets));
    base.set(
        "reach_fallbacks_upper_bound",
        Cell::int(structure.reach_fallbacks_possible),
    );
    set_network_shape(&mut base, &baseline);
    let look = LookBaseline::measure_design(design);
    let mut produced = false;
    for target in &ctx.args.targets {
        let Ok(scoring) = resolve_scoring(design, ctx.catalogue, Some(target)) else {
            continue;
        };
        let current = current_gem(design, ctx.catalogue);
        let plan = match shift_plan(design, &scoring.resolved, ctx) {
            Ok(plan) => plan,
            Err(error) => {
                out.rows.push(unchecked(base.clone(), error.to_string()));
                return out;
            }
        };
        if (plan.n_to() - plan.n_from()).abs() <= RI_EPS {
            continue;
        }
        let job = Job {
            ctx,
            subject,
            design,
            stone,
            analysis: &analysis,
            baseline: &baseline,
            look: look.as_ref(),
            plan: &plan,
            scoring: &scoring,
            current: current.as_ref(),
            capture_ms,
        };
        for mode in &ctx.args.modes {
            produced = true;
            let mut row = target_row(&base, &job);
            let (word, file) = match mode {
                Mode::Shift => ("shift", shift_row(&job, &mut row)),
                Mode::Optimize => ("optimize", optimize_row(&job, &mut row)),
            };
            row.set("mode", Cell::text(word));
            out.rows.push(row);
            if let Some(edit) = file
                && let Some(written) = stone_file(&job, edit, word)
            {
                out.files.push(written);
            }
        }
    }
    if !produced {
        base.set("status", Cell::text("no_target_differs"));
        out.rows.push(base);
    }
    out
}

/// The options the dialog's attempt projects its anchored seed with: the editor's own
/// function, so the census cannot drift from the dialog.
fn projection_options(
    original: &Design,
    stone: &StoneAnalysis,
    requested: &Design,
    moves: &[(usize, f64)],
) -> OptimizeOptions {
    pleochroma_editor::retarget::check::retarget_projection_options(
        original, stone, requested, moves,
    )
}

/// What the census reads of a refused shift.
struct Refused {
    /// The design to measure: the projected one, or the projection's last refused probe.
    candidate: Option<Design>,
    /// The diagnosis of that probe, when the projection was refused.
    diagnosis: Option<BranchDiagnosis>,
    /// How far the state the projection had reached is from keeping the design's meets.
    misses: Option<MeetMisses>,
    /// What the gate's topology checks object to in that state.
    objection: Option<GateObjection>,
}

/// For a refused shift: the design to measure and, when the projection was refused, the
/// diagnosis of its last probe and the misses of the state it had reached.
fn refused_candidate(job: &Job<'_>) -> Refused {
    let nothing = |reason: &str| Refused {
        candidate: None,
        diagnosis: Some(unattempted(reason)),
        misses: None,
        objection: None,
    };
    let moves = job.plan.moving_angles();
    let Ok((seed, _)) = anchored_candidate_for(job.design, &moves, job.stone) else {
        return nothing("no anchored seed");
    };
    let options = projection_options(job.design, job.stone, &seed, &moves);
    let control = SolveControl::default();
    let report = project_preserved_design_report(job.design, &seed, &options, &control);
    match (report.result, report.last_probe) {
        (Ok(design), _) => Refused {
            candidate: Some(design),
            diagnosis: None,
            misses: None,
            objection: None,
        },
        (Err(_), None) => nothing("no refused probe"),
        (Err(_), Some(probe)) => {
            let reached = report.closest_probe.as_ref().unwrap_or(&probe);
            let misses = job.baseline.meet_misses(reached);
            let objection = job.baseline.gate_objection(reached);
            let diagnosis = job.baseline.diagnose_refusal(&probe, &control);
            Refused {
                candidate: Some(probe),
                diagnosis: Some(diagnosis),
                misses,
                objection,
            }
        }
    }
}

/// Fills the `probe_*` columns of a refused shift: the distances in millionths of the stone.
pub(super) fn set_misses(row: &mut Row, misses: Option<MeetMisses>) {
    let Some(misses) = misses else {
        return;
    };
    row.set("probe_miss_ppm", Cell::num(misses.open * 1e6));
    row.set("probe_cut_ppm", Cell::num(misses.cut_away * 1e6));
    row.set("probe_meets_missed", Cell::int(misses.meets_missed));
}

/// Fills the `probe_gate*` columns of a refused shift: what the gate's topology checks object
/// to in the state its projection had reached, the distances in millionths of the stone.
pub(super) fn set_objection(row: &mut Row, objection: Option<GateObjection>) {
    let Some(objection) = objection else {
        return;
    };
    let ppm = |value: Option<f64>| Cell::opt(value.map(|fraction| fraction * 1e6));
    row.set("probe_gate", Cell::text(objection.check.word()));
    row.set("probe_gate_excess_ppm", ppm(objection.junction_excess));
    row.set("probe_gate_cut_ppm", ppm(objection.junction_cut));
    row.set("probe_gate_slack_ppm", ppm(objection.junction_slack));
    if let Some(planes) = objection.junction_planes {
        row.set("probe_gate_planes", Cell::int(planes));
    }
    if let Some(extra) = objection.junction_extra_planes {
        row.set("probe_gate_extra_planes", Cell::int(extra));
    }
    row.set("probe_gate_gap_ppm", ppm(objection.junction_basis_gap));
    row.set("probe_gate_row_ppm", ppm(objection.junction_row));
    if let Some(corners) = objection.facet_corners {
        row.set("probe_facet_corners", Cell::int(corners));
    }
    row.set(
        "probe_min_edge_ppm",
        Cell::num(objection.shortest_edge * 1e6),
    );
}

/// The diagnosis of a refused row the census could not attempt, so the branch column never
/// reads `none` for a row that was not examined.
fn unattempted(reason: &str) -> BranchDiagnosis {
    BranchDiagnosis::Unresolved {
        reason: reason.to_owned(),
    }
}

/// Fills a shift row; the edit of a Valid row is returned for `--out-dir`.
fn shift_row(job: &Job<'_>, row: &mut Row) -> Option<Edit> {
    let before = job.baseline.diagnostics();
    if job.plan.is_empty() {
        row.set("status", Cell::text("no_move"));
        row.set("reasons", Cell::text("none of the facet angles can move"));
        return None;
    }
    let inputs = CheckInputs {
        girdle: None,
        design: job.design,
        plan: job.plan,
        current_gem: job.current,
        metrics: MetricsRequest::Measure,
    };
    let Some((_, check)) = run_check(&inputs, Some(job.analysis.clone()), &|| false) else {
        row.set("status", Cell::text("unchecked"));
        return None;
    };
    // The dialog's own cost; the measurement below solves and validates on the same baseline.
    let spent = job.baseline.diagnostics().since(&before);
    let validity = &check.validity;
    let valid = validity.status == ValidityStatus::Valid;
    set_verdict(row, validity, &check.metrics);
    let mut reasons = reason_texts(validity);
    let Refused {
        candidate,
        diagnosis,
        misses,
        objection,
    } = if valid {
        Refused {
            candidate: check.candidate.clone(),
            diagnosis: None,
            misses: None,
            objection: None,
        }
    } else {
        refused_candidate(job)
    };
    if valid {
        let facts = candidate
            .as_ref()
            .and_then(|c| job.baseline.validate(c, PreservationPolicy::RETARGET).ok());
        if let Some(facts) = facts {
            set_facts(row, &facts);
        }
        set_look(row, job, candidate.as_ref());
        set_pavilion_after(row, job, candidate.as_ref());
    }
    set_deltas(row, job.baseline, candidate.as_ref());
    set_branch(row, job.design, diagnosis.as_ref(), &mut reasons);
    set_misses(row, misses);
    set_objection(row, objection);
    row.set("reasons", Cell::text(reasons.join(";")));
    set_timings(row, job.capture_ms, &spent);
    if valid && job.ctx.args.out_dir.is_some() {
        check.validated_edit(job.design).ok()
    } else {
        None
    }
}

/// Fills an optimize row; the edit of a Valid best option is returned for `--out-dir`.
fn optimize_row(job: &Job<'_>, row: &mut Row) -> Option<Edit> {
    let defaults = SearchSettings::default();
    let settings = SearchSettings {
        preset: ObjectivePreset::Balanced,
        weights: None,
        range_deg: defaults.range_deg,
        evaluations: job.ctx.args.budget,
        seed: 0,
        keep: defaults.keep,
        keep_look: true,
        girdle: None,
    };
    let inputs = SearchInputs {
        design: job.design,
        plan: job.plan,
        current_gem: job.current,
        settings: &settings,
        checked: None,
    };
    let report = match run_search(&inputs, &AtomicBool::new(false), &|_, _| {}) {
        Ok(report) => report,
        Err(error) => {
            row.set("status", Cell::text("error"));
            row.set("reasons", Cell::text(format!("search:{error}")));
            return None;
        }
    };
    let best = report.best();
    // A Shift that changes no angle and a search that found nothing better leave the design as
    // it is. The row then reads the Shift's own check, so its optics are those of that stone and
    // not empty: a search that keeps the design costs no brilliance, and the row says so.
    let kept = if best.is_none() && report.shift_changes_nothing() {
        let check_inputs = CheckInputs {
            girdle: None,
            design: job.design,
            plan: job.plan,
            current_gem: job.current,
            metrics: MetricsRequest::Measure,
        };
        run_check(&check_inputs, Some(job.analysis.clone()), &|| false)
            .map(|(_, check)| check.metrics)
    } else {
        None
    };
    let validity = best.map_or(&report.shift_validity, |option| &option.validity);
    let metrics = best.map_or_else(|| kept.unwrap_or_default(), |option| option.metrics);
    set_verdict(row, validity, &metrics);
    if let Some(facts) = best.and_then(|option| option.preservation) {
        set_facts(row, &facts);
    }
    if kept.is_some() {
        set_pavilion_after(row, job, Some(job.design));
    }
    set_deltas(row, job.baseline, best.map(|option| &option.design));
    if let Some(option) = best {
        set_look(row, job, Some(&option.design));
        set_pavilion_after(row, job, Some(&option.design));
        let kept = report
            .candidates
            .iter()
            .filter(|listed| {
                look_report(job, &listed.design)
                    .as_ref()
                    .is_some_and(LookReport::shares_and_order_kept)
            })
            .count();
        row.set("look_options", Cell::int(report.candidates.len()));
        row.set("look_options_kept", Cell::int(kept));
        row.set(
            "look_fallback",
            Cell::int(usize::from(report.look_fallback)),
        );
        row.set("look_start", Cell::int(usize::from(report.look_start)));
        row.set("whole_start", Cell::int(usize::from(report.whole_start())));
    }
    row.set("branch", Cell::text("none"));
    let mut reasons = reason_texts(validity);
    if best.is_none() {
        reasons.push(
            if kept.is_some() {
                "search:nothing better than the design as it is"
            } else {
                "search:no valid option"
            }
            .to_string(),
        );
    }
    row.set("reasons", Cell::text(reasons.join(";")));
    let spent = report.baseline.diagnostics();
    set_timings(row, job.capture_ms, &spent);
    let option = best?;
    if validity.status == ValidityStatus::Valid && job.ctx.args.out_dir.is_some() {
        let proposal = job.plan.with_angles(job.design, &option.angles).proposal();
        apply_with_anchors(job.design, &proposal, &option.anchors).ok()
    } else {
        None
    }
}

/// `edit` and the target material applied to a copy of `design` as one editor edit, checked to
/// be a closed stone (the `retarget` command's own application of a decision).
fn apply_edit(
    design: &Design,
    edit: Edit,
    selection: &MaterialSelection,
) -> Result<Design, String> {
    let edit = pleochroma_editor::retarget::retarget_edit(design, edit, Some(selection));
    let mut session = EditorSession::with_history(design.clone(), History::new());
    session
        .try_apply(edit)
        .map_err(|error| format!("the change could not be applied: {error}"))?;
    if let Some(problem) = analyze_stone(&session.design).problem(&session.design) {
        return Err(format!(
            "the retargeted design is not a usable stone: {problem}"
        ));
    }
    Ok(session.design)
}

fn sanitize(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// The file name of the stone of a Valid row.
pub(super) fn stone_file_name(key: &str, target: &str, mode: &str) -> String {
    format!("{}__{}__{mode}.psdd", sanitize(key), sanitize(target))
}

fn stone_file(job: &Job<'_>, edit: Edit, mode: &str) -> Option<(String, String)> {
    let after = apply_edit(job.design, edit, &job.scoring.selection).ok()?;
    let name = stone_file_name(&job.subject.key, &job.scoring.label, mode);
    let text = match design_text(job.subject, &after, job.ctx.catalogue) {
        Ok(text) => text,
        Err(error) => {
            eprintln!("{name} was not written: {}", error.message);
            return None;
        }
    };
    Some((name, text))
}
