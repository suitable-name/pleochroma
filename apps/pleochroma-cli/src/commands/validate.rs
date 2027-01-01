//! `validate`: the manufacturability warnings and the overall verdict of a design.
//!
//! The verdict is the one the editor's status strip shows (Good, Check or Problem, with the
//! reasons and the fix each reason offers), computed by `pleochroma_editor::verdict` from the
//! same inputs. The measured optics (windowing, extinction, brilliance with the table up) join
//! it only when a material is known: the design names one, or `--material` or `--ri` does.
//! A design that does not solve or close is not an error here: it is a Problem verdict.
//!
//! `validate` applies no fix. A reason's text line names the editor's fix, and for the one
//! reason this program can fix itself (tiers with no meet point) also the command that does
//! (`snap-meets`).
//!
//! The exit code is 4 when the verdict is Problem, 0 otherwise.

use super::{deliver, key_values, list_block, open};
use crate::{
    args::ValidateArgs,
    format::{INDEX_DECIMALS, PERCENT_DECIMALS, fixed, json_number, json_text},
    load::Loaded,
    materials::{Catalogue, resolve_scoring},
    outcome::{CliError, CommandResult, EXIT_OK, EXIT_PROBLEM},
    stone::{Closure, analyze},
};
use pleochroma::color::metrics::FIGURE_MODEL_VERSION;
use pleochroma_cut_core::{AlignedMasts, Design};
use pleochroma_editor::{
    retarget::{
        metrics::{MetricColumn, measure_column_with_finishes},
        plan::tier_display_names,
    },
    solve_policy::design_to_gpu_planes_from_solved,
    verdict::{FixAction, Level, Reason, ReasonKind, SolveFacts, Verdict, evaluate, gather},
};
use serde_json::{Value, json};
use std::fmt::Write as _;

/// What the text line of a reason this program fixes itself adds: the command that fixes it.
/// `None` for every other reason (their fix is the editor's only), and for a meet-point reason
/// that only tells of a lost picked corner, which `snap-meets` does not change.
fn command_line_fix(reason: &Reason) -> Option<&'static str> {
    (reason.kind == ReasonKind::NoMeetPoint
        && matches!(
            reason.fix,
            Some(pleochroma_editor::verdict::FixAction::SnapToMeets)
        ))
    .then_some("From the command line: pleochroma-cli snap-meets.")
}

/// The verdict of a design with what it was judged on.
struct Report {
    verdict: Verdict,
    warnings: Vec<String>,
    optics: Option<MetricColumn>,
    material: Option<String>,
    n_d: f64,
    notes: Vec<String>,
}

/// Judges `loaded`.
///
/// # Errors
///
/// [`CliError`] when `--material` is unknown or the design's own material cannot be found.
fn judge(loaded: &Loaded, catalogue: &Catalogue, args: &ValidateArgs) -> Result<Report, CliError> {
    let design = &loaded.design;
    let analysis = analyze(design);
    let mut notes = loaded.notes.clone();
    let material = &design.material;
    let named = args.material.is_some()
        || material.name.is_some()
        || material.refractive_index_override.is_some();
    let scoring = if named {
        Some(resolve_scoring(design, catalogue, args.material.as_ref())?)
    } else {
        None
    };
    let n_d = if let Some(scoring) = &scoring {
        notes.extend(scoring.note.clone());
        scoring.n_d()
    } else {
        let n_d = design.effective_refractive_index_with(catalogue.custom());
        notes.push(format!(
            "the design names no material, so the optics are not judged and windowing is read \
             at refractive index {}",
            fixed(n_d, INDEX_DECIMALS)
        ));
        n_d
    };
    // A solve that left a tier unplaced has no stone to read: it is judged as not solved.
    let solved = match analysis.closure {
        Closure::NotSolved | Closure::Incomplete(_) => None,
        Closure::Closed | Closure::Unbounded | Closure::Degenerate => analysis.solved.as_deref(),
    };
    let mut inputs = gather(design, solved, n_d, analysis.failure.as_deref());
    if let Closure::Incomplete(reason) = analysis.closure {
        inputs.solve = SolveFacts::Incomplete(reason);
    }
    let optics = match (&scoring, solved) {
        (Some(scoring), Some(solved))
            if analysis.is_closed() && inputs.solve == SolveFacts::Closed =>
        {
            // A mast list that does not fit the design has no stone to measure: no optics.
            AlignedMasts::new(design, solved).and_then(|masts| {
                // Sized by the design's girdle width, like the render.
                let gpu_planes = design_to_gpu_planes_from_solved(design, solved);
                let gem = scoring.sized_gem(design, &gpu_planes);
                let planes = design.planes_from_aligned(&masts);
                // The stone with its concave tools and its frosted facets and girdle (none for
                // a flat polished design), as the Compare window draws it and the status
                // strip's verdict is read off.
                let tools = design.tools_for_scoring(&planes);
                let finishes = design.facet_finishes_from_solved(solved, &gpu_planes);
                measure_column_with_finishes(&planes, &tools, &finishes, &gem)
            })
        }
        _ => None,
    };
    Ok(Report {
        warnings: inputs.warnings.iter().map(ToString::to_string).collect(),
        verdict: evaluate(&inputs.with_optics(optics)),
        optics,
        material: scoring.map(|scoring| scoring.label),
        n_d,
        notes,
    })
}

/// Where a reason points: `row 4: Pavilion Main` (the name the tier table shows: the tier's
/// own name, or its standard code when it has none or an old-style one such as `3`), or just
/// `row 4` for a tier the design lacks.
fn tier_text(design: &Design, tier: usize) -> String {
    match tier_display_names(design).get(tier) {
        Some(name) if !name.trim().is_empty() => format!("row {}: {}", tier + 1, name.trim()),
        _ => format!("row {}", tier + 1),
    }
}

/// One reason as a line of the text report.
fn reason_line(design: &Design, reason: &Reason) -> String {
    let mut line = format!("[{}] {}", reason.level.word(), reason.text);
    if let Some(tier) = reason.tier {
        let _ = write!(line, " ({})", tier_text(design, tier));
    }
    if let Some(fix) = &reason.fix {
        let _ = write!(line, " Fix in the editor: {}.", fix.label());
    }
    if let Some(command) = command_line_fix(reason) {
        line.push(' ');
        line.push_str(command);
    }
    line
}

/// The optics as one line.
fn optics_text(optics: &MetricColumn) -> String {
    format!(
        "windowing {} %, brilliance {} %, extinction {} % (table up, canonical light)",
        fixed(f64::from(optics.windowing_pct), PERCENT_DECIMALS),
        fixed(f64::from(optics.brilliance_pct), PERCENT_DECIMALS),
        fixed(f64::from(optics.extinction_pct), PERCENT_DECIMALS),
    )
}

/// The text report.
fn text_report(loaded: &Loaded, report: &Report) -> String {
    let design = &loaded.design;
    let mut rows = vec![
        ("Design", format!("{} ({})", loaded.name, loaded.file_name)),
        (
            "Material",
            report
                .material
                .clone()
                .unwrap_or_else(|| "none named".to_string()),
        ),
        ("Verdict", report.verdict.level.word().to_string()),
        ("Summary", report.verdict.headline.clone()),
    ];
    if let Some(optics) = &report.optics {
        rows.push(("Optics", optics_text(optics)));
    }
    let mut text = key_values(&rows);
    let _ = writeln!(text, "Figure model {FIGURE_MODEL_VERSION}");
    let reasons: Vec<String> = report
        .verdict
        .reasons
        .iter()
        .map(|reason| reason_line(design, reason))
        .collect();
    for block in [
        list_block("Reasons", &reasons),
        list_block("Warnings", &report.warnings),
        list_block("Notes", &report.notes),
    ] {
        if !block.is_empty() {
            text.push('\n');
            text.push_str(&block);
        }
    }
    text
}

/// One reason as a JSON object.
fn reason_json(design: &Design, reason: &Reason) -> Value {
    json!({
        "level": reason.level.word(),
        "kind": format!("{:?}", reason.kind),
        "text": reason.text,
        "row": reason.tier.map(|tier| tier + 1),
        "tier": reason.tier.and_then(|tier| design.tiers.get(tier)).map(|tier| tier.name.clone()),
        "fix": reason.fix.as_ref().map(FixAction::label),
    })
}

/// The JSON report.
fn json_report(loaded: &Loaded, report: &Report) -> String {
    let design = &loaded.design;
    let reasons: Vec<Value> = report
        .verdict
        .reasons
        .iter()
        .map(|reason| reason_json(design, reason))
        .collect();
    let optics = report.optics.map(|optics| {
        json!({
            "table_up_windowing_pct": json_number(f64::from(optics.windowing_pct), 2),
            "table_up_brilliance_pct": json_number(f64::from(optics.brilliance_pct), 2),
            "table_up_extinction_pct": json_number(f64::from(optics.extinction_pct), 2),
        })
    });
    json_text(&json!({
        "design": loaded.name,
        "file": loaded.file_name,
        "material": report.material,
        "refractive_index": json_number(report.n_d, 4),
        "verdict": report.verdict.level.word(),
        "level": report.verdict.level.code(),
        "headline": report.verdict.headline,
        "reasons": reasons,
        "warnings": report.warnings,
        "optics": optics,
        "figure_model": FIGURE_MODEL_VERSION,
        "notes": report.notes,
    }))
}

/// Runs `validate` on an opened design.
///
/// # Errors
///
/// [`CliError`] when the material cannot be resolved.
fn execute(loaded: &Loaded, catalogue: &Catalogue, args: &ValidateArgs) -> CommandResult {
    let report = judge(loaded, catalogue, args)?;
    let text = if args.json {
        json_report(loaded, &report)
    } else {
        text_report(loaded, &report)
    };
    let exit = if report.verdict.level == Level::Problem {
        EXIT_PROBLEM
    } else {
        EXIT_OK
    };
    Ok(deliver(text, args.out.as_deref()).with_exit(exit))
}

/// Runs `validate`.
///
/// # Errors
///
/// [`CliError`] when the design cannot be opened or its material cannot be resolved. A design
/// that does not solve is not an error: it is the verdict Problem, exit code 4.
pub fn run(args: &ValidateArgs) -> CommandResult {
    let (loaded, catalogue) = open(&args.design, args.db.as_deref())?;
    loaded.with_load_notes(execute(&loaded, &catalogue, args))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{args::MaterialArg, testing};
    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_core::{ConstraintTier, Edit, PreformSpec, ScheduleMeta, TierFrosting};
    use pleochroma_editor::retarget::metrics::{measure_column, measure_column_with_tools};
    use std::path::PathBuf;

    fn args(material: Option<MaterialArg>, json: bool) -> ValidateArgs {
        ValidateArgs {
            design: PathBuf::new(),
            json,
            material,
            out: None,
            db: None,
        }
    }

    /// A design with a lone tier that has nothing to anchor it: it does not solve.
    fn unsolvable() -> Design {
        let tier = ConstraintTier {
            angle_deg: -41.0,
            name: "P1".to_string(),
            indices: vec![12.0, 36.0, 60.0, 84.0],
            constraint: MeetConstraint::MeetExisting,
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        };
        Design::new(
            PreformSpec::block(2.0, 1.0, 4.0),
            ScheduleMeta::standard_round_brilliant(),
            vec![tier],
        )
    }

    fn template_report(material: Option<MaterialArg>) -> Report {
        let loaded = Loaded::in_memory(testing::template(), "round.psdd");
        judge(&loaded, &Catalogue::default(), &args(material, false)).expect("judges")
    }

    #[test]
    fn a_stone_that_closes_is_not_judged_as_unsolved() {
        let report = template_report(Some(MaterialArg::Ri(1.76)));
        assert!(
            report.verdict.reasons.iter().all(|reason| !matches!(
                reason.kind,
                ReasonKind::DoesNotSolve | ReasonKind::NotClosed | ReasonKind::IncompleteSolid
            )),
            "{:?}",
            report.verdict
        );
        assert!(report.optics.is_some(), "a named index measures the optics");
        assert_eq!(report.material.as_deref(), Some("refractive index 1.7600"));
    }

    #[test]
    fn without_a_material_the_optics_are_left_out_and_the_notes_say_so() {
        let mut design = testing::template();
        design.material = pleochroma_cut_core::MaterialSelection::default();
        let loaded = Loaded::in_memory(design, "round.psdd");
        let report = judge(&loaded, &Catalogue::default(), &args(None, false)).expect("judges");
        assert!(report.optics.is_none());
        assert!(report.material.is_none());
        assert!(
            report
                .notes
                .iter()
                .any(|note| note.contains("names no material")),
            "{:?}",
            report.notes
        );
    }

    #[test]
    fn a_design_that_does_not_solve_is_a_problem_with_exit_code_4() {
        let loaded = Loaded::in_memory(unsolvable(), "lonely.psdd");
        let outcome = execute(
            &loaded,
            &Catalogue::default(),
            &args(Some(MaterialArg::Ri(1.76)), false),
        )
        .expect("a verdict, not an error");
        assert_eq!(outcome.exit, EXIT_PROBLEM, "{}", outcome.stdout);
        assert!(
            outcome.stdout.contains("Verdict:   Problem"),
            "{}",
            outcome.stdout
        );
        assert!(outcome.stdout.contains("Reasons ("), "{}", outcome.stdout);
        assert_eq!(outcome.stderr, "");
    }

    #[test]
    fn the_json_verdict_matches_the_exit_code() {
        let loaded = Loaded::in_memory(unsolvable(), "lonely.psdd");
        let outcome = execute(
            &loaded,
            &Catalogue::default(),
            &args(Some(MaterialArg::Ri(1.76)), true),
        )
        .expect("a verdict");
        let value: Value = serde_json::from_str(&outcome.stdout).expect("valid JSON");
        assert_eq!(value["verdict"], "Problem");
        assert_eq!(value["level"], 2);
        assert_eq!(outcome.exit, EXIT_PROBLEM);
        let reasons = value["reasons"].as_array().expect("reasons");
        assert_ne!(reasons.len(), 0);
        assert!(reasons[0]["text"].is_string());
        assert!(value["optics"].is_null());
    }

    /// Fails when the verdict does not name the figure model of its optics.
    #[test]
    fn the_json_names_the_figure_model() {
        let loaded = Loaded::in_memory(unsolvable(), "lonely.psdd");
        let ri = Some(MaterialArg::Ri(1.76));
        let json =
            execute(&loaded, &Catalogue::default(), &args(ri.clone(), true)).expect("a verdict");
        let value: Value = serde_json::from_str(&json.stdout).expect("valid JSON");
        assert_eq!(value["figure_model"], 2);
        let text = execute(&loaded, &Catalogue::default(), &args(ri, false)).expect("a verdict");
        assert!(
            text.stdout.contains("\nFigure model 2\n"),
            "{}",
            text.stdout
        );
    }

    #[test]
    fn the_exit_code_follows_the_verdict_level() {
        let loaded = Loaded::in_memory(testing::template(), "round.psdd");
        let outcome = execute(
            &loaded,
            &Catalogue::default(),
            &args(Some(MaterialArg::Ri(1.76)), true),
        )
        .expect("a verdict");
        let value: Value = serde_json::from_str(&outcome.stdout).expect("valid JSON");
        let problem = value["level"] == 2;
        assert_eq!(outcome.exit == EXIT_PROBLEM, problem, "{}", outcome.stdout);
        assert!(value["optics"]["table_up_brilliance_pct"].is_number());
    }

    #[test]
    fn reasons_name_their_row_and_their_fix() {
        let design = testing::template();
        let reason = Reason {
            kind: ReasonKind::OffGear,
            level: Level::Check,
            text: "Some positions are between gear teeth.".to_string(),
            tier: Some(2),
            fix: Some(FixAction::SnapToTeeth { tier: 2 }),
            confirm: None,
        };
        let line = reason_line(&design, &reason);
        assert!(
            line.starts_with("[Check] Some positions are between gear teeth. (row 3"),
            "{line}"
        );
        assert!(
            line.ends_with("Fix in the editor: Snap to Teeth."),
            "{line}"
        );
    }

    /// `validate` cannot apply a fix, so a reason with no meet point whose tiers can snap also
    /// names the command that can; one with nothing to snap (only a lost pick) does not, and no
    /// other reason does.
    #[test]
    fn a_reason_with_no_meet_point_names_the_command_that_snaps_it() {
        let design = testing::template();
        let reason = Reason {
            kind: ReasonKind::NoMeetPoint,
            level: Level::Check,
            text: "1 tier has no meet point: P2 (0.12 mm off). A cutter has to set its depth by \
                   measurement."
                .to_string(),
            tier: Some(2),
            fix: Some(pleochroma_editor::verdict::FixAction::SnapToMeets),
            confirm: None,
        };
        let line = reason_line(&design, &reason);
        assert!(
            line.starts_with("[Check] 1 tier has no meet point: P2 (0.12 mm off)."),
            "{line}"
        );
        assert!(
            line.ends_with(" From the command line: pleochroma-cli snap-meets."),
            "{line}"
        );
        let unsnappable = Reason {
            fix: None,
            ..reason.clone()
        };
        assert!(
            !reason_line(&design, &unsnappable).contains("pleochroma-cli"),
            "a reason with nothing to snap names no command"
        );
        let gear = Reason {
            kind: ReasonKind::OffGear,
            ..reason
        };
        assert!(
            !reason_line(&design, &gear).contains("pleochroma-cli"),
            "only the meet reason names a command"
        );
    }

    #[test]
    fn a_reason_names_an_old_style_tier_by_its_standard_code() {
        let mut design = testing::brilliant_at_172();
        let tier = design
            .tier_position_by_name("Pavilion Main")
            .expect("the standard brilliant has a Pavilion Main");
        let named = tier_text(&design, tier);
        assert_eq!(named, format!("row {}: Pavilion Main", tier + 1));

        design.tiers[tier].name = "3".to_string();
        let code = pleochroma_cut_core::compute_tier_labels(&design.tiers)[tier]
            .code
            .clone();
        let coded = tier_text(&design, tier);
        assert_eq!(coded, format!("row {}: {code}", tier + 1));
        assert!(!coded.ends_with(": 3"), "{coded}");
        assert_eq!(tier_text(&design, 999), "row 1000");
    }

    #[test]
    fn end_to_end_validate_writes_a_report_file_and_keeps_the_verdict_exit() {
        let input = testing::write_design("validate-e2e.psdd", &testing::template());
        let target = testing::temp_path("validate-e2e.json")
            .to_string_lossy()
            .into_owned();
        let outcome = testing::run(&[
            "validate", &input, "--ri", "1.76", "--json", "--out", &target,
        ]);
        assert!(
            outcome.exit == EXIT_OK || outcome.exit == EXIT_PROBLEM,
            "{} {}",
            outcome.exit,
            outcome.stderr
        );
        let text = testing::file_text(&outcome, &target).expect("the report is written");
        let value: Value = serde_json::from_str(text).expect("valid JSON");
        assert!(value["headline"].is_string());
        assert_eq!(outcome.stdout, "");
    }

    /// The optics of a design with concave tiers are those of the stone with its tools, not of
    /// its flat shell; a design without them is measured on its planes alone.
    #[test]
    fn the_optics_of_a_concave_design_are_those_of_the_stone_with_its_tools() {
        let ri = || Some(MaterialArg::Ri(1.76));
        let design = testing::concave();
        let loaded = Loaded::in_memory(design.clone(), "concave.psdd");
        let report = judge(&loaded, &Catalogue::default(), &args(ri(), false)).expect("judges");
        let optics = report.optics.expect("a named index measures the optics");

        let solved = design.solve().expect("the fixture pins every mast");
        let planes = design.planes_from_solved(&solved);
        let tools = design.tools_for_scoring(&planes);
        assert!(!tools.is_empty(), "the fixture carves");
        let scoring =
            resolve_scoring(&design, &Catalogue::default(), ri().as_ref()).expect("scoring");
        let gem = scoring.sized_gem(&design, &design_to_gpu_planes_from_solved(&design, &solved));
        let carved =
            measure_column_with_tools(&planes, &tools, &gem).expect("the carved stone measures");
        let shell = measure_column(&planes, &gem).expect("the shell measures");
        assert_eq!(optics, carved);
        assert_ne!(optics, shell, "the grooves and dimples change the optics");

        // Without concave tiers the column is the planes-only one.
        let flat = Loaded::in_memory(testing::concave_shell(), "shell.psdd");
        let flat_report = judge(&flat, &Catalogue::default(), &args(ri(), false)).expect("judges");
        assert_eq!(flat_report.optics, Some(shell));
    }

    /// The optics of a frosted design are those of the frosted stone: they differ from its
    /// polished twin's, and equal the column measured with the design's own finishes.
    #[test]
    fn the_optics_of_a_frosted_design_are_those_of_the_frosted_stone() {
        let ri = || Some(MaterialArg::Ri(1.76));
        let polished = testing::template();
        let mut frosted = polished.clone();
        for index in 0..frosted.tiers.len() {
            frosted
                .apply_edit(Edit::SetTierFrosting {
                    index,
                    frosting: Some(TierFrosting::Tier),
                })
                .expect("the tier exists");
        }
        let optics_of = |design: &Design| {
            let loaded = Loaded::in_memory(design.clone(), "frosted.psdd");
            judge(&loaded, &Catalogue::default(), &args(ri(), false))
                .expect("judges")
                .optics
                .expect("a named index measures the optics")
        };
        let polished_optics = optics_of(&polished);
        let frosted_optics = optics_of(&frosted);
        assert_ne!(polished_optics, frosted_optics);

        let solved = frosted.solve().expect("the template solves");
        let planes = frosted.planes_from_solved(&solved);
        let gpu = design_to_gpu_planes_from_solved(&frosted, &solved);
        let finishes = frosted.facet_finishes_from_solved(&solved, &gpu);
        let scoring =
            resolve_scoring(&frosted, &Catalogue::default(), ri().as_ref()).expect("scoring");
        let gem = scoring.sized_gem(&frosted, &gpu);
        assert_eq!(
            Some(frosted_optics),
            measure_column_with_finishes(
                &planes,
                &frosted.tools_for_scoring(&planes),
                &finishes,
                &gem
            )
        );
        // A polished design is the plain column it always was.
        assert_eq!(
            Some(polished_optics),
            measure_column(
                &polished.planes_from_solved(&polished.solve().expect("solves")),
                &scoring.sized_gem(&polished, &gpu)
            )
        );
    }

    #[test]
    fn end_to_end_validate_reports_the_optics_of_the_carved_stone() {
        let carved = testing::write_design("validate-e2e-concave.psdd", &testing::concave());
        let shell = testing::write_design("validate-e2e-shell.psdd", &testing::concave_shell());
        let optics = |input: &str| -> Value {
            let outcome = testing::run(&["validate", input, "--ri", "1.76", "--json"]);
            assert!(
                outcome.exit == EXIT_OK || outcome.exit == EXIT_PROBLEM,
                "{} {}",
                outcome.exit,
                outcome.stderr
            );
            let value: Value = serde_json::from_str(&outcome.stdout).expect("valid JSON");
            value["optics"].clone()
        };
        assert!(optics(&carved).is_object());
        assert_ne!(optics(&carved), optics(&shell));
    }
}
