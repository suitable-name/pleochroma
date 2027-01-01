//! The Meet Point row of the Tier form: its state, chip and note, and the pill's availability.

use crate::{
    EditorModel, MainWindow, ManipulateModel,
    gui::editor::{
        manipulate::{CTX, HandleSession, SESSION, Shared, handles},
        state::EditorState,
    },
};
use pleochroma_editor::{
    manipulate::pick_mode::PickMode,
    view_model::meet_pick_row::{
        meet_pick_blocked_text, meet_pick_row, meet_pick_row_while_solving,
    },
};
use slint::ComponentHandle as _;

/// Pushes the Meet Point row and the pill's availability for the selected tier of `st`.
///
/// The row's note is the armed sentence while pick mode is armed for that tier. Called with the
/// other selection-fed fields (`view::push_selected_tier_chips`) and whenever pick mode changes.
pub(in crate::gui::editor) fn publish_row(ui: &MainWindow, st: &EditorState) {
    let editor = ui.global::<EditorModel>();
    let manipulate = ui.global::<ManipulateModel>();
    let ctx = CTX.with(Clone::clone);
    // Which masts this row is worked out from and whether it waits for newer ones, for
    // `republish_row_when_due`.
    let masts_generation = ctx
        .as_ref()
        .and_then(handles::solved_summary)
        .map(|(generation, _)| generation);
    let generations = (st.current_generation(), masts_generation);
    let selected = usize::try_from(editor.get_selected_tier_index())
        .ok()
        .filter(|&index| index < st.design.tiers.len());
    let (awaits_solve, armed_note) =
        SESSION.with_mut(|session| row_facts(session, generations, selected));
    let Some(index) = selected else {
        editor.set_meet_pick_state(0);
        editor.set_meet_pick_chip("".into());
        editor.set_meet_pick_note("".into());
        manipulate.set_pick_available(false);
        manipulate.set_pick_blocked_reason("".into());
        return;
    };
    let solved = ctx
        .as_ref()
        .and_then(|ctx| handles::aligned_masts(ctx, st.design.tiers.len()))
        .unwrap_or_default();
    let row = if awaits_solve {
        meet_pick_row_while_solving(&st.design, &solved, index)
    } else {
        meet_pick_row(&st.design, &solved, index)
    };
    editor.set_meet_pick_state(row.state.code());
    editor.set_meet_pick_chip(row.chip.into());
    editor.set_meet_pick_note(armed_note.unwrap_or(row.note).into());
    let blocked = st.design.meet_pick_blocked(index);
    manipulate.set_pick_available(blocked.is_none());
    manipulate.set_pick_blocked_reason(
        blocked
            .map_or_default(|block| meet_pick_blocked_text(&st.design, index, block))
            .into(),
    );
}

/// Stamps the row's masts and returns whether it waits for a solve, and the armed sentence when
/// pick mode is armed for tier `index`.
fn row_facts(
    session: &mut HandleSession,
    (design_generation, masts_generation): (u64, Option<u64>),
    index: Option<usize>,
) -> (bool, Option<String>) {
    let awaits_solve = session
        .pick
        .row
        .stamp(design_generation, masts_generation);
    let armed_note = session
        .pick
        .mode
        .as_ref()
        .filter(|mode| index == Some(mode.armed().tier))
        .map(PickMode::note);
    (awaits_solve, armed_note)
}

/// [`publish_row`] for a caller that holds no editor state borrow.
pub(super) fn publish_row_now(ui: &MainWindow, ctx: &Shared) {
    if let Ok(st) = ctx.state.try_borrow() {
        publish_row(ui, &st);
    }
}

#[cfg(test)]
mod tests {
    use super::super::toggled;
    use super::{HandleSession, publish_row, row_facts};
    use crate::{
        EditorModel, ManipulateModel,
        gui::editor::manipulate::{
            handles,
            tests::stage::{Stage, brilliant_to_pick},
        },
    };
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_editor::{
        manipulate::pick_mode::PickMode, view_model::meet_pick_row::MEET_PICK_SOLVING_CHIP,
    };
    use slint::ComponentHandle as _;

    #[test]
    fn the_row_reads_its_wait_and_the_armed_sentence_together() {
        let design = brilliant_to_pick();
        let t = 6;
        let mode = PickMode::arm(&design, t, 5, 0, -1).expect("the tier takes a pick");
        let note = mode.note();
        assert_eq!(note, "Click a ringed corner in the view.");
        let mut session = HandleSession::default();
        session.pick.mode = Some(mode);

        assert_eq!(
            row_facts(&mut session, (5, Some(5)), Some(t)),
            (false, Some(note.clone()))
        );
        assert_eq!(
            row_facts(&mut session, (5, Some(5)), Some(t + 1)),
            (false, None)
        );
        assert_eq!(
            row_facts(&mut session, (6, Some(5)), Some(t)),
            (true, Some(note))
        );
        assert_eq!(row_facts(&mut session, (6, Some(5)), None), (true, None));
        assert!(!session.pick.row.due(6, Some(5)));
        session.pick.mode = None;
        assert_eq!(
            row_facts(&mut session, (6, Some(6)), Some(t)),
            (false, None)
        );
    }

    /// The state, chip and note of the row, and whether the pill is available.
    fn shown(stage: &Stage) -> (i32, String, String, bool) {
        publish_row(&stage.ui, &stage.ctx.state.borrow());
        let editor = stage.ui.global::<EditorModel>();
        (
            editor.get_meet_pick_state(),
            editor.get_meet_pick_chip().to_string(),
            editor.get_meet_pick_note().to_string(),
            stage.ui.global::<ManipulateModel>().get_pick_available(),
        )
    }

    #[test]
    fn the_row_on_screen_follows_the_session() {
        on_ui_thread(|| {
            let stage = Stage::of(brilliant_to_pick(), "Diamond");
            let editor = stage.ui.global::<EditorModel>();
            let empty = (0, String::new(), String::new(), false);
            editor.set_selected_tier_index(-1);
            assert_eq!(shown(&stage), empty);

            editor.set_selected_tier_index(6);
            let (pick_state, chip, note, available) = shown(&stage);
            assert_eq!(pick_state, 0);
            assert_eq!(chip, "Shallowest of the names");
            assert_eq!(
                note,
                "No corner picked: Lower Girdle meets the shallowest point where its named facets meet."
            );
            assert!(available);

            // Tier 2 is pinned to a depth.
            editor.set_selected_tier_index(2);
            let (pick_state, chip, note, _) = shown(&stage);
            assert_eq!((pick_state, chip.as_str(), note.as_str()), (0, "", ""));

            editor.set_selected_tier_index(6);
            let corner = {
                let held = stage.ctx.state.borrow();
                let masts = handles::aligned_masts(&stage.ctx, held.design.tiers.len())
                    .expect("the masts of the first frame");
                held.design
                    .pick_corners(&masts, 6)
                    .and_then(|corners| corners.into_iter().next())
                    .expect("the tier has a corner")
            };
            let change = stage
                .ctx
                .state
                .borrow_mut()
                .pick_meet_corner(6, &corner)
                .expect("the corner is accepted");
            assert!(change.is_some());
            // No frame of the edit has landed yet.
            let (pick_state, chip, _, _) = shown(&stage);
            assert_eq!(pick_state, 5);
            assert_eq!(chip, MEET_PICK_SOLVING_CHIP);

            stage.ui.global::<ManipulateModel>().set_pick_mode(true);
            toggled(&stage.ui, &stage.ctx);
            let (_, _, note, _) = shown(&stage);
            assert!(
                note.starts_with("Click a ringed corner in the view."),
                "{note}"
            );
        });
    }
}
