//! The locate window: photos of a mesh rough on a fixed rig, the alignment of the mesh to the
//! rig, the marks, the solve with its checks and Accept.
//!
//! The window is created on the first open and hidden when closed, with its photos, marks
//! and results, so a closed window can be reopened where it was. Its state lives in
//! [`State`], on the UI thread; the heavy steps (reading a photo, aligning, solving) run on
//! worker threads and hand a result back through a ticket, so a result that was overtaken (the
//! rig changed, another job started) is dropped. No `RefCell` borrow is held across a file
//! dialog or a job: handlers read what they need, drop the borrow, then act.

use super::{
    super::host::with_host,
    canvas::{
        CanvasView, axis_drawn, empty_list, report_rows, slot, strings, strings_model,
        with_axis_line,
    },
    photo::{Photo, read_photo},
    rig_window, stored_rigs,
};
use crate::{
    LocateWindow, PhotoSlot,
    gui::{
        background::{Asked, Question},
        model_sync::{self, change_row, set_options},
        pickers::{PickerFilter, PickerKind, PickerRequest, pick},
        rough_plan::format::to_i32,
    },
    locate_io::{
        axes::{AXIS_NAMES, DEFAULT_AXES, NUDGE_LABELS, axis_frame},
        marks::{ClickMode, ViewMarks},
        overlay::locate_drawing,
        photo_fit::{refusal, same_shape},
        rig_store,
    },
};
use slint::{CloseRequestResponse, ComponentHandle};
use state::{Edit, Notice, State, rigs_notice};
use std::{cell::RefCell, path::PathBuf, rc::Rc};
use tracing::warn;

/// The window and its state.
struct LocateHost {
    window: LocateWindow,
    state: RefCell<State>,
}

crate::gui::window_local::window_local! {
    /// The one locate window of the app session, created on first open.
    static LOCATE: Option<Rc<LocateHost>>, holds: Option::is_some;
}

/// Runs `f` with the locate host, or returns `None` when the window does not exist. The host
/// is cloned out first, so `f` may call this again.
fn with_locate<R>(f: impl FnOnce(&Rc<LocateHost>) -> R) -> Option<R> {
    let host = LOCATE.with(Clone::clone)?;
    Some(f(&host))
}

/// The locate window when it exists. UI harness and unit tests only.
#[cfg(any(test, feature = "ui-harness"))]
pub fn harness_window() -> Option<LocateWindow> {
    with_locate(|host| host.window.clone_strong())
}

/// [`with_locate`] for callbacks that return nothing.
fn on_locate(f: impl FnOnce(&Rc<LocateHost>)) {
    let _ = with_locate(f);
}

/// The rig editor saved or deleted a rig: the picker follows, and so does an open wizard, also
/// when the Locate window was never opened.
pub(super) fn rigs_changed() {
    on_locate(reload_rigs);
    crate::gui::rough_plan::colour_link::locate_changed();
}

/// The alignment, the rig it was made with and the loaded photos.
pub(super) fn alignment_snapshot()
-> Option<crate::gui::rough_colour::wizard::context::AlignmentSnapshot> {
    with_locate(|host| {
        let state = host.state.borrow();
        let alignment = state.alignment?;
        Some(
            crate::gui::rough_colour::wizard::context::AlignmentSnapshot {
                rig_name: state.rig().map(|rig| rig.name.clone())?,
                transform: alignment.transform,
                scan: alignment.scan,
                photos: state
                    .photos
                    .iter()
                    .map(|photo| photo.as_ref().map(|p| p.path.clone()))
                    .collect(),
            },
        )
    })
    .flatten()
}

/// Hides the window for good (the planner is closing).
pub(super) fn close() {
    if let Some(host) = LOCATE.take() {
        let _ = host.window.hide();
    }
}

/// Opens the window: creates it on the first call, otherwise brings the open one to the front
/// with everything it held.
pub(super) fn open() {
    let Some(host) = with_locate(Rc::clone).or_else(create) else {
        return;
    };
    reload_rigs(&host);
    if let Err(error) = crate::gui::window_front::show_in_front(&host.window) {
        warn!("Could not show the locate window: {error}");
    }
}

/// Creates the window and wires every callback once.
fn create() -> Option<Rc<LocateHost>> {
    let window = match LocateWindow::new() {
        Ok(window) => window,
        Err(error) => {
            warn!("Could not create the locate window: {error}");
            return None;
        }
    };
    crate::gui::keyboard_home::watch(&window);
    crate::gui::messages::install(&window);
    let main = with_host(|planner| planner.main.clone()).unwrap_or_default();
    crate::gui::help::wire_help_buttons(&window, &main);
    crate::gui::preferences::bind_window_theme(&window);
    wire_close(&window);
    window.set_axis_names(strings_model(
        AXIS_NAMES.iter().map(ToString::to_string).collect(),
    ));
    window.set_axis_z_index(to_i32(DEFAULT_AXES.0));
    window.set_axis_x_index(to_i32(DEFAULT_AXES.1));
    // Each list gets a model of its own here, so a push changes rows instead of the model.
    window.set_slots(empty_list());
    window.set_markers(empty_list());
    window.set_paths(empty_list());
    window.set_align_rows(empty_list());
    window.set_solve_rows(empty_list());
    window.set_records(empty_list());
    window.set_nudge_labels(strings_model(
        NUDGE_LABELS.iter().map(ToString::to_string).collect(),
    ));
    let host = Rc::new(LocateHost {
        window,
        state: RefCell::new(State::new()),
    });
    push_nudges(&host);
    wire(&host);
    LOCATE.set(Some(Rc::clone(&host)));
    Some(host)
}

/// Escape and the title bar hide the window; its photos, marks and texts stay.
fn wire_close(window: &LocateWindow) {
    let weak = window.as_weak();
    window.on_close_window(move || {
        if let Some(window) = weak.upgrade() {
            crate::gui::window_front::hide_kept(&window);
        }
    });
    let weak = window.as_weak();
    window.window().on_close_requested(move || {
        if let Some(window) = weak.upgrade() {
            crate::gui::keyboard_home::hidden(&window);
        }
        CloseRequestResponse::HideWindow
    });
}

/// Registers the window's callbacks.
fn wire(host: &Rc<LocateHost>) {
    let window = &host.window;
    window.on_rig_selected(|index| on_locate(|host| select_rig(host, index)));
    window.on_edit_rigs(rig_window::open);
    window.on_load_photo(|view| on_locate(|host| load_photo(host, view)));
    window.on_select_view(|view| on_locate(|host| select_view(host, view)));
    window.on_canvas_clicked(|fx, fy| on_locate(|host| canvas_clicked(host, fx, fy)));
    window.on_mode_changed(|index| on_locate(|host| choose_tool(host, index)));
    window.on_undo_click(|| on_locate(|host| edit_marks(host, Edit::Undo)));
    window.on_clear_view(|| on_locate(|host| edit_marks(host, Edit::Clear)));
    window.on_nudge_edited(|index, text| on_locate(|host| nudge_edited(host, index, &text)));
    window.on_axes_changed(|| on_locate(axes_changed));
    window.on_align(|| on_locate(flow::start_align));
    window.on_solve(|| on_locate(flow::start_solve));
    window.on_accept_inclusion(|| on_locate(flow::accept));
    window.on_reopen_record(|index| on_locate(|host| flow::reopen_record(host, index)));
}

fn set_status(host: &LocateHost, text: &str) {
    host.window.set_error_text("".into());
    host.window.set_status_text(text.into());
}

fn set_error(host: &LocateHost, text: &str) {
    host.window.set_error_text(text.into());
}

// --- Showing the state ---------------------------------------------------------------------

/// Pushes everything but the nudge fields (replacing those while the user types would cost
/// them the keyboard focus).
fn push_all(host: &LocateHost) {
    push_rigs(host);
    push_slots(host);
    push_canvas(host);
    push_reports(host);
    push_records(host);
    tell_wizard(host);
}

/// Pushes what a change of the marks or of the tool can change: the photo rows, the canvas
/// and the reports.
fn push_marks(host: &LocateHost) {
    push_slots(host);
    push_canvas(host);
    push_reports(host);
    // An edit of the outline ends the alignment the wizard was told of.
    tell_wizard(host);
}

/// Tells the Rough Color wizard of a new rig or alignment. No borrow of the state may be held:
/// the wizard reads it back.
fn tell_wizard(host: &LocateHost) {
    let news = host.state.borrow_mut().take_news();
    if news {
        crate::gui::rough_plan::colour_link::locate_changed();
    }
}

fn push_nudges(host: &LocateHost) {
    let texts = host.state.borrow().nudges.clone();
    host.window.set_nudge_texts(strings_model(texts));
}

fn push_rigs(host: &LocateHost) {
    let (names, index) = {
        let state = host.state.borrow();
        (
            strings(rig_store::names(&state.rigs)),
            state.rig_index.map_or(-1, to_i32),
        )
    };
    let window = &host.window;
    set_options(&window.get_rig_names(), &names, |list| {
        window.set_rig_names(list);
    });
    window.set_rig_index(index);
}

fn push_slots(host: &LocateHost) {
    let slots: Vec<PhotoSlot> = {
        let state = host.state.borrow();
        (0..state.view_count())
            .map(|view| {
                slot(
                    &state.view_name(view),
                    state.photos.get(view).and_then(Option::as_ref),
                    state.marks.summary(view),
                    view == state.active,
                    state.photo_problem(view),
                )
            })
            .collect()
    };
    let window = &host.window;
    model_sync::push_rows(&window.get_slots(), slots, |list| window.set_slots(list));
}

fn push_canvas(host: &LocateHost) {
    let (view, title, tool, axis) = {
        let state = host.state.borrow();
        let photo = state.photos.get(state.active).and_then(Option::as_ref);
        let size = state.canvas_size(state.active);
        // A photo that does not fit its camera shows neither the solution nor the axis: both
        // are pixels of the camera's picture.
        let fits = state.photo_problem(state.active).is_none();
        let drawing = photo.map_or_else(
            || (Vec::new(), Vec::new()),
            |_| {
                locate_drawing(
                    state.active,
                    size,
                    &state.marks,
                    state.solution.as_ref().filter(|_| fits),
                )
            },
        );
        // The rough's Crystal Axis, when it is set and the mesh is aligned to the rig.
        let drawing = if fits {
            with_axis_line(
                drawing,
                state.rig().and_then(|rig| rig.views.get(state.active)),
                state
                    .alignment
                    .map(|alignment| (alignment.transform, alignment.scan)),
            )
        } else {
            drawing
        };
        // Asked of the finished drawing, so the legend cannot differ from the picture.
        let axis = axis_drawn(&drawing);
        (
            CanvasView::new(photo, size, drawing),
            state.view_name(state.active),
            state.tool().index(),
            axis,
        )
    };
    let window = &host.window;
    window.set_mode_index(tool);
    window.set_axis_shown(axis);
    window.set_photo(view.image);
    window.set_image_w(view.width);
    window.set_image_h(view.height);
    window.set_has_photo(view.has_photo);
    model_sync::push_rows(&window.get_markers(), view.markers, |list| {
        window.set_markers(list);
    });
    model_sync::push_rows(&window.get_paths(), view.paths, |list| window.set_paths(list));
    window.set_view_title(title.into());
}

fn push_reports(host: &LocateHost) {
    let (align, solve, accept) = {
        let state = host.state.borrow();
        (
            state.align_report.clone(),
            state.solve_report.clone(),
            state.accept_offer(),
        )
    };
    let window = &host.window;
    window.set_align_text(align.text.into());
    model_sync::push_rows(&window.get_align_rows(), report_rows(align.rows), |list| {
        window.set_align_rows(list);
    });
    window.set_solve_text(solve.text.into());
    model_sync::push_rows(&window.get_solve_rows(), report_rows(solve.rows), |list| {
        window.set_solve_rows(list);
    });
    window.set_can_accept(accept.0);
    window.set_accept_hint(accept.1.into());
}

fn push_records(host: &LocateHost) {
    let rows: Vec<String> = host
        .state
        .borrow()
        .records
        .iter()
        .enumerate()
        .map(|(index, record)| record.row_text(index + 1))
        .collect();
    let window = &host.window;
    model_sync::push_rows(&window.get_records(), strings(rows), |list| {
        window.set_records(list);
    });
}

// --- Rigs ------------------------------------------------------------------------------------

/// Reads the stored rigs again and keeps the picked one (by name) when it still exists. A rig
/// that was edited invalidates the alignment and the solution, which were made with the old
/// poses.
fn reload_rigs(host: &Rc<LocateHost>) {
    let retired = host.state.borrow_mut().adopt_rigs(stored_rigs());
    if host.state.borrow().job.is_none() {
        host.window.set_busy(false);
        host.window.set_busy_text("".into());
    }
    let no_rigs = host.state.borrow().rigs.is_empty();
    match rigs_notice(retired, no_rigs) {
        Some(Notice::Error(text)) => set_error(host, text),
        Some(Notice::Status(text)) => set_status(host, text),
        None => {}
    }
    push_all(host);
}

fn select_rig(host: &Rc<LocateHost>, index: i32) {
    {
        let mut state = host.state.borrow_mut();
        if state.inputs_frozen() {
            return;
        }
        let position = usize::try_from(index).ok();
        // The picker reports a click on the rig that is already shown.
        if position.is_some() && position == state.rig_index {
            return;
        }
        state.rig_index = position.filter(|&index| index < state.rigs.len());
        state.forget_results();
        state.sync_views();
    }
    push_all(host);
}

// --- Photos and marks ----------------------------------------------------------------------

fn load_photo(host: &Rc<LocateHost>, view: i32) {
    let Ok(view) = usize::try_from(view) else {
        return;
    };
    set_error(host, "");
    let request = PickerRequest {
        kind: PickerKind::OpenFile,
        title: Some("Load the Photo of This View".to_string()),
        filters: vec![PickerFilter {
            label: "Photos (PNG, JPEG)".to_string(),
            extensions: ["png", "jpg", "jpeg"].map(str::to_string).to_vec(),
        }],
        default_file_name: None,
        start_at: None,
    };
    // No borrow is held here: the dialog runs on its own thread and answers later.
    pick(&host.window, request, move |_, path| {
        let Some(path) = path else {
            return;
        };
        on_locate(move |host| decode_photo(host, view, path));
    });
}

fn decode_photo(host: &Rc<LocateHost>, view: usize, path: PathBuf) {
    let asked = host.state.borrow().photo_questions.get(view).map(Question::ask);
    let Some(asked) = asked else {
        return;
    };
    set_status(host, "Reading the photo...");
    read_photo(&host.window, path, move |photo| {
        on_locate(move |host| photo_ready(host, view, &asked, photo));
    });
}

fn photo_ready(host: &Rc<LocateHost>, view: usize, asked: &Asked, photo: Result<Photo, String>) {
    // A newer photo was picked for this place: its own answer ends the reading.
    if !asked.still_wanted() {
        return;
    }
    set_status(host, "");
    let photo = match photo {
        Ok(photo) => photo,
        Err(message) => {
            set_error(host, &message);
            return;
        }
    };
    let note = format!(
        "Loaded {} ({} x {} px).",
        photo.file_name(),
        photo.size[0],
        photo.size[1]
    );
    {
        let mut state = host.state.borrow_mut();
        if view >= state.photos.len() {
            return;
        }
        if state.inputs_frozen() {
            drop(state);
            set_error(
                host,
                "Wait for the running task to finish, then load the photo again.",
            );
            return;
        }
        if let Some(pose) = state.rig().and_then(|rig| rig.views.get(view))
            && !same_shape(photo.size, pose.image_size)
        {
            let message = refusal(
                &photo.file_name(),
                photo.size,
                &state.view_name(view),
                pose.image_size,
                "Edit Rigs...",
            );
            drop(state);
            set_error(host, &message);
            return;
        }
        let replaced = state.photos[view].is_some();
        state.photos[view] = Some(photo);
        if replaced {
            // The marks and the outline were placed on the old photo: the alignment fitted to
            // that outline and the solution traced from those marks go with them.
            state.marks.views[view] = ViewMarks::default();
            state.forget_results();
        }
        state.active = view;
    }
    set_status(host, &note);
    push_all(host);
}

fn select_view(host: &Rc<LocateHost>, view: i32) {
    {
        let mut state = host.state.borrow_mut();
        let Ok(view) = usize::try_from(view) else {
            return;
        };
        if view >= state.view_count() {
            return;
        }
        state.active = view;
    }
    push_slots(host);
    push_canvas(host);
}

/// A tool pill was pressed; the pills show the state, so what the tool decides is pushed
/// again, also after a refusal.
fn choose_tool(host: &Rc<LocateHost>, index: i32) {
    host.state
        .borrow_mut()
        .choose_tool(ClickMode::from_index(index));
    push_marks(host);
}

fn canvas_clicked(host: &Rc<LocateHost>, fx: f32, fy: f32) {
    let clicked = host.state.borrow_mut().click_marks([fx, fy]);
    match clicked {
        Ok(true) => push_marks(host),
        Ok(false) => {}
        Err(problem) => set_error(host, &problem),
    }
}

fn edit_marks(host: &Rc<LocateHost>, edit: Edit) {
    if host.state.borrow_mut().edit_marks_of(edit) {
        push_marks(host);
    }
}

fn nudge_edited(host: &Rc<LocateHost>, index: i32, text: &str) {
    let Ok(index) = usize::try_from(index) else {
        return;
    };
    if let Some(field) = host.state.borrow_mut().nudges.get_mut(index) {
        text.clone_into(field);
    }
    // The field follows its row, so the row holds the typed text as it is.
    change_row(&host.window.get_nudge_texts(), index, |shown| *shown = text.into());
}

/// One of the two axis dropdowns changed. The picks only seed the next Align, so nothing is
/// recomputed here: two picks along the same mesh axis are reported at once (Align would refuse
/// them), and an alignment made with the old picks is pointed out as such.
fn axes_changed(host: &Rc<LocateHost>) {
    let axis = |index: i32| usize::try_from(index).unwrap_or(usize::MAX);
    let picked = axis_frame(
        axis(host.window.get_axis_z_index()),
        axis(host.window.get_axis_x_index()),
    );
    match picked {
        Err(message) => set_error(host, &message),
        Ok(_) if host.state.borrow().alignment.is_some() => set_status(
            host,
            "The axes changed: press Align again to align the mesh with the new axes.",
        ),
        Ok(_) => set_status(host, ""),
    }
}

mod flow;
mod state;

#[cfg(test)]
mod tests;
