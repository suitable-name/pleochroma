//! The JSON and the CSV report of `explore`.
//!
//! The keys are sorted (a `serde_json` map is ordered), every number has a fixed number of
//! decimals, and both formats carry the model versions of the run and of the pattern and the range
//! the tilt was rated over, so a golden file pins them.

use super::{
    Run,
    facts::{
        badges, floating_names, needs_measured_depth, params_text, result_sentence, tried_line,
        tried_totals,
    },
    figures::{Row, change, rows},
    labels::{
        family_label, gate_failure_key, girdle_word, guarded_key, not_tried_key, region_word,
        value_key, weakness_label,
    },
};
use crate::{
    args::{budget_word, family_word, lighting_name},
    format::{csv_line, fixed, json_number, json_number32, json_optional, json_text},
};
use pleochroma::{
    color::metrics::{FIGURE_MODEL_VERSION, PATTERN_MODEL_VERSION},
    geometry::meet_solver::Block,
};
use pleochroma_cut_core::explore::{
    ExploreBudget, ExploreOptions, FamilyTried, MoveParams, Path, PathStep, RefineScope, ScoredOn,
    Switch, Weakness,
};
use pleochroma_editor::explore_view::observations::has_measured_base;
use serde_json::{Map, Value, json};

/// The decimals of a severity, a utility or a parameter in JSON.
const SCORE_DECIMALS: i32 = 4;

/// The `figures` object of one list of rows: key to value, `null` when it was not measured.
fn figures_object(figures: &[Row]) -> Value {
    let mut map = Map::new();
    for row in figures {
        map.insert(
            row.key.to_string(),
            json_optional(row.value, i32::try_from(row.decimals).unwrap_or(0)),
        );
    }
    Value::Object(map)
}

/// The `changes` object of a path: key to the change against the base, `null` when either is
/// missing.
fn changes_object(base: &[Row], path: &[Row]) -> Value {
    let mut map = Map::new();
    for (before, now) in base.iter().zip(path) {
        let difference = change(before.value, now.value);
        map.insert(
            now.key.to_string(),
            json_optional(difference, i32::try_from(now.decimals).unwrap_or(0)),
        );
    }
    Value::Object(map)
}

/// A move's parameters as a JSON object.
fn params_json(params: &MoveParams) -> Value {
    let index_set: Vec<Value> = params
        .index_set
        .iter()
        .map(|index| json_number(*index, SCORE_DECIMALS))
        .collect();
    let mut extra = Map::new();
    for (name, value) in &params.extra {
        extra.insert((*name).to_string(), json_number(*value, SCORE_DECIMALS));
    }
    let family = family_word(params.family);
    let family_id = params.family.code();
    let angle = json_optional(params.angle_deg, SCORE_DECIMALS);
    let offset = json_optional(params.angle_offset_deg, SCORE_DECIMALS);
    let amount = json_optional(params.amount, SCORE_DECIMALS);
    let text = params_text(params);
    json!({
        "family": family,
        "move_id": family_id,
        "ordinal": params.ordinal,
        "tiers": params.tiers,
        "tier_codes": params.tier_codes,
        "index_set": index_set,
        "angle_deg": angle,
        "angle_offset_deg": offset,
        "amount": amount,
        "teeth": params.teeth,
        "corner_tiers": params.corner_tiers,
        "count_change": params.count_change,
        "extra": extra,
        "text": text,
    })
}

/// A weakness as a JSON object.
fn weakness_json(weakness: &Weakness) -> Value {
    let values: Vec<Value> = weakness
        .values
        .iter()
        .map(|(value, number)| {
            json!({
                "name": value_key(*value),
                "value": json_number32(*number, SCORE_DECIMALS),
            })
        })
        .collect();
    json!({
        "code": weakness.kind.code(),
        "label": weakness_label(weakness.kind),
        "region": region_word(weakness.region),
        "severity": json_number32(weakness.severity, SCORE_DECIMALS),
        "values": values,
    })
}

/// What the gate found about a path, as a JSON object.
fn gate_json(run: &Run<'_>, path: &Path) -> Value {
    let gated = &path.gated;
    json!({
        "badges": badges(path, &run.result.base),
        "meet_point": gated.floating.is_empty(),
        "floating_tiers": floating_names(path),
        "needs_measured_depth": needs_measured_depth(path, &run.result.base),
        "girdle": girdle_word(gated.girdle),
        "table_set_by_size": gated.table_set_by_size,
        "outline_changed": gated.outline_changed,
    })
}

/// One step of a path as a JSON object: its move, its parameters, the utility of the design after
/// it, and its figures when they were measured.
fn step_json(step: &PathStep) -> Value {
    let mut map = Map::new();
    map.insert("family".to_string(), json!(family_word(step.family)));
    map.insert("params".to_string(), params_json(&step.params));
    map.insert(
        "utility".to_string(),
        json_number32(step.utility, SCORE_DECIMALS),
    );
    if let Some(figures) = &step.figures {
        map.insert("figures".to_string(), figures_object(&rows(figures)));
    }
    Value::Object(map)
}

/// One path as a JSON object.
fn path_json(run: &Run<'_>, number: usize, path: &Path, base: &[Row]) -> Value {
    let now = rows(&path.figures);
    let costs: Vec<Value> = path
        .costs
        .iter()
        .map(|cost| {
            json!({
                "figure": guarded_key(cost.figure),
                "worsening": json_number32(cost.worsening, SCORE_DECIMALS),
                "cost": json_number32(cost.cost, SCORE_DECIMALS),
            })
        })
        .collect();
    let chain: Vec<Value> = path.chain.iter().map(params_json).collect();
    let id = path.id.0;
    let parent = path.parent.map(|parent| parent.0);
    let family = family_word(path.family);
    let family_id = path.family.code();
    let label = family_label(path.family);
    let addresses = path.addresses.code();
    let utility = json_number32(path.utility, SCORE_DECIMALS);
    let params = params_json(&path.params);
    let figures = figures_object(&now);
    let changes = changes_object(base, &now);
    let gate = gate_json(run, path);
    let steps: Vec<Value> = path.steps.iter().map(step_json).collect();
    json!({
        "number": number,
        "id": id,
        "parent": parent,
        "move": family,
        "move_id": family_id,
        "label": label,
        "params": params,
        "chain": chain,
        "steps": steps,
        "addresses": addresses,
        "utility": utility,
        "figures": figures,
        "changes": changes,
        "gate": gate,
        "costs": costs,
    })
}

/// One move type of the what-was-tried summary as a JSON object.
fn family_json(family: &FamilyTried) -> Value {
    let mut failures = Map::new();
    for (kind, count) in &family.gate_failures {
        failures.insert(gate_failure_key(*kind).to_string(), Value::from(*count));
    }
    json!({
        "move": family_word(family.family),
        "move_id": family.family.code(),
        "not_tried": family.not_tried.map(not_tried_key),
        "seeds": family.seeds,
        "gate_failures": failures,
        "too_sensitive": family.too_sensitive,
        // Legacy alias for every remaining seed without a path, including unscored seeds.
        "worse": family.worse,
        "other_without_path": family.worse,
        "same_as_earlier": family.same_as_earlier,
        "shown": family.shown,
    })
}

/// What was tried, as a JSON object.
fn tried_json(run: &Run<'_>) -> Value {
    let tried = &run.result.tried;
    let totals = tried_totals(tried);
    let families: Vec<Value> = tried.families.iter().map(family_json).collect();
    json!({
        "families": families,
        "move_types_tried": totals.families,
        "designs_tried": totals.designs,
        "could_not_be_cut": totals.gate,
        "too_sensitive": totals.sensitive,
        // Legacy alias for the residual count, which does not imply a worse score.
        "worse": totals.worse,
        "other_without_path": totals.worse,
        "shown": totals.shown,
        "line": tried_line(&totals),
    })
}

/// The switches of the run as a JSON object.
fn options_json(options: &ExploreOptions) -> Value {
    let block = options.block.map(|block| match block {
        Block::Crown => "crown",
        Block::Pavilion => "pavilion",
        Block::Girdle => "girdle",
    });
    let moves: Option<Vec<&str>> = options
        .families
        .as_ref()
        .map(|families| families.iter().map(|family| family_word(*family)).collect());
    json!({
        "add_facets": options.switches.is_on(Switch::AddFacets),
        "remove_or_merge": options.switches.is_on(Switch::RemoveOrMerge),
        "change_table_and_crown": options.switches.is_on(Switch::ChangeTableAndCrown),
        "keep_outline": options.switches.is_on(Switch::KeepOutline),
        "keep_meet_points": options.switches.is_on(Switch::KeepMeetPoints),
        "block": block,
        "moves": moves,
    })
}

/// The word of a refinement scope.
const fn refine_scope_word(scope: RefineScope) -> &'static str {
    match scope {
        RefineScope::Seed => "seed",
        RefineScope::Blocks => "blocks",
        RefineScope::Stone => "stone",
    }
}

/// The depth of the run's budget, as the keys of the report's header: the steps, the designs
/// carried on after each, and what a probe and a later design may spend.
fn depth_entries(budget: &ExploreBudget) -> Vec<(&'static str, Value)> {
    let carried = budget.steps.saturating_sub(1).min(budget.carry.len());
    let carry: Vec<usize> = budget.carry.iter().take(carried).copied().collect();
    vec![
        ("steps", json!(budget.steps)),
        ("carry", json!(carry)),
        ("probe_per_family", json!(budget.probe_per_family)),
        ("probe_evaluations", json!(budget.probe_evaluations)),
        (
            "refine_scope",
            json!(refine_scope_word(budget.refine_scope)),
        ),
        (
            "later_seeds_per_family",
            json!(budget.later_seeds_per_family),
        ),
        (
            "later_probe_per_design",
            json!(budget.later_probe_per_design),
        ),
        ("later_keep_per_design", json!(budget.later_keep_per_design)),
    ]
}

/// Where the final scoring ran, as one word or `worker:NAME`.
fn scored_on_word(scored_on: &ScoredOn) -> String {
    match scored_on {
        ScoredOn::ThisComputer => "this_computer".to_string(),
        ScoredOn::Worker(name) => format!("worker:{name}"),
    }
}

/// The outcome of each attempt in execution and job order.
fn finalist_batches(result: &pleochroma_cut_core::explore::ExploreResult) -> Vec<Value> {
    result
        .observations
        .finalist_batches
        .iter()
        .map(|batch| {
            let measured = batch
                .statuses
                .iter()
                .filter(|&&status| status == pleochroma::observation::ObservationStatus::Measured)
                .count();
            json!({
                "step": batch.step,
                "scored_on": scored_on_word(&batch.scored_on),
                "measured": measured,
                "expected": batch.statuses.len(),
                "statuses": batch.statuses,
            })
        })
        .collect()
}

/// The JSON report.
pub(super) fn report(run: &Run<'_>) -> String {
    let result = run.result;
    let measured = has_measured_base(result);
    let base_rows = rows(&result.base.figures);
    let eligible_paths = if measured {
        result.paths.as_slice()
    } else {
        &[]
    };
    let paths: Vec<Value> = eligible_paths
        .iter()
        .enumerate()
        .map(|(position, path)| path_json(run, position + 1, path, &base_rows))
        .collect();
    let weaknesses: Vec<Value> = result.weaknesses.iter().map(weakness_json).collect();
    let config = &run.config;
    let (design, file, material) = (run.name, run.file, run.material);
    let lighting = lighting_name(config.lighting);
    let (model_version, rated) = (result.model_version, result.tilt_rating_range_deg);
    let budget = budget_word(run.args.budget);
    let units = config.budget.total_units_for(config.tilt_rating_range_deg);
    let (seed, max_paths) = (config.seed, config.max_paths);
    let options = options_json(&run.args.options);
    let scored_on = measured.then(|| scored_on_word(&result.scored_on));
    let status = result_sentence(result);
    let base = measured.then(|| base_json(run, &base_rows));
    let tried = tried_json(run);
    let mut document = json!({
        "design": design,
        "file": file,
        "material": material,
        "lighting": lighting,
        "model_version": model_version,
        "figure_model": FIGURE_MODEL_VERSION,
        "pattern_model_version": PATTERN_MODEL_VERSION,
        "tilt_rating_range_deg": rated,
        "budget": budget,
        "units_of_optics": units,
        "seed": seed,
        "max_paths": max_paths,
        "options": options,
        "scored_on": scored_on,
        "stopped_early": result.stopped_early,
        "status": status,
        "base": base,
        "observations": {
            "base": result.observations.base,
            "finalist_batches": finalist_batches(result),
        },
        "weaknesses": measured.then_some(weaknesses),
        "paths": paths,
        "tried": tried,
        "written": run.written,
        "notes": run.notes,
    });
    if let Some(map) = document.as_object_mut() {
        for (key, value) in depth_entries(&config.budget) {
            map.insert(key.to_string(), value);
        }
    }
    json_text(&document)
}

/// The design as the run saw it, as a JSON object.
fn base_json(run: &Run<'_>, base_rows: &[Row]) -> Value {
    let base = &run.result.base;
    let floating_rows: Vec<usize> = base.floating.iter().map(|tier| tier + 1).collect();
    let figures = figures_object(base_rows);
    let girdle = girdle_word(base.girdle);
    json!({
        "figures": figures,
        "floating_rows": floating_rows,
        "girdle": girdle,
        "tier_count": base.tier_count,
        "facet_count": base.facet_count,
    })
}

/// A cell of a figure: its value with the row's decimals, empty when it was not measured.
fn cell(value: Option<f64>, decimals: usize) -> String {
    value.map_or_else(String::new, |number| fixed(number, decimals))
}

/// The columns before the figures: the path and the versions of the run.
const LEADING_COLUMNS: [&str; 8] = [
    "path",
    "move",
    "move_id",
    "addresses",
    "utility",
    "model_version",
    "pattern_model_version",
    "tilt_rating_range_deg",
];

/// The CSV report: a header line, a row for the design as it is, then a row for each path. Each
/// figure has a column and a column of its change against the design.
pub(super) fn csv(run: &Run<'_>) -> String {
    let result = run.result;
    let measured = has_measured_base(result);
    let base_rows = rows(&result.base.figures);
    let mut header: Vec<String> = LEADING_COLUMNS.into_iter().map(String::from).collect();
    for row in &base_rows {
        header.push(row.key.to_string());
        header.push(format!("{}_change", row.key));
    }
    header.extend(
        [
            "observation_status",
            "observation_reason",
            "finalist_batches",
            "figure_model",
        ]
        .map(String::from),
    );
    let versions = [
        result.model_version.to_string(),
        PATTERN_MODEL_VERSION.to_string(),
        result.tilt_rating_range_deg.to_string(),
    ];
    let mut text = csv_line(&header);
    let mut line: Vec<String> = vec!["0".to_string()];
    line.extend(std::iter::repeat_n(String::new(), 4));
    line.extend_from_slice(&versions);
    for row in &base_rows {
        line.push(cell(row.value.filter(|_| measured), row.decimals));
        line.push(String::new());
    }
    let base_status = json!(result.observations.base);
    let batches = finalist_batches(result);
    line.extend([
        base_status["status"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        base_status["reason"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        if batches.is_empty() {
            String::new()
        } else {
            json!(batches).to_string()
        },
        FIGURE_MODEL_VERSION.to_string(),
    ]);
    text.push_str(&csv_line(&line));
    let eligible_paths = if measured {
        result.paths.as_slice()
    } else {
        &[]
    };
    for (position, path) in eligible_paths.iter().enumerate() {
        let now = rows(&path.figures);
        let mut line = vec![
            (position + 1).to_string(),
            family_word(path.family).to_string(),
            path.family.code().to_string(),
            path.addresses.code().to_string(),
            fixed(f64::from(path.utility), 4),
        ];
        line.extend_from_slice(&versions);
        for (before, row) in base_rows.iter().zip(&now) {
            line.push(cell(row.value, row.decimals));
            line.push(cell(change(before.value, row.value), row.decimals));
        }
        line.extend(["measured".to_owned(), String::new(), String::new()]);
        line.push(FIGURE_MODEL_VERSION.to_string());
        text.push_str(&csv_line(&line));
    }
    text
}
