//! The tier table's and the Tier form's few callbacks that need Rust beyond the design edits
//! in `EditorModel` (`ui/models/tier_table.slint`, `TierTableModel`).
//!
//! Three of them read a number a cutter typed the way every other number field does: a plain
//! number or a small calculation (`0.5+0.25`, `96/4`), with a plain-English toast when it cannot
//! be read (`pleochroma_editor::loading::eval_number`). Slint's own `to-float` reads neither
//! calculations nor a decimal comma, and silently turns anything else into 0.
//!
//! - `offset_selected` -- the multi-select bar's Offset box: moves every ticked tier, and
//!   nothing else.
//! - `add_facet` -- the Tier form's "+ Add" box.
//! - `rotate_tier` -- the Tier form's Rotate buttons.
//! - `explain_concave_angle` -- F2 on a concave tier: says where its angle is set.
//! - `mirror_refusal` -- why the Steps / Mirror panel's Mirror button is off for a row.
//!
//! All three hand the number to the edit itself, as it was read.

use crate::gui::messages::MessageKind;
use crate::{
    MainWindow, TierTableModel,
    gui::{
        editor::{
            BUSY_EDIT_TEXT,
            callbacks::{TierEditPorts, add_facet, offset_tiers, rotate_tier},
            drain_pending_edits,
            state::push_multi_selected_count,
        },
        show_toast,
    },
};
use pleochroma_editor::{EditorSession, loading::eval_number};
use slint::ComponentHandle;
use std::collections::BTreeSet;

/// What F2 on a concave tier says.
const CONCAVE_ANGLE_TEXT: &str =
    "The angle of a concave tier is set in its form, in the Tier tab of the inspector.";

/// Narrows a UI value to the `f32` the Slint models hold.
fn to_f32(value: f64) -> f32 {
    pleochroma::cast::f64_to_f32(value)
}

/// Reads the number or calculation in a field called `label`. `Err` is the toast text: a blank
/// field asks for a number, text that is no number gets the usual "... is not a number.", a
/// calculation that cannot be done says why, and `inf` or `NaN` is refused.
fn read_number(label: &str, text: &str) -> Result<f64, String> {
    if text.trim().is_empty() {
        return Err(format!(
            "{label} is empty -- type a number or a calculation."
        ));
    }
    let value = eval_number(text, None).map_err(|error| error.message(label, text))?;
    if !value.is_finite() {
        return Err(format!("{label} must be a finite number."));
    }
    if !to_f32(value).is_finite() {
        return Err(format!("{label} is outside the editor's numeric range."));
    }
    Ok(value)
}

/// The signed tooth count a Rotate button asks for: `direction` 1 moves the facets to higher
/// index numbers, -1 to lower ones.
fn signed_teeth(teeth: f64, direction: i32) -> f64 {
    if direction < 0 { -teeth } else { teeth }
}

/// The ticked rows Offset moves, or `None` with fewer than two: the bar offers it for a group only.
fn offset_group(ticked: &BTreeSet<usize>) -> Option<Vec<usize>> {
    (ticked.len() > 1).then(|| ticked.iter().copied().collect())
}

/// What the Offset button does: moves the ticked group by the degrees typed in `text`. `false`
/// after a message.
fn offset_ticked(ui: &MainWindow, ports: &TierEditPorts, text: &str) -> bool {
    if !drain_pending_edits(ui) {
        return false;
    }
    let Ok(ticked) = ports.state.try_borrow().map(|st| st.multi_selected.clone()) else {
        show_toast(ui, BUSY_EDIT_TEXT, MessageKind::Warning);
        return false;
    };
    let Some(group) = offset_group(&ticked) else {
        show_toast(
            ui,
            "Tick two or more tiers first, then press Offset.",
            MessageKind::Info,
        );
        // The bar can still show an older count: correct it, so that it goes.
        push_multi_selected_count(ui, ticked.len());
        return false;
    };
    match read_number("Offset", text) {
        Ok(degrees) => offset_tiers(ui, ports, &group, degrees),
        Err(message) => {
            show_toast(ui, &message, MessageKind::Error);
            false
        }
    }
}

/// Why the tier in table row `row` cannot be mirrored to the other block, "" when it can. A
/// negative row is no tier at all.
pub(in crate::gui::editor) fn mirror_refusal_at(session: &EditorSession, row: i32) -> String {
    usize::try_from(row).map_or_else(
        |_| "Select a tier in the tier table first.".to_owned(),
        |row| session.mirror_refusal(row).unwrap_or_default(),
    )
}

/// Registers `TierTableModel`'s callbacks. Called once from `setup_editor_callbacks`.
///
/// `ports.state` is the editor state the other callbacks hold: the Offset group is read from
/// `EditorState::multi_selected`, the set the tier list's nudges move, and not from the rows'
/// `multi_selected` flags, which are only the marks of the last push of the rows.
pub(in crate::gui::editor) fn setup_tier_table_model(ui: &MainWindow, ports: &TierEditPorts) {
    let model = ui.global::<TierTableModel>();

    model.on_offset_selected({
        let ui_weak = ui.as_weak();
        let ports = ports.clone();
        move |text| {
            ui_weak
                .upgrade()
                .is_some_and(|ui| offset_ticked(&ui, &ports, &text))
        }
    });

    model.on_add_facet({
        let ui_weak = ui.as_weak();
        let ports = ports.clone();
        move |tier, text| {
            let Some(ui) = ui_weak.upgrade() else {
                return false;
            };
            match read_number("Position", &text) {
                Ok(position) => add_facet(&ui, &ports, tier, position),
                Err(message) => {
                    show_toast(&ui, &message, MessageKind::Error);
                    false
                }
            }
        }
    });

    model.on_rotate_tier({
        let ui_weak = ui.as_weak();
        let ports = ports.clone();
        move |tier, text, direction| {
            let Some(ui) = ui_weak.upgrade() else {
                return false;
            };
            match read_number("Teeth", &text) {
                Ok(teeth) => rotate_tier(&ui, &ports, tier, signed_teeth(teeth, direction)),
                Err(message) => {
                    show_toast(&ui, &message, MessageKind::Error);
                    false
                }
            }
        }
    });

    // The second argument only makes the binding ask again after an edit. A held state answers
    // "": the press says the reason then.
    model.on_mirror_refusal({
        let state = std::rc::Rc::clone(&ports.state);
        move |row, _| {
            state
                .try_borrow()
                .map_or_else(|_| "".into(), |st| mirror_refusal_at(&st, row).into())
        }
    });

    model.on_explain_concave_angle({
        let ui_weak = ui.as_weak();
        move || {
            if let Some(ui) = ui_weak.upgrade() {
                show_toast(&ui, CONCAVE_ANGLE_TEXT, MessageKind::Info);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        EditorModel, MessageModel,
        bridge::render_thread::RenderContext,
        gui::{
            editor::{
                callbacks::test_window::{TestWindow, round_brilliant},
                state::EditorState,
            },
            solid_preview::preview_state::{NullSink, SolidPreviewState},
        },
    };
    use pleochroma_cut_core::History;
    use pleochroma_editor::{
        EditorSession,
        guide::{lesson_start_spec, tier_position},
    };
    use std::{
        cell::RefCell,
        rc::Rc,
        sync::{Arc, Mutex},
    };

    #[test]
    fn the_concave_angle_message_names_the_place() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            crate::gui::messages::install(&ui);
            let state = Rc::new(RefCell::new(EditorState::fresh()));
            let ports = TierEditPorts::new(
                &state,
                &Arc::new(Mutex::new(RenderContext::default())),
                &SolidPreviewState::new(Arc::new(NullSink)),
                &Arc::new(Mutex::new(None)),
            );
            setup_tier_table_model(&ui, &ports);
            ui.global::<TierTableModel>().invoke_explain_concave_angle();
            let message = ui.global::<MessageModel>();
            assert_eq!(
                message.get_text().as_str(),
                "The angle of a concave tier is set in its form, in the Tier tab of the inspector."
            );
            assert_eq!(message.get_kind().as_str(), MessageKind::Info.as_slint());
        });
    }

    #[test]
    fn the_reason_for_a_row_number() {
        let mut fresh = EditorState::fresh();
        fresh.session.design = pleochroma_cut_core::Design::concave_fixture();
        let no_row = "Select a tier in the tier table first.";
        let girdle = "G1 is a girdle tier, so it has no other block to mirror to.";
        let flat = "Only a flat tier can be mirrored to the other block.";
        for (row, expected) in [(-1, no_row), (0, girdle), (3, ""), (5, flat), (7, flat)] {
            assert_eq!(mirror_refusal_at(&fresh.session, row), expected, "row {row}");
        }

        pleochroma_cut_ui_units::on_ui_thread(move || {
            let ui = MainWindow::new().expect("the window is built");
            let mut held = EditorState::fresh();
            held.session.design = pleochroma_cut_core::Design::concave_fixture();
            let state = Rc::new(RefCell::new(held));
            let ports = TierEditPorts::new(
                &state,
                &Arc::new(Mutex::new(RenderContext::default())),
                &SolidPreviewState::new(Arc::new(NullSink)),
                &Arc::new(Mutex::new(None)),
            );
            setup_tier_table_model(&ui, &ports);
            let model = ui.global::<TierTableModel>();
            let asked = |row| model.invoke_mirror_refusal(row, "".into()).to_string();
            assert_eq!(asked(-1), no_row);
            assert_eq!(asked(3), "");
            let guard = state.borrow_mut();
            assert_eq!(asked(-1), "");
            drop(guard);
        });
    }

    #[test]
    fn finite_f64_values_that_narrow_to_infinity_are_refused() {
        assert!(read_number("Position", "1e40").is_err());
        assert!(read_number("Teeth", "-1e40").is_err());
        assert_eq!(
            read_number("Position", "12+0.1").unwrap().to_bits(),
            12.1_f64.to_bits()
        );
    }

    #[test]
    fn a_plain_number_is_read_as_it_is() {
        assert_eq!(read_number("Offset", "0.5"), Ok(0.5));
        assert_eq!(read_number("Offset", "  -2 "), Ok(-2.0));
    }

    #[test]
    fn a_calculation_is_worked_out() {
        assert_eq!(read_number("Offset", "0.5+0.25"), Ok(0.75));
        assert_eq!(read_number("Position", "96/4"), Ok(24.0));
        assert_eq!(read_number("Teeth", "(2 + 1) * 2"), Ok(6.0));
    }

    #[test]
    fn a_blank_field_asks_for_a_number() {
        let message = read_number("Position", "   ").unwrap_err();
        assert_eq!(
            message,
            "Position is empty -- type a number or a calculation."
        );
    }

    #[test]
    fn text_that_is_no_number_gets_the_usual_message() {
        assert_eq!(
            read_number("Offset", "abc"),
            Err("Offset 'abc' is not a number.".to_string())
        );
    }

    #[test]
    fn a_broken_calculation_says_why() {
        let message = read_number("Offset", "1/0").unwrap_err();
        assert!(
            message.starts_with("Offset '1/0' cannot be calculated: "),
            "{message}"
        );
        let message = read_number("Offset", "(1+2").unwrap_err();
        assert!(
            message.starts_with("Offset '(1+2' cannot be calculated: "),
            "{message}"
        );
    }

    #[test]
    fn infinity_and_nan_are_refused() {
        assert_eq!(
            read_number("Teeth", "inf"),
            Err("Teeth must be a finite number.".to_string())
        );
        assert_eq!(
            read_number("Teeth", "NaN"),
            Err("Teeth must be a finite number.".to_string())
        );
    }

    #[test]
    fn offset_needs_a_group() {
        assert_eq!(offset_group(&BTreeSet::new()), None);
        assert_eq!(offset_group(&BTreeSet::from([4])), None);
        assert_eq!(offset_group(&BTreeSet::from([2, 1])), Some(vec![1, 2]));
        assert_eq!(
            offset_group(&BTreeSet::from([0, 3, 7])),
            Some(vec![0, 3, 7])
        );
    }

    /// The standard round brilliant in a window with the table's callbacks wired.
    fn table_on(ui: &MainWindow) -> (Rc<RefCell<EditorState>>, TierEditPorts) {
        let state =
            EditorState::fresh_from_template(lesson_start_spec(1), 1).expect("the round brilliant");
        let state = Rc::new(RefCell::new(state));
        let ports = TierEditPorts::new(
            &state,
            &Arc::new(Mutex::new(RenderContext::default())),
            &SolidPreviewState::new(Arc::new(NullSink)),
            &Arc::new(Mutex::new(None)),
        );
        setup_tier_table_model(ui, &ports);
        (state, ports)
    }

    /// The row of the tier called `name`.
    fn tier_row(state: &Rc<RefCell<EditorState>>, name: &str) -> usize {
        tier_position(&state.borrow().design, name).expect(name)
    }

    /// The rows of the crown main (34.5 degrees) and the pavilion main (-41 degrees).
    fn main_rows(state: &Rc<RefCell<EditorState>>) -> (usize, usize) {
        (
            tier_row(state, "Crown Main"),
            tier_row(state, "Pavilion Main"),
        )
    }

    fn angle_of(state: &Rc<RefCell<EditorState>>, row: usize) -> f64 {
        state.borrow().design.tiers[row].angle_deg
    }

    fn indices_of(state: &Rc<RefCell<EditorState>>, row: usize) -> Vec<u64> {
        state.borrow().design.tiers[row]
            .indices
            .iter()
            .map(|index| index.to_bits())
            .collect()
    }

    #[test]
    fn two_offsets_move_at_once_and_need_two_undos() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let (state, _ports) = table_on(&ui);
            let (crown, pavilion) = main_rows(&state);
            state.borrow_mut().multi_selected = BTreeSet::from([crown, pavilion]);
            let table = ui.global::<TierTableModel>();
            let near = |row, want: f64| (angle_of(&state, row) - want).abs() < 1e-9;

            assert!(table.invoke_offset_selected("0.5".into()));
            assert!(near(crown, 35.0) && near(pavilion, -41.5));
            assert!(table.invoke_offset_selected("-0.2".into()));
            assert!(state.borrow_mut().undo().expect("the step is undone").is_some());
            assert!(near(crown, 35.0) && near(pavilion, -41.5));
            assert_eq!(state.borrow().history_position(), 1);
        });
    }

    #[test]
    fn a_typed_number_reaches_the_design_bit_for_bit() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let (state, _ports) = table_on(&ui);
            let (crown, pavilion) = main_rows(&state);
            let row = i32::try_from(pavilion).expect("a small row");
            state.borrow_mut().multi_selected = BTreeSet::from([crown, pavilion]);
            let table = ui.global::<TierTableModel>();

            assert!(table.invoke_offset_selected("0.1".into()));
            assert_eq!(
                angle_of(&state, pavilion).to_bits(),
                (-(41.0_f64 + 0.1)).to_bits()
            );
            assert_eq!(state.borrow().history_position(), 1);

            assert!(table.invoke_add_facet(row, "12.1".into()));
            assert!(indices_of(&state, pavilion).contains(&12.1_f64.to_bits()));
            assert_eq!(state.borrow().history_position(), 2);

            for (direction, teeth, position) in [(1, 0.1, 3), (-1, -0.1, 4)] {
                let mut copy = state.borrow().design.clone();
                let edit = copy.rotate_indices(pavilion, teeth).expect("a rotation");
                copy.apply_edit(edit).expect("applied to the copy");
                assert!(table.invoke_rotate_tier(row, "0.1".into(), direction));
                let want: Vec<u64> = copy.tiers[pavilion]
                    .indices
                    .iter()
                    .map(|index| index.to_bits())
                    .collect();
                assert_eq!(indices_of(&state, pavilion), want);
                assert_eq!(state.borrow().history_position(), position);
            }
        });
    }

    #[test]
    fn a_typed_number_reaches_the_design_as_it_was_typed() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let w = TestWindow::on(round_brilliant());
            let ports = TierEditPorts::new(
                &w.state,
                &w.render_ctx,
                &w.preview_state,
                &w.solid_last_solved,
            );
            setup_tier_table_model(&w.ui, &ports);
            let table = w.ui.global::<TierTableModel>();

            // What the Indices field stores for the same text.
            assert_eq!(
                eval_number("95.1", None).ok().map(f64::to_bits),
                Some(95.1_f64.to_bits())
            );
            assert!(table.invoke_add_facet(5, "95.1".into()));
            assert!(indices_of(&w.state, 5).contains(&95.1_f64.to_bits()));

            assert!(table.invoke_rotate_tier(2, "0.1".into(), 1));
            assert!(indices_of(&w.state, 2).contains(&(12.0_f64 + 0.1).to_bits()));

            w.state.borrow_mut().multi_selected = BTreeSet::from([3, 6]);
            assert!(table.invoke_offset_selected("0.1".into()));
            assert_eq!(angle_of(&w.state, 3).to_bits(), (41.0_f64 + 0.1).to_bits());
        });
    }

    #[test]
    fn an_edit_that_cannot_be_made_answers_no_and_says_why() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let (state, _ports) = table_on(&ui);
            let pavilion = i32::try_from(tier_row(&state, "Pavilion Main")).expect("a small row");
            let table = ui.global::<TierTableModel>();
            let add = |tier, text: &str| table.invoke_add_facet(tier, text.into());
            let rotate = |tier, text: &str| table.invoke_rotate_tier(tier, text.into(), 1);
            let refused = |press: &dyn Fn() -> bool| {
                crate::gui::messages::dismiss_test_window(&ui);
                assert!(!press());
                assert_eq!(state.borrow().history_position(), 0);
                ui.get_toast_message().to_string()
            };
            let no_tier_add = state
                .borrow()
                .design
                .add_orbit_member(99, 3.0)
                .unwrap_err()
                .to_string();
            let no_tier_rotate = state
                .borrow()
                .design
                .rotate_indices(99, 1.0)
                .unwrap_err()
                .to_string();

            assert_eq!(refused(&|| add(-1, "3")), "");
            assert_eq!(refused(&|| rotate(-1, "1")), "");
            assert_eq!(refused(&|| add(99, "3")), no_tier_add);
            assert_eq!(refused(&|| rotate(99, "1")), no_tier_rotate);
            assert_eq!(
                refused(&|| add(pavilion, "")),
                "Position is empty -- type a number or a calculation."
            );
            assert_eq!(
                refused(&|| rotate(pavilion, "")),
                "Teeth is empty -- type a number or a calculation."
            );
            assert_eq!(
                refused(&|| add(pavilion, "x")),
                "Position 'x' is not a number."
            );
            assert_eq!(
                refused(&|| rotate(pavilion, "x")),
                "Teeth 'x' is not a number."
            );
            let held = state.borrow_mut();
            crate::gui::messages::dismiss_test_window(&ui);
            assert!(!add(pavilion, "3"));
            assert_eq!(ui.get_toast_message().as_str(), BUSY_EDIT_TEXT);
            crate::gui::messages::dismiss_test_window(&ui);
            assert!(!rotate(pavilion, "1"));
            assert_eq!(ui.get_toast_message().as_str(), BUSY_EDIT_TEXT);
            drop(held);
            assert_eq!(state.borrow().history_position(), 0);

            // A position the tier has already is skipped.
            let row = usize::try_from(pavilion).expect("not negative");
            let before = indices_of(&state, row);
            assert!(add(pavilion, "0"));
            assert_eq!(indices_of(&state, row), before);
        });
    }

    #[test]
    fn a_facet_between_the_teeth_is_added_with_a_warning() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let (state, _ports) = table_on(&ui);
            let row = i32::try_from(tier_row(&state, "Pavilion Main")).expect("a small row");
            let base = state.borrow().design.clone();
            for order in [5, 8] {
                let mut design = base.clone();
                design.meta.symmetry_order = order;
                *state.borrow_mut() = EditorState::fresh_from_session(EditorSession::with_history(
                    design,
                    History::new(),
                ));
                let warning = state.borrow().orbit_step_warning();
                assert_eq!(warning.is_some(), order == 5);
                crate::gui::messages::dismiss_test_window(&ui);
                assert!(
                    ui.global::<TierTableModel>()
                        .invoke_add_facet(row, "3".into())
                );
                assert_eq!(
                    ui.get_toast_message().as_str(),
                    warning.unwrap_or_default()
                );
            }
        });
    }

    #[test]
    fn the_table_model_calls_no_other_callback() {
        let module = pleochroma_rules::SourceText::new(
            "tier_table_model.rs",
            include_str!("tier_table_model.rs"),
        )
        .expect("a Rust file")
        .without_test_items(&[])
        .code();
        assert_eq!(module.matches("invoke_").count(), 0);
        // The one narrowing is the body of `to_f32`, which `read_number` asks for its range check.
        assert_eq!(module.matches("f64_to_f32(").count(), 1);
        let model = pleochroma_rules::SourceText::new(
            "editor.slint",
            include_str!("../../../ui/models/editor.slint"),
        )
        .expect("a Slint file")
        .code();
        assert!(!model.contains("facet_add"));
        assert!(!model.contains("tier_rotate_indices"));
    }

    /// Every tier's angle, bit for bit.
    fn angle_bits(state: &Rc<RefCell<EditorState>>) -> Vec<u64> {
        state
            .borrow()
            .design
            .tiers
            .iter()
            .map(|tier| tier.angle_deg.to_bits())
            .collect()
    }

    /// Presses Offset with `text` and returns the message shown; the press must change nothing.
    fn refused_press(ui: &MainWindow, state: &Rc<RefCell<EditorState>>, text: &str) -> String {
        let before = angle_bits(state);
        crate::gui::messages::dismiss_test_window(ui);
        assert!(
            !ui.global::<TierTableModel>()
                .invoke_offset_selected(text.into()),
            "{text:?} was accepted"
        );
        assert_eq!(angle_bits(state), before);
        assert_eq!(state.borrow().history_position(), 0);
        ui.get_toast_message().to_string()
    }

    #[test]
    fn offset_never_moves_an_unticked_tier() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let (state, _ports) = table_on(&ui);
            let editor = ui.global::<EditorModel>();
            let no_group = "Tick two or more tiers first, then press Offset.";

            // One ticked, the cursor elsewhere and the bar showing an older count.
            state.borrow_mut().multi_selected = BTreeSet::from([1]);
            editor.set_selected_tier_index(5);
            editor.set_multi_selected_count(3);
            assert_eq!(refused_press(&ui, &state, "0.5"), no_group);
            assert_eq!(editor.get_multi_selected_count(), 1);

            state.borrow_mut().multi_selected.clear();
            editor.set_multi_selected_count(3);
            assert_eq!(refused_press(&ui, &state, "0.5"), no_group);
            assert_eq!(editor.get_multi_selected_count(), 0);

            state.borrow_mut().multi_selected = BTreeSet::from([1, 2]);
            assert_eq!(
                refused_press(&ui, &state, "abc"),
                "Offset 'abc' is not a number."
            );
            assert_eq!(
                refused_press(&ui, &state, ""),
                "Offset is empty -- type a number or a calculation."
            );
            assert_eq!(
                refused_press(&ui, &state, "0"),
                "Offset 0 changes nothing. Type another number."
            );

            let before = angle_bits(&state);
            let held = state.borrow_mut();
            crate::gui::messages::dismiss_test_window(&ui);
            assert!(
                !ui.global::<TierTableModel>()
                    .invoke_offset_selected("0.5".into())
            );
            assert_eq!(ui.get_toast_message().as_str(), BUSY_EDIT_TEXT);
            drop(held);
            assert_eq!(angle_bits(&state), before);

            // A waiting edit that cannot land stops the press.
            editor.on_flush_pending_nudges(|| true);
            assert_eq!(refused_press(&ui, &state, "0.5"), BUSY_EDIT_TEXT);
        });
    }

    #[test]
    fn the_rotate_direction_signs_the_teeth() {
        assert_eq!(signed_teeth(3.0, 1), 3.0);
        assert_eq!(signed_teeth(3.0, -1), -3.0);
        assert_eq!(
            signed_teeth(-3.0, -1),
            3.0,
            "the sign flips, it is not forced negative"
        );
    }
}
