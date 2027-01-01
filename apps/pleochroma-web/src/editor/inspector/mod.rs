//! The inspector (Tier / Preform / Stone / Optimize / Schedule / History tabs), the panels beside it
//! and their refresh.
//!
//! # State and refresh
//!
//! The design lives in [`WebApp`](crate::app::state::WebApp); the panels are pushed from
//! it into the Slint globals `InspectorModel`, `DesignSettingsModel`, `StoneModel` and
//! `OptimizeModel` by [`refresh`]. A 100 ms poll compares a small fingerprint (design generation, dirty
//! marker, selection, solve, the visible tab) with the last push and refreshes when
//! it changed -- how an edit made anywhere (the tier table, the Solid view, undo,
//! open, an asynchronous solve result) reaches these panels without those modules
//! calling in -- and every edit made here ends in [`finish`], which refreshes at once.
//!
//! # The tier form
//!
//! The form's five fields are scratch state seeded from the selected tier and committed
//! only by Save / Add Tier (`form`). A selection change never silently discards a typed
//! draft, and undo / redo re-seed a clean form. A driven tier's Angle field shows its
//! relation (`=P1 - 2`); Remove Relation keeps the angle and frees the tier. The Meet Point
//! row is pushed by the views' pick module (`views::manip::pick`), not by this one: it needs
//! the views' masts and frames.
//!
//! # The concave form
//!
//! A concave tier (the design's separate list of tool-cut facets) has its own form in the
//! same Tier tab (`concave`): `InspectorModel.concave-mode` swaps it in while
//! `EditorSession::selected_concave` is the selection (or a "New Concave Tier" draft is
//! open) and swaps the flat form back when a flat tier is selected. It follows the flat
//! form's rules (a draft survives a selection change behind a Keep / Discard choice, undo
//! and redo re-seed a clean form) and adds a stale guard: a save is refused when the tier
//! it would overwrite changed since the form was seeded, unless the user chose Keep Draft.
//! A save ends in [`finish_no_tier`], so the design is re-solved (the render's tools come
//! back with the solve).
//!
//! # Modules
//!
//! - `form`: seeding, the dirty-draft guard, the live margin bar and Save / Add Tier;
//! - `concave`: the same for a concave tier (its form, stale guard and Save / Add);
//! - `facets`: the chips, add / rotate / mirror, cheater offset and tier note;
//! - `surface`: the Surface Finish section (grade, Custom values, Custom Angle, No Sweep and
//!   the per-facet override) and its `SurfaceModel` state;
//! - `preform`: the Preform tab's Apply Preform and Apply Yield Inputs;
//! - `readouts`: the Solved section, the proportions and yield figures, the schedule rows;
//! - `poll`: the fingerprint and the refresh orchestration.

pub mod concave;
mod facets;
mod form;
mod poll;
mod preform;
mod readouts;
mod surface;

pub use facets::settle_annotations;
pub use form::open_anchor;
pub use poll::refresh;
pub use preform::settle_yield;

use crate::{
    AppWindow, InspectorModel,
    app::{
        Ctx,
        state::{DesignState, WebApp},
    },
    editor::{
        edit::{Dirty, finish_edit, finish_edit_after_solve},
        settle_fields,
    },
};
use slint::ComponentHandle;
use pleochroma::{geometry::meet_solver::SolvedTier, optics::materials::GemMaterial};
use pleochroma_cut_core::Design;
use pleochroma_editor::{
    scratch::ScratchGroups,
    view_model::{
        TierRow,
        rows::{tier_items_from_solved, tier_items_stale},
    },
};
use std::{cell::OnceCell, collections::BTreeSet};

/// Everything one refresh pushes from: the app, the design, what changed since the last
/// push, and the values every panel needs.
pub struct PushCtx<'a> {
    /// The window whose globals are written.
    pub ui: &'a AppWindow,
    /// The callback context (for the compare surface an edit or replacement closes).
    pub ctx: &'a Ctx,
    /// The whole app state (read-only for the push).
    pub app: &'a WebApp,
    /// The loaded design and its session.
    pub design_state: &'a DesignState,
    /// `design_state.session.design`.
    pub design: &'a Design,
    /// Which form groups changed since the last push (see `pleochroma_editor::scratch`).
    pub delta: &'a ScratchGroups,
    /// The last solve, when it matches the design's generation.
    pub solved: Option<&'a [SolvedTier]>,
    /// The design's effective refractive index (custom-material aware).
    pub n_d: f64,
    /// The session's custom materials.
    pub custom: &'a [GemMaterial],
    /// The design was replaced wholesale (New, Open, restore) since the last push.
    pub replaced: bool,
    /// The selection of the last push (`None` when nothing was selected, or on a
    /// replacement).
    pub previous_selection: Option<usize>,
    /// The design generation of the last push.
    pub previous_generation: Option<u64>,
    /// The tier count of the last push.
    pub previous_tiers: usize,
    /// The inspector tab showing (`InspectorModel.tab`: 0 Tier, 1 Preform, 2 Optimize,
    /// 3 Schedule, 4 History, 5 Stone).
    pub tab: i32,
    /// Whether the inspector is collapsed.
    pub collapsed: bool,
    /// The tier rows, built on first use (see [`Self::rows`]).
    rows_cell: OnceCell<Vec<TierRow>>,
}

impl PushCtx<'_> {
    /// The tier rows of the design as the tier table shows them: from the last solve when
    /// it is current, otherwise without one. Built once per push, only when a panel needs
    /// them.
    pub fn rows(&self) -> &[TierRow] {
        self.rows_cell.get_or_init(|| {
            self.solved.map_or_else(
                || tier_items_stale(self.design, self.n_d),
                |solved| tier_items_from_solved(self.design, solved, self.n_d),
            )
        })
    }

    /// The selected tier, if it exists.
    #[must_use]
    pub fn selected(&self) -> Option<usize> {
        self.app
            .selected_tier
            .filter(|&i| i < self.design.tiers.len())
    }

    /// The selected concave tier (an index into `design.concave_tiers`), if it exists.
    ///
    /// `EditorSession::selected_concave` is the one source of truth; whoever selects a
    /// concave row sets it and clears the flat selection.
    #[must_use]
    pub fn selected_concave(&self) -> Option<usize> {
        self.design_state
            .session
            .selected_concave
            .filter(|&i| i < self.design.concave_tiers.len())
    }
}

/// Ends every edit made from these panels: the shared edit path (design summary,
/// auto-solve, persistence, the views, the tier table), then the panels themselves.
/// Call with no `RefCell` borrow held.
pub fn finish(ctx: &Ctx, dirty: Dirty) {
    finish_edit(ctx, dirty);
    refresh(ctx);
}

/// [`finish`] for a History-tab jump, whose solve was already kept or left stale by
/// `WebApp::keep_solve_after_jump`.
pub fn finish_jump(ctx: &Ctx, dirty: Dirty) {
    finish_edit_after_solve(ctx, dirty);
    refresh(ctx);
}

/// [`finish`] for an edit that moves no tier's mast (a material or note edit).
pub fn finish_no_tier(ctx: &Ctx) {
    finish(ctx, Dirty::Tiers(BTreeSet::new()));
}

/// [`finish`] for an edit of the stone's size (width, preform) or of the index offset: marks the
/// tiers whose masts it can move.
pub fn finish_size(ctx: &Ctx) {
    let moved = ctx
        .state
        .borrow()
        .design
        .as_ref()
        .map_or_default(|state| state.session.design.tiers_moved_by_size());
    finish(ctx, Dirty::Tiers(moved));
}

/// Saves the changed forms of tiers that exist, the flat one first.
pub fn settle_forms(ctx: &Ctx) -> bool {
    form::settle(ctx) && concave::settle(ctx)
}

/// Wires the inspector's callbacks and starts the refresh poll.
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    form::wire(ui, ctx);
    concave::wire(ui, ctx);
    facets::wire(ui, ctx);
    surface::wire(ui, ctx);
    preform::wire(ui, ctx);
    let c = ctx.clone();
    ui.global::<InspectorModel>().on_place_left(move || {
        // A refused text stays where it was typed, and the refusal has been said.
        let _ = settle_fields(&c);
    });
    poll::start(ctx);
}
