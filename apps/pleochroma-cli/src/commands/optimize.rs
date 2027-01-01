//! `optimize`: search the free tier angles of a design for a better stone, as the editor's
//! Optimize tab does.
//!
//! The run is the tab's own: `build_run_plan` turns the objective, the budget, the seed and
//! the number of candidates into the search settings, `optimize_design_with` runs the
//! deterministic coordinate search and the polish stage, and the ranked candidates are the
//! ones the tab lists. Like the tab, anchored (scale-reference) tiers are varied when nothing
//! else is free, so an imported `.asc` can be optimized without `--vary-anchored`; the
//! flag turns it on for any design. "Keep the girdle" and "Polish" are on, as in the tab, and
//! the yield is not part of the score.
//!
//! `--keep-look` is the tab's "Keep the Design's Look": the search fine-tunes angles only and
//! every candidate keeps each facet's share, the order of the rows and the proportions. Without
//! it each candidate is judged against the design's look and the report says whether it kept it.
//!
//! The figures are measured the way the tab measures them: the search scores table-up under the
//! canonical light pose, and the start and every candidate are re-scored at full quality (the
//! tilt averages over four axes and 181 angles). A design with no material is scored as the
//! built-in material its refractive index matches, and the report says so; when none matches
//! the command stops and asks for `--material` or `--ri`.
//!
//! A design with concave tiers is searched and reported as the stone with its tools (the
//! engine places them on every candidate, `Design::tools_for_scoring`), and its yield loss
//! reads the carved volume; a design without them is scored on its planes alone.
//!
//! `--out FILE` saves the best candidate as a `.psdd` file, applied through the same
//! editor session path as the tab's Apply (tiers that follow a relation follow). When the search
//! finds nothing better, nothing is written and the exit code is still 0: the report says so.

use super::{key_values, list_block, open};
use crate::{
    args::{OptimizeArgs, lighting_name, preset_name},
    format::{
        ANGLE_DECIMALS, Align, count_noun, fixed, json_number, json_number32, json_text, table,
    },
    load::Loaded,
    materials::{Catalogue, Scoring, resolve_scoring},
    outcome::{CliError, CommandResult, Outcome},
    stone::{Analysis, analyze},
};
use pleochroma::color::metrics::{FIGURE_MODEL_VERSION, FaceUpTone};
use pleochroma_cut_core::{
    AngleChange, Design, History, LookReport, ObjectiveComponents, ObjectivePreset,
    OptimizeCandidate, OptimizeOptions, OptimizeResult, RowSearch, SearchHooks, ShapeLimitKind,
    ToneGoal, optimize::display_score, optimize_design_with,
};
use pleochroma_editor::{
    EditorSession,
    optimize_view::{
        CandidateLine, RunForm, RunPlan, Toggle, Toggles, apply_candidate, attach_look_badges,
        baseline_line, build_run_plan, candidate_lines, default_vary_anchored, look_lines,
        measure_anchor_hinges, optimize_availability, optimize_run_status, tone_lighting_label,
    },
    retarget::plan::tier_display_names,
    solve_policy::design_to_gpu_planes_from_solved,
};
use serde_json::{Value, json};
use std::fmt::Write as _;

/// The decimals of a percentage or a score in JSON.
const FIGURE_DECIMALS: i32 = 2;

/// The decimals of an angle in JSON.
const JSON_ANGLE_DECIMALS: i32 = 4;

/// The decimals of a share, a ratio or a proportion's change in JSON.
const SHARE_DECIMALS: i32 = 4;

/// The run plan for `args` against `design`, with the hinges anchored variation needs.
///
/// # Errors
///
/// [`CliError::design`] when Optimize is not available for the design (nothing can move) or the
/// settings cannot be read.
fn plan_for(
    design: &Design,
    analysis: &Analysis,
    args: &OptimizeArgs,
) -> Result<(RunPlan, bool), CliError> {
    let vary_anchored = args.vary_anchored || default_vary_anchored(design);
    let mut scope = OptimizeOptions {
        vary_anchored,
        ..OptimizeOptions::default()
    };
    if vary_anchored {
        // A pinned tier is free only with its hinge, so the availability
        // question needs the measured hinges, as the desktop's Optimize tab has them.
        let solved = analysis.require_stone(design)?;
        measure_anchor_hinges(&mut scope, design, solved, None).map_err(CliError::design)?;
    }
    let (available, hint) = optimize_availability(design, args.budget, &scope);
    if !available {
        return Err(CliError::design(format!(
            "there is nothing to optimize in this design: {hint}"
        )));
    }
    let budget = args.budget.to_string();
    let seed = args.seed.to_string();
    let form = RunForm {
        preset_index: ObjectivePreset::ALL
            .iter()
            .position(|preset| *preset == args.preset)
            .unwrap_or(0),
        weight_windowing: "",
        weight_extinction: "",
        weight_tilt_brilliance: "",
        yield_weight: 0.0,
        tone: 0.0,
        weight_lively: 0.0,
        toggles: Toggles::NONE
            .with(Toggle::VaryAnchored, vary_anchored)
            .with(Toggle::KeepGirdle, true)
            .with(Toggle::KeepLook, args.keep_look)
            .with(Toggle::Polish, true),
        budget_text: &budget,
        starts: args.starts,
        seed_text: &seed,
        candidates: args.candidates,
        ranges: &[],
    };
    let mut plan = build_run_plan(design, &form).map_err(CliError::design)?;
    apply_look_overrides(&mut plan, args);
    if plan.options.vary_anchored {
        // The stone is solved already; the hinges are measured exactly as the desktop's
        // Optimize tab measures them (`prepare_anchor_hinges`, which solves for itself).
        let solved = analysis.require_stone(design)?;
        measure_anchor_hinges(&mut plan.options, design, solved, None).map_err(CliError::design)?;
    }
    Ok((plan, vary_anchored))
}

/// Puts the tuning flags of a keep-look run into `plan`.
///
/// The flags change nothing without `--keep-look`: the plan has no look guard then, and the
/// parser has refused the flags already. A keep-look plan has no row search of its own;
/// `--row-search` or `--row-share` gives it one.
const fn apply_look_overrides(plan: &mut RunPlan, args: &OptimizeArgs) {
    let Some(guard) = plan.options.look_guard.as_mut() else {
        return;
    };
    if let Some(tolerance) = args.share_tolerance {
        guard.share_tolerance = tolerance;
    }
    if let Some(floor) = args.share_floor {
        guard.share_floor = floor;
    }
    if let Some(view) = args.share_view {
        guard.share_view = view;
    }
    if args.row_search || args.row_share.is_some() {
        let mut rows = RowSearch::DEFAULT;
        if let Some(share) = args.row_share {
            rows.budget_share = share;
        }
        plan.options.row_search = Some(rows);
    }
}

/// The best candidate applied to a copy of `loaded`'s design, through the editor session (so
/// the tiers that follow a relation follow), checked to still be a closed stone.
///
/// # Errors
///
/// [`CliError::design`] when the candidate no longer applies or the result is not a stone.
fn applied_design(loaded: &Loaded, best: &OptimizeCandidate) -> Result<Design, CliError> {
    let mut session = EditorSession::with_history(loaded.design.clone(), History::new());
    apply_candidate(&mut session, best).map_err(CliError::design)?;
    if let Some(problem) = analyze(&session.design).problem(&session.design) {
        return Err(CliError::design(format!(
            "the best candidate does not make a usable stone, so nothing was written: {problem}"
        )));
    }
    Ok(session.design)
}

/// `value` with an explicit sign.
fn signed(value: f64, decimals: usize) -> String {
    format!("{value:+.decimals$}")
}

/// The changed tiers of a candidate as table rows.
///
/// The text report is read by a person, so the tier is named the way the tier table names it
/// (an old-style `3` reads as its standard code) and both angles are magnitudes. The change is
/// the difference of those two numbers, with an explicit sign: `+0.5` is half a degree steeper
/// whichever side of the girdle the tier is on. JSON keeps the stored signed angles.
fn change_rows(design: &Design, changes: &[AngleChange]) -> Vec<Vec<String>> {
    let names = tier_display_names(design);
    changes
        .iter()
        .map(|change| {
            vec![
                (change.index + 1).to_string(),
                names.get(change.index).cloned().unwrap_or_default(),
                fixed(change.from_deg.abs(), ANGLE_DECIMALS),
                fixed(change.to_deg.abs(), ANGLE_DECIMALS),
                signed(change.to_deg.abs() - change.from_deg.abs(), ANGLE_DECIMALS),
            ]
        })
        .collect()
}

/// The Look cell of a row: `kept` or `changed` from the row's badge, `-` without one.
///
/// A keep-look run gives its candidates no badge, because every one of them passed the gates;
/// `kept_by_run` makes their cell read `kept`. The starting stone's row is always `-`.
fn look_cell(line: &CandidateLine, kept_by_run: bool) -> String {
    match &line.look {
        Some(badge) if badge.kept => "kept",
        Some(_) => "changed",
        None if kept_by_run && line.rank != "Start" => "kept",
        None => "-",
    }
    .to_string()
}

/// One row of the candidate table.
fn line_cells(line: &CandidateLine, kept_by_run: bool) -> Vec<String> {
    vec![
        line.rank.clone(),
        line.score.clone(),
        line.windowing.clone(),
        line.brilliance.clone(),
        line.extinction.clone(),
        line.yield_loss.clone(),
        line.tone.clone(),
        line.changed.clone(),
        look_cell(line, kept_by_run),
    ]
}

/// Everything the report prints.
struct Run<'a> {
    loaded: &'a Loaded,
    scoring: &'a Scoring,
    args: &'a OptimizeArgs,
    vary_anchored: bool,
    result: &'a OptimizeResult,
    status: String,
    notes: Vec<String>,
    written: Option<String>,
}

/// The "Search" line of the text report.
fn search_summary(run: &Run<'_>) -> String {
    let outcome = &run.result.outcome;
    format!(
        "budget {}, {} of {} requested, seed {}, {} evaluations ({} polishing), \
         light {}{}",
        run.args.budget,
        count_noun(run.result.starts_run, "start", "starts"),
        run.args.starts,
        run.args.seed,
        outcome.evaluations,
        outcome.polish_evaluations,
        lighting_name(run.result.lighting),
        if run.result.starts_run > 1 {
            format!(", best from start {}", run.result.best_start + 1)
        } else {
            String::new()
        }
    )
}

/// One indented line per line of the tooltip of every candidate whose look changed, headed by
/// the candidate's rank; empty when every candidate kept its look.
fn look_change_notes(candidates: &[CandidateLine]) -> String {
    let mut look_notes = String::new();
    for line in candidates {
        if let Some(badge) = line.look.as_ref().filter(|badge| !badge.kept) {
            for text_line in badge.tooltip.lines() {
                let _ = writeln!(look_notes, "  {}: {text_line}", line.rank);
            }
        }
    }
    look_notes
}

/// The text report.
fn text_report(run: &Run<'_>) -> String {
    let mut text = key_values(&[
        (
            "Design",
            format!("{} ({})", run.loaded.name, run.loaded.file_name),
        ),
        ("Material", run.scoring.label.clone()),
        ("Objective", preset_name(run.args.preset).to_string()),
        ("Search", search_summary(run)),
        (
            "Varied",
            if run.vary_anchored {
                "free tiers, and anchored tiers turned about their girdle edges"
            } else {
                "free tiers"
            }
            .to_string(),
        ),
        ("Result", run.status.clone()),
    ]);
    let _ = writeln!(text, "Figure model {FIGURE_MODEL_VERSION}");
    let mut candidates = candidate_lines(run.result, &run.loaded.design);
    attach_look_badges(&mut candidates, run.result, &run.loaded.design);
    let mut lines = vec![baseline_line(run.result)];
    lines.extend(candidates.iter().cloned());
    let rows: Vec<Vec<String>> = lines
        .iter()
        .map(|line| line_cells(line, run.result.keep_look))
        .collect();
    text.push('\n');
    text.push_str(&table(
        &[
            "Rank",
            "Score",
            "Windowing",
            "Brilliance",
            "Extinction",
            "Yield loss",
            "Tone",
            "Changed",
            "Look",
        ],
        &[
            Align::Left,
            Align::Right,
            Align::Right,
            Align::Right,
            Align::Right,
            Align::Right,
            Align::Right,
            Align::Right,
            Align::Left,
        ],
        &rows,
    ));
    let look_notes = look_change_notes(&candidates);
    if !look_notes.is_empty() {
        let _ = write!(text, "\nLook changes:\n{look_notes}");
    }
    if run.result.tone_before.is_some() {
        let weighted = run.result.tone_goal.map_or_else(String::new, |goal| {
            format!(", weighted: the search favored a {} stone", goal.label())
        });
        let _ = write!(
            text,
            "\nTone: the face-up lightness L* of the returned light, table-up, {}{weighted}.\n",
            tone_lighting_label(),
        );
    }
    if let Some(best) = run.result.candidates.first() {
        let _ = write!(
            text,
            "\nBest candidate changes {}:\n",
            count_noun(best.changes.len(), "tier", "tiers")
        );
        text.push_str(&table(
            &["Row", "Tier", "From", "To", "Change"],
            &[
                Align::Right,
                Align::Left,
                Align::Right,
                Align::Right,
                Align::Right,
            ],
            &change_rows(&run.loaded.design, &best.changes),
        ));
    }
    if let Some(path) = &run.written {
        let _ = write!(text, "\nWrote the best candidate to {path}\n");
    }
    let notes = list_block("Notes", &run.notes);
    if !notes.is_empty() {
        text.push('\n');
        text.push_str(&notes);
    }
    text
}

/// A set of objective figures as a JSON object.
///
/// `score` is the internal loss (lower is better). `display_score` is the figure the text table
/// and the apps show: `100 - score` clamped to 0 to 100, higher is better.
fn components_json(
    components: &ObjectiveComponents,
    score: f32,
    yield_loss_pct: f32,
) -> serde_json::Map<String, Value> {
    let mut map = serde_json::Map::new();
    map.insert("score".to_string(), json_number32(score, FIGURE_DECIMALS));
    map.insert(
        "display_score".to_string(),
        json_number32(display_score(score), FIGURE_DECIMALS),
    );
    map.insert(
        "windowing_pct".to_string(),
        json_number32(components.windowing_pct, FIGURE_DECIMALS),
    );
    map.insert(
        "brilliance_pct".to_string(),
        json_number32(components.tilt_brilliance_pct, FIGURE_DECIMALS),
    );
    map.insert(
        "extinction_pct".to_string(),
        json_number32(components.extinction_pct, FIGURE_DECIMALS),
    );
    map.insert(
        "yield_loss_pct".to_string(),
        json_number32(yield_loss_pct, FIGURE_DECIMALS),
    );
    map
}

/// A face-up tone as a JSON object.
fn tone_json(tone: &FaceUpTone) -> Value {
    json!({
        "l_star": json_number32(tone.l_star, FIGURE_DECIMALS),
        "chroma": json_number32(tone.chroma, FIGURE_DECIMALS),
        "srgb": tone.srgb,
    })
}

/// One candidate as a JSON object.
fn candidate_json(design: &Design, rank: usize, candidate: &OptimizeCandidate) -> Value {
    let mut map = components_json(&candidate.after, candidate.score, candidate.yield_loss_pct);
    if let Some(tone) = &candidate.tone {
        map.insert("tone".to_string(), tone_json(tone));
    }
    map.insert("rank".to_string(), Value::from(rank));
    let changes: Vec<Value> = candidate
        .changes
        .iter()
        .map(|change| {
            json!({
                "row": change.index + 1,
                "tier": design.tiers.get(change.index).map(|tier| tier.name.clone()),
                "from_deg": json_number(change.from_deg, JSON_ANGLE_DECIMALS),
                "to_deg": json_number(change.to_deg, JSON_ANGLE_DECIMALS),
            })
        })
        .collect();
    map.insert("changes".to_string(), Value::Array(changes));
    map.insert(
        "mast_changes".to_string(),
        Value::from(candidate.mast_changes.len()),
    );
    let look = candidate
        .look
        .as_ref()
        .map_or(Value::Null, |report| look_json(design, report));
    map.insert("look".to_string(), look);
    Value::Object(map)
}

/// The tier's name as JSON, `null` for an index the design does not have.
fn tier_name_json(names: &[String], index: usize) -> Value {
    names.get(index).map_or(Value::Null, |name| json!(name))
}

/// The wire name of a proportion a keep-look bound is about.
const fn shape_kind_name(kind: ShapeLimitKind) -> &'static str {
    match kind {
        ShapeLimitKind::MeetMovement => "meet_movement",
        ShapeLimitKind::Aspect => "aspect",
        ShapeLimitKind::Table => "table",
        ShapeLimitKind::Crown => "crown",
        ShapeLimitKind::Pavilion => "pavilion",
        ShapeLimitKind::Girdle => "girdle",
    }
}

/// A candidate's look report as a JSON object.
///
/// `lines` are the same sentences the text report prints under its table.
fn look_json(design: &Design, report: &LookReport) -> Value {
    let names = tier_display_names(design);
    let largest = report.largest_share_change.map(|share| {
        json!({
            "tier": tier_name_json(&names, share.tier),
            "row": share.tier + 1,
            "before": json_number(share.before, SHARE_DECIMALS),
            "after": json_number(share.after, SHARE_DECIMALS),
            "ratio": json_number(share.ratio, SHARE_DECIMALS),
        })
    });
    let swaps: Vec<Value> = report
        .order_swaps
        .iter()
        .map(|swap| {
            json!({
                "steeper": tier_name_json(&names, swap.steeper),
                "shallower": tier_name_json(&names, swap.shallower),
                "steeper_row": swap.steeper + 1,
                "shallower_row": swap.shallower + 1,
                "inversion_deg": json_number(swap.inversion_deg, JSON_ANGLE_DECIMALS),
            })
        })
        .collect();
    let shape_limit = report.shape_limit.map(|hit| {
        json!({
            "kind": shape_kind_name(hit.kind),
            "change": json_number(hit.change, SHARE_DECIMALS),
            "limit": json_number(hit.limit, SHARE_DECIMALS),
        })
    });
    json!({
        "kept": report.kept,
        "largest_share_change": largest,
        "order_swaps": swaps,
        "shape_limit": shape_limit,
        "lines": look_lines(report, &names),
    })
}

/// The JSON report.
fn json_report(run: &Run<'_>) -> String {
    let outcome = &run.result.outcome;
    let candidates: Vec<Value> = run
        .result
        .candidates
        .iter()
        .enumerate()
        .map(|(position, candidate)| candidate_json(&run.loaded.design, position + 1, candidate))
        .collect();
    let mut start = components_json(
        &outcome.before,
        outcome.before_score,
        outcome.before_yield_loss_pct,
    );
    if let Some(tone) = &run.result.tone_before {
        start.insert("tone".to_string(), tone_json(tone));
    }
    json_text(&json!({
        "design": run.loaded.name,
        "file": run.loaded.file_name,
        "material": run.scoring.label,
        "objective": preset_name(run.args.preset),
        "lighting": lighting_name(run.result.lighting),
        "figure_model": FIGURE_MODEL_VERSION,
        "budget": run.args.budget,
        "starts": run.args.starts,
        "starts_run": run.result.starts_run,
        "best_start": run.result.best_start,
        "seed": run.args.seed,
        "vary_anchored": run.vary_anchored,
        "keep_look": run.result.keep_look,
        "evaluations": outcome.evaluations,
        "polish_evaluations": outcome.polish_evaluations,
        "tone_lighting": lighting_name(run.result.lighting),
        "tone_goal": run.result.tone_goal.map(ToneGoal::label),
        "start": start,
        "candidates": candidates,
        "status": run.status,
        "written": run.written,
        "notes": run.notes,
    }))
}

/// Runs `optimize` on an opened design.
///
/// # Errors
///
/// [`CliError`] when the design's material cannot be found, the design is not a usable stone,
/// nothing in it can move, or the search cannot start.
fn execute(loaded: &Loaded, catalogue: &Catalogue, args: &OptimizeArgs) -> CommandResult {
    let design = &loaded.design;
    let scoring = resolve_scoring(design, catalogue, None)?;
    let analysis = analyze(design);
    analysis.require_stone(design)?;
    let (plan, vary_anchored) = plan_for(design, &analysis, args)?;
    // The face-up tone is sized by the design's girdle width, like the live render.
    let planes = design_to_gpu_planes_from_solved(design, analysis.require_stone(design)?);
    let gem = scoring.sized_gem(design, &planes);
    let result = optimize_design_with(
        design,
        &gem,
        &plan.config,
        &plan.options,
        &SearchHooks::default(),
    )
    .map_err(|error| CliError::design(format!("the search could not start: {error}")))?;
    let mut notes = loaded.notes.clone();
    notes.extend(scoring.note.clone());
    let best = result.candidates.first();
    let file = if let (Some(path), Some(best)) = (&args.out, best) {
        let after = applied_design(loaded, best)?;
        Some((path.clone(), loaded.design_text(&after, catalogue)?))
    } else {
        None
    };
    let status = if best.is_none() && result.outcome.evaluations == 0 {
        "no tier was free to move, so nothing was changed.".to_string()
    } else {
        optimize_run_status(&result, design, None)
    };
    let run = Run {
        loaded,
        scoring: &scoring,
        args,
        vary_anchored,
        status,
        result: &result,
        notes,
        written: file
            .as_ref()
            .map(|(path, _)| path.to_string_lossy().into_owned()),
    };
    let report = if args.json {
        json_report(&run)
    } else {
        text_report(&run)
    };
    let mut outcome = Outcome::text(report);
    match file {
        Some((path, text)) => outcome = outcome.with_file(path, text),
        None if args.out.is_some() => {
            outcome = outcome.with_note("no better arrangement was found, so nothing was written");
        }
        None => {}
    }
    Ok(outcome)
}

/// Runs `optimize`.
///
/// # Errors
///
/// [`CliError`] when the design cannot be opened, is not a usable stone, has nothing that can
/// move, or the search cannot start.
pub fn run(args: &OptimizeArgs) -> CommandResult {
    let (loaded, catalogue) = open(&args.design, args.db.as_deref())?;
    loaded.with_load_notes(execute(&loaded, &catalogue, args))
}

#[cfg(test)]
mod tests;
