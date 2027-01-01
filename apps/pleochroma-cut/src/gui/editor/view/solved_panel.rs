//! What one solve decides of the editor's panel, as one value: a worker builds it
//! ([`SolvedPanel::of`]) and the window only assigns it ([`push_solved_panel`]). The background
//! solve and the solid preview's plan worker make it with the same function, so the two ways
//! cannot show different things.

use super::{
    panel::push_solved_fields,
    panel_stale::push_warning_counts,
    solved_fields::SolvedFields,
    tier_rows::{RowMarks, push_marked_rows},
};
use crate::{
    EditorModel, EditorTierItem, MainWindow, SolverState,
    bridge::render_thread::RenderContext,
    gui::editor::{
        auto_solve, guide,
        state::{
            push_rows, status_text_and_is_problem_from_solved,
            tier_items_from_solved_with_warnings, yield_report_texts_from_solved,
        },
        verdict,
    },
};
use pleochroma::{geometry::meet_solver::SolvedTier, optics::materials::GemMaterial};
use pleochroma_cut_core::{Design, ManufacturabilityWarning};
use pleochroma_editor::{
    cut_sheet::SheetMaterials,
    view_model::rows::{
        WarningCounts, log_row_index, manufacturability_warnings_counted_with,
        solved_manufacturability_warnings_until,
    },
};
use slint::{ComponentHandle, SharedString};
use std::sync::Arc;

/// The materials a panel was worked out with.
#[derive(Clone, Debug)]
pub struct PanelLook {
    /// The cutter's own materials.
    pub custom: Arc<Vec<GemMaterial>>,
    /// Their specific gravities, by name.
    pub custom_sg: Arc<Vec<(String, f64)>>,
}

impl PanelLook {
    /// The lists `ctx` holds now; nothing is copied.
    #[must_use]
    pub fn of(ctx: &RenderContext) -> Self {
        Self {
            custom: Arc::clone(&ctx.custom_materials),
            custom_sg: Arc::clone(&ctx.custom_material_specific_gravity),
        }
    }

    /// Whether `other` holds the very same two lists.
    #[must_use]
    pub fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.custom, &other.custom) && Arc::ptr_eq(&self.custom_sg, &other.custom_sg)
    }
}

/// Everything the editor's panel shows of one solve. A worker builds it, the window assigns it.
#[derive(Debug)]
pub struct SolvedPanel {
    /// The materials it was worked out with.
    pub look: PanelLook,
    /// The effective refractive index of the design.
    pub n_d: f64,
    /// The rows of the tier table.
    pub tiers: Vec<EditorTierItem>,
    /// The line of the status strip.
    pub status_text: String,
    /// Whether that line tells of a problem.
    pub status_is_problem: bool,
    /// Every finding as `(table row, warning text)`.
    pub warnings: Vec<(usize, String)>,
    /// The counts of the same pass, for the status strip.
    pub warning_counts: WarningCounts,
    /// The full manufacturability pass; `None` while the concave tools are not checked yet.
    pub findings: Option<Arc<Vec<ManufacturabilityWarning>>>,
    /// The volumetric yield, carat weight, specific gravity and preform fit texts.
    pub yield_texts: (String, String, String, String),
    /// The fields of the Preform tab.
    pub fields: Arc<SolvedFields>,
}

/// When the concave tools are checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolCheck {
    /// As part of the panel.
    Now,
    /// After it: a design with concave tiers gets a panel without findings.
    Later,
}

impl SolvedPanel {
    /// The panel of `design` from its masts. It builds the stone's solid, so call it on a
    /// worker. `stopped` is asked before each part (the status, the findings, the rows with the
    /// list, the yield texts and the Preform fields) and before each solid of the checks;
    /// `None` when it said yes.
    #[must_use]
    pub fn of(
        design: &Design,
        solved: &[SolvedTier],
        look: &PanelLook,
        tools: ToolCheck,
        stopped: &dyn Fn() -> bool,
    ) -> Option<Self> {
        #[cfg(feature = "ui-harness")]
        {
            crate::harness_support::note_stone_measured();
            crate::harness_support::note_panel_built();
        }
        if stopped() {
            return None;
        }
        let n_d = design.effective_refractive_index_with(&look.custom);
        let (status_text, status_is_problem) =
            status_text_and_is_problem_from_solved(design, solved);
        let findings = if tools == ToolCheck::Now || design.concave_tiers.is_empty() {
            Some(Arc::new(solved_manufacturability_warnings_until(
                design, solved, stopped,
            )?))
        } else {
            None
        };
        if stopped() {
            return None;
        }
        let known = findings.as_deref().map(Vec::as_slice);
        let (warnings, warning_counts) =
            manufacturability_warnings_counted_with(design, solved, known);
        let tiers = tier_items_from_solved_with_warnings(design, solved, n_d, known);
        if stopped() {
            return None;
        }
        let yield_texts = yield_report_texts_from_solved(
            design,
            solved,
            SheetMaterials {
                custom: &look.custom,
                specific_gravity: &look.custom_sg,
            },
        );
        if stopped() {
            return None;
        }
        Some(Self {
            look: look.clone(),
            n_d,
            tiers,
            status_text,
            status_is_problem,
            warnings,
            warning_counts,
            findings,
            yield_texts,
            fields: Arc::new(SolvedFields::of(design, solved, n_d)),
        })
    }
}

/// Puts `panel`, the panel of `design` with the masts `solved`, on screen under `generation`.
/// Everything is assigned; nothing is worked out.
pub(in crate::gui::editor) fn push_solved_panel(
    ui: &MainWindow,
    design: &Design,
    solved: &[SolvedTier],
    panel: SolvedPanel,
    generation: u64,
) {
    let SolvedPanel {
        look,
        n_d,
        tiers,
        status_text,
        status_is_problem,
        warnings,
        warning_counts,
        findings,
        yield_texts,
        fields,
    } = panel;
    push_marked_rows(ui, &RowMarks::live(ui), tiers);
    let model = ui.global::<EditorModel>();
    model.set_status_text(status_text.into());
    model.set_status_is_problem(status_is_problem);
    model.set_solve_state(if status_is_problem {
        SolverState::Failed
    } else {
        SolverState::Solved
    });
    // Lets the guide's "Solve and check" step see the verdict set above.
    guide::check_design_progress(ui, design);
    push_warning_counts(ui, warning_counts);
    let warning_tiers: Vec<i32> = warnings
        .iter()
        .map(|(index, _)| log_row_index(*index))
        .collect();
    let warning_texts: Vec<SharedString> = warnings
        .into_iter()
        .map(|(_, text)| SharedString::from(text))
        .collect();
    push_rows(
        &model.get_manufacturability_warnings(),
        warning_texts,
        |rows| model.set_manufacturability_warnings(rows),
    );
    push_rows(
        &model.get_manufacturability_warning_tiers(),
        warning_tiers,
        |rows| model.set_manufacturability_warning_tiers(rows),
    );
    let (vol_yield_text, carat_text, sg_used_text, fit_text) = yield_texts;
    model.set_volumetric_yield_text(vol_yield_text.into());
    model.set_carat_weight_text(carat_text.into());
    model.set_specific_gravity_used_text(sg_used_text.into());
    model.set_preform_fit_warning(fit_text.into());
    verdict::on_solved(ui, design, Some(solved), n_d);
    push_solved_fields(ui, design, solved, &fields);
    auto_solve::file_solved_fields(generation, fields);
    if let Some(findings) = &findings {
        // A finish-only edit keeps this solve and reuses these findings.
        super::kept_findings::remember(generation, findings);
    }
    auto_solve::note_panel(generation, look, findings.is_some());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::editor::{
        callbacks::test_window::{TestWindow, round_brilliant},
        state::tier_items_from_solved,
        view::solved_fields::built_here,
    };
    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_editor::{
        material_pick::named_material, view_model::rows::manufacturability_warnings_counted,
    };
    use slint::Model as _;
    use std::{cell::Cell, collections::BTreeSet};

    fn own_look() -> PanelLook {
        PanelLook {
            custom: Arc::new(Vec::new()),
            custom_sg: Arc::new(Vec::new()),
        }
    }

    fn solved_of(design: &Design) -> Vec<SolvedTier> {
        design.solve().expect("it solves")
    }

    /// A sized brilliant in Sapphire, one with a vanished facet, a concave design and one with
    /// an unusable mast list.
    fn designs() -> Vec<(Design, Vec<SolvedTier>)> {
        let mut sapphire = round_brilliant();
        sapphire.girdle_diameter_mm = Some(6.5);
        sapphire.material = named_material(
            &sapphire.material,
            sapphire.meta.refractive_index,
            "Sapphire",
        );
        let mut vanished = round_brilliant();
        vanished.tiers[1].constraint = MeetConstraint::ScaleReference(2.0);
        let concave = Design::concave_fixture();
        let unusable = round_brilliant();
        let mut broken = solved_of(&unusable);
        broken[0].mast = f64::NAN;
        let sapphire_masts = solved_of(&sapphire);
        let vanished_masts = solved_of(&vanished);
        let concave_masts = solved_of(&concave);
        vec![
            (sapphire, sapphire_masts),
            (vanished, vanished_masts),
            (concave, concave_masts),
            (unusable, broken),
        ]
    }

    #[test]
    fn a_panel_says_what_the_single_functions_say() {
        for (design, solved) in designs() {
            let n_d = design.effective_refractive_index_with(&[]);
            let now = SolvedPanel::of(&design, &solved, &own_look(), ToolCheck::Now, &|| false)
                .expect("nothing stops it");
            let later = SolvedPanel::of(&design, &solved, &own_look(), ToolCheck::Later, &|| false)
                .expect("nothing stops it");
            assert_eq!(now.n_d.to_bits(), n_d.to_bits());
            assert_eq!(
                format!("{:?}", now.tiers),
                format!("{:?}", tier_items_from_solved(&design, &solved, n_d))
            );
            let (warnings, counts) = manufacturability_warnings_counted(&design, Some(&solved));
            assert_eq!(now.warnings, warnings);
            assert_eq!(
                format!("{:?}", now.warning_counts),
                format!("{counts:?}")
            );
            assert_eq!(
                (now.status_text.clone(), now.status_is_problem),
                status_text_and_is_problem_from_solved(&design, &solved)
            );
            let materials = SheetMaterials {
                custom: &[],
                specific_gravity: &[],
            };
            assert_eq!(
                now.yield_texts,
                yield_report_texts_from_solved(&design, &solved, materials)
            );
            let fields = SolvedFields::of(&design, &solved, n_d);
            assert_eq!(now.fields.facet_count, fields.facet_count);
            assert_eq!(now.fields.readout.proportions, fields.readout.proportions);
            assert_eq!(
                now.fields.readout.girdle_and_ratios,
                fields.readout.girdle_and_ratios
            );
            assert_eq!(now.fields.readout.preform_mm, fields.readout.preform_mm);
            assert_eq!(
                format!("{:?}", now.fields.cutting_rows),
                format!("{:?}", fields.cutting_rows)
            );

            if design.concave_tiers.is_empty() {
                assert_eq!(format!("{:?}", later.tiers), format!("{:?}", now.tiers));
                assert_eq!(later.warnings, now.warnings);
                assert_eq!(later.findings.is_some(), now.findings.is_some());
            } else {
                assert!(now.findings.is_some());
                assert!(later.findings.is_none());
                assert!(
                    later
                        .warnings
                        .iter()
                        .all(|(_, text)| text.starts_with("(tools not checked yet) ")),
                    "{:?}",
                    later.warnings
                );
            }
        }
    }

    #[test]
    fn a_stopped_panel_is_none() {
        let design = round_brilliant();
        let solved = solved_of(&design);
        let asked = Cell::new(0);
        let run = |stop_at: usize| {
            asked.set(0);
            let panel = SolvedPanel::of(&design, &solved, &own_look(), ToolCheck::Later, &|| {
                asked.set(asked.get() + 1);
                asked.get() == stop_at
            });
            (panel.is_some(), asked.get())
        };
        assert_eq!(run(0), (true, 5));
        for stop_at in 1..=5 {
            assert!(!run(stop_at).0, "{stop_at}");
        }
    }

    #[test]
    fn one_function_shows_a_solve() {
        on_ui_thread(|| {
            let design = round_brilliant();
            let solved = solved_of(&design);
            let w = TestWindow::on(design.clone());
            auto_solve::stash_editor_state(&w.state);
            w.state.borrow_mut().multi_selected = BTreeSet::from([1]);
            let mut panel =
                SolvedPanel::of(&design, &solved, &own_look(), ToolCheck::Now, &|| false)
                    .expect("nothing stops it");
            "given".clone_into(&mut panel.status_text);
            panel.status_is_problem = true;
            "11 %".clone_into(&mut panel.yield_texts.0);
            panel.warnings = vec![(2, "w".to_owned())];
            Arc::get_mut(&mut panel.fields)
                .expect("not shared yet")
                .facet_count = 777;
            let built = built_here();

            push_solved_panel(&w.ui, &design, &solved, panel, 7);

            let model = w.ui.global::<EditorModel>();
            assert_eq!(model.get_status_text(), "given");
            assert!(model.get_status_is_problem());
            assert_eq!(model.get_volumetric_yield_text(), "11 %");
            assert_eq!(model.get_facet_count(), 777);
            let texts: Vec<SharedString> =
                model.get_manufacturability_warnings().iter().collect();
            assert_eq!(texts, ["w"]);
            assert_eq!(model.get_solve_state(), SolverState::Failed);
            let tiers: Vec<i32> = model.get_manufacturability_warning_tiers().iter().collect();
            assert_eq!(tiers, [2]);
            let ticked: Vec<bool> = model
                .get_tiers()
                .iter()
                .map(|row| row.multi_selected)
                .collect();
            assert_eq!(ticked.len(), 8);
            assert!(ticked[1]);
            assert!(auto_solve::solved_fields_of(7).is_some());
            assert!(super::super::kept_findings::of(7).is_some());
            assert_eq!(built_here(), built, "nothing was worked out");
        });
    }
}
