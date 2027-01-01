//! A design landing in the editor: New Design, Open, Open Recent, Load Selected, a click on a
//! library row and the start-up restore prompt.
//!
//! The three commit tails (`callbacks::tier_actions::new_design::do_new_design_create`,
//! `callbacks::tier_actions::lifecycle::apply_loaded_design` and
//! `native_io::open_commit::finish_state_replace`) call [`design_landed`] once the new design is
//! in the editor state and its wholesale refresh has run. Three things follow:
//!
//! - **The Design place is shown on its Tiers tab.** A design that lands in the editor is worked
//!   on there, so the cutter is taken to it from whichever page the action was started on (the
//!   palette and the keys work on every page). Three landings leave the place and the open tab
//!   alone: a design given on the command line (the app starts on the Design place), a design a
//!   guide asked for, because the guide shows its own first step's stage when it opens
//!   (`guide::launch`), and a design opened by a click on a library row ([`Landing::FromSelection`]),
//!   where the cutter may be reading the Cutting Instructions of several designs in a row.
//! - **The landing is remembered** until the design's first solve has claimed the viewport, so
//!   showing the Design place meanwhile does not solve the same design a second time
//!   ([`first_solve_claims_viewport`], read by `view::reclaim_viewport_for_editor`).
//! - **A library selection that has not rested yet is dropped** when the landing is one the
//!   cutter asked for ([`Landing::ShowEditView`]), so a row clicked a moment before New Design or
//!   Open is not opened or shown over the design that just landed.
//!
//! # Order against the refresh
//!
//! The refresh has run when a landing is reported: the content is on screen and the solve is on
//! its way. The place is shown next, then the action the cutter asked for. All are plain calls in
//! the order they are written.

use super::{guide, state::EditorState};
use crate::{
    CuttingModeModel, EditorModel, MainWindow,
    gui::{
        commands,
        messages::MessageKind,
        parameters_dock::{PanelTab, show_panel},
        show_toast,
    },
};
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    sync::atomic::{AtomicU64, Ordering},
};

/// Whether a design that lands in the editor takes the cutter to the Design place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::gui::editor) enum Landing {
    /// Show the Design place on its Tiers tab: New Design, Open, Open Recent, Load Selected, the
    /// restore prompt.
    ShowEditView,
    /// Leave the page as it is: a design given on the command line.
    StayOnPage,
    /// Leave the place and the open tab as they are: a design opened by a click on a library row.
    FromSelection,
}

/// What the Cutting Instructions tab asked for on a library design that is not the open one: the
/// design is loaded first, and the action runs on it once it has landed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::gui::editor) enum AfterLanding {
    /// Print / PDF: the one-page cutting sheet.
    PrintSheet,
    /// Start Cut Mode.
    CutMode,
    /// Open in Design: the Design place with the tier table.
    ShowTiers,
}

impl AfterLanding {
    /// The action of `EditorModel.act_on_selected_design` (1 sheet, 2 Cut Mode, 3 the tiers).
    pub(in crate::gui::editor) const fn from_code(code: i32) -> Option<Self> {
        match code {
            1 => Some(Self::PrintSheet),
            2 => Some(Self::CutMode),
            3 => Some(Self::ShowTiers),
            _ => None,
        }
    }
}

/// The action waiting for its design to land, and which library row it was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::gui::editor) struct PendingAction {
    action: AfterLanding,
    entry_id: i64,
    /// The request token of the load that was started for this action.
    token: u64,
}

/// The request tokens of actions asked for with a load: unique over every window, so a token of
/// one window's request never matches another's.
static NEXT_ACTION_TOKEN: AtomicU64 = AtomicU64::new(1);

/// What one window's Cutting Instructions tab asked of a load, kept in its `EditorState`
/// (so a landing, which replaces that state, drops what no load claimed).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::gui::editor) struct AfterLandingState {
    /// The action asked for by `act_on_selected_design`, while it invokes the load.
    asking: Option<(AfterLanding, i64)>,
    /// The action waiting for the load that was started for it.
    pending: Option<PendingAction>,
    /// The action whose load is applying right now.
    claimed: Option<PendingAction>,
    /// The editor generation of the design that landed in this window, `None` before a landing
    /// (a replaced state starts with none): see [`first_solve_claims_viewport`].
    landed: Option<u64>,
}

impl AfterLandingState {
    /// `action` for library row `entry_id`, local or remote, is about to invoke its load.
    pub(in crate::gui::editor) const fn ask(&mut self, action: AfterLanding, entry_id: i64) {
        self.asking = Some((action, entry_id));
    }

    /// The invoke of the load has returned.
    pub(in crate::gui::editor) const fn end_ask(&mut self) {
        self.asking = None;
    }

    /// A Load Selected was invoked: stamps the action asked for with it with a new request token,
    /// or drops an older action when this load was not asked for by one.
    pub(in crate::gui::editor) fn load_requested(&mut self) {
        self.pending = self
            .asking
            .take()
            .map(|(action, entry_id)| PendingAction {
                action,
                entry_id,
                token: NEXT_ACTION_TOKEN.fetch_add(1, Ordering::Relaxed),
            });
    }

    /// The user cancelled the unsaved-changes question: the action goes at once, it does not wait
    /// for a later landing.
    pub(in crate::gui::editor) const fn drop_pending(&mut self) {
        self.pending = None;
        self.claimed = None;
    }

    /// The token a load that lands as `landing` carries: the explicit Load Selected (also resumed
    /// after Save or Discard) carries the pending action's, a click on a library row none.
    pub(in crate::gui::editor) fn token_for_load(&self, landing: Landing) -> Option<u64> {
        (landing == Landing::ShowEditView)
            .then(|| self.pending.map(|pending| pending.token))
            .flatten()
    }

    /// The load with request token `token` is about to land: the action stamped with that token is
    /// claimed for that landing, any other waiting action is dropped.
    pub(in crate::gui::editor) const fn claim_for_load(&mut self, token: Option<u64>) {
        self.claimed = claimed(self.pending.take(), token);
    }

    /// The claimed action, taken by the landing that follows at once.
    pub(in crate::gui::editor) const fn take_claimed(&mut self) -> Option<PendingAction> {
        self.claimed.take()
    }

    /// A design landed in this window at editor generation `generation`.
    pub(in crate::gui::editor) const fn landed_at(&mut self, generation: u64) {
        self.landed = Some(generation);
    }

    /// The generation of the design that landed last in this window.
    pub(in crate::gui::editor) const fn landed_generation(&self) -> Option<u64> {
        self.landed
    }
}

/// The pending action of the load with `token`, if it is that load's.
const fn claimed(pending: Option<PendingAction>, token: Option<u64>) -> Option<PendingAction> {
    match (pending, token) {
        (Some(p), Some(t)) if p.token == t => Some(p),
        _ => None,
    }
}

/// What the cutter reads when the load an action was asked with brought another design.
const OTHER_ROW_TEXT: &str = "Another design was opened meanwhile. Choose the action again.";

/// The action to run now: the one asked for with this load, when the load brought the row it was
/// asked for. `Err` is the sentence for an action that is dropped.
const fn action_due(
    pending: Option<PendingAction>,
    landed_row: i64,
) -> Result<Option<AfterLanding>, &'static str> {
    match pending {
        None => Ok(None),
        Some(p) if p.entry_id == landed_row => Ok(Some(p.action)),
        Some(_) => Err(OTHER_ROW_TEXT),
    }
}

/// Runs the action a landing was waiting for. `landed_row` is the library row the load was
/// started for.
///
/// Called last in a landing, with no borrow of the editor state held: the action reads the
/// design, and Cut Mode covers the place.
pub(in crate::gui::editor) fn start_claimed_action(
    ui: &MainWindow,
    pending: Option<PendingAction>,
    landed_row: i64,
) {
    match action_due(pending, landed_row) {
        Ok(Some(action)) => run_action(ui, action),
        Ok(None) => {}
        Err(sentence) => show_toast(ui, sentence, MessageKind::Info),
    }
}

/// Does `action` on the design the editor holds.
pub(in crate::gui::editor) fn run_action(ui: &MainWindow, action: AfterLanding) {
    match action {
        AfterLanding::PrintSheet => ui.global::<EditorModel>().invoke_export_cutting_sheet_pdf(),
        AfterLanding::CutMode => ui.global::<CuttingModeModel>().invoke_open_cutting_mode(),
        AfterLanding::ShowTiers => {
            show_edit_view(ui);
            ui.global::<EditorModel>().set_tier_table_collapsed(false);
            // The short one-pane layout shows the tier table only when it is asked for.
            commands::request_pane(ui, commands::PANE_TIER_EDITOR);
        }
    }
}

/// Whether a landing shows the Design place: it asks for it, and no guide is waiting for this
/// design (the guide shows its own stage when it opens).
const fn shows_edit_view(landing: Landing, guide_launch_pending: bool) -> bool {
    matches!(landing, Landing::ShowEditView) && !guide_launch_pending
}

/// Whether the first solve of the design that landed at generation `landed` is still on its
/// way to the viewport: the design has not been edited since (`generation`), a solve is running
/// or about to, and no Library selection or job view took the viewport after the landing.
const fn first_solve_pending(
    landed: Option<u64>,
    generation: u64,
    solve_running: bool,
    library_took_over: bool,
) -> bool {
    matches!(landed, Some(at) if at == generation) && solve_running && !library_took_over
}

/// Shows the Design place on its Tiers tab. The place is not asked to change hands when it is on
/// screen already (nothing moves then, and the viewport is not asked to change hands).
fn show_edit_view(ui: &MainWindow) {
    if !commands::edit_view_showing(ui) {
        commands::show_edit_view(ui);
    }
    show_panel(ui, PanelTab::Tiers);
}

/// A design has landed in the editor `state` and its wholesale refresh has run: remembers the
/// landing (in the window's own state) and shows the Design place as `landing` says (see the
/// module doc).
///
/// Call it before the worked-example guide is told about the new design: the guide's launch
/// ends on that report, and a design a launch asked for must not show the Design place here.
pub(in crate::gui::editor) fn design_landed(
    ui: &MainWindow,
    state: &RefCell<EditorState>,
    landing: Landing,
) {
    {
        let mut editor = state.borrow_mut();
        let generation = editor.current_generation();
        editor.after_landing.landed_at(generation);
    }
    if matches!(landing, Landing::ShowEditView) {
        // The cutter said which design to open. A library row selected just before (its
        // selection has not rested yet) is not judged afterwards: it would be loaded over this
        // design, or shown view-only over it.
        crate::gui::library::diagram_list::cancel_open_for_editing(ui);
    }
    if shows_edit_view(landing, guide::launch_pending()) {
        show_edit_view(ui);
    }
}

/// Whether the design that landed last in this window (`state`) is still waiting for its first
/// solve to claim the viewport, so the Design place need not start another one. `generation` is
/// the editor's live generation, `solve_running` is `EditorModel.solve_running` (raised by the
/// dispatch of a solve), and `library_took_over` is
/// `RenderContext::library_took_over_since(generation)`: a Library row or a job view picked
/// after the landing keeps the viewport, and only the editor's own refresh takes it back.
#[must_use]
pub(in crate::gui::editor) const fn first_solve_claims_viewport(
    state: &AfterLandingState,
    generation: u64,
    solve_running: bool,
    library_took_over: bool,
) -> bool {
    first_solve_pending(
        state.landed_generation(),
        generation,
        solve_running,
        library_took_over,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EditorTierItem, LibraryModel, MessageModel, ParametersModel};
    use pleochroma_cut_ui_units::{Calls, on_ui_thread};
    use slint::{ModelRc, VecModel};

    /// The decision depends on the row the load names, not on what the editor state holds.
    #[test]
    fn an_action_runs_for_the_row_its_load_brought_also_when_the_design_was_recovered() {
        let pending = Some(PendingAction {
            action: AfterLanding::CutMode,
            entry_id: 7,
            token: 1,
        });
        assert_eq!(action_due(pending, 7), Ok(Some(AfterLanding::CutMode)));
        assert_eq!(action_due(pending, 8), Err(OTHER_ROW_TEXT));
        let print = Some(PendingAction {
            action: AfterLanding::PrintSheet,
            entry_id: 3,
            token: 2,
        });
        assert_eq!(action_due(print, 3), Ok(Some(AfterLanding::PrintSheet)));
        assert_eq!(action_due(None, 7), Ok(None));
        assert_eq!(
            OTHER_ROW_TEXT,
            "Another design was opened meanwhile. Choose the action again."
        );
    }

    /// A Cut Mode or a sheet for row `entry_id`.
    const fn waiting(action: AfterLanding, entry_id: i64) -> PendingAction {
        PendingAction {
            action,
            entry_id,
            token: 1,
        }
    }

    /// The load of a row starts the action once, or says why not.
    #[test]
    fn a_landing_runs_the_action_or_says_why_not() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            crate::gui::messages::install(&ui);
            let cut = Calls::<()>::default();
            let sink = cut.sink();
            ui.global::<CuttingModeModel>()
                .on_open_requested(move || sink(()));
            let sheet = Calls::<()>::default();
            let sink = sheet.sink();
            ui.global::<EditorModel>()
                .on_export_cutting_sheet_pdf(move || sink(()));
            for (pending, row, cuts, sheets, said) in [
                (None, 7, 0, 0, ""),
                (Some(waiting(AfterLanding::CutMode, 7)), 7, 1, 0, ""),
                (Some(waiting(AfterLanding::PrintSheet, 7)), 7, 0, 1, ""),
                (Some(waiting(AfterLanding::CutMode, 7)), 8, 0, 0, OTHER_ROW_TEXT),
            ] {
                // An open Cut Mode ignores a second start, which would hide a wrong one.
                ui.global::<CuttingModeModel>().invoke_close();
                start_claimed_action(&ui, pending, row);
                assert_eq!((cut.take().len(), sheet.take().len()), (cuts, sheets));
                assert_eq!(ui.get_toast_message(), said, "{pending:?} {row}");
            }
            assert_eq!(ui.global::<MessageModel>().get_kind(), "info");
        });
    }

    /// The place and the action are there as soon as the calls return, in the order written.
    #[test]
    fn a_landing_shows_the_place_before_it_runs_the_action() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            crate::gui::messages::install(&ui);
            let state = RefCell::new(EditorState::fresh());
            for (landing, tab) in [
                (Landing::ShowEditView, 0),
                (Landing::FromSelection, 1),
                (Landing::StayOnPage, 1),
            ] {
                ui.set_active_tab(1);
                design_landed(&ui, &state, landing);
                assert_eq!(ui.get_active_tab(), tab, "{landing:?}");
                let editor = state.borrow();
                assert_eq!(
                    editor.after_landing.landed_generation(),
                    Some(editor.current_generation())
                );
            }

            let seen = Calls::<i32>::default();
            let sink = seen.sink();
            let weak = ui.as_weak();
            ui.global::<CuttingModeModel>().on_open_requested(move || {
                if let Some(ui) = weak.upgrade() {
                    sink(ui.get_active_tab());
                }
            });
            ui.set_active_tab(1);
            design_landed(&ui, &state, Landing::ShowEditView);
            start_claimed_action(&ui, Some(waiting(AfterLanding::CutMode, 7)), 7);
            assert_eq!(seen.take(), [0]);
            // An open Cut Mode ignores a second start, which would hide a wrong one.
            ui.global::<CuttingModeModel>().invoke_close();
            start_claimed_action(&ui, None, 7);
            assert_eq!(seen.take(), [] as [i32; 0]);
            assert_eq!(ui.get_toast_message(), "");
            start_claimed_action(&ui, Some(waiting(AfterLanding::CutMode, 7)), 8);
            assert_eq!(seen.take(), [] as [i32; 0]);
            assert_eq!(ui.get_toast_message(), OTHER_ROW_TEXT);
        });
    }

    /// Only a landing the cutter asked for turns down a library selection that has not rested.
    #[test]
    fn a_landing_the_cutter_asked_for_drops_a_selection_that_has_not_rested() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let state = RefCell::new(EditorState::fresh());
            let library = ui.global::<LibraryModel>();
            for (landing, drops) in [
                (Landing::ShowEditView, 1),
                (Landing::StayOnPage, 0),
                (Landing::FromSelection, 0),
            ] {
                let before = library.get_selection_rest_request();
                design_landed(&ui, &state, landing);
                assert_eq!(
                    library.get_selection_rest_request() - before,
                    drops,
                    "{landing:?}"
                );
            }
        });
    }

    /// The codes of `EditorModel.act_on_selected_design`.
    #[test]
    fn the_code_three_shows_the_tiers() {
        for (code, action) in [
            (0, None),
            (1, Some(AfterLanding::PrintSheet)),
            (2, Some(AfterLanding::CutMode)),
            (3, Some(AfterLanding::ShowTiers)),
            (4, None),
            (-1, None),
        ] {
            assert_eq!(AfterLanding::from_code(code), action, "{code}");
        }
    }

    /// Each waiting action starts its own thing and nothing else.
    #[test]
    fn each_waiting_action_does_its_own_thing() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let editor = ui.global::<EditorModel>();
            let cutting = ui.global::<CuttingModeModel>();
            let parameters = ui.global::<ParametersModel>();
            let printed = Calls::<()>::default();
            let print = printed.sink();
            editor.on_export_cutting_sheet_pdf(move || print(()));
            let cut = Calls::<()>::default();
            let opened = cut.sink();
            cutting.on_open_requested(move || opened(()));
            // Cut Mode asks for its steps only for a design with tiers.
            editor.set_has_design(true);
            editor.set_tiers(ModelRc::new(VecModel::from(vec![EditorTierItem::default()])));
            ui.set_active_tab(1);
            editor.set_tier_table_collapsed(true);
            editor.invoke_request_pane(0);
            parameters.invoke_show_panel(1);
            let untouched = || {
                assert_eq!(ui.get_active_tab(), 1);
                assert!(editor.get_tier_table_collapsed());
                assert_eq!(editor.get_pane_request(), 0);
                assert_eq!(parameters.get_panel_tab(), 1);
            };

            run_action(&ui, AfterLanding::PrintSheet);
            assert_eq!((printed.take().len(), cut.take().len()), (1, 0));
            untouched();

            run_action(&ui, AfterLanding::CutMode);
            assert_eq!((printed.take().len(), cut.take().len()), (0, 1));
            untouched();

            run_action(&ui, AfterLanding::ShowTiers);
            assert_eq!((printed.take().len(), cut.take().len()), (0, 0));
            assert_eq!(ui.get_active_tab(), 0);
            assert!(!editor.get_tier_table_collapsed());
            assert_eq!(editor.get_pane_request(), 1);
            assert_eq!(parameters.get_panel_tab(), 0);
        });
    }

    /// Cancel on the unsaved-changes question clears the pending action at once, so a
    /// later landing of the same selection by another route finds nothing to run.
    #[test]
    fn cancelling_the_unsaved_question_clears_the_pending_action_at_once() {
        let mut state = AfterLandingState::default();
        asked_with_a_load(&mut state, AfterLanding::CutMode, 7);
        let token = state.token_for_load(Landing::ShowEditView);
        assert!(token.is_some(), "the explicit load carries the token");
        state.drop_pending();
        assert_eq!(state.token_for_load(Landing::ShowEditView), None);
        state.claim_for_load(token);
        assert_eq!(state.take_claimed(), None);
    }

    /// The `act_on_selected_design` handler: asks, the load's handler stamps, the invoke returns.
    fn asked_with_a_load(state: &mut AfterLandingState, action: AfterLanding, entry: i64) {
        state.ask(action, entry);
        state.load_requested();
        state.end_ask();
    }

    /// The pending actions of two windows stay apart (the state is per window, not
    /// a thread-local), and one window's token never claims the other's action.
    #[test]
    fn two_windows_keep_their_pending_actions_apart() {
        let (mut first, mut second) = (AfterLandingState::default(), AfterLandingState::default());
        asked_with_a_load(&mut first, AfterLanding::CutMode, 7);
        assert_eq!(
            second.token_for_load(Landing::ShowEditView),
            None,
            "the other window has none"
        );
        asked_with_a_load(&mut second, AfterLanding::PrintSheet, 9);
        let (a, b) = (
            first.token_for_load(Landing::ShowEditView),
            second.token_for_load(Landing::ShowEditView),
        );
        assert!(
            a.is_some() && b.is_some() && a != b,
            "each window has its own token"
        );
        second.claim_for_load(a);
        assert_eq!(
            second.take_claimed(),
            None,
            "another window's token claims nothing"
        );
        first.claim_for_load(a);
        assert_eq!(
            first.take_claimed().map(|p| p.action),
            Some(AfterLanding::CutMode)
        );
        assert_eq!(
            second.token_for_load(Landing::ShowEditView),
            None,
            "the claim dropped its pending action"
        );
    }

    /// Only the load the action was stamped with claims it; a click-opened design or a
    /// later plain Load Selected never does.
    #[test]
    fn only_the_load_that_was_asked_for_claims_the_action() {
        let mut state = AfterLandingState::default();
        asked_with_a_load(&mut state, AfterLanding::PrintSheet, 3);
        let token = state.token_for_load(Landing::ShowEditView);
        assert_eq!(state.token_for_load(Landing::FromSelection), None);
        state.claim_for_load(state.token_for_load(Landing::FromSelection));
        assert_eq!(state.take_claimed(), None, "a click-opened design");
        asked_with_a_load(&mut state, AfterLanding::PrintSheet, 3);
        let first = state.token_for_load(Landing::ShowEditView);
        state.load_requested();
        assert_eq!(
            state.token_for_load(Landing::ShowEditView),
            None,
            "a plain Load Selected drops it"
        );
        asked_with_a_load(&mut state, AfterLanding::PrintSheet, 3);
        let second = state.token_for_load(Landing::ShowEditView);
        assert_ne!(first, second);
        state.claim_for_load(first);
        assert_eq!(state.take_claimed(), None, "an older request's token");
        assert!(token.is_some());
        asked_with_a_load(&mut state, AfterLanding::PrintSheet, 3);
        state.claim_for_load(state.token_for_load(Landing::ShowEditView));
        assert_eq!(
            state.take_claimed().map(|p| p.action),
            Some(AfterLanding::PrintSheet)
        );
    }

    #[test]
    fn the_design_place_is_asked_for_only_when_it_is_not_on_screen() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let changed = Calls::<()>::default();
            let sink = changed.sink();
            ui.on_active_tab_changed(move || sink(()));
            ui.set_active_tab(1);

            show_edit_view(&ui);
            assert_eq!(ui.get_active_tab(), 0);
            assert_eq!(changed.take().len(), 1);

            show_edit_view(&ui);
            assert_eq!(changed.take().len(), 0);
        });
    }

    #[test]
    fn a_design_that_lands_shows_the_edit_view() {
        assert!(shows_edit_view(Landing::ShowEditView, false));
    }

    #[test]
    fn a_design_from_the_command_line_leaves_the_start_up_page() {
        assert!(!shows_edit_view(Landing::StayOnPage, false));
        assert!(!shows_edit_view(Landing::StayOnPage, true));
    }

    #[test]
    fn a_design_opened_by_a_library_click_moves_nothing() {
        assert!(!shows_edit_view(Landing::FromSelection, false));
        assert!(!shows_edit_view(Landing::FromSelection, true));
    }

    #[test]
    fn a_design_a_guide_asked_for_is_left_to_the_guide() {
        assert!(!shows_edit_view(Landing::ShowEditView, true));
    }

    /// The landing is remembered per window, not per thread: a landing of one
    /// window never makes another window's first solve claim the viewport, and a replaced state
    /// (which starts from the default) has no landing.
    #[test]
    fn the_landing_generation_is_kept_per_window() {
        let (mut first, second) = (AfterLandingState::default(), AfterLandingState::default());
        assert_eq!(first.landed_generation(), None);
        first.landed_at(7);
        assert!(first_solve_claims_viewport(&first, 7, true, false));
        assert!(
            !first_solve_claims_viewport(&second, 7, true, false),
            "another window"
        );
        first = AfterLandingState::default();
        assert!(
            !first_solve_claims_viewport(&first, 7, true, false),
            "a replaced state"
        );
    }

    #[test]
    fn the_first_solve_of_an_unedited_landing_claims_the_viewport() {
        assert!(first_solve_pending(Some(7), 7, true, false));
    }

    #[test]
    fn the_edit_view_reclaims_the_viewport_itself_in_every_other_case() {
        // Nothing landed yet.
        assert!(!first_solve_pending(None, 7, true, false));
        // The design was edited since it landed.
        assert!(!first_solve_pending(Some(7), 8, true, false));
        // The solve finished, failed or was abandoned.
        assert!(!first_solve_pending(Some(7), 7, false, false));
        // A Library row or a job view took the viewport after the landing.
        assert!(!first_solve_pending(Some(7), 7, true, true));
    }
}
