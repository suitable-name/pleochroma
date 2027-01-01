//! The tier list's "Adopt" action.

use crate::{
    EditorModel, MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            callbacks::adoption_notice::{self, Adopted},
            stall_guard::stall_guard,
            state::EditorState,
            view::{SolidLastSolved, refresh_editor_panel_stale, submit_preview_replan},
        },
        messages::MessageKind,
        show_toast,
        solid_preview::preview_state::SolidPreviewState,
    },
};
use pleochroma_editor::adoption::AdoptionBaseline;
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    collections::BTreeSet,
    rc::Rc,
    sync::{Arc, Mutex},
};

/// The tier list's "Adopt" action: switches a pinned tier to the meet instruction the source
/// file stated for it (`ConstraintTier::imported_meet`), as `Edit::SetConstraint` like any other
/// edit. It is a no-op if the tier has nothing to adopt or the index is stale. `EditorView`
/// shows the button only when `imported_meet_text` is set, so this only guards a race.
///
/// A tier that is the last one of its block pinned to a depth is not adopted: the block would
/// have no fixed depth left and the design no solve. Its row offers no Adopt
/// (`pleochroma_editor::adoption::adoptable`); a click that still arrives is refused with the
/// reason, shown as an error toast.
///
/// It calls `refresh_editor_panel_stale` (with `dirty = {index}`) rather than a full `refresh_all`
/// solve: the panel shows the tier as stale at once, and the background dirty-set replan solves
/// it through `resolve_dirty`, as the per-row "Pin" action does
/// (`callbacks::tier_actions::setup_pin_to_mast_callback`).
///
/// The meet the solver finds can land at another depth than the one the tier was pinned to.
/// [`adoption_notice::announce`] says how far, in a toast, once the design is solved.
pub(in crate::gui::editor) fn setup_adopt_meet_callback(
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
    ui.global::<EditorModel>().on_adopt_meet(move |index: i32| {
        stall_guard("on_adopt_meet", || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let Ok(index) = usize::try_from(index) else {
                return;
            };
            if !crate::gui::editor::drain_pending_edits(&ui) {
                return;
            }
            let mut st = state.borrow_mut();
            // The pinned depth, read before the edit replaces it.
            let baseline = AdoptionBaseline::capture_one(&st.design, index);
            // The lookup of the imported meet and the one `Edit::SetConstraint` live in
            // `EditorSession::adopt_imported_meet` (shared with the web app).
            match st.adopt_imported_meet(index) {
                Ok(false) => {}
                Ok(true) => {
                    let dirty: BTreeSet<usize> = std::iter::once(index).collect();
                    refresh_editor_panel_stale(&ui, &render_ctx, &st, &dirty);
                    submit_preview_replan(
                        &ui,
                        &render_ctx,
                        &preview_state,
                        &solid_last_solved,
                        &st,
                        dirty,
                        false,
                    );
                    let design = st.design.clone();
                    let generation = st.current_generation();
                    drop(st);
                    adoption_notice::announce(&ui, design, generation, baseline, Adopted::Tier);
                }
                Err(e) => show_toast(&ui, &e.to_string(), MessageKind::Error),
            }
        });
    });
}
