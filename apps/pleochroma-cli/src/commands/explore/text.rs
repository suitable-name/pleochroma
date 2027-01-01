//! The text report of `explore`: the header, the weaknesses of the design, one row and one block
//! of figures per path, and what was tried.

use super::{
    Run,
    facts::{
        badges, floating_names, needs_measured_depth, params_text, result_sentence, tried_line,
        tried_totals,
    },
    figures::{GROUPS, Row, rows},
    labels::{
        family_label, gate_failure_label, guarded_label, not_tried_text, region_word, value_key,
        weakness_label,
    },
};
use crate::{
    args::{budget_word, family_word, lighting_name},
    commands::{key_values, list_block},
    format::{Align, count_noun, fixed, table},
};
use pleochroma::{
    color::metrics::{FIGURE_MODEL_VERSION, PATTERN_MODEL_VERSION},
    geometry::meet_solver::Block,
};
use pleochroma_cut_core::explore::{
    ExploreOptions, GateFailureKind, Path, ScoredOn, Switch, Weakness,
};
use pleochroma_editor::explore_view::observations::{
    finalist_coverage_text, has_measured_base, observation_status_text,
};
use std::{collections::BTreeMap, fmt::Write as _};

/// The decimals of a severity or a utility.
const SCORE_DECIMALS: usize = 2;

/// "yes" or "no".
const fn yes_no(on: bool) -> &'static str {
    if on { "yes" } else { "no" }
}

/// The switches of the run in one line.
fn options_line(options: &ExploreOptions) -> String {
    let mut line = format!(
        "add facets {}, remove or merge {}, table and crown {}, keep outline {}, keep meets {}",
        yes_no(options.switches.is_on(Switch::AddFacets)),
        yes_no(options.switches.is_on(Switch::RemoveOrMerge)),
        yes_no(options.switches.is_on(Switch::ChangeTableAndCrown)),
        yes_no(options.switches.is_on(Switch::KeepOutline)),
        yes_no(options.switches.is_on(Switch::KeepMeetPoints)),
    );
    if let Some(block) = options.block {
        let word = match block {
            Block::Crown => "crown",
            Block::Pavilion => "pavilion",
            Block::Girdle => "girdle",
        };
        let _ = write!(line, ", only the {word}");
    }
    line
}

/// The move types a run was restricted to, by the words of `--moves`.
fn moves_line(options: &ExploreOptions) -> String {
    options.families.as_ref().map_or_else(
        || "all that apply".to_string(),
        |families| {
            families
                .iter()
                .map(|family| family_word(*family))
                .collect::<Vec<_>>()
                .join(", ")
        },
    )
}

/// Where the final scoring ran, in words.
fn scored_on_text(scored_on: &ScoredOn) -> String {
    match scored_on {
        ScoredOn::ThisComputer => "this computer".to_string(),
        ScoredOn::Worker(name) => format!("render server {name}"),
    }
}

/// The header block: what was run, on what, and what came of it.
fn header(run: &Run<'_>) -> String {
    let args = run.args;
    let rated = run.result.tilt_rating_range_deg;
    let depth = if run.config.budget.steps > 1 {
        format!(", {} steps", run.config.budget.steps)
    } else {
        String::new()
    };
    let mut block = key_values(&[
        ("Design", format!("{} ({})", run.name, run.file)),
        ("Material", run.material.to_string()),
        (
            "Run",
            format!(
                "{}{depth}, up to {}, seed {}, about {} units of optics",
                budget_word(args.budget),
                count_noun(run.config.max_paths, "path", "paths"),
                run.config.seed,
                run.config
                    .budget
                    .total_units_for(run.config.tilt_rating_range_deg),
            ),
        ),
        ("Moves", moves_line(&args.options)),
        ("Options", options_line(&args.options)),
        ("Rated tilt", format!("to \u{b1}{rated}\u{b0}")),
        ("Light", lighting_name(run.config.lighting).to_string()),
        (
            "Scored on",
            if has_measured_base(run.result) {
                scored_on_text(&run.result.scored_on)
            } else {
                "no finalist scores".to_owned()
            },
        ),
        (
            "Model",
            format!(
                "explore {}, pattern {PATTERN_MODEL_VERSION}",
                run.result.model_version
            ),
        ),
        ("Result", result_sentence(run.result)),
        (
            "Base observation",
            observation_status_text(run.result.observations.base),
        ),
    ]);
    let _ = writeln!(block, "Figure model {FIGURE_MODEL_VERSION}");
    block
}

/// `text` with every line indented by two spaces.
fn indented(text: &str) -> String {
    text.lines().fold(String::new(), |mut all, line| {
        let _ = writeln!(all, "  {line}");
        all
    })
}

/// The figures of the design as the run saw it, a block per group.
fn base_block(run: &Run<'_>) -> String {
    let base = rows(&run.result.base.figures);
    let rated = run.result.tilt_rating_range_deg;
    let mut text = format!(
        "Your design ({}, {}):\n",
        count_noun(run.result.base.tier_count, "tier", "tiers"),
        count_noun(run.result.base.facet_count, "facet", "facets"),
    );
    for group in GROUPS {
        let pairs: Vec<(&str, String)> = base
            .iter()
            .filter(|row| row.group == group)
            .map(|row| (row.label, row.value_text()))
            .collect();
        let _ = writeln!(text, "{}:", group.heading(rated));
        text.push_str(&indented(&key_values(&pairs)));
    }
    text
}

/// One weakness: its name, where, how severe, and the values behind it.
fn weakness_lines(weakness: &Weakness) -> String {
    let mut text = format!(
        "  {:<3} {} ({}), severity {}\n",
        weakness.kind.code(),
        weakness_label(weakness.kind),
        region_word(weakness.region),
        fixed(f64::from(weakness.severity), SCORE_DECIMALS),
    );
    if !weakness.values.is_empty() {
        let values: Vec<String> = weakness
            .values
            .iter()
            .map(|(value, number)| {
                format!(
                    "{} {}",
                    value_key(*value),
                    fixed(f64::from(*number), SCORE_DECIMALS)
                )
            })
            .collect();
        let _ = writeln!(text, "      {}", values.join(", "));
    }
    text
}

/// What the sensing of the design found.
fn weakness_block(run: &Run<'_>) -> String {
    let found = &run.result.weaknesses;
    if found.is_empty() {
        return "Weaknesses: none found.\n".to_string();
    }
    let mut text = format!("Weaknesses ({}):\n", found.len());
    for weakness in found {
        text.push_str(&weakness_lines(weakness));
    }
    text
}

/// The change of the row of `figure_key` in a path against the base, for the summary table.
fn change_of(base: &[Row], path: &[Row], figure_key: &str) -> String {
    let find = |all: &[Row]| all.iter().find(|row| row.key == figure_key).cloned();
    match (find(base), find(path)) {
        (Some(before), Some(now)) => now.change_text(&before),
        _ => "n/a".to_string(),
    }
}

/// The table with one row per path.
fn summary_table(run: &Run<'_>) -> String {
    let base_rows = rows(&run.result.base.figures);
    let table_rows: Vec<Vec<String>> = run
        .result
        .paths
        .iter()
        .enumerate()
        .map(|(position, path)| {
            let path_rows = rows(&path.figures);
            let change = |key: &str| change_of(&base_rows, &path_rows, key);
            vec![
                (position + 1).to_string(),
                family_word(path.family).to_string(),
                path.addresses.code().to_string(),
                fixed(f64::from(path.utility), SCORE_DECIMALS),
                change("table_up_brilliance_pct"),
                change("table_up_windowing_pct"),
                change("rated_tilt_brilliance_pct"),
                change("pattern_center_observer_pct"),
                change("facet_count"),
                if path.gated.floating.is_empty() {
                    "yes".to_string()
                } else {
                    format!("{} float", path.gated.floating.len())
                },
            ]
        })
        .collect();
    let mut aligns = vec![Align::Right, Align::Left, Align::Left];
    aligns.extend([Align::Right; 6]);
    aligns.push(Align::Left);
    table(
        &[
            "Path",
            "Move",
            "Addresses",
            "Utility",
            "Brilliance",
            "Windowing",
            "Rated tilt brilliance",
            "Center reflection",
            "Facets",
            "Meets",
        ],
        &aligns,
        &table_rows,
    )
}

/// The figure table of one path: its value and its change against the base, group by group.
fn figure_table(run: &Run<'_>, path: &Path) -> String {
    let base_rows = rows(&run.result.base.figures);
    let path_rows = rows(&path.figures);
    let rated = run.result.tilt_rating_range_deg;
    let mut shown = Vec::new();
    for group in GROUPS {
        let mut first = true;
        for (before, now) in base_rows
            .iter()
            .zip(&path_rows)
            .filter(|(before, _)| before.group == group)
        {
            shown.push(vec![
                if first {
                    group.heading(rated)
                } else {
                    String::new()
                },
                now.label.to_string(),
                before.value_text(),
                now.value_text(),
                now.change_text(before),
            ]);
            first = false;
        }
    }
    table(
        &["Group", "Figure", "Base", "Path", "Change"],
        &[
            Align::Left,
            Align::Left,
            Align::Right,
            Align::Right,
            Align::Right,
        ],
        &shown,
    )
}

/// The costs of a path in one line.
fn costs_text(path: &Path) -> String {
    if path.costs.is_empty() {
        return "none above their free bands".to_string();
    }
    path.costs
        .iter()
        .map(|cost| {
            format!(
                "{} worse by {} (cost {})",
                guarded_label(cost.figure),
                fixed(f64::from(cost.worsening), SCORE_DECIMALS),
                fixed(f64::from(cost.cost), SCORE_DECIMALS),
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// `facts` with one line for each step of a path of several steps under its "Moves so far" line:
/// the step's number, its move and the utility of the design after it. A path of one step is
/// returned as it is.
fn with_step_lines(facts: &str, path: &Path) -> String {
    if path.steps.len() < 2 {
        return facts.to_string();
    }
    let mut text = String::new();
    for line in facts.lines() {
        text.push_str(line);
        text.push('\n');
        if line.starts_with("Moves so far:") {
            for (position, step) in path.steps.iter().enumerate() {
                let prec = SCORE_DECIMALS;
                let _ = writeln!(
                    text,
                    "  step {}: {}  {:+.prec$}",
                    position + 1,
                    family_label(step.family),
                    step.utility
                );
            }
        }
    }
    text
}

/// The block of one path: what it does, what it costs, how it can be cut and its figures.
fn path_block(run: &Run<'_>, number: usize, path: &Path) -> String {
    let result = run.result;
    let mut text = format!(
        "Path {number}: {} ({}), addresses {} {}\n",
        family_label(path.family),
        path.family.code(),
        path.addresses.code(),
        weakness_label(path.addresses),
    );
    let mut facts = vec![("Parameters", params_text(&path.params))];
    if path.chain.len() > 1 {
        let chain: Vec<&str> = path
            .chain
            .iter()
            .map(|step| family_label(step.family))
            .collect();
        facts.push(("Moves so far", chain.join(", then ")));
    }
    if let Some(parent) = path.parent {
        facts.push(("Explored from", format!("path id {}", parent.0)));
    }
    facts.push(("Badges", badges(path, &result.base).join("; ")));
    let floating = floating_names(path);
    if !floating.is_empty() {
        facts.push(("Without a meet point", floating.join(", ")));
    }
    if needs_measured_depth(path, &result.base) {
        facts.push((
            "Note",
            "this path needs one depth set by measurement".to_string(),
        ));
    }
    facts.push(("Utility", fixed(f64::from(path.utility), SCORE_DECIMALS)));
    facts.push(("Costs", costs_text(path)));
    text.push_str(&indented(&with_step_lines(&key_values(&facts), path)));
    text.push_str(&indented(&figure_table(run, path)));
    text
}

/// The paths: the summary table, then a block for each.
fn paths_block(run: &Run<'_>) -> String {
    if run.result.paths.is_empty() {
        return String::new();
    }
    let mut text = format!(
        "Paths ({}; the figures of the table are changes against your design):\n",
        run.result.paths.len()
    );
    text.push_str(&indented(&summary_table(run)));
    for (position, path) in run.result.paths.iter().enumerate() {
        text.push('\n');
        text.push_str(&path_block(run, position + 1, path));
    }
    text
}

/// What was tried: a row per move type, the gate's failures by kind, and the totals.
fn tried_block(run: &Run<'_>) -> String {
    let tried = &run.result.tried;
    let family_rows: Vec<Vec<String>> = tried
        .families
        .iter()
        .map(|family| {
            vec![
                family_word(family.family).to_string(),
                family.family.code().to_string(),
                family.seeds.to_string(),
                family.gate_failure_count().to_string(),
                family.too_sensitive.to_string(),
                family.worse.to_string(),
                family.shown.to_string(),
                family.not_tried.map_or_else(String::new, |reason| {
                    not_tried_text(reason, family.family).to_string()
                }),
            ]
        })
        .collect();
    let mut text = String::from("What was tried:\n");
    let mut aligns = vec![Align::Left, Align::Left];
    aligns.extend([Align::Right; 5]);
    aligns.push(Align::Left);
    text.push_str(&indented(&table(
        &[
            "Move",
            "Id",
            "Seeds",
            "Not cut",
            "Too sensitive",
            "Other",
            "Shown",
            "Note",
        ],
        &aligns,
        &family_rows,
    )));
    let mut failures: BTreeMap<GateFailureKind, usize> = BTreeMap::new();
    for family in &tried.families {
        for (kind, count) in &family.gate_failures {
            *failures.entry(*kind).or_insert(0) += count;
        }
    }
    if !failures.is_empty() {
        text.push_str("  Why designs could not be cut to meet points:\n");
        for (kind, count) in &failures {
            let _ = writeln!(
                text,
                "    step {}, {}: {count}",
                kind.step(),
                gate_failure_label(*kind)
            );
        }
    }
    let _ = writeln!(text, "  {}", tried_line(&tried_totals(tried)));
    text
}

/// The text report.
pub(super) fn report(run: &Run<'_>) -> String {
    let mut text = header(run);
    if has_measured_base(run.result) {
        text.push('\n');
        text.push_str(&base_block(run));
        text.push('\n');
        text.push_str(&weakness_block(run));
        let paths = paths_block(run);
        if !paths.is_empty() {
            text.push('\n');
            text.push_str(&paths);
        }
        text.push('\n');
        text.push_str(&tried_block(run));
    }
    let coverage: Vec<_> = run
        .result
        .observations
        .finalist_batches
        .iter()
        .map(finalist_coverage_text)
        .collect();
    for block in [
        list_block("Finalist observations", &coverage),
        list_block("Designs written", &run.written),
        list_block("Notes", &run.notes),
    ] {
        if !block.is_empty() {
            text.push('\n');
            text.push_str(&block);
        }
    }
    text
}
