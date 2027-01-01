//! Design Paths in the browser: the Optimize tab's Paths view (`ui/editor/paths_view.slint`, state
//! in `ui/editor/paths_model.slint`).
//!
//! # Flow
//!
//! "Look at This Design" senses the open design and "Explore Paths", "Explore Again" and "Explore
//! Further" run Design Paths, both in the analysis Worker as `SolveRequest::ExploreSense` and
//! `SolveRequest::ExplorePaths` under `JobKey::Paths` (`pleochroma_web_core::jobs`). The shared
//! rules and view data live in `pleochroma_editor::explore_view`; this module keeps the page's
//! window state for them, one [`state::Runtime`] in a `thread_local!`:
//!
//! - [`state`]: the runs kept in memory ([`state::StoredRun`]), the levels of Explore Further, the
//!   sensing result, the in-flight flags and progress, the form read from `PathsModel`, the
//!   gallery's pictures, the detail cache and the open design's library entry.
//! - [`push`]: builds the view from that state and the form (`weakness_rows`, `card_views`,
//!   `base_tile`, `result_view`) and writes it into `PathsModel`, then rebuilds the gallery's
//!   grid rows for the column count the gallery reported.
//! - [`run`]: what the controls do. Look and run submit a job to the analysis lane, await it with
//!   an epoch guard and store the answer for the current design generation only. The lane refuses
//!   a request while the Angle Sweep or the Tilt Performance sweep holds the Worker; the refusal
//!   sentence is shown as the status and nothing starts. Cancel calls `WorkerPool::cancel_job`:
//!   a stopped run answers with the paths it finished, marked stopped early. The metrics HUD is a
//!   yielding job and waits by itself.
//! - [`gallery`]: opening and closing the gallery, the selection and the detail page's
//!   previous / next moves, Dismiss and Show dismissed, the library-entry hooks, and the
//!   pictures of the cards and the "Your design now" tile: the Solid
//!   stand-ins drawn once per run from the returned masts, which the traced pictures replace.
//! - [`detail`]: the detail page of the selected path (`figure_groups`, `region_bars`,
//!   `sheet_change_rows`, `step_rows`), kept per run and path, and its rock maps: the
//!   desktop's pattern-stack maps of the path and of the base design, traced by the figures
//!   Worker once per path and once per run (at `MAP_SIZE`, in the high-contrast palette when
//!   the theme asks for it).
//! - [`traced`]: the cards' and the base tile's traced pictures, made by the render Workers
//!   through the still-picture queue (`render::stills`) under the run's picture light; each
//!   landed picture replaces a Solid stand-in, and "Refresh Pictures" takes the 3D view's light
//!   again.
//! - [`actions`]: Preview (the candidate on the Solid tab, `views::show_candidate`), Compare
//!   (the base design and the path in the compare dialog, view only), Apply and Apply up to
//!   Here, Keep as Trial, Save as Variant..., Explore Further and Refresh Pictures.
//!
//! The design's edits reach the view through `editor::edit::finish_edit_after_solve`, which calls
//! [`design_changed`]: a sensing result of an older generation is dropped, a preview ends (the
//! candidate is taken off the Solid view too) and the view is pushed again. An answer that arrives
//! after the design moved on is dropped as well.
//!
//! # What differs from the desktop
//!
//! - The browser has no render server: every run is scored on this computer, so there is no
//!   "Scored on Render Server" line, no render-server fallback line and no render-server scorer.
//! - The weakness rows carry no "Show in Path-Traced" link: the browser's picture has no
//!   Optical Diagnostics layers to switch on.
//! - The gallery is always inline: the browser has neither the pop-out Paths window nor its Dock
//!   button.
//! - The cards' and the "Your design now" tile's pictures start as Solid stand-ins drawn from
//!   the returned masts and are replaced by pictures traced under the viewport's light (the
//!   light taken when the run started; "Refresh Pictures" takes it again).
//!
//! One more difference is not one of the omitted parts: the Worker answers once, with the result
//! and the base's solved masts together, so the "Your design now" tile arrives with the result.
//! The desktop's run thread reports the base sensing at the end of stage 1, before any path is
//! chosen, and the tile shows while the run is still working.

mod actions;
mod detail;
mod gallery;
mod push;
mod run;
mod state;
mod traced;

pub use gallery::{library_entry_gone, library_entry_present};

use crate::{AppWindow, PathsModel, app::Ctx};
use pleochroma_editor::explore_view::{
    form::TILT_RATING_HINT,
    size_details, size_hints,
    text::{INSPECTOR_RUNNING_TEXT, LOOK_NOTE_TEXT, PICTURES_FOOTER_TEXT},
};
use pleochroma_web_core::paths_gate::NO_DESIGN_TEXT;
use slint::ComponentHandle;

/// Wires `PathsModel`'s callbacks and pushes the view's initial state. Call once from
/// `editor::wire`.
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<PathsModel>();
    let c = ctx.clone();
    model.on_look_at_design(move || {
        if crate::editor::settle_typed(&c) {
            run::look_at_design(&c);
        }
    });
    let c = ctx.clone();
    model.on_form_edited(move || run::form_edited(&c));
    let c = ctx.clone();
    model.on_size_picked(move |size| run::size_picked(&c, size));
    let c = ctx.clone();
    model.on_explore(move || {
        if crate::editor::settle_typed(&c) {
            run::explore(&c);
        }
    });
    let c = ctx.clone();
    model.on_explore_again(move || {
        if crate::editor::settle_typed(&c) {
            run::explore_again(&c);
        }
    });
    let c = ctx.clone();
    model.on_explore_further(move |card| {
        if crate::editor::settle_typed(&c) {
            actions::explore_further(&c, card);
        }
    });
    let c = ctx.clone();
    model.on_explore_again_without_meet_points(move || {
        if crate::editor::settle_typed(&c) {
            gallery::explore_again_without_meet_points(&c);
        }
    });
    let c = ctx.clone();
    model.on_stop(move || run::stop(&c));
    let c = ctx.clone();
    model.on_select(move |card| gallery::select(&c, card));
    let c = ctx.clone();
    model.on_breadcrumb_start(move || run::breadcrumb_start(&c));
    let c = ctx.clone();
    model.on_back_to_optimize(move || run::back_to_optimize(&c));
    let c = ctx.clone();
    model.on_open_gallery(move || gallery::open_gallery(&c));
    let c = ctx.clone();
    model.on_close_gallery(move || gallery::close_gallery(&c));
    let c = ctx.clone();
    model.on_show_dismissed(move || gallery::show_dismissed(&c));
    let c = ctx.clone();
    model.on_preview(move |card| actions::preview(&c, card));
    let c = ctx.clone();
    model.on_compare(move |card| {
        if crate::editor::settle_typed(&c) {
            actions::compare(&c, card);
        }
    });
    let c = ctx.clone();
    model.on_apply(move |card| {
        if crate::editor::settle_typed(&c) {
            actions::apply(&c, card);
        }
    });
    let c = ctx.clone();
    model.on_apply_step(move |card, step| {
        if crate::editor::settle_typed(&c) {
            actions::apply_step(&c, card, step);
        }
    });
    let c = ctx.clone();
    model.on_keep_as_trial(move |card| {
        if crate::editor::settle_typed(&c) {
            actions::keep_as_trial(&c, card);
        }
    });
    let c = ctx.clone();
    model.on_save_as_variant(move |card| {
        if crate::editor::settle_typed(&c) {
            actions::save_as_variant(&c, card);
        }
    });
    let c = ctx.clone();
    model.on_dismiss(move |card| gallery::dismiss(&c, card));
    let c = ctx.clone();
    model.on_open_detail(move |card| detail::open_detail(&c, card));
    let c = ctx.clone();
    model.on_close_detail(move || detail::close_detail(&c));
    let c = ctx.clone();
    model.on_previous_path(move || gallery::previous_path(&c));
    let c = ctx.clone();
    model.on_next_path(move || gallery::next_path(&c));
    let c = ctx.clone();
    model.on_refresh_pictures(move || actions::refresh_pictures(&c));
    let c = ctx.clone();
    model.on_grid_shape_changed(move |cols| gallery::grid_shape_changed(&c, cols));
    set_fixed_texts(&model);
    push::push_all(ctx);
    traced::watch_light(ctx);
}

/// Sets the texts of the view that no run changes.
fn set_fixed_texts(model: &PathsModel<'_>) {
    let details: Vec<slint::SharedString> = size_details().into_iter().map(Into::into).collect();
    model.set_size_details(push::model_of(details));
    let hints: Vec<slint::SharedString> = size_hints().into_iter().map(Into::into).collect();
    model.set_size_hints(push::model_of(hints));
    model.set_tilt_rating_hint(TILT_RATING_HINT.into());
    model.set_inspector_running_text(INSPECTOR_RUNNING_TEXT.into());
    model.set_look_note(LOOK_NOTE_TEXT.into());
    model.set_footer_text(PICTURES_FOOTER_TEXT.into());
}

/// Another job took the analysis Worker (the Angle Sweep or Tilt Performance): "Explore
/// Paths" says so at once, not at the next look of the light watch.
pub fn holder_changed(ctx: &Ctx) {
    push::push_all(ctx);
}

/// The open design was looked at again (a design was opened, or a tick of the Search view): the
/// buttons of Paths follow whether there is a design. An opened design is no edit, so nothing
/// else tells the view that it is there.
pub fn availability_written(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let asks_for_a_design = ui.global::<PathsModel>().get_explore_hint() == NO_DESIGN_TEXT;
    if asks_for_a_design == push::can_rate(ctx) {
        push::push_all(ctx);
    }
}

/// The design changed (`finish_edit_after_solve`): a sensing result of an older generation is
/// dropped, a preview ends and the view is pushed again.
pub fn design_changed(ctx: &Ctx) {
    push::push_all(ctx);
}
