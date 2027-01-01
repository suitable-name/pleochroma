//! Route the guide's tier actions through the same controls as the tier table and form.

use super::runtime;
use crate::{
    EditorModel, MainWindow, TierTableModel,
    gui::editor::{BUSY_EDIT_TEXT, auto_solve, drain_pending_edits},
};
use pleochroma::cast::f64_to_f32;
use pleochroma_editor::guide::{FacetAction, TierAction, TierGesture};
use slint::ComponentHandle;
use std::collections::BTreeSet;

const BUSY: &str = "The editor is busy for a moment.";
const REFUSED: &str = "The tier edit could not be applied.";

fn drain(ui: &MainWindow) -> Result<(), String> {
    if !drain_pending_edits(ui) {
        return Err(BUSY_EDIT_TEXT.to_owned());
    }
    Ok(())
}

/// Give the preceding edit's preview replan time to populate the cache. Pin's callback
/// still validates the row, solve strategy and generation at the moment of the press.
pub(super) fn waiting_for_mast() -> bool {
    let (Some(state), Some(cache)) = (runtime::state(), auto_solve::solid_last_solved()) else {
        return false;
    };
    let Ok(st) = state.try_borrow() else {
        return true;
    };
    let generation = st.current_generation();
    let count = st.design.tiers.len();
    drop(st);
    let held = cache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    held.as_ref()
        .is_none_or(|solve| solve.generation != generation || solve.masts.len() != count)
}

/// Resolve against the live selection on every press. The callbacks borrow the state again,
/// including when the second tick reports its event to the guide.
fn dispatch(
    action: &TierAction,
    press: impl FnOnce(TierGesture) -> Result<(), String>,
) -> Result<(), String> {
    let state = runtime::state().ok_or("The editor is not ready yet.")?;
    let (gesture, generation) = {
        let st = state.try_borrow_mut().map_err(|_| BUSY)?;
        let gesture = action.resolve(&st)?;
        (gesture, st.current_generation())
    };
    let result = press(gesture);
    let st = state.try_borrow_mut().map_err(|_| BUSY)?;
    result?;
    // A void callback can refuse an edit. Stop a sequence here so later gestures cannot
    // run on the wrong state. Only the guide's own goal check can complete the step.
    match gesture {
        TierGesture::SelectPair(rows) if st.multi_selected != BTreeSet::from(rows) => {
            Err("The two tiers could not be selected.".to_owned())
        }
        TierGesture::SelectPair(_) => Ok(()),
        _ if st.current_generation() != generation => Ok(()),
        TierGesture::Pin(_) => Err("Wait for a solved depth before pinning this tier.".to_owned()),
        _ => Err(REFUSED.to_owned()),
    }
}

fn accepted(applied: bool) -> Result<(), String> {
    applied.then_some(()).ok_or_else(|| REFUSED.to_owned())
}

fn row(index: usize) -> Result<i32, String> {
    i32::try_from(index).map_err(|_| "The design has too many tiers.".to_owned())
}

/// The controls report refusals themselves. As for the Tier form's commit, the goal check
/// decides whether the step finished. In particular Pin needs a real solve of the current generation.
pub(super) fn execute(ui: &MainWindow, action: &TierAction) -> Result<(), String> {
    drain(ui)?;
    let editor = ui.global::<EditorModel>();
    let table = ui.global::<TierTableModel>();
    let pick = |tier| -> Result<i32, String> {
        let index = row(tier)?;
        editor.set_selected_tier_index(index);
        Ok(index)
    };
    dispatch(action, |gesture| {
        match gesture {
            TierGesture::Add { tier, .. } => {
                // Type the original calculation into the form's own number reader.
                let TierAction::Facet {
                    action: FacetAction::Add(text),
                    ..
                } = action
                else {
                    return Err("The facet position is missing.".to_owned());
                };
                accepted(table.invoke_add_facet(pick(tier)?, text.as_str().into()))?;
            }
            TierGesture::Remove { tier, position } => {
                editor.invoke_facet_remove(pick(tier)?, f64_to_f32(position));
            }
            TierGesture::Detach { tier, position } => {
                editor.invoke_facet_toggle_detach(pick(tier)?, f64_to_f32(position));
            }
            TierGesture::Rotate { tier, teeth } => {
                accepted(table.invoke_rotate_tier(pick(tier)?, teeth.to_string().into(), 1))?;
            }
            TierGesture::Mirror(tier) => editor.invoke_tier_mirror_indices(pick(tier)?),
            TierGesture::Adopt(tier) => editor.invoke_adopt_meet(row(tier)?),
            TierGesture::Pin(tier) => editor.invoke_pin_to_mast(row(tier)?),
            TierGesture::SelectPair([first, second]) => {
                let rows = [row(first)?, row(second)?];
                editor.invoke_clear_multi_select();
                for index in rows {
                    editor.invoke_toggle_multi_select(index);
                }
            }
            TierGesture::OffsetSelected(degrees) => {
                accepted(table.invoke_offset_selected(degrees.to_string().into()))?;
            }
            TierGesture::DeleteSelected => editor.invoke_remove_multi_selected(),
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::editor::state::EditorState;
    use pleochroma_editor::guide::{lesson_start_spec, tier_position};
    use std::{cell::RefCell, rc::Rc, time::Duration};

    fn install_template() -> Rc<RefCell<EditorState>> {
        let state = EditorState::fresh_from_template(lesson_start_spec(5), 5).expect("template");
        let state = Rc::new(RefCell::new(state));
        runtime::install_state(&state);
        state
    }

    #[test]
    fn arithmetic_add_releases_the_live_session_before_the_callback() {
        let state = install_template();
        let tier = tier_position(&state.borrow().design, "Crown Main").expect("crown");
        let add = TierAction::Facet {
            tier: "Crown Main".to_owned(),
            action: FacetAction::Add("96/16".to_owned()),
        };
        let held = state.borrow_mut();
        assert!(dispatch(&add, |_| panic!("busy editor")).is_err());
        drop(held);
        assert!(dispatch(&add, |_| Ok(())).is_err(), "no edit landed");
        dispatch(&add, |gesture| {
            assert_eq!(
                gesture,
                TierGesture::Add {
                    tier,
                    position: 6.0
                }
            );
            let mut st = state.try_borrow_mut().expect("released for the callback");
            let edit = st.design.add_orbit_member(tier, 6.0).expect("add a chip");
            st.apply(edit).expect("apply chip");
            Ok(())
        })
        .expect("add");
        crate::gui::window_local::release_all();
    }

    #[test]
    fn offset_is_its_own_undo_step_and_a_changed_group_blocks_both_toolbar_actions() {
        let state = install_template();
        let pair = ["Crown Main".to_owned(), "Pavilion Main".to_owned()];
        let offset = TierAction::OffsetSelected {
            tiers: pair.clone(),
            degrees: 1.0,
        };
        let rows = pair
            .each_ref()
            .map(|name| tier_position(&state.borrow().design, name).expect("the lesson row"));
        let select = TierAction::SelectPair(pair.clone());
        let delete = TierAction::DeleteSelected(pair);
        let extra = tier_position(&state.borrow().design, "Girdle").expect("girdle");
        state.borrow_mut().multi_selected.insert(extra);
        assert!(dispatch(&select, |_| Ok(())).is_err(), "stale ticks");
        dispatch(&select, |gesture| {
            assert_eq!(gesture, TierGesture::SelectPair(rows));
            state.borrow_mut().multi_selected = rows.into();
            Ok(())
        })
        .expect("exact ticks");
        let nudge = |degrees| {
            state
                .borrow_mut()
                .nudge_displayed_angles(&rows, degrees, Duration::from_secs(1))
                .expect("valid angles")
                .expect("targets");
        };
        nudge(0.5);
        dispatch(&offset, |gesture| {
            let TierGesture::OffsetSelected(degrees) = gesture else {
                panic!("expected Offset");
            };
            state
                .borrow_mut()
                .offset_displayed_angles(&rows, degrees)
                .expect("valid angles")
                .expect("targets");
            Ok(())
        })
        .expect("exact pair");
        nudge(0.5);
        assert_eq!(state.borrow().history_position(), 3);

        state.borrow_mut().multi_selected.insert(extra);
        for action in [&offset, &delete] {
            assert!(dispatch(action, |_| panic!("wrong group")).is_err());
        }
        state.borrow_mut().multi_selected.remove(&extra);
        dispatch(&delete, |gesture| {
            assert_eq!(gesture, TierGesture::DeleteSelected);
            state
                .borrow_mut()
                .remove_multi_selected()
                .expect("can remove")
                .expect("group");
            Ok(())
        })
        .expect("exact pair restored");
        crate::gui::window_local::release_all();
    }
}
