//! The Inspector's "History" tab: every step of the open design's undo history as a list,
//! with a small picture of the design at each step, and a click to go back to it.
//!
//! The list, the pictures and the jump all work on the editor's own history (see
//! `pleochroma_editor::EditorSession::history_entries_ref`, `jump_to` and `history_snapshot`);
//! this module is the glue to the tab (`ui/components/editor_inspector/history_tab.slint`,
//! state in `ui/models/history.slint`).
//!
//! # Keeping the list current
//!
//! Many places change the design (every edit callback, Undo, Redo, Optimize, Retarget, the
//! drag handles), and none of them should have to know about this tab. So a UI-thread timer
//! ([`TICK`]) looks at a cheap [`Signature`] of the editor (design epoch, edit generation,
//! undo and redo depth, picture size) and rebuilds the rows only when it changed -- and only
//! while the tab is showing. The tab also asks for an immediate refresh when it is opened,
//! and a jump refreshes right away. The rows are updated in place (row by row), so the list
//! keeps its scroll position while a drag adds steps.
//!
//! # Pictures
//!
//! A row asks `HistoryModel.thumbnail` for its picture, and only the rows in view exist (the
//! list is virtualised), so only the pictures you can see are drawn. The callback answers
//! from a cache ([`thumbs::ThumbCache`], keyed by [`thumbs::ThumbKey`]: the design's id and
//! the size) and, on a miss, queues the picture for the [`worker::Worker`]
//! thread, which works out the design at that step on a copy, solves it and draws it with
//! the flat solid raster. Nothing here ever waits for the thread: the timer collects finished
//! pictures and bumps `HistoryModel.thumb_version` so the visible rows ask again. A row without
//! a picture says why ([`render::NoPicture`]). The thread starts with the first picture asked
//! for; if the system refuses it, the row says so at once, and a later request or opening the
//! tab again tries once more.
//!
//! # Jump
//!
//! A row names a design, not a step number: a click goes to where that design stands now,
//! and is refused only when the history no longer holds it (it was undone and a new change
//! replaced it, or a nudge was merged into it). A click calls `EditorSession::jump_to_mapped` and then the same refresh Undo and Redo end
//! in (`refresh_after_renumbering_move`: the selected row follows its tier, then a full
//! re-solve, selection check, preview replan). Jumping is not itself a step, so every step
//! stays where it is and the cutter can jump back; a new change after a jump back drops the
//! undone steps, as after an ordinary undo.

mod render;
mod rows;
#[cfg(test)]
mod tests;
mod thumbs;
mod worker;

use crate::gui::messages::MessageKind;
use super::{
    callbacks::{HistoryMove, refresh_after_jump},
    state::EditorState,
};
use crate::{
    EditorModel, GuideModel, HistoryModel, HistoryRowData, HistoryThumb, MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        show_toast,
        solid_preview::preview_state::{SolidLastSolved, SolidPreviewState},
        thread_start::refusal_sentence,
    },
};
use pleochroma_editor::HistoryDesignId;
use render::NoPicture;
pub(super) use render::{ThumbRenderer, draw_design};
use rows::{RowView, build_rows};
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex, atomic::Ordering},
    time::Duration,
};
use thumbs::{CACHE_CAPACITY, Lookup, ThumbCache, ThumbKey, edge_px};
use worker::{Finished, Outcome, RenderSnapshot, Worker};

/// How often the timer looks for a changed history and finished pictures.
const TICK: Duration = Duration::from_millis(150);

/// `n` as the `int` Slint wants, saturating.
fn to_i32(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// What decides whether the rows are out of date.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Signature {
    /// The design epoch: bumped when New / Open / Load swap in another design.
    epoch: u64,
    /// The edit generation: bumped by every edit, undo, redo and jump.
    generation: u64,
    /// Steps that can be undone.
    undo: usize,
    /// Steps that can be redone.
    redo: usize,
    /// The picture edge in physical pixels (the window's scale factor changed).
    edge_px: u32,
}

impl Signature {
    fn of(state: &EditorState, edge_px: u32) -> Self {
        Self {
            epoch: state.design_epoch.load(Ordering::Relaxed),
            generation: state.current_generation(),
            undo: state.history().len_undo(),
            redo: state.history().len_redo(),
            edge_px,
        }
    }
}

/// What stands in a row's picture box while its picture is being drawn.
const DRAWING_TEXT: &str = "Drawing";

/// The picture a row shows while there is none yet.
fn waiting_thumb() -> HistoryThumb {
    HistoryThumb {
        picture: Image::default(),
        waiting: true,
        text: DRAWING_TEXT.into(),
    }
}

/// A finished picture.
fn ready_thumb(picture: Image) -> HistoryThumb {
    HistoryThumb {
        picture,
        waiting: false,
        text: slint::SharedString::default(),
    }
}

/// The row of a picture there is none of, saying why.
fn missing_thumb(why: NoPicture) -> HistoryThumb {
    HistoryThumb {
        picture: Image::default(),
        waiting: false,
        text: why.text().into(),
    }
}

/// The edge a row's picture is drawn at, from the height it is shown at.
fn picture_edge(ui: &MainWindow) -> u32 {
    edge_px(
        ui.global::<HistoryModel>().get_picture_height(),
        ui.window().scale_factor(),
    )
}

/// The Slint row for a [`RowView`]; the only place that makes the row's text.
fn to_row_data(view: &RowView<'_>) -> HistoryRowData {
    HistoryRowData {
        position: to_i32(view.position),
        title: view.title.into(),
        detail: view.detail.text().into(),
        current: view.current,
        undone: view.detail.undone(),
        start: view.detail.start(),
    }
}

/// Whether the row in the list already shows `view`.
///
/// A step's second line follows from its number and its undone mark; only the "Start" row's
/// sentence is compared.
fn shows(row: &HistoryRowData, view: &RowView<'_>) -> bool {
    row.position == to_i32(view.position)
        && row.title.as_str() == view.title
        && row.current == view.current
        && row.undone == view.detail.undone()
        && row.start == view.detail.start()
        && (!view.detail.start() || row.detail.as_str() == view.detail.text())
}

/// Everything the tab keeps between ticks. UI thread only.
struct Panel {
    /// The rows the list shows.
    model: Rc<VecModel<HistoryRowData>>,
    /// What the rows were built from.
    signature: Option<Signature>,
    /// The design of every row, indexed by position.
    designs: Vec<HistoryDesignId>,
    /// The picture edge in physical pixels the rows were built for.
    edge_px: u32,
    cache: ThumbCache<Image>,
    worker: Worker,
    /// `HistoryModel.thumb_version`: bumped whenever pictures may have changed.
    version: i32,
    /// `HistoryModel.current_position` and `step_count`, as last built.
    current_position: usize,
    step_count: usize,
    /// The design the history stood at when the rows were last built.
    current_design: Option<HistoryDesignId>,
    /// `HistoryModel.moves`: counts up whenever the design stands somewhere else.
    moves: i32,
    /// The last start of the picture thread was refused.
    refused: bool,
}

impl Panel {
    fn new(model: Rc<VecModel<HistoryRowData>>) -> Self {
        Self {
            model,
            signature: None,
            designs: Vec::new(),
            edge_px: 0,
            cache: ThumbCache::new(CACHE_CAPACITY),
            worker: Worker::new(),
            version: 0,
            current_position: 0,
            step_count: 0,
            current_design: None,
            moves: 0,
            refused: false,
        }
    }

    /// A row's picture: from the cache, or marked as being drawn and queued. Never waits.
    fn thumbnail(&mut self, position: i32) -> HistoryThumb {
        let Some(design) = usize::try_from(position)
            .ok()
            .and_then(|position| self.design_at(position))
        else {
            return waiting_thumb();
        };
        let key = ThumbKey {
            design,
            edge_px: self.edge_px,
        };
        match self.cache.lookup(&key) {
            Lookup::Ready(picture) => ready_thumb(picture),
            Lookup::Failed(why) => missing_thumb(why),
            Lookup::Waiting => waiting_thumb(),
            Lookup::Requested => self.request(key),
        }
    }

    /// Queues the picture of `key` and gives what its row shows meanwhile.
    fn request(&mut self, key: ThumbKey) -> HistoryThumb {
        match self.worker.request(key.clone()) {
            Ok(()) => {
                if self.refused {
                    self.cache.forget_unstarted();
                    self.refused = false;
                }
                waiting_thumb()
            }
            Err(error) => {
                tracing::warn!(
                    "{}",
                    refusal_sentence("The history pictures could not be drawn", &error)
                );
                self.cache.store_failed(key, NoPicture::NotStarted);
                self.refused = true;
                missing_thumb(NoPicture::NotStarted)
            }
        }
    }

    /// Lets the rows ask again for the pictures that were never started. Does nothing
    /// without a refusal.
    fn retry_unstarted(&mut self) {
        if self.refused {
            self.cache.forget_unstarted();
            self.refused = false;
            self.bump_version();
        }
    }

    /// Takes in the pictures the worker finished. Returns whether there were any (the
    /// visible rows then have to ask again).
    fn collect_finished(&mut self) -> bool {
        let finished = self.worker.take_finished();
        if finished.is_empty() {
            return false;
        }
        for Finished { key, outcome } in finished {
            match outcome {
                Outcome::Ready(pixels) => self
                    .cache
                    .store_ready(key, crate::bridge::pixel_buffer::rgba_image(pixels)),
                Outcome::None(why) => self.cache.store_failed(key, why),
                Outcome::Stale => self.cache.forget_waiting(&key),
            }
        }
        self.bump_version();
        true
    }

    /// Rebuilds the rows, their designs and the worker's snapshot when `state`'s history
    /// differs from what they were built from, or the picture size changed.
    ///
    /// Returns whether it did.
    fn sync(&mut self, state: &EditorState, edge: u32) -> bool {
        let signature = Signature::of(state, edge);
        if self.signature == Some(signature) {
            return false;
        }
        let entries = state.history_entries_ref();
        let position = state.history_position();
        self.designs = state.history_identities();
        self.edge_px = edge;
        // A history that has dropped nothing has no revision at its base.
        let start_moved = self
            .designs
            .first()
            .is_some_and(|start| start.revision().is_some());
        self.push_rows(&build_rows(&entries, position, start_moved));
        if let Some(start) = self.designs.first() {
            self.cache.retain_document(start);
        }
        self.worker.set_snapshot(Arc::new(RenderSnapshot::new(
            edge,
            state.history_snapshot(),
        )));
        self.current_position = position;
        self.step_count = entries.len();
        let current_design = Some(state.current_design_id());
        if self.current_design != current_design {
            self.current_design = current_design;
            self.moves = self.moves.wrapping_add(1);
        }
        self.signature = Some(signature);
        self.bump_version();
        true
    }

    /// Makes the list show `rows`, writing only the rows that differ, so the list keeps its
    /// scroll position and its row components. Returns how many rows were written.
    ///
    /// The list is newest first, so the rows are compared from the bottom and a new step is
    /// inserted at the top: the older rows keep their elements.
    fn push_rows(&self, rows: &[RowView<'_>]) -> usize {
        let have = self.model.row_count();
        let same = (0..have.min(rows.len()))
            .take_while(|&back| {
                self.model
                    .row_data(have - 1 - back)
                    .is_some_and(|row| shows(&row, &rows[rows.len() - 1 - back]))
            })
            .count();
        let (old_top, new_top) = (have - same, rows.len() - same);
        let both = old_top.min(new_top);
        let mut written = 0;
        for offset in 0..both {
            let index = old_top - both + offset;
            let view = &rows[new_top - both + offset];
            if self
                .model
                .row_data(index)
                .is_none_or(|row| !shows(&row, view))
            {
                self.model.set_row_data(index, to_row_data(view));
                written += 1;
            }
        }
        for _ in both..old_top {
            self.model.remove(0);
        }
        for (index, view) in rows[..new_top - both].iter().enumerate() {
            self.model.insert(index, to_row_data(view));
            written += 1;
        }
        written
    }

    /// The design of the row at `position`, as the list shows it now.
    fn design_at(&self, position: usize) -> Option<HistoryDesignId> {
        self.designs.get(position).cloned()
    }

    const fn bump_version(&mut self) {
        self.version = self.version.wrapping_add(1);
    }

    /// Writes the numbers the tab reads into `HistoryModel`.
    fn publish(&self, ui: &MainWindow) {
        let model = ui.global::<HistoryModel>();
        model.set_current_position(to_i32(self.current_position));
        model.set_step_count(to_i32(self.step_count));
        model.set_thumb_version(self.version);
        model.set_moves(self.moves);
    }
}

/// What the callbacks of the tab share. Owned by the callbacks of the window it was wired for,
/// so the timer, the picture thread and the history snapshot go with the window: nothing here
/// is kept in a thread-local.
struct Deps {
    state: Rc<RefCell<EditorState>>,
    render_ctx: Arc<Mutex<RenderContext>>,
    preview_state: Arc<SolidPreviewState>,
    solid_last_solved: SolidLastSolved,
    panel: RefCell<Panel>,
    /// The timer behind [`TICK`]; it holds this state weakly.
    ticker: RefCell<Option<slint::Timer>>,
}

/// Whether the History tab is on screen (selected and its section not collapsed).
fn history_tab_showing(ui: &MainWindow) -> bool {
    let editor = ui.global::<EditorModel>();
    editor.get_inspector_tab() == pleochroma_editor::guide::InspectorTab::History.index() && !editor.get_inspector_collapsed()
}

/// One look at the editor: collects finished pictures and, while the tab shows, rebuilds the
/// list if the history moved.
///
/// A no-op when the panel or the state is busy (a callback is in the middle of using it); the
/// next tick tries again.
fn refresh(ui: &MainWindow, deps: &Deps) {
    let Ok(mut panel) = deps.panel.try_borrow_mut() else {
        return;
    };
    let mut changed = panel.collect_finished();
    if history_tab_showing(ui)
        && let Ok(state) = deps.state.try_borrow()
    {
        changed |= panel.sync(&state, picture_edge(ui));
    }
    if changed {
        panel.publish(ui);
    }
}

/// The step a click goes to: where the design of the clicked row stands now. `None` when the
/// list showed no such row, or when the history no longer holds its design.
fn clicked_position(clicked: Option<&HistoryDesignId>, state: &EditorState) -> Option<usize> {
    clicked.and_then(|design| state.history_position_of(design))
}

const STALE_LIST_TEXT: &str = "The history changed. Choose the step again.";

/// Goes to step `position` and refreshes everything a move along the history refreshes.
fn jump(ui: &MainWindow, deps: &Deps, position: i32) {
    // The same lock the Undo and Redo buttons have.
    if !ui.global::<GuideModel>().invoke_allows_history() {
        return;
    }
    let Ok(position) = usize::try_from(position) else {
        return;
    };
    // The design of the row as the cutter saw it, before a pending edit is flushed into the
    // history. A row names a design; it can only be gone when it was undone and a new change
    // replaced it, or when a nudge was merged into it.
    let clicked = deps
        .panel
        .try_borrow()
        .ok()
        .and_then(|panel| panel.design_at(position));
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let target = {
        let Ok(state) = deps.state.try_borrow() else {
            return;
        };
        clicked_position(clicked.as_ref(), &state)
    };
    let Some(position) = target else {
        show_toast(ui, STALE_LIST_TEXT, MessageKind::Info);
        refresh(ui, deps);
        return;
    };
    {
        let Ok(mut state) = deps.state.try_borrow_mut() else {
            return;
        };
        // The map is every undo or redo of the jump composed into one, so the selected
        // row follows its tier across the whole jump (also one that stopped early).
        let (result, renumbering) = state.jump_to_mapped(position);
        let change = match &result {
            Ok(outcome) => outcome.change,
            Err(failure) => {
                show_toast(
                    ui,
                    &format!("Could not go to that step. {failure}"),
                    MessageKind::Error,
                );
                failure.change
            }
        };
        if let Some(change) = change {
            // A jump over finish-only steps alone keeps a solved design solved; any geometry
            // step crossed, or a failed replay, refreshes in full.
            refresh_after_jump(
                ui,
                &deps.render_ctx,
                &deps.preview_state,
                &deps.solid_last_solved,
                &mut state,
                &result,
                &HistoryMove::new(change, renumbering),
            );
        }
    }
    refresh(ui, deps);
}

/// Wires the History tab: its picture lookup, the jump, the "opened" refresh and the timer
/// that keeps the list current. Called once from `setup_editor_callbacks`.
pub(in crate::gui::editor) fn setup_history_panel(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    let model = Rc::new(VecModel::<HistoryRowData>::default());
    let history = ui.global::<HistoryModel>();
    history.set_rows(ModelRc::from(Rc::clone(&model)));

    let deps = Rc::new(Deps {
        state: Rc::clone(state),
        render_ctx: Arc::clone(render_ctx),
        preview_state: Arc::clone(preview_state),
        solid_last_solved: Arc::clone(solid_last_solved),
        panel: RefCell::new(Panel::new(model)),
        ticker: RefCell::new(None),
    });

    // Asked while a row is drawn, with a panel that is busy only if a refresh is in the
    // middle of writing the list: that row shows "Drawing" and asks again at the next bump.
    let lookup_deps = Rc::clone(&deps);
    history.on_thumbnail(move |position, _version| {
        lookup_deps
            .panel
            .try_borrow_mut()
            .map_or_else(|_| waiting_thumb(), |mut panel| panel.thumbnail(position))
    });

    let jump_deps = Rc::clone(&deps);
    let jump_weak = ui.as_weak();
    history.on_jump(move |position| {
        if let Some(ui) = jump_weak.upgrade() {
            jump(&ui, &jump_deps, position);
        }
    });

    let opened_deps = Rc::clone(&deps);
    let opened_weak = ui.as_weak();
    history.on_opened(move || {
        if let Some(ui) = opened_weak.upgrade() {
            if let Ok(mut panel) = opened_deps.panel.try_borrow_mut() {
                panel.retry_unstarted();
                panel.publish(&ui);
            }
            refresh(&ui, &opened_deps);
        }
    });

    // The timer holds the state weakly and the state holds the timer; the window's callbacks
    // own the state, so a released window stops the timer and the picture thread.
    let timer = slint::Timer::default();
    let (tick_weak, owner) = (ui.as_weak(), Rc::downgrade(&deps));
    timer.start(slint::TimerMode::Repeated, TICK, move || {
        if let Some(ui) = tick_weak.upgrade()
            && let Some(deps) = owner.upgrade()
        {
            refresh(&ui, &deps);
        }
    });
    *deps.ticker.borrow_mut() = Some(timer);
}
