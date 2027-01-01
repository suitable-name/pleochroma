//! The CAD editing panels of the web app: the Design dock's tier table
//! and command bar, tier editing, and the unsaved-changes dialog.
//!
//! # Layout
//!
//! - [`table`]: builds the tier-table rows (`pleochroma_editor::view_model::rows`), the
//!   solve status and the warning list from [`WebApp`](crate::app::state::WebApp), keeps
//!   `TierTableModel` in step with it (a 100 ms poll plus an immediate [`table::sync`]
//!   after every edit), and wires the table's own callbacks.
//! - [`selection`]: selecting tiers (plain, Ctrl/Shift multi-select, arrow keys, warning
//!   jumps) and keeping `WebApp::selected_tier` and `EditorSession::multi_selected` in
//!   step with the Solid and Diagram views.
//! - [`edit`]: the editing actions (delete, duplicate, move, detach, adopt, pin, steps,
//!   mirror, Solve, auto-solve) and [`edit::finish_edit`], the one path every edit ends in
//!   (refresh, persist, auto-solve); [`edit_add`] is quick-add.
//! - [`nudge`]: the inline angle cell's commit and the coalesced nudge.
//! - [`orbit_tools`]: Complete orbit and Mirror indices.
//! - [`unsaved`]: the Save / Discard / Cancel dialog in front of every action that would
//!   replace a design with unsaved changes ([`unsaved::confirm_discard`]).
//!
//! The inspector, design settings, New Design dialog, Optimize, Retarget and Baseline
//! panels live in their own modules, declared below:
//!
//! - [`inspector`]: the Tier / Preform / Optimize / Cutting Instructions tabs and the refresh of every
//!   one of these panels ([`inspector::refresh`]);
//! - [`settings`]: the Design settings dialog (gear, symmetry, details, printed proportions);
//! - [`stone`]: the inspector's Stone tab (the material card, Material Menu, material list,
//!   RI override, body color tiles, the SIZE section's Girdle Width and the stone effects);
//! - [`material_editor`]: the Gem Material Editor dialog, opened from the Stone tab's Material
//!   Menu ("New/Edit Material...");
//! - [`new_design`]: the full New Design dialog over the template gallery;
//! - [`optimize`] and [`retarget`]: the searches that run in the solve Worker;
//! - [`deep_solve`]: Deep Solve, the check of the stone against its printed proportions,
//!   which runs in the solve Worker beside them (its section is on the Optimize tab);
//! - [`baseline`]: the Baseline store, its figures from the figures Worker, and Compare to
//!   Baseline;
//! - [`compare`]: the compare view opened from the Baseline table ("Compare Visually...") and
//!   a Design Paths card ("Compare...") in the compare dialog, from the Optimize tab's
//!   "Compare..." inline in the main view area and from the Retarget dialog embedded in it:
//!   solid and traced frames, the overlay and the figures strip on the figures Worker, with
//!   Keep After through Optimize's or Retarget's own Apply handler;
//! - [`tune`]: the Optimize tab's Tune view, the tiers tuned by hand one at a time with a small
//!   sweep of the picked tier's angle in the analysis Worker;
//! - [`paths`]: the Optimize tab's Paths view (Design Paths): Look at This Design and Explore
//!   Paths in the analysis Worker, with the compact list of paths;
//! - [`material_reference`]: the Material Reference dialog (Design > Material Reference... and
//!   the Design settings' Details...).
//! - [`preferences`]: applies the Preferences dialog's stored choices at start-up and stores
//!   a change of the interface mode (the header's Simple | Advanced pill and the dialog's
//!   Interface section), of Larger Handles (the dialog's Direct Manipulation switch), of the
//!   Interface Scale and of High Contrast (the dialog's Appearance controls; High Contrast
//!   switches the kit `Theme`'s palette at once).
//! - `settings::machine`: the Preferences dialog's Faceting Machine preference, published to
//!   `FacetingMachineModel` and stored in the settings payload.
//! - [`commands`]: the command palette (Edit > Command Palette..., Ctrl+K): the window's state
//!   as the shared command checks read it, the rows for the typed query and the actions.
//! - [`raw_text`]: the Edit as Text dialog (Edit > Edit as Text...): the cutting instructions
//!   as editable `.asc` text with a live check, Apply in one undo step and a line comparison
//!   with the saved file or the Baseline.
//! - [`sweep`]: the Angle Sweep dialog (Edit > Angle Sweep...): one tier's angle over a range
//!   or two tiers' angles over a grid, run on the analysis lane of the Worker pool.
//!
//! The tutorial browser's listing and the finished marks are [`tutorials`].
//!
//! Cutting Mode's model (the steps, the current step and the done marks, no window) is
//! [`cutting_mode`]; its screen is wired separately.
//!
//! The guided walkthrough is [`guide`]: the shared step content, the automatic
//! advance and the controls it locks.
//!
//! The Trials store is [`trials`]: the designs kept this session, the hooks that record them,
//! the timer that watches the history and the push into `TrialsModel`; `trials::actions` is
//! the Trials view's controls (Keep as Trial, the preview on the stone, Restore, Compare to
//! Current, Set as Baseline, Save as Variant..., Delete, the star and the note, the sort,
//! Record Every Change, Re-score Trials and Measure the Pattern).

pub mod baseline;
pub mod color_pattern;
pub mod commands;
pub mod compare;
pub mod cutting_mode;
pub mod deep_solve;
pub mod edit;
pub mod edit_add;
pub mod guide;
pub mod history;
pub mod inspector;
pub mod material_editor;
pub mod material_reference;
pub mod new_design;
pub mod nudge;
pub mod optimize;
pub mod orbit_tools;
pub mod paths;
pub mod preferences;
pub mod raw_text;
pub mod retarget;
pub mod selection;
pub mod settings;
pub mod stone;
pub mod sweep;
pub mod table;
pub mod trials;
pub mod tune;
pub mod tutorials;
pub mod unsaved;
pub mod variants;
pub mod verdict;

use crate::{AppWindow, app::Ctx};

/// Applies the texts of single fields that are typed and not entered. `false`: one was refused,
/// and the reason is on screen.
pub fn settle_fields(ctx: &Ctx) -> bool {
    inspector::settle_annotations(ctx)
        && inspector::settle_yield(ctx)
        && tune::settle_angle(ctx)
        && stone::settle_index(ctx)
        && trials::settle_note(ctx)
}

/// The first step of every action on the design: queued nudges, changed forms and typed texts
/// go in. `false`: stop.
pub fn settle_typed(ctx: &Ctx) -> bool {
    nudge::flush(ctx);
    // After a design was opened the fields hold the old texts until the next push.
    inspector::refresh(ctx);
    inspector::settle_forms(ctx)
        && table::settle_cell(ctx)
        && settle_fields(ctx)
        && settings::settle_details(ctx)
}

/// [`settle_typed`] for a press on a handle: `false` also when it changed the design, because
/// the handle on screen belongs to the design before.
pub fn settle_in_place(ctx: &Ctx) -> bool {
    let before = ctx.state.borrow().generation();
    settle_typed(ctx) && ctx.state.borrow().generation() == before
}

/// Wires the editor's callbacks. Call once from `app::main`, after `app::callbacks::wire`.
/// Other editor modules (the inspector, design settings, Optimize, ...) add their own
/// `wire` calls here.
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    unsaved::wire(ui, ctx);
    table::wire(ui, ctx);
    inspector::wire(ui, ctx);
    settings::wire(ui, ctx);
    stone::wire(ui, ctx);
    material_editor::wire(ui, ctx);
    color_pattern::wire(ui, ctx);
    settings::machine::wire(ui, ctx);
    preferences::wire(ui, ctx);
    commands::wire(ui, ctx);
    optimize::wire(ui, ctx);
    paths::wire(ui, ctx);
    deep_solve::wire(ui, ctx);
    retarget::wire(ui, ctx);
    material_reference::wire(ui, ctx);
    new_design::wire(ui, ctx);
    baseline::wire(ui, ctx);
    compare::wire(ui, ctx);
    tune::wire(ui, ctx);
    trials::wire(ui, ctx);
    guide::wire(ui, ctx);
    verdict::wire(ui, ctx);
    history::wire(ui, ctx);
    trials::actions::wire(ui, ctx);
    variants::wire(ui, ctx);
    raw_text::wire(ui, ctx);
    sweep::wire(ui, ctx);
    crate::library::wire(ui, ctx);
    crate::planner::wire(ui, ctx);
}
