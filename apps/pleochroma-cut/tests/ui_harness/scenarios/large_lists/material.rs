//! Row-write accounting for a real angle edit and a material's refractive index.

use super::{Watched, template_table};
use crate::support::{Ctx, app::pump};
use pleochroma_cut::{EditorModel, EditorTierItem, MainWindow, SolverState, harness_support};
use pleochroma_cut_core::Design;
use slint::{ComponentHandle, Model, ModelRc};
use std::{rc::Rc, time::Duration};

const SOLVE: Duration = Duration::from_secs(60);
const OVERRIDE: f64 = 2.0;
const TEMPLATE_TIERS: [&str; 8] = [
    "Pavilion Main", "Girdle", "Lower Girdle", "Culet", "Upper Girdle", "Crown Main",
    "Star", "Table",
];

/// Fails when an edit writes a tier row it did not change, or when rows are written while idle.
pub(super) fn tier_table_writes(ctx: &mut Ctx<'_>) {
    let Some(ui) = template_table(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let Some(design) = harness_support::editor_design() else {
        ctx.expect(false, "tier-template", "the editor has no design to nudge");
        return;
    };
    let index = design.effective_refractive_index();
    if !ctx.expect(
        design.tiers.iter().map(|tier| tier.name.as_str()).eq(TEMPLATE_TIERS)
            && design.tiers[0].angle_deg.to_bits() == (-41.0_f64).to_bits()
            && design.material.name.as_deref() == Some("Diamond")
            && design.material.refractive_index_override.is_none()
            && (2.4..2.5).contains(&index),
        "tier-template",
        format!("the first template's tiers, material or effective RI differ: {:?}, RI {index}", design.material),
    ) {
        return;
    }

    let tiers = Watched::new(editor.get_tiers());
    editor.set_tiers(ModelRc::from(Rc::clone(&tiers)));
    pump(600);
    tiers.forget();
    if nudge_main(ctx, &ui, &tiers) {
        material_writes(ctx, &ui, &tiers);
    }
    ctx.check_health("tier rows written");
}

fn nudge_main(ctx: &mut Ctx<'_>, ui: &MainWindow, tiers: &Rc<Watched<EditorTierItem>>) -> bool {
    let editor = ui.global::<EditorModel>();
    let Some((epoch, generation)) = harness_support::design_revision() else {
        return ctx.expect(false, "angle-revision", "the template has no live revision");
    };
    editor.invoke_nudge_angle(0, 0.5);
    if !ctx.wait_for("the nudged angle and its solved picture land", SOLVE, || {
        settled(ui, (epoch, generation + 1))
            && harness_support::editor_design().is_some_and(|design| {
                design.tiers[0].angle_deg.to_bits() == (-41.5_f64).to_bits()
            })
            && tiers.rows.row_data(0).is_some_and(|row| row.angle_deg == "41.50")
    }) {
        return false;
    }
    let writes = tiers.writes.borrow().clone();
    let changed = writes.iter().any(|&(row, _)| row == 0)
        && writes.iter().all(|&(_, unchanged)| !unchanged)
        && watched_model_is_live(ui, tiers);
    let judged = ctx.expect(changed, "angle-writes-changed-rows", format!("one nudge: {writes:?}"));
    let idle = writes_stay_idle(ctx, tiers, "angle-then-idle");
    judged && idle
}

fn settled(ui: &MainWindow, revision: (u64, u64)) -> bool {
    let editor = ui.global::<EditorModel>();
    harness_support::design_revision() == Some(revision)
        && harness_support::preview_job_generation() == revision.1
        && harness_support::solved_masts_match_design()
        && !editor.get_solve_running()
        && editor.get_solve_state() == SolverState::Solved
        && harness_support::solid_view_unsettled().is_none()
}

fn watched_model_is_live(ui: &MainWindow, tiers: &Rc<Watched<EditorTierItem>>) -> bool {
    ui.global::<EditorModel>().get_tiers() == ModelRc::from(Rc::clone(tiers))
}

fn writes_stay_idle(ctx: &mut Ctx<'_>, tiers: &Watched<EditorTierItem>, check: &'static str) -> bool {
    tiers.forget();
    pump(800);
    let writes = tiers.writes.borrow();
    ctx.expect(writes.is_empty(), check, format!("idle wrote rows {writes:?}"))
}

/// The template order is known independently of the rows. The pavilion margin is the
/// facet angle less the critical angle; through a crown facet add its refraction bend.
fn projected_rows(design: &Design, baseline: &[EditorTierItem], n: f64) -> Vec<EditorTierItem> {
    let critical = n.recip().asin().to_degrees();
    let pavilion = design.tiers[0].angle_deg.abs();
    baseline.iter().zip(&design.tiers).enumerate().map(|(index, (row, tier))| {
        let mut row = row.clone();
        let angle = tier.angle_deg.abs();
        let (margin, suffix) = match index {
            0 | 2 => (angle - critical, ""),
            4..=6 => {
                let refracted = (angle.to_radians().sin() / n).asin().to_degrees();
                (pavilion + (angle - refracted) - critical, " (est.)")
            }
            _ => {
                row.margin_text = "".into();
                row.risk_level = -1;
                return row;
            }
        };
        row.margin_text = format!("{margin:+.1}°{suffix}").into();
        row.risk_level = if margin < 0.0 { 2 } else { i32::from(margin < 2.0) };
        row
    }).collect()
}

fn material_writes(ctx: &mut Ctx<'_>, ui: &MainWindow, tiers: &Rc<Watched<EditorTierItem>>) {
    let (Some(design), Some(revision)) = (
        harness_support::editor_design(), harness_support::design_revision()
    ) else {
        ctx.expect(false, "material-revision", "the nudged design has no live revision");
        return;
    };
    let baseline: Vec<_> = tiers.rows.iter().collect();
    let starting = projected_rows(&design, &baseline, design.effective_refractive_index());
    if !ctx.expect(
        baseline.len() == TEMPLATE_TIERS.len() && baseline == starting,
        "material-baseline-margins",
        format!("actual {:?}, expected {:?}", margins(&baseline), margins(&starting)),
    ) {
        return;
    }
    let editor = ui.global::<EditorModel>();
    editor.invoke_set_material_from_guess("Diamond".into());
    let idle = writes_stay_idle(ctx, tiers, "same-material-no-writes");
    if !ctx.expect(
        idle && settled(ui, revision) && watched_model_is_live(ui, tiers)
            && harness_support::editor_design().is_some_and(|live| {
                live == design && live.tier_ids_eq(&design)
            }),
        "same-material-no-edit",
        "selecting the stored Diamond must keep the design, revision, and watched rows",
    ) {
        return;
    }

    let expected = projected_rows(&design, &baseline, OVERRIDE);
    let mut expected_design = design;
    expected_design.material.refractive_index_override = Some(OVERRIDE);
    let expected_writes = [(0, false), (2, false), (4, false), (5, false), (6, false)];
    let answer = editor.invoke_commit_ri_override("2.0".into());
    if !ctx.expect(answer.is_empty(), "commit-ri-override", format!("the RI commit returned {answer:?}")) {
        return;
    }
    let completed = ctx.wait_for("the committed RI and its projected tier rows land", SOLVE, || {
        settled(ui, (revision.0, revision.1 + 1))
            && harness_support::editor_design().is_some_and(|live| {
                live == expected_design && live.tier_ids_eq(&expected_design)
                    && live.effective_refractive_index().to_bits() == OVERRIDE.to_bits()
            })
            && tiers.rows.iter().eq(expected.iter().cloned())
    });
    let mut writes = tiers.writes.borrow().clone();
    writes.sort_unstable();
    let visible: Vec<_> = tiers.rows.iter().collect();
    ctx.expect(
        completed && writes == expected_writes && watched_model_is_live(ui, tiers),
        "material-writes-changed-rows",
        format!(
            "RI writes {writes:?} (expected {expected_writes:?}), margins {:?} (expected {:?}), live revision {:?}",
            margins(&visible), margins(&expected), harness_support::design_revision(),
        ),
    );
    writes_stay_idle(ctx, tiers, "material-then-idle");
}

fn margins(rows: &[EditorTierItem]) -> Vec<(&str, i32)> {
    rows.iter().map(|row| (row.margin_text.as_str(), row.risk_level)).collect()
}
