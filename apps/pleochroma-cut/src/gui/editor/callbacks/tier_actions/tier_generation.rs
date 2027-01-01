//! Generated tier series ("Generate steps") and mirroring a tier to the other block.
//!
//! Both edits live on `pleochroma_editor::EditorSession` (`generate_ladder`,
//! `mirror_tier_to_other_block`), shared with the web app's tier table; the callbacks here
//! only refresh and announce. The name-generation helpers they share with Duplicate and
//! the Tier form's commit live in `pleochroma_editor::loading`.

use crate::gui::messages::MessageKind;
use std::{
    cell::RefCell,
    collections::BTreeSet,
    rc::Rc,
    sync::{Arc, Mutex},
};

use pleochroma_editor::session::{LadderForm, MirrorOutcome};
use slint::{ComponentHandle, SharedString};

use crate::{
    EditorModel, MainWindow, RelationModel,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            state::EditorState,
            tier_table_model::mirror_refusal_at,
            view::{SolidLastSolved, refresh_editor_panel_stale, submit_preview_replan},
        },
        show_toast,
        solid_preview::preview_state::SolidPreviewState,
    },
};

/// "Generate steps": builds `count` tiers and applies them as one `Edit::Batch`,
/// appended after the design's current last tier -- see
/// `pleochroma_editor::EditorSession::generate_ladder` for the form parsing and the
/// edit. The arguments come in the order of the Generate form in
/// `ui/components/editor_tier_table/tier_table_toolbar.slint`: name prefix, start-angle text,
/// angle-step text, tier count, a comma-separated index list shared by every generated tier, and
/// an optional anchor. Every argument is the text as typed; the session reads and refuses it.
///
/// `pub(super)` since it is registered from `super::tier_list::setup_tier_list_callbacks`.
///
/// Also registers `RelationModel.generate_step_series_linked`, the Steps panel's Generate
/// with "Keep linked" ticked: the same form, but every tier after the first follows the
/// first ([`LadderForm::linked`]), so later changes to the first tier move the whole
/// ladder.
pub(super) fn setup_generate_step_series_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    let handles = Rc::new(SeriesHandles {
        state: Rc::clone(state),
        render_ctx: Arc::clone(render_ctx),
        preview_state: Arc::clone(preview_state),
        solid_last_solved: Arc::clone(solid_last_solved),
    });
    let ui_weak = ui.as_weak();
    let plain_handles = Rc::clone(&handles);
    ui.global::<EditorModel>().on_generate_step_series(
        move |name_prefix: SharedString,
              start_angle_text: SharedString,
              angle_step_text: SharedString,
              count: SharedString,
              indices_text: SharedString,
              anchor_text: SharedString| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            generate_series_now(
                &ui,
                &plain_handles,
                &LadderForm {
                    name_prefix: &name_prefix,
                    start_angle: &start_angle_text,
                    angle_step: &angle_step_text,
                    count: &count,
                    indices: &indices_text,
                    anchor: &anchor_text,
                    linked: false,
                },
            );
        },
    );
    let ui_weak = ui.as_weak();
    ui.global::<RelationModel>().on_generate_step_series_linked(
        move |name_prefix: SharedString,
              start_angle_text: SharedString,
              angle_step_text: SharedString,
              count: SharedString,
              indices_text: SharedString,
              anchor_text: SharedString| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            generate_series_now(
                &ui,
                &handles,
                &LadderForm {
                    name_prefix: &name_prefix,
                    start_angle: &start_angle_text,
                    angle_step: &angle_step_text,
                    count: &count,
                    indices: &indices_text,
                    anchor: &anchor_text,
                    linked: true,
                },
            );
        },
    );
}

/// The editor handles a Generate action refreshes through.
struct SeriesHandles {
    state: Rc<RefCell<EditorState>>,
    render_ctx: Arc<Mutex<RenderContext>>,
    preview_state: Arc<SolidPreviewState>,
    solid_last_solved: SolidLastSolved,
}

/// Generates the ladder `form` describes, refreshes the panel and the preview for the added
/// rows and announces it with the editor's own note; a refused form is a toast.
fn generate_series_now(ui: &MainWindow, handles: &SeriesHandles, form: &LadderForm<'_>) {
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let mut st = handles.state.borrow_mut();
    match st.generate_ladder(form) {
        Ok(series) => {
            let dirty: BTreeSet<usize> =
                (series.start_index..series.start_index + series.added).collect();
            refresh_editor_panel_stale(ui, &handles.render_ctx, &st, &dirty);
            submit_preview_replan(
                ui,
                &handles.render_ctx,
                &handles.preview_state,
                &handles.solid_last_solved,
                &st,
                dirty,
                false,
            );
            drop(st);
            show_toast(ui, &series.message(), MessageKind::Info);
        }
        Err(e) => {
            drop(st);
            show_toast(ui, &e, MessageKind::Error);
        }
    }
}

/// The kind of a mirror's message: a lost meet is a warning, which stays until it is dismissed.
const fn mirror_kind(outcome: &MirrorOutcome) -> MessageKind {
    if outcome.lost_meets() {
        MessageKind::Warning
    } else {
        MessageKind::Info
    }
}

/// "Mirror tier to other block": duplicates the tier at `tier_index` to the opposite
/// block (angle negated, same indices/constraint/detached set, name suffixed by
/// `name_suffix`) and applies it as one `Edit::AddTier`, appended after the design's
/// current last tier -- see `pleochroma_editor::EditorSession::
/// mirror_tier_to_other_block`. A row that is no flat tier is answered with the reason
/// (`mirror_refusal_at`).
///
/// `pub(super)` for the same reason as [`setup_generate_step_series_callback`] above.
pub(super) fn setup_mirror_tier_to_other_block_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    let state = Rc::clone(state);
    let render_ctx = Arc::clone(render_ctx);
    let preview_state = Arc::clone(preview_state);
    let solid_last_solved = Arc::clone(solid_last_solved);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>().on_mirror_tier_to_other_block(
        move |tier_index: i32, name_suffix: SharedString| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            if !crate::gui::editor::drain_pending_edits(&ui) {
                return;
            }
            let Ok(source) = usize::try_from(tier_index) else {
                let refusal = mirror_refusal_at(&state.borrow(), tier_index);
                show_toast(&ui, &refusal, MessageKind::Info);
                return;
            };
            let mut st = state.borrow_mut();
            match st.mirror_tier_to_other_block(source, &name_suffix) {
                Ok(None) => {
                    // A concave row is answered; a row that is gone needs no answer.
                    let rows = st.design.tiers.len() + st.design.concave_tiers.len();
                    let refusal = (source < rows).then(|| mirror_refusal_at(&st, tier_index));
                    drop(st);
                    if let Some(refusal) = refusal {
                        show_toast(&ui, &refusal, MessageKind::Info);
                    }
                }
                Ok(Some(mirrored)) => {
                    let new_index = mirrored.new_index;
                    refresh_editor_panel_stale(&ui, &render_ctx, &st, &BTreeSet::from([new_index]));
                    submit_preview_replan(
                        &ui,
                        &render_ctx,
                        &preview_state,
                        &solid_last_solved,
                        &st,
                        BTreeSet::from([new_index]),
                        false,
                    );
                    drop(st);
                    ui.global::<EditorModel>().set_selected_tier_index(
                        i32::try_from(new_index).expect("tier index fits in i32"),
                    );
                    show_toast(&ui, &mirrored.sentence(), mirror_kind(&mirrored));
                }
                Err(e) => {
                    drop(st);
                    show_toast(&ui, &e.to_string(), MessageKind::Error);
                }
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_core::{ConstraintTier, Design, Edit};
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_editor::EditorSession;

    use super::*;
    use crate::{MessageModel, gui::solid_preview::preview_state::NullSink};

    /// The window with both handlers wired over `state`.
    fn wired(state: &Rc<RefCell<EditorState>>) -> MainWindow {
        let ui = MainWindow::new().expect("the window is built");
        crate::gui::messages::install(&ui);
        let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
        let preview_state = SolidPreviewState::new(Arc::new(NullSink));
        let solid_last_solved = SolidLastSolved::default();
        setup_generate_step_series_callback(
            &ui,
            state,
            &render_ctx,
            &preview_state,
            &solid_last_solved,
        );
        setup_mirror_tier_to_other_block_callback(
            &ui,
            state,
            &render_ctx,
            &preview_state,
            &solid_last_solved,
        );
        ui
    }

    /// The newest message's text and kind.
    fn newest(ui: &MainWindow) -> (String, String) {
        let messages = ui.global::<MessageModel>();
        (
            messages.get_text().to_string(),
            messages.get_kind().to_string(),
        )
    }

    #[test]
    fn a_refused_ladder_is_told_and_changes_nothing() {
        on_ui_thread(|| {
            let state = Rc::new(RefCell::new(EditorState::fresh()));
            let ui = wired(&state);
            let error = MessageKind::Error.as_slint().to_string();
            let max = pleochroma_cut_core::ConstraintTier::MAX_STEP_SERIES;

            ui.global::<EditorModel>().invoke_generate_step_series(
                "".into(),
                "40".into(),
                "5".into(),
                "".into(),
                "0".into(),
                "".into(),
            );
            assert_eq!(
                newest(&ui),
                (
                    format!("Tier count is empty. Enter a whole number from 1 to {max}."),
                    error.clone()
                )
            );
            ui.global::<RelationModel>()
                .invoke_generate_step_series_linked(
                    "".into(),
                    "40".into(),
                    "5".into(),
                    "x".into(),
                    "0".into(),
                    "".into(),
                );
            assert_eq!(
                newest(&ui),
                (
                    format!("Tier count 'x' must be a whole number from 1 to {max}."),
                    error
                )
            );
            assert_eq!(state.borrow().design.tiers, [] as [pleochroma_cut_core::ConstraintTier; 0]);
            assert!(!state.borrow().history().can_undo());
        });
    }

    #[test]
    fn a_lost_meet_is_a_warning() {
        let mut session = EditorSession::fresh();
        for (index, (name, angle_deg, mast)) in [
            ("C1", 41.0, 0.5),
            ("P1", -41.0, 0.9),
            ("Girdle", 90.0, 0.95),
            ("C2", 35.0, 0.6),
        ]
        .into_iter()
        .enumerate()
        {
            session
                .apply(Edit::AddTier {
                    index,
                    tier: ConstraintTier {
                        angle_deg,
                        name: name.to_owned(),
                        indices: vec![0.0, 24.0, 48.0, 72.0],
                        constraint: MeetConstraint::ScaleReference(mast),
                        imported_meet: None,
                        original_notes: None,
                        detached: Vec::new(),
                    },
                })
                .expect("the tier is added");
        }
        session.design.tiers[3].constraint =
            MeetConstraint::MeetNamed(vec!["C1".into(), "Z9".into()]);

        let lost = session
            .mirror_tier_to_other_block(3, "'")
            .expect("the copy is made")
            .expect("tier 4 exists");
        assert!(matches!(mirror_kind(&lost), MessageKind::Warning));
        assert_eq!(
            lost.sentence(),
            "Mirrored as C2'. Dropped unmatched meets (Z9). The copy meets P1."
        );
        let plain = session
            .mirror_tier_to_other_block(0, "'")
            .expect("the copy is made")
            .expect("tier 1 exists");
        assert!(matches!(mirror_kind(&plain), MessageKind::Info));
    }

    #[test]
    fn a_press_on_a_concave_row_is_answered() {
        on_ui_thread(|| {
            let mut fresh = EditorState::fresh();
            fresh.session.design = Design::concave_fixture();
            let state = Rc::new(RefCell::new(fresh));
            let ui = wired(&state);
            let tiers = state.borrow().design.tiers.len();
            let info = MessageKind::Info.as_slint().to_string();
            let error = MessageKind::Error.as_slint().to_string();
            for (row, text, kind) in [
                (
                    5,
                    "Only a flat tier can be mirrored to the other block.",
                    &info,
                ),
                (
                    0,
                    "G1 is a girdle tier, so it has no other block to mirror to.",
                    &error,
                ),
                (-1, "Select a tier in the tier table first.", &info),
            ] {
                ui.global::<EditorModel>()
                    .invoke_mirror_tier_to_other_block(row, "'".into());
                assert_eq!(newest(&ui), (text.to_owned(), kind.clone()), "row {row}");
                assert_eq!(state.borrow().design.tiers.len(), tiers);
            }
        });
    }
}
