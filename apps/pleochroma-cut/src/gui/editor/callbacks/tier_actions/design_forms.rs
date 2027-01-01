//! Design-wide form applies: specific gravity and preform Y-offset, and the step that applies
//! an edit of the design and shows it.

use std::{
    cell::RefCell,
    collections::BTreeSet,
    rc::Rc,
    sync::{Arc, Mutex},
};

use pleochroma_cut_core::Edit;
use pleochroma_editor::loading::eval_number;
use slint::{ComponentHandle, SharedString};

use crate::{
    EditorModel, MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            state::EditorState,
            view::{
                SolidLastSolved, refresh_editor_panel_finish_only, refresh_editor_panel_stale,
                submit_preview_replan,
            },
        },
        solid_preview::preview_state::SolidPreviewState,
    },
};

/// A design-wide number field (the preform Y-offset, the gear index offset): a plain number
/// or arithmetic over numbers (`1.5 - 0.25`, see `pleochroma_editor::loading::eval_number`).
/// `Err` is the toast text: "<label> '<text>' is not a number." for text that is no number,
/// "... cannot be calculated: <reason>." for a broken calculation, and "<label> must be a
/// finite number." for `inf` or `NaN`.
pub(super) fn finite_number_field(label: &str, text: &str) -> Result<f64, String> {
    let value = eval_number(text, None).map_err(|error| error.message(label, text))?;
    if value.is_finite() {
        Ok(value)
    } else {
        Err(format!("{label} must be a finite number."))
    }
}

/// The Preform tab's Specific Gravity Override: one typed value, one undoable
/// [`Edit::SetMaterial`]. The answer is "" or the sentence why not; no message is shown.
pub(in crate::gui::editor) fn setup_commit_specific_gravity_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    let state = Rc::clone(state);
    let render_ctx = Arc::clone(render_ctx);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>()
        .on_commit_specific_gravity(move |text: SharedString| -> SharedString {
            let Some(ui) = ui_weak.upgrade() else {
                return SharedString::default();
            };
            if !crate::gui::editor::drain_queued_edits(&ui) {
                return crate::gui::editor::BUSY_EDIT_TEXT.into();
            }
            let Ok(mut st) = state.try_borrow_mut() else {
                return crate::gui::editor::BUSY_EDIT_TEXT.into();
            };
            let material = match crate::gui::editor::state::parse_yield_form(
                "",
                &text,
                &st.design.material,
            ) {
                Ok((_, material)) => material,
                Err(sentence) => return sentence.into(),
            };
            if material == st.design.material {
                return SharedString::default();
            }
            if let Err(error) = st.apply(Edit::SetMaterial {
                material: Box::new(material),
            }) {
                return error.to_string().into();
            }
            // A density changes neither a plane nor the refractive index: the solve and the
            // picture stay.
            refresh_editor_panel_finish_only(&ui, &render_ctx, &mut st);
            SharedString::default()
        });
}

/// The handles an edit needs to show itself.
#[derive(Clone)]
pub(super) struct EditHandles {
    pub(super) render_ctx: Arc<Mutex<RenderContext>>,
    pub(super) preview_state: Arc<SolidPreviewState>,
    pub(super) solid_last_solved: SolidLastSolved,
}

/// Applies `edit` as one undo step and shows it. A finish-only edit refreshes the panel. Any
/// other edit also sends the design to the picture; `dirty` names the tiers it touched. `Err`
/// is the refusal, and nothing was refreshed. Not for a material edit, whose picture changes
/// although the masts stay.
pub(super) fn apply_and_refresh(
    ui: &MainWindow,
    handles: &EditHandles,
    st: &mut EditorState,
    edit: Edit,
    dirty: &BTreeSet<usize>,
) -> Result<(), String> {
    let keeps_masts = edit.keeps_masts();
    st.apply(edit).map_err(|error| error.to_string())?;
    if keeps_masts {
        refresh_editor_panel_finish_only(ui, &handles.render_ctx, st);
    } else {
        refresh_editor_panel_stale(ui, &handles.render_ctx, st, dirty);
        submit_preview_replan(
            ui,
            &handles.render_ctx,
            &handles.preview_state,
            &handles.solid_last_solved,
            st,
            dirty.clone(),
            false,
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_editor::index_offset::INDEX_OFFSET_ERROR;
    use slint::Model;

    use super::super::setup_design_sheet_callbacks;
    use crate::SolverState;

    use super::*;
    use crate::gui::{
        editor::{
            activity::ActivityRegistry,
            auto_solve,
            callbacks::test_window::{TestWindow, round_brilliant},
        },
        solid_preview::preview_state::LastSolved,
    };

    fn handles(window: &TestWindow) -> EditHandles {
        EditHandles {
            render_ctx: Arc::clone(&window.render_ctx),
            preview_state: Arc::clone(&window.preview_state),
            solid_last_solved: Arc::clone(&window.solid_last_solved),
        }
    }

    /// Files the masts of the window's design as its last solve.
    fn solved(window: &TestWindow) {
        auto_solve::init(
            &window.preview_state,
            &window.solid_last_solved,
            &window.render_ctx,
            &ActivityRegistry::new(&window.ui),
        );
        let st = window.state.borrow();
        let design = st.design.clone();
        let masts = design.solve().expect("the design solves");
        let held = LastSolved::for_design(st.current_generation(), masts, Arc::new(design));
        *window.solid_last_solved.lock().expect("the cache locks") = Some(held);
    }

    #[test]
    fn an_offset_reaches_the_picture_and_a_note_does_not() {
        on_ui_thread(|| {
            let window = TestWindow::on(round_brilliant());
            solved(&window);
            let handles = handles(&window);
            let dirty = BTreeSet::from([0]);
            let apply = |edit: Edit| {
                apply_and_refresh(
                    &window.ui,
                    &handles,
                    &mut window.state.borrow_mut(),
                    edit,
                    &dirty,
                )
            };

            let note = Edit::SetTierNote {
                index: 0,
                note: Some("n".into()),
            };
            assert_eq!(apply(note), Ok(()));
            assert_eq!(window.planned_generation(), 0);

            let offset = Edit::SetCheaterOffset {
                index: 0,
                offset_deg: Some(1.5),
            };
            assert_eq!(apply(offset), Ok(()));
            assert_eq!(window.planned_generation(), 2);
            assert_eq!(window.state.borrow().current_generation(), 2);
            let model = window.ui.global::<EditorModel>();
            assert_eq!(model.get_solve_state(), SolverState::Stale);

            let before = window.state.borrow().design.clone();
            let refused = apply(Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: Some(f64::NAN),
            });
            assert!(
                matches!(&refused, Err(text) if !text.is_empty()),
                "{refused:?}"
            );
            assert!(window.state.borrow().design == before, "nothing changed");
            assert_eq!(window.state.borrow().current_generation(), 2);
            assert_eq!(window.planned_generation(), 2);
            crate::gui::window_local::release_all();
        });
    }

    #[test]
    fn the_changed_tier_is_the_stale_one() {
        on_ui_thread(|| {
            let window = TestWindow::on(round_brilliant());
            solved(&window);
            super::super::setup_tier_annotation_callbacks(
                &window.ui,
                &window.state,
                &window.render_ctx,
                &window.preview_state,
                &window.solid_last_solved,
            );
            let model = window.ui.global::<EditorModel>();
            let generation = || window.state.borrow().current_generation();
            let identity: SharedString = window.state.borrow().tier_form_identity(2).into();
            let offset =
                |text: &str| model.invoke_commit_tier_cheater(identity.clone(), text.into());

            assert_eq!(offset("1.5"), "");
            let rows = model.get_tiers();
            let changed = rows.row_data(2).expect("row 2");
            assert_eq!(changed.mast.as_str(), "-");
            assert_eq!(changed.strategy.as_str(), "not solved");
            let kept = rows.row_data(1).expect("row 1");
            assert!(
                kept.strategy.starts_with("stale ("),
                "{}",
                kept.strategy
            );
            assert_eq!(window.planned_generation(), 1);

            assert_eq!(offset("1.5"), "");
            assert_eq!(generation(), 1, "the same value is no edit");
            assert_eq!(offset("abc"), "Cheater offset 'abc' is not a number.");
            assert_eq!(window.message().0, "");
            assert_eq!((generation(), window.planned_generation()), (1, 1));

            setup_design_sheet_callbacks(
                &window.ui,
                &window.state,
                &window.render_ctx,
                &window.preview_state,
                &window.solid_last_solved,
            );
            let turn = |text: &str| model.invoke_commit_index_offset(text.into()).to_string();
            assert_eq!(turn("0.5"), "");
            assert_eq!(window.planned_generation(), 2);
            assert_eq!(turn("0.5"), "");
            assert_eq!(window.planned_generation(), 2);
            assert_eq!(turn("x"), INDEX_OFFSET_ERROR);
            assert_eq!(window.message().0, "");
            assert_eq!(window.planned_generation(), 2);
            crate::gui::window_local::release_all();
        });
    }

    #[test]
    fn a_new_title_plans_nothing_and_an_offset_does() {
        on_ui_thread(|| {
            let window = TestWindow::on(round_brilliant());
            solved(&window);
            setup_design_sheet_callbacks(
                &window.ui,
                &window.state,
                &window.render_ctx,
                &window.preview_state,
                &window.solid_last_solved,
            );
            let model = window.ui.global::<EditorModel>();
            let rename = |text: &str| model.invoke_commit_design_title(text.into()).to_string();
            let turn = |text: &str| model.invoke_commit_index_offset(text.into()).to_string();
            let generation = || window.state.borrow().current_generation();
            let title = || window.state.borrow().design.meta.headers.first().cloned();
            let steps = || window.state.borrow().history().len_undo();

            assert_eq!(rename("Harness Title"), "");
            assert_eq!(title().as_deref(), Some("Harness Title"));
            assert_eq!(generation(), 1);
            assert_eq!(window.planned_generation(), 0);
            assert_ne!(model.get_solve_state(), SolverState::Stale);
            let cached = window
                .solid_last_solved
                .lock()
                .expect("the cache locks")
                .as_ref()
                .map(|held| held.generation);
            assert_eq!(cached, Some(1));

            assert_eq!(rename("Harness Title"), "");
            assert_eq!(steps(), 1, "unchanged details are no step");

            assert_eq!(turn("0.5"), "");
            assert_eq!((generation(), window.planned_generation()), (2, 2));

            assert_eq!(turn("abc"), INDEX_OFFSET_ERROR);
            assert_eq!(window.message().0, "", "the field shows the sentence");
            assert_eq!(title().as_deref(), Some("Harness Title"));
            crate::gui::window_local::release_all();
        });
    }

    #[test]
    fn a_plain_number_reads_as_before_and_arithmetic_is_worked_out() {
        assert_eq!(finite_number_field("Y-offset", " 1.5 "), Ok(1.5));
        assert_eq!(finite_number_field("Y-offset", "-0.25"), Ok(-0.25));
        let sum = finite_number_field("Y-offset", "1.5 - 0.25").unwrap();
        assert_eq!(sum.to_bits(), 1.25_f64.to_bits());
    }

    #[test]
    fn text_that_is_no_number_keeps_the_old_wording() {
        assert_eq!(
            finite_number_field("Y-offset", " abc "),
            Err("Y-offset 'abc' is not a number.".to_owned())
        );
        assert_eq!(
            finite_number_field("Y-offset", ""),
            Err("Y-offset '' is not a number.".to_owned())
        );
    }

    #[test]
    fn a_value_that_is_not_finite_is_refused() {
        assert_eq!(
            finite_number_field("Y-offset", "inf"),
            Err("Y-offset must be a finite number.".to_owned())
        );
        assert_eq!(
            finite_number_field("Y-offset", "NaN"),
            Err("Y-offset must be a finite number.".to_owned())
        );
    }

    #[test]
    fn a_broken_calculation_says_why_and_names_the_field() {
        let message = finite_number_field("Y-offset", "1 +").unwrap_err();
        assert!(
            message.starts_with("Y-offset '1 +' cannot be calculated:"),
            "{message}"
        );
        // A relation is for a tier's angle only.
        assert!(finite_number_field("Y-offset", "=P1").is_err());
    }
}
