//! The wizard's callbacks: what each button, field and click does. Handlers read what they need
//! from the state, drop the borrow, then act; heavy steps run through [`spawn_job`].

use super::{
    brush::BrushMode,
    compare,
    fitwork::{self, FitOutput},
    flow::{BandChange, commit_point},
    host::{
        Host, cancel_job, on_host, refuse_while_busy, set_error, set_status, spawn_commit_job,
        spawn_job,
    },
    progress::FitClock,
    question,
    report::{self, ReportImage, ReportInput},
    state::State,
    steps::{self, Step},
    view_model::{self, push_all},
    work::{self, BacklightChoice, CameraChoice, PreparedView, SceneData},
    zone_rows::{self, ShapeKind},
};
use crate::{
    gui::pickers::{PickerFilter, PickerKind, PickerRequest, pick},
    locate_io::rig_form::parse_number,
};
use pleochroma::{color::led::LedKind, optics::chromophore::ChromophoreCatalogue};
use pleochroma_cut_core::rough_plan::{
    colour_fit::zones::ZoneEdit,
    photometry::{PixelMask, ResampledImage, WorkingGrid},
    zoned_plan::RoughColour,
};
use std::{
    path::{Path, PathBuf},
    rc::Rc,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant, SystemTime},
};

/// The extensions the photo pickers offer.
const PHOTO_EXTENSIONS: [&str; 17] = [
    "png", "jpg", "jpeg", "tif", "tiff", "dng", "cr2", "cr3", "nef", "arw", "orf", "rw2", "raf",
    "pef", "srw", "3fr", "iiq",
];

/// The brush radius a new window shows, and the one used while the typed one does not parse,
/// working pixels.
pub(super) const FALLBACK_BRUSH_RADIUS_PX: f64 = 4.0;

mod fit_export;
mod follow;
mod photos;
mod restore;
#[cfg(test)]
mod retire_tests;
mod settle;
#[cfg(test)]
mod tests;
mod trace_cache;
mod zones;

use restore::load_stored;

pub use follow::{locate_changed, plan_saved, refresh_from_planner, window_free};
use follow::{reload_stored, select_rig, sync_plan_id};
pub use settle::settle_typed;
use settle::{ready_to_start, settled, typed_committed};
#[cfg(test)]
pub(super) use follow::restore_done;

pub(super) use fit_export::replace_stored;
#[cfg(test)]
pub(in crate::gui::rough_colour) use fit_export::fit_facts;
use fit_export::{accept_result, compare_clicked, export_report, start_fit};
use photos::{
    apply_calibration, backlight_selected, camera_selected, clear_frames, clear_view_files,
    led_selected, load_file, pick_backlight_file, pick_camera_file, prepare, use_locate_photos,
};
use trace_cache::clear_trace_cache;
use zones::{
    accept_suggestion, add_zone, current_setup, marks_clear, marks_fit, marks_undo, param_edited,
    refine, remove_zone, select_zone, suggest_zones, toggle_lock, undo_zone_edit,
};

// --- Wiring ----------------------------------------------------------------------------------

/// [`on_host`] for a callback that edits the inputs of a step (marks, zones, brush, windows):
/// refused with a message while a step runs on them. A running step works on a copy of the
/// masks, windows and marks, so an edit now would leave its result describing something else.
fn on_idle(f: impl FnOnce(&Rc<Host>)) {
    on_host(|h| {
        if !refuse_while_busy(h) {
            f(h);
        }
    });
}

/// Registers the window's callbacks.
pub fn wire(host: &Rc<Host>) {
    let w = &host.window;
    w.on_go_step(|i| on_host(|h| go_step(h, i)));
    w.on_next(|| on_host(go_next));
    w.on_back(|| {
        on_host(|h| {
            let step = h.state.borrow().step;
            if let Some(previous) = step.previous() {
                set_step(h, previous);
            }
        });
    });
    w.on_cancel_job(|| on_host(cancel_job));
    w.on_rig_selected(|i| on_host(|h| select_rig(h, i)));
    w.on_open_locate(|| on_host(|h| (h.link.open_locate)()));
    w.on_load_file(|view, kind| on_host(|h| load_file(h, view, kind)));
    w.on_clear_view_files(|view| on_host(|h| clear_view_files(h, view)));
    w.on_clear_frames(|view, kind| on_host(|h| clear_frames(h, view, kind)));
    w.on_use_locate_photos(|| on_host(use_locate_photos));
    w.on_prepare(|| on_host(prepare));
    w.on_camera_selected(|i| on_host(|h| camera_selected(h, i)));
    w.on_pick_camera_file(|| on_host(pick_camera_file));
    w.on_backlight_selected(|i| on_host(|h| backlight_selected(h, i)));
    w.on_led_selected(|i| on_host(|h| led_selected(h, i)));
    w.on_pick_backlight_file(|| on_host(pick_backlight_file));
    w.on_apply_calibration(|| on_host(apply_calibration));
    w.on_select_view(|i| on_host(|h| select_view(h, i)));
    w.on_canvas_clicked(|fx, fy| on_idle(|h| canvas_clicked(h, fx, fy)));
    w.on_typed_committed(|| on_idle(typed_committed));
    w.on_clear_brush(|| on_idle(clear_brush));
    w.on_surface_selected(|i| on_idle(|h| surface_selected(h, i)));
    w.on_clear_windows(|| on_idle(clear_windows));
    w.on_add_zone(|k| on_idle(|h| add_zone(h, k)));
    w.on_remove_zone(|i| on_idle(|h| remove_zone(h, i)));
    w.on_select_zone(|i| on_host(|h| select_zone(h, i)));
    w.on_param_edited(|row, text| on_idle(|h| param_edited(h, row, &text)));
    w.on_toggle_lock(|row| on_idle(|h| toggle_lock(h, row)));
    w.on_undo_zone_edit(|| on_idle(undo_zone_edit));
    w.on_suggest_zones(|| on_host(suggest_zones));
    w.on_accept_suggestion(|i| on_idle(|h| accept_suggestion(h, i)));
    w.on_marks_undo(|| on_idle(marks_undo));
    w.on_marks_clear(|| on_idle(marks_clear));
    w.on_marks_fit(|| on_host(marks_fit));
    w.on_refine(|| on_host(refine));
    w.on_start_fit(|| on_host(start_fit));
    w.on_compare_clicked(|x, y, w, h| on_host(|h2| compare_clicked(h2, [x, y], [w, h])));
    w.on_compare_zoom_changed(|| on_host(|h| view_model::push_compare(h)));
    w.on_add_zones_from_prompt(|| on_host(|h| set_step(h, Step::Fit)));
    w.on_accept_result(|| on_host(accept_result));
    w.on_reload_stored(|| on_host(reload_stored));
    w.on_export_report(|| on_host(export_report));
    w.on_clear_trace_cache(|| on_host(clear_trace_cache));
    w.on_question_accepted(|| on_host(question::accepted));
    w.on_question_kept(|| on_host(question::kept));
}

// --- Opening and steps -----------------------------------------------------------------------

fn go_step(host: &Rc<Host>, index: i32) {
    let Some(step) = Step::from_index(index) else {
        return;
    };
    set_step(host, step);
}

/// "Next": the typed numbers are taken before the step after this one is looked for, so they
/// are taken (or refused) also where there is no step to go to.
fn go_next(host: &Rc<Host>) {
    if refuse_while_busy(host) || !settled(host) {
        return;
    }
    let (step, facts) = {
        let state = host.state.borrow();
        (state.step, state.facts())
    };
    if let Some(next) = steps::next_step(step, &facts) {
        enter_step(host, next);
    }
}

fn set_step(host: &Rc<Host>, step: Step) {
    if refuse_while_busy(host) || !settled(host) {
        return;
    }
    enter_step(host, step);
}

/// Opens `step` when it can be opened; the caller has taken the typed numbers.
fn enter_step(host: &Rc<Host>, step: Step) {
    // The planner's plan is looked at first: another plan changes which steps are open, and the
    // reason for that stays on the error line.
    if sync_plan_id(host) == super::state::PlanSync::Replaced {
        push_all(host);
        return;
    }
    {
        let mut state = host.state.borrow_mut();
        if !steps::reachable(step, &state.facts()) {
            return;
        }
        state.step = step;
    }
    set_error(host, "");
    push_all(host);
}

// --- The picture: views, brush, windows, marks -------------------------------------------------

fn select_view(host: &Rc<Host>, index: i32) {
    {
        let mut state = host.state.borrow_mut();
        let Ok(view) = usize::try_from(index) else {
            return;
        };
        if view >= state.view_count() {
            return;
        }
        state.active_view = view;
    }
    view_model::push_views(host);
    view_model::push_canvas(host);
    view_model::push_masks(host);
    view_model::push_compare(host);
}

/// The brush radius typed in the window, in working pixels. A text that is not a number is
/// reported in the window's error line and the brush keeps [`FALLBACK_BRUSH_RADIUS_PX`] until it
/// is fixed.
pub fn radius_px(host: &Host) -> f64 {
    match parse_number(
        host.window.get_brush_radius_text().as_str(),
        "The brush radius",
    ) {
        Ok(radius) => radius,
        Err(message) => {
            set_error(
                host,
                &format!("{message} The brush uses {FALLBACK_BRUSH_RADIUS_PX} pixels until then."),
            );
            FALLBACK_BRUSH_RADIUS_PX
        }
    }
}

const CACHED_VIEW_MASK_TEXT: &str = "This view comes from the saved plan's cache: its masks are fixed. Load its photos and prepare it again to change them.";

fn canvas_clicked(host: &Rc<Host>, fx: f32, fy: f32) {
    let step = host.state.borrow().step;
    match step {
        Step::Masks => {
            let mode = match host.window.get_brush_mode() {
                1 => BrushMode::Exclude,
                2 => BrushMode::Restore,
                _ => return,
            };
            // Painting shows the number fields again, so what is typed is taken first.
            if !ready_to_start(host) {
                return;
            }
            let radius = radius_px(host);
            let (working, view) = {
                let state = host.state.borrow();
                let Some((working, _)) = state.click_pixels(fx, fy) else {
                    return;
                };
                let view = state.active_view;
                if state.active_prepared().is_some_and(PreparedView::is_cached) {
                    drop(state);
                    set_error(host, CACHED_VIEW_MASK_TEXT);
                    return;
                }
                (working, view)
            };
            view_model::change_inputs(host, |state| {
                state.paint_mask(view, working, radius, mode)
            });
        }
        Step::Surfaces => {
            let paint = match host.window.get_paint_mode() {
                1 => true,
                2 => false,
                _ => return,
            };
            if !ready_to_start(host) {
                return;
            }
            let radius = radius_px(host);
            let (working, view) = {
                let state = host.state.borrow();
                let Some((working, _)) = state.click_pixels(fx, fy) else {
                    return;
                };
                let view = state.active_view;
                let Some(prepared) = state.active_prepared() else {
                    return;
                };
                if prepared.is_cached() {
                    drop(state);
                    set_error(
                        host,
                        "This view comes from the saved plan's cache and has no surface map. Load its photos and prepare it again to paint windows.",
                    );
                    return;
                }
                (working, view)
            };
            view_model::change_inputs(host, |state| {
                state.paint_windows(view, working, radius, paint)
            });
        }
        Step::Fit => {
            if !host.window.get_mark_mode() || !settled(host) {
                return;
            }
            {
                let mut state = host.state.borrow_mut();
                let Some((_, full)) = state.click_pixels(fx, fy) else {
                    return;
                };
                let view = state.active_view;
                state.marks.click(view, full);
            }
            view_model::push_canvas(host);
            view_model::push_zones(host);
        }
        _ => {}
    }
}

/// Makes the masks again with an edge band of `edge` pixels. Without anything to make, the
/// field shows the band in use.
fn recompute_masks(host: &Rc<Host>, edge: usize) {
    let change = host.state.borrow_mut().change_band(edge);
    match change {
        BandChange::Unchanged | BandChange::Stored => view_model::push_typed(host),
        BandChange::Recompute { data, views } => spawn_job(
            host,
            "Recomputing the masks...",
            move |cancel, sink| masks_with_band(&views, &data, edge, &cancel, &*sink),
            move |host, result| masks_done(host, edge, result),
        ),
    }
}

/// The mesh masks of `views` with an edge band of `edge` pixels. An error names its view.
fn masks_with_band(
    views: &[(usize, String, WorkingGrid)],
    data: &SceneData,
    edge: usize,
    cancel: &AtomicBool,
    sink: &dyn Fn(String, f32),
) -> Result<Vec<(usize, PixelMask)>, String> {
    let total = views.len();
    let mut out = Vec::with_capacity(total);
    for (n, (view, name, grid)) in views.iter().enumerate() {
        commit_point(cancel)?;
        sink(format!("Masks of {name}..."), n as f32 / total as f32);
        let mask = work::mesh_flags(data, *view, grid, edge).map_err(|e| format!("{name}: {e}"))?;
        out.push((*view, mask));
    }
    Ok(out)
}

/// Takes the answer of the mask job: the band is stored only together with its masks.
fn masks_done(host: &Rc<Host>, edge: usize, result: Result<Vec<(usize, PixelMask)>, String>) {
    match result {
        Ok(masks) => host.state.borrow_mut().take_masks(edge, masks),
        Err(message) => set_error(host, &message),
    }
    push_all(host);
}

fn clear_brush(host: &Rc<Host>) {
    if !ready_to_start(host) {
        return;
    }
    let (view, cached) = {
        let state = host.state.borrow();
        (
            state.active_view,
            state.active_prepared().is_some_and(PreparedView::is_cached),
        )
    };
    if cached {
        set_error(host, CACHED_VIEW_MASK_TEXT);
        return;
    }
    view_model::change_inputs(host, |state| state.clear_brush(view));
}

fn surface_selected(host: &Rc<Host>, index: i32) {
    // A refused press writes nothing: the pills keep showing the surface in use.
    if settled(host) {
        view_model::change_inputs(host, |state| state.choose_surface(index));
    }
}

fn clear_windows(host: &Rc<Host>) {
    if !ready_to_start(host) {
        return;
    }
    view_model::change_inputs(host, State::clear_windows);
}
