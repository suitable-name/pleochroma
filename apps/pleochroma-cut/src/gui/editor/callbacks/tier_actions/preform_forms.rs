//! Draft validation and the atomic preform edit.

use crate::gui::messages::MessageKind;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{Arc, Mutex, atomic::Ordering},
};

use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::{Design, Edit, PreformShape, PreformSpec};
use pleochroma_editor::slider_ranges::{
    PreformField, SliderSpecData, format_slider_number, preform_spec_data,
};
use slint::{ComponentHandle, SharedString};

use super::{
    FIXED_CYLINDER_PREFORM_SIDES, design_forms::finite_number_field, misc::refresh_after_size_edit,
    tier_form::slider_spec_from,
};
use crate::{
    EditorModel, MainWindow, PreformDrawingModel, SliderModel,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            loading::parse_preform_form,
            native_io::{ask_write_confirm, recovery::ContentRevision, solve_proposal_then},
            state::{EditorState, preform_girdle_label, preform_y_offset_mm_text},
            view::SolidLastSolved,
        },
        show_toast,
        solid_preview::preview_state::SolidPreviewState,
    },
};

/// Answers the Preform tab's sliders (`SliderModel`'s two Preform callbacks): `preform_spec`
/// says whether a field's slider works and gives its range and value, `preform_text` is the
/// number a drag writes into the field. Both are pure functions of their arguments (the
/// Y-offset's range is half the Depth in millimetres, so the Depth and Girdle Width texts
/// come along); the work is done in `pleochroma_editor::slider_ranges`. A slider only fills
/// its field in: "Apply Preform" applies it.
fn setup_preform_slider_callbacks(ui: &MainWindow) {
    let model = ui.global::<SliderModel>();
    model.on_preform_spec(|field, text, depth_text, girdle_diameter_text| {
        let data = PreformField::from_name(&field).map_or_else(SliderSpecData::default, |field| {
            preform_spec_data(field, &text, &depth_text, &girdle_diameter_text)
        });
        slider_spec_from(data)
    });
    model.on_preform_text(|value| format_slider_number(f64::from(value)).into());
}

/// A zero offset has no sign: `-0.0` reads and compares as `0.0`.
const fn unsigned_zero(value: f64) -> f64 {
    if value == 0.0 { 0.0 } else { value }
}

#[derive(Clone, Debug)]
struct PreformDraft {
    shape: Option<PreformSpec>,
    offset_mm: Option<f64>,
}

impl PreformDraft {
    fn parse(
        shape: i32,
        width: &str,
        ratio: &str,
        depth: &str,
        offset: &str,
    ) -> Result<Self, String> {
        let shape = match shape {
            -1 => None,
            0 | 1 => Some(parse_preform_form(
                shape,
                width,
                ratio,
                depth,
                FIXED_CYLINDER_PREFORM_SIDES,
            )?),
            _ => return Err("Choose Block or Cylinder to change the preform shape.".to_owned()),
        };
        let offset_mm = if offset.is_empty() {
            None
        } else {
            Some(unsigned_zero(finite_number_field("Y-offset", offset)?))
        };
        Ok(Self { shape, offset_mm })
    }

    fn proposed(&self, current: &Design) -> (Vec<Edit>, Design) {
        let mut proposed = current.clone();
        let mut edits = Vec::new();
        if let Some(preform) = self
            .shape
            .as_ref()
            .filter(|shape| **shape != current.preform)
        {
            proposed.preform = preform.clone();
            edits.push(Edit::SetPreform {
                preform: preform.clone(),
            });
        }
        (edits, proposed)
    }
}

fn y_offset_from_solve(design: &Design, solved: &[SolvedTier], mm: f64) -> Result<f64, String> {
    let scale = design
        .mm_per_unit_from_solved(solved)
        .ok_or_else(|| "The proposed preform has no usable millimeter scale.".to_owned())?;
    let offset = mm / scale;
    if !offset.is_finite() {
        return Err("Y-offset is outside the usable range.".to_owned());
    }
    Ok(offset)
}

#[derive(PartialEq, Eq)]
struct DraftStamp {
    epoch: u64,
    revision: ContentRevision,
    form: (i32, SharedString, SharedString, SharedString, SharedString),
    pending: bool,
}

impl DraftStamp {
    fn capture(ui: &MainWindow, st: &EditorState) -> Self {
        Self {
            epoch: st.design_epoch.load(Ordering::Relaxed),
            revision: st.content_revision(),
            form: visible_form(ui),
            pending: ui.global::<EditorModel>().get_preform_edit_pending(),
        }
    }
}

#[derive(Clone)]
struct PreformServices {
    state: Rc<RefCell<EditorState>>,
    render_ctx: Arc<Mutex<RenderContext>>,
    preview_state: Arc<SolidPreviewState>,
    solid_last_solved: SolidLastSolved,
    next_apply: Rc<Cell<u64>>,
}

impl PreformServices {
    fn apply(&self, ui: &MainWindow, draft: &PreformDraft) -> bool {
        let state = self.state.borrow();
        let stamp = DraftStamp::capture(ui, &state);
        let (edits, proposed) = draft.proposed(&state.design);
        drop(state);
        let request = self.next_apply.get().wrapping_add(1);
        self.next_apply.set(request);
        let Some(mm) = draft.offset_mm.filter(|&mm| mm != 0.0) else {
            return self.commit(ui, edits, draft.offset_mm.map(|zero| (zero, zero)));
        };
        if proposed.girdle_diameter_mm.is_none() {
            show_toast(
                ui,
                "Set the girdle width before setting a Y-offset in millimeters.",
                MessageKind::Error,
            );
            return false;
        }
        let services = self.clone();
        solve_proposal_then(ui, Arc::new(proposed), move |ui, proposed, solved| {
            if services.next_apply.get() != request || !services.still_current(ui, &stamp) {
                return;
            }
            let converted = solved
                .map_err(|error| {
                    format!("Could not solve the proposed preform to set its Y-offset. {error}")
                })
                .and_then(|solved| y_offset_from_solve(&proposed, &solved, mm));
            match converted {
                Ok(offset) => {
                    services.commit(ui, edits, Some((offset, mm)));
                }
                Err(error) => show_toast(ui, &error, MessageKind::Error),
            }
        });
        false
    }

    fn still_current(&self, ui: &MainWindow, expected: &DraftStamp) -> bool {
        if !crate::gui::editor::drain_pending_edits(ui) {
            return false;
        }
        if *expected == DraftStamp::capture(ui, &self.state.borrow()) {
            return true;
        }
        show_toast(
            ui,
            "The design or preform draft changed. Review it and apply again.",
            MessageKind::Warning,
        );
        false
    }

    fn commit(&self, ui: &MainWindow, edits: Vec<Edit>, offset: Option<(f64, f64)>) -> bool {
        let mut st = self.state.borrow_mut();
        if let Some(edit) = preform_edit(&st.design, edits, offset.map(|(model, _)| model)) {
            if let Err(error) = st.apply(edit) {
                show_toast(ui, &error.to_string(), MessageKind::Error);
                return false;
            }
            ui.global::<EditorModel>().set_preform_edit_pending(false);
            ui.global::<EditorModel>().set_preform_y_typed(false);
            refresh_after_size_edit(
                ui,
                &self.render_ctx,
                &self.preview_state,
                &self.solid_last_solved,
                &st,
            );
        } else {
            ui.global::<EditorModel>().set_preform_edit_pending(false);
            ui.global::<EditorModel>().set_preform_y_typed(false);
        }
        // Written after the refresh, which has no millimeter scale and blanks both.
        if let Some((_, mm)) = offset {
            let model = ui.global::<EditorModel>();
            let text: SharedString = preform_y_offset_mm_text(mm, Some(1.0)).into();
            model.set_applied_preform_y(text.clone());
            model.set_preform_y_offset_mm(text);
            ui.global::<PreformDrawingModel>()
                .set_girdle(preform_girdle_label(mm, Some(1.0)).into());
        }
        true
    }

    fn submit(&self, ui: &MainWindow, draft: Result<PreformDraft, String>) -> bool {
        let draft = match draft {
            Ok(draft) => draft,
            Err(error) => {
                show_toast(ui, &error, MessageKind::Error);
                return false;
            }
        };
        if !crate::gui::editor::drain_pending_edits(ui) {
            return false;
        }
        let state = self.state.borrow();
        let converting =
            draft.shape.is_some() && matches!(state.design.preform.shape, PreformShape::Planes(_));
        let stamp = DraftStamp::capture(ui, &state);
        drop(state);
        if !converting {
            return self.apply(ui, &draft);
        }
        let services = self.clone();
        ask_write_confirm(
            ui,
            "Replace Planned Preform?",
            "This replaces the planned preform's exact planes with the selected shape.".into(),
            "Replace Preform",
            None,
            move |ui| {
                if services.still_current(ui, &stamp) {
                    services.apply(ui, &draft);
                }
            },
        );
        false
    }
}

fn preform_edit(design: &Design, mut edits: Vec<Edit>, offset: Option<f64>) -> Option<Edit> {
    if let Some(y_offset) = offset.map(unsigned_zero)
        && y_offset.to_bits() != unsigned_zero(design.preform_y_offset).to_bits()
    {
        edits.push(Edit::SetPreformYOffset { y_offset });
    }
    (!edits.is_empty()).then_some(Edit::Batch(edits))
}

/// What the cutter sees and typed; an offset nobody typed is a readout and not part of the draft.
fn visible_form(ui: &MainWindow) -> (i32, SharedString, SharedString, SharedString, SharedString) {
    let model = ui.global::<EditorModel>();
    let offset = if model.get_preform_y_typed() {
        model.get_preform_y_offset_mm()
    } else {
        SharedString::default()
    };
    (
        model.get_preform_shape_index(),
        model.get_preform_half_width(),
        model.get_preform_length_over_width(),
        model.get_preform_depth(),
        offset,
    )
}

pub(in crate::gui::editor) fn setup_apply_preform_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    setup_preform_slider_callbacks(ui);
    let services = PreformServices {
        state: Rc::clone(state),
        render_ctx: Arc::clone(render_ctx),
        preview_state: Arc::clone(preview_state),
        solid_last_solved: Arc::clone(solid_last_solved),
        next_apply: Rc::new(Cell::new(0)),
    };
    let weak = ui.as_weak();
    ui.global::<EditorModel>()
        .on_commit_preform(move |shape, width, ratio, depth, offset| {
            weak.upgrade().is_some_and(|ui| {
                services.submit(
                    &ui,
                    PreformDraft::parse(shape, &width, &ratio, &depth, &offset),
                )
            })
        });
}

#[cfg(test)]
mod tests {
    use pleochroma_cut_ui_units::on_ui_thread;

    use super::*;
    use crate::gui::editor::{
        callbacks::test_window::{TestWindow, round_brilliant},
        view::push_preform_y_offset,
    };

    /// A solve that lands fills the untouched offset field: the waiting draft is the same.
    #[test]
    fn a_solve_that_lands_does_not_change_the_waiting_draft() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let model = ui.global::<EditorModel>();
            model.set_preform_half_width("1.9".into());
            model.set_preform_edit_pending(true);

            push_preform_y_offset(&ui, 0.125, None);
            let before = visible_form(&ui);
            push_preform_y_offset(&ui, 0.125, Some(4.0));
            assert_eq!(model.get_preform_y_offset_mm().as_str(), "0.5");
            let after = visible_form(&ui);
            assert_eq!(after, before);
            assert_eq!(before.4.as_str(), "");
            assert_eq!(after.4.as_str(), "");

            model.set_preform_y_typed(true);
            model.set_preform_y_offset_mm("0.7".into());
            let typed = visible_form(&ui);
            assert_eq!(typed.4.as_str(), "0.7");

            model.set_preform_y_offset_mm("0.8".into());
            let again = visible_form(&ui);
            assert_eq!(again.4.as_str(), "0.8");
            assert_ne!(again, typed);
        });
    }

    fn planned() -> PreformSpec {
        let block = PreformSpec::block(1.234_567, 1.12, 0.62);
        PreformSpec::from_planes(block.planes(), "Planned test rough".to_owned()).unwrap()
    }

    #[test]
    fn unchanged_and_offset_only_drafts_preserve_exact_planned_planes() {
        let mut st = EditorState::fresh();
        let planned = planned();
        st.apply(Edit::SetPreform {
            preform: planned.clone(),
        })
        .unwrap();
        st.apply(Edit::SetPreformYOffset {
            y_offset: 0.123_456_789,
        })
        .unwrap();
        let unchanged = PreformDraft::parse(-1, "", "", "", "").unwrap();
        let (edits, _) = unchanged.proposed(&st.design);
        assert!(preform_edit(&st.design, edits, unchanged.offset_mm).is_none());
        let offset_only = PreformDraft::parse(-1, "", "", "", "0").unwrap();
        let (edits, proposed) = offset_only.proposed(&st.design);
        assert_eq!(proposed.preform, planned);
        st.apply(preform_edit(&st.design, edits, offset_only.offset_mm).unwrap())
            .unwrap();
        assert_eq!(st.design.preform, planned);
        assert_eq!(st.design.preform_y_offset.to_bits(), 0.0_f64.to_bits());
        assert!(st.undo().unwrap().is_some());
        assert_eq!(
            st.design.preform_y_offset.to_bits(),
            0.123_456_789_f64.to_bits()
        );
    }

    #[test]
    fn a_negative_zero_offset_is_no_change() {
        let parsed = |text: &str| {
            PreformDraft::parse(-1, "", "", "", text)
                .unwrap()
                .offset_mm
        };
        for text in ["-0", "0", "0 - 0", "-0.0"] {
            assert_eq!(
                parsed(text).map(f64::to_bits),
                Some(0.0_f64.to_bits()),
                "{text}"
            );
        }
        assert_eq!(parsed(""), None);

        let mut design = round_brilliant();
        let typed = parsed("-0");
        for stored in [0.0, -0.0] {
            design.preform_y_offset = stored;
            assert_eq!(preform_edit(&design, Vec::new(), typed), None, "{stored}");
        }
        design.preform_y_offset = 0.3;
        let edit = preform_edit(&design, Vec::new(), typed);
        let Some(Edit::Batch(edits)) = edit else {
            panic!("one batch, not {edit:?}");
        };
        let [Edit::SetPreformYOffset { y_offset }] = edits.as_slice() else {
            panic!("one offset edit, not {edits:?}");
        };
        assert_eq!(y_offset.to_bits(), 0.0_f64.to_bits());
        assert_eq!(preform_edit(&design, Vec::new(), Some(0.3)), None);
        assert_eq!(preform_edit(&design, Vec::new(), None), None);
    }

    #[test]
    fn the_field_shows_a_plain_zero() {
        on_ui_thread(|| {
            for (stored, steps) in [(0.0, 0), (0.3, 1)] {
                let mut design = round_brilliant();
                design.preform_y_offset = stored;
                let w = TestWindow::on(design);
                setup_apply_preform_callback(
                    &w.ui,
                    &w.state,
                    &w.render_ctx,
                    &w.preview_state,
                    &w.solid_last_solved,
                );
                let model = w.ui.global::<EditorModel>();
                model.set_preform_edit_pending(true);
                assert!(model.invoke_commit_preform(
                    -1,
                    "".into(),
                    "".into(),
                    "".into(),
                    "-0".into()
                ));
                let st = w.state.borrow();
                assert_eq!(st.history().len_undo(), steps, "{stored}");
                assert_eq!(st.design.preform_y_offset.to_bits(), 0.0_f64.to_bits());
                assert_eq!(model.get_preform_y_offset_mm().as_str(), "0");
                assert_eq!(model.get_applied_preform_y().as_str(), "0");
                assert!(!model.get_preform_edit_pending());
            }
        });
    }

    /// The window with `design` open and the Preform callbacks wired.
    fn wired(design: Design) -> TestWindow {
        let w = TestWindow::on(design);
        setup_apply_preform_callback(
            &w.ui,
            &w.state,
            &w.render_ctx,
            &w.preview_state,
            &w.solid_last_solved,
        );
        w
    }

    #[test]
    fn the_apply_button_writes_every_value_of_the_form() {
        on_ui_thread(|| {
            let mut design = round_brilliant();
            design.preform = PreformSpec::block(1.5, 1.0, 0.5);
            design.girdle_diameter_mm = None;
            let w = wired(design.clone());
            let model = w.ui.global::<EditorModel>();
            let press = |shape: i32, width: &str, ratio: &str, depth: &str, offset: &str| {
                model.invoke_commit_preform(
                    shape,
                    width.into(),
                    ratio.into(),
                    depth.into(),
                    offset.into(),
                )
            };
            let applied = PreformSpec::block(1.8, 1.1, 0.6);
            let unchanged = || {
                let st = w.state.borrow();
                assert_eq!(st.design.preform, applied);
                assert_eq!(st.design.preform_y_offset.to_bits(), 0.0_f64.to_bits());
                assert_eq!(st.history().len_undo(), 1);
            };

            assert!(press(0, "1.8", "1.1", "0.6", "0"));
            unchanged();

            assert!(!press(0, "x", "1", "0.5", ""));
            let sentence =
                parse_preform_form(0, "x", "1", "0.5", FIXED_CYLINDER_PREFORM_SIDES).unwrap_err();
            assert_eq!(w.message().0, sentence);
            unchanged();

            assert!(!press(-1, "", "", "", "0.3"));
            assert_eq!(
                w.message().0,
                "Set the girdle width before setting a Y-offset in millimeters."
            );
            unchanged();

            w.answer_settle(2);
            let shown = w.message();
            assert!(!press(0, "1.9", "1", "0.5", ""));
            assert_eq!(w.message(), shown);
            unchanged();

            design.preform = planned();
            let w = wired(design);
            let model = w.ui.global::<EditorModel>();
            assert!(!model.invoke_commit_preform(
                0,
                "1.35".into(),
                "1".into(),
                "0.5".into(),
                "".into()
            ));
            assert!(model.get_write_confirm_open());
            assert_eq!(
                model.get_write_confirm_heading().as_str(),
                "Replace Planned Preform?"
            );
            assert_eq!(w.state.borrow().design.preform, planned());
            assert_eq!(w.state.borrow().history().len_undo(), 0);
            crate::gui::window_local::release_all();
        });
    }

    #[test]
    fn unsigned_zero_touches_nothing_else() {
        for zero in [-0.0, 0.0] {
            assert_eq!(unsigned_zero(zero).to_bits(), 0.0_f64.to_bits());
        }
        for value in [-0.25, 1.5, f64::MIN_POSITIVE] {
            assert_eq!(unsigned_zero(value).to_bits(), value.to_bits());
        }
    }

    #[test]
    fn invalid_drafts_are_refused_and_a_confirmed_conversion_is_one_edit() {
        assert!(PreformDraft::parse(2, "1.5", "1", "0.5", "0").is_err());
        assert!(PreformDraft::parse(0, "1.5", "-1", "0.5", "1").is_err());
        assert!(PreformDraft::parse(0, "1.5", "1", "0.5", "1/0").is_err());
        let mut st = EditorState::fresh();
        let planned = planned();
        st.apply(Edit::SetPreform {
            preform: planned.clone(),
        })
        .unwrap();
        st.apply(Edit::SetPreformYOffset { y_offset: 0.3 }).unwrap();
        let draft = PreformDraft::parse(0, "1.25 + 0.1", "1", "0.5", "0").unwrap();
        let (edits, proposed) = draft.proposed(&st.design);
        assert_eq!(proposed.preform, PreformSpec::block(1.35, 1.0, 0.5));
        assert_eq!(st.design.preform, planned);
        st.apply(preform_edit(&st.design, edits, draft.offset_mm).unwrap())
            .unwrap();
        assert_eq!(st.design.preform, proposed.preform);
        assert!(st.undo().unwrap().is_some());
        assert_eq!(st.design.preform, planned);
        assert_eq!(st.design.preform_y_offset.to_bits(), 0.3_f64.to_bits());
    }
}
