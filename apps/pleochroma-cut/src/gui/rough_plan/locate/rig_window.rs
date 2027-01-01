//! The rig window: edit a camera rig by hand, and calibrate it from photos of a beam-splitter
//! cube.
//!
//! Like the locate window it is created on the first open and hidden when closed, keeps its
//! state on the UI thread, runs the calibration on a worker thread behind a ticket, and holds
//! no `RefCell` borrow across a file dialog or a job. Rigs are stored in the settings file
//! through the settings persister (the only writer of that file); this window and the locate
//! window both read them from there.

use super::{
    super::host::with_host,
    canvas::{CanvasView, empty_list, report_rows, slot, strings, strings_model},
    photo::{Photo, read_photo},
    stored_rigs, update_rigs, window,
};
use crate::{
    PhotoSlot, RigViewRow, RigWindow,
    gui::{
        background::{Asked, Question},
        model_sync::{self, change_row, set_options},
        pickers::{PickerFilter, PickerKind, PickerRequest, pick},
        rough_plan::format::to_i32,
    },
    locate_io::{
        calib_marks::CalibMode,
        overlay::calibration_drawing,
        report::SCALE_CAVEAT,
        photo_fit::{refusal, same_shape},
        rig_form::{
            DEFAULT_LAYOUT, FIELD_LABELS, RigForm, ViewForm, default_stone_n, layout_views,
        },
        rig_store,
    },
};
use pleochroma_cut_core::rough_plan::locate::RigProfile;
use slint::{CloseRequestResponse, ComponentHandle, Model, ModelRc, VecModel};
use question::{Next, RigQuestion};
use state::{CalibFields, CalibReport, CalibStamp, Edit, State, Unsaved};
use std::{cell::RefCell, path::PathBuf, rc::Rc};
use tracing::warn;

/// The window and its state.
struct RigHost {
    window: RigWindow,
    state: RefCell<State>,
}

crate::gui::window_local::window_local! {
    /// The one rig window of the app session, created on first open.
    static RIGS: Option<Rc<RigHost>>, holds: Option::is_some;
}

/// Runs `f` with the rig host, or returns `None` when the window does not exist.
fn with_rigs<R>(f: impl FnOnce(&Rc<RigHost>) -> R) -> Option<R> {
    let host = RIGS.with(Clone::clone)?;
    Some(f(&host))
}

/// The rig window when it exists. UI harness only.
#[cfg(feature = "ui-harness")]
pub fn harness_window() -> Option<RigWindow> {
    with_rigs(|host| host.window.clone_strong())
}

/// [`with_rigs`] for callbacks that return nothing.
fn on_rigs(f: impl FnOnce(&Rc<RigHost>)) {
    let _ = with_rigs(f);
}

/// Hides the window for good (the planner is closing).
pub(super) fn close() {
    if let Some(host) = RIGS.take() {
        let _ = host.window.hide();
    }
}

/// What closing the program would lose in this window: a sentence when the open rig has changes
/// that are not saved. `None` without a window.
pub(super) fn work_at_risk() -> Option<String> {
    with_rigs(|host| {
        // A state that is being written to right now cannot be read.
        if host.state.try_borrow_mut().is_err() {
            return None;
        }
        read_header(host);
        let state = host.state.try_borrow().ok()?;
        (state.unsaved() == Some(Unsaved::Rig)).then(|| {
            format!(
                "The camera rig \"{}\" has changes that are not saved.",
                state.form.name
            )
        })
    })
    .flatten()
}

/// The refractive index a new rig starts with: the planner's material.
fn new_rig_stone_n() -> f64 {
    with_host(|planner| super::planner_stone_n(planner)).unwrap_or_else(|| default_stone_n(""))
}

/// A form for a new rig named so that no stored rig has the name.
fn blank_form(rigs: &[RigProfile]) -> RigForm {
    RigForm::blank(&rig_store::fresh_name(rigs), new_rig_stone_n())
}

/// Opens the window (the locate window's "Edit rigs..."): creates it on the first call,
/// otherwise brings the open one to the front with what the user was editing.
pub(super) fn open() {
    let Some(host) = with_rigs(Rc::clone).or_else(create) else {
        return;
    };
    reload_rigs(&host);
    if let Err(error) = crate::gui::window_front::show_in_front(&host.window) {
        warn!("Could not show the rig window: {error}");
    }
}

/// Creates the window and wires every callback once.
fn create() -> Option<Rc<RigHost>> {
    let window = match RigWindow::new() {
        Ok(window) => window,
        Err(error) => {
            warn!("Could not create the rig window: {error}");
            return None;
        }
    };
    crate::gui::keyboard_home::watch(&window);
    crate::gui::messages::install(&window);
    let main = with_host(|planner| planner.main.clone()).unwrap_or_default();
    crate::gui::help::wire_help_buttons(&window, &main);
    crate::gui::preferences::bind_window_theme(&window);
    wire_close(&window);
    window.set_field_labels(strings_model(
        FIELD_LABELS.iter().map(ToString::to_string).collect(),
    ));
    let [distance, elevation, scale, width, height] = DEFAULT_LAYOUT;
    window.set_gen_distance(distance.into());
    window.set_gen_elevation(elevation.into());
    window.set_gen_scale(scale.into());
    window.set_gen_width(width.into());
    window.set_gen_height(height.into());
    // Each list gets a model of its own here, so a push changes rows instead of the model.
    window.set_slots(empty_list());
    window.set_markers(empty_list());
    window.set_paths(empty_list());
    window.set_calib_rows(empty_list());
    let rigs = stored_rigs();
    let mut state = rigs.first().cloned().map_or_else(
        || State::new(blank_form(&rigs)),
        |first| {
            let mut state = State::new(RigForm::from_profile(&first));
            state.original = Some(first);
            state.rig_index = Some(0);
            state
        },
    );
    state.rigs = rigs;
    let host = Rc::new(RigHost {
        window,
        state: RefCell::new(state),
    });
    wire(&host);
    RIGS.set(Some(Rc::clone(&host)));
    push_all(&host);
    Some(host)
}

/// Escape and the title bar hide the window; its photos, marks and texts stay.
fn wire_close(window: &RigWindow) {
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
fn wire(host: &Rc<RigHost>) {
    let window = &host.window;
    window.on_rig_selected(|index| on_rigs(|host| select_rig(host, index)));
    window.on_new_rig(|| on_rigs(new_rig));
    window.on_delete_rig(|| on_rigs(delete_rig));
    window.on_save_rig(|| {
        on_rigs(|host| {
            save_rig(host);
        });
    });
    window.on_question_yes(|| on_rigs(question::answer_yes));
    window.on_question_no(|| on_rigs(question::answer_no));
    window.on_question_cancel(|| on_rigs(|host| question::answer_cancel(host)));
    window.on_field_edited(|row, field, text| {
        on_rigs(|host| field_edited(host, row, field, &text));
    });
    window.on_projection_toggled(|row| on_rigs(|host| projection_toggled(host, row)));
    window.on_fill_layout(|| on_rigs(fill_layout));
    window.on_load_photo(|view| on_rigs(|host| load_photo(host, view)));
    window.on_select_view(|view| on_rigs(|host| select_view(host, view)));
    window.on_canvas_clicked(|fx, fy| on_rigs(|host| canvas_clicked(host, fx, fy)));
    window.on_undo_click(|| on_rigs(|host| edit_marks(host, Edit::Undo)));
    window.on_clear_view(|| on_rigs(|host| edit_marks(host, Edit::Clear)));
    window.on_calibrate(|| on_rigs(calibration::start_calibration));
    window.on_save_calibrated(|| {
        on_rigs(|host| {
            calibration::save_calibrated(host);
        });
    });
}

fn set_message(host: &RigHost, text: &str) {
    host.window.set_error_text("".into());
    host.window.set_message(text.into());
}

fn set_error(host: &RigHost, text: &str) {
    host.window.set_error_text(text.into());
}

// --- Showing the state ---------------------------------------------------------------------

/// Pushes the rig list, the form and the calibration tab.
fn push_all(host: &RigHost) {
    push_list(host);
    push_header(host);
    push_rows(host);
    push_calibration(host);
}

fn push_list(host: &RigHost) {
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

/// The name and the two refractive indices, and what is known of the rig's calibration.
fn push_header(host: &RigHost) {
    let (name, stone, surround, info) = {
        let state = host.state.borrow();
        (
            state.form.name.clone(),
            state.form.stone_n.clone(),
            state.form.surround_n.clone(),
            calibration_info(state.original.as_ref()),
        )
    };
    let window = &host.window;
    window.set_name_text(name.into());
    window.set_stone_n_text(stone.into());
    window.set_surround_n_text(surround.into());
    window.set_calibration_info(info.into());
}

/// The line under the form about the stored calibration.
fn calibration_info(original: Option<&RigProfile>) -> String {
    original
        .and_then(|rig| rig.calibration.as_ref())
        .map_or_else(
            || "Not calibrated.".to_owned(),
            |result| {
                let accuracy = result.diagonal_rms_mm.map_or_else(
                    || "no diagonal check".to_owned(),
                    |rms| format!("measured accuracy {rms:.2} mm RMS"),
                );
                format!(
                    "Calibrated: scale {:+.2} % against the datasheet, {accuracy}.",
                    (result.scale_ratio - 1.0) * 100.0
                )
            },
        )
}

/// The view table. Replacing the model makes the fields new, so this is only called when the
/// rows changed under the user (a rig was opened, the layout was filled, a lens was switched),
/// never while they type.
fn push_rows(host: &RigHost) {
    let rows: Vec<RigViewRow> = host
        .state
        .borrow()
        .form
        .views
        .iter()
        .map(|view| RigViewRow {
            fields: strings_model(view.fields.clone()),
            orthographic: view.orthographic,
        })
        .collect();
    host.window
        .set_view_rows(ModelRc::new(VecModel::from(rows)));
}

fn push_calibration(host: &RigHost) {
    let (slots, view, title, report, can_save) = {
        let state = host.state.borrow();
        let slots: Vec<PhotoSlot> = (0..state.form.views.len())
            .map(|view| {
                slot(
                    &state.view_name(view),
                    state.photos.get(view).and_then(Option::as_ref),
                    state.marks.summary(view),
                    view == state.active,
                    state.photo_problem(view),
                )
            })
            .collect();
        let photo = state.photos.get(state.active).and_then(Option::as_ref);
        let size = state.canvas_size(state.active);
        let drawing = photo.map_or_else(
            || (Vec::new(), Vec::new()),
            |_| calibration_drawing(state.active, size, &state.marks),
        );
        (
            slots,
            CanvasView::new(photo, size, drawing),
            state.view_name(state.active),
            state.report.clone(),
            state.calibrated.is_some(),
        )
    };
    let window = &host.window;
    model_sync::push_rows(&window.get_slots(), slots, |list| window.set_slots(list));
    window.set_photo(view.image);
    window.set_image_w(view.width);
    window.set_image_h(view.height);
    window.set_has_photo(view.has_photo);
    model_sync::push_rows(&window.get_markers(), view.markers, |list| {
        window.set_markers(list);
    });
    model_sync::push_rows(&window.get_paths(), view.paths, |list| window.set_paths(list));
    window.set_view_title(title.into());
    window.set_calib_text(report.text.into());
    model_sync::push_rows(&window.get_calib_rows(), report_rows(report.rows), |list| {
        window.set_calib_rows(list);
    });
    let caveat = if can_save { SCALE_CAVEAT } else { "" };
    window.set_caveat(caveat.into());
    window.set_can_save_calibrated(can_save);
}

// --- Rigs ------------------------------------------------------------------------------------

/// Reads the stored rigs again. The form being edited stays; the list and the picked entry are
/// brought up to date.
fn reload_rigs(host: &Rc<RigHost>) {
    read_header(host);
    {
        let mut state = host.state.borrow_mut();
        let name = state.original.as_ref().map(|rig| rig.name.clone());
        state.rigs = stored_rigs();
        state.rig_index = name
            .as_deref()
            .and_then(|name| rig_store::position(&state.rigs, name));
    }
    push_all(host);
}

fn select_rig(host: &Rc<RigHost>, index: i32) {
    let name = {
        let state = host.state.borrow();
        if state.inputs_frozen() {
            return;
        }
        let Ok(position) = usize::try_from(index) else {
            return;
        };
        // The picker reports a click on the rig that is already shown.
        if state.rig_index == Some(position) {
            return;
        }
        let Some(rig) = state.rigs.get(position) else {
            return;
        };
        rig.name.clone()
    };
    question::leave_form(host, Next::Open(name));
}

fn new_rig(host: &Rc<RigHost>) {
    if host.state.borrow().inputs_frozen() {
        return;
    }
    question::leave_form(host, Next::New);
}

fn delete_rig(host: &Rc<RigHost>) {
    let name = {
        let state = host.state.borrow();
        if state.inputs_frozen() {
            return;
        }
        state
            .rig_index
            .and_then(|index| state.rigs.get(index))
            .map(|rig| rig.name.clone())
    };
    let Some(name) = name else {
        set_error(host, "Pick a stored rig to delete.");
        return;
    };
    question::ask(host, RigQuestion::Delete(name));
}

/// Copies what the window's own fields hold (the name and the two indices are bound to it, so
/// the form does not see them change) into the form.
fn read_header(host: &RigHost) {
    let name = host.window.get_name_text().to_string();
    let stone = host.window.get_stone_n_text().to_string();
    let surround = host.window.get_surround_n_text().to_string();
    let mut state = host.state.borrow_mut();
    state.form.name = name;
    state.form.stone_n = stone;
    state.form.surround_n = surround;
}

/// Stores the form as it reads. `false` when nothing is stored (yet): it could not be read or
/// stored (the error line says why), or a question is up first.
fn save_rig(host: &Rc<RigHost>) -> bool {
    read_header(host);
    let profile = {
        let state = host.state.borrow();
        state.form.to_profile(state.original.as_ref())
    };
    let profile = match profile {
        Ok(profile) => profile,
        Err(message) => {
            set_error(host, &message);
            return false;
        }
    };
    store_or_ask(host, profile, "Saved the rig", false)
}

/// Stores `profile`, or asks first when that would replace another stored rig. `false`: nothing
/// is stored (yet).
fn store_or_ask(
    host: &Rc<RigHost>,
    profile: RigProfile,
    said: &'static str,
    calibrated: bool,
) -> bool {
    let replaces_another = rig_store::position(&stored_rigs(), &profile.name).is_some()
        && host
            .state
            .borrow()
            .original
            .as_ref()
            .is_none_or(|original| original.name != profile.name);
    if !replaces_another {
        return store_now(host, profile, said);
    }
    question::ask(
        host,
        RigQuestion::Replace {
            rig: Box::new(profile),
            said,
            calibrated,
        },
    );
    false
}

/// Stores `profile` in the settings, makes it the picked rig and tells the locate window.
/// `said` begins the message that names the rig. `false` when the settings refused.
fn store_now(host: &Rc<RigHost>, profile: RigProfile, said: &str) -> bool {
    let name = profile.name.clone();
    let calibration_lost = profile.calibration.is_none()
        && host
            .state
            .borrow()
            .original
            .as_ref()
            .is_some_and(|original| original.name == name && original.calibration.is_some());
    let stored = profile.clone();
    if !update_rigs(move |rigs| {
        rig_store::upsert(rigs, profile);
    }) {
        set_error(
            host,
            "The settings are not available, so the rig cannot be saved.",
        );
        return false;
    }
    {
        let mut state = host.state.borrow_mut();
        state.rigs = stored_rigs();
        state.rig_index = rig_store::position(&state.rigs, &name);
        state.original = Some(stored);
        state.opened = state.form.clone();
    }
    let note = if calibration_lost {
        " Its calibration is cleared because the poses changed."
    } else {
        ""
    };
    set_message(host, &format!("{said} {name}.{note}"));
    push_list(host);
    push_header(host);
    window::rigs_changed();
    true
}

fn field_edited(host: &Rc<RigHost>, row: i32, field: i32, text: &str) {
    let (Ok(row), Ok(field)) = (usize::try_from(row), usize::try_from(field)) else {
        return;
    };
    {
        let mut state = host.state.borrow_mut();
        if state.inputs_frozen() {
            return;
        }
        let views = &mut state.form.views;
        let Some(slot) = views.get_mut(row).and_then(|view| view.fields.get_mut(field)) else {
            return;
        };
        text.clone_into(slot);
    }
    if let Some(view) = host.window.get_view_rows().row_data(row) {
        change_row(&view.fields, field, |shown| *shown = text.into());
    }
    // The photo rows depend on the size fields and the names.
    push_calibration(host);
}

fn projection_toggled(host: &Rc<RigHost>, row: i32) {
    {
        let mut state = host.state.borrow_mut();
        if state.inputs_frozen() {
            return;
        }
        let Some(view) = usize::try_from(row)
            .ok()
            .and_then(|row| state.form.views.get_mut(row))
        else {
            return;
        };
        view.orthographic = !view.orthographic;
    }
    push_rows(host);
}

fn fill_layout(host: &Rc<RigHost>) {
    if host.state.borrow().inputs_frozen() {
        return;
    }
    let window = &host.window;
    let views = layout_views(
        window.get_gen_distance().as_str(),
        window.get_gen_elevation().as_str(),
        window.get_gen_scale().as_str(),
        window.get_gen_width().as_str(),
        window.get_gen_height().as_str(),
        window.get_gen_ortho(),
    );
    match views {
        Ok(views) => {
            {
                let mut state = host.state.borrow_mut();
                state.form.views = views;
                state.sync_views();
                state.forget_calibration();
            }
            set_message(
                host,
                "The eight views are filled. Check each camera's position, and press Save Rig.",
            );
            push_rows(host);
            push_calibration(host);
        }
        Err(message) => set_error(host, &message),
    }
}

// --- Photos and marks ----------------------------------------------------------------------

fn load_photo(host: &Rc<RigHost>, view: i32) {
    let Ok(view) = usize::try_from(view) else {
        return;
    };
    set_error(host, "");
    let request = PickerRequest {
        kind: PickerKind::OpenFile,
        title: Some("Load the Cube Photo of This View".to_string()),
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
        on_rigs(move |host| decode_photo(host, view, path));
    });
}

fn decode_photo(host: &Rc<RigHost>, view: usize, path: PathBuf) {
    let asked = host.state.borrow().photo_questions.get(view).map(Question::ask);
    let Some(asked) = asked else {
        return;
    };
    set_message(host, "Reading the photo...");
    read_photo(&host.window, path, move |photo| {
        on_rigs(move |host| photo_ready(host, view, &asked, photo));
    });
}

fn photo_ready(host: &Rc<RigHost>, view: usize, asked: &Asked, photo: Result<Photo, String>) {
    // A newer photo was picked for this place: its own answer ends the reading.
    if !asked.still_wanted() {
        return;
    }
    set_message(host, "");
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
                "Wait for the calibration to finish, then load the photo again.",
            );
            return;
        }
        if let Some(camera) = state.form.views.get(view).and_then(ViewForm::image_size)
            && !same_shape(photo.size, camera)
        {
            let message = refusal(
                &photo.file_name(),
                photo.size,
                &state.view_name(view),
                camera,
                "the Rig tab",
            );
            drop(state);
            set_error(host, &message);
            return;
        }
        if state.photos[view].is_some() {
            // The marks were placed on the old photo.
            state.marks.clear(view);
            state.forget_calibration();
        }
        state.photos[view] = Some(photo);
        state.active = view;
    }
    set_message(host, &note);
    push_calibration(host);
}

fn select_view(host: &Rc<RigHost>, view: i32) {
    {
        let mut state = host.state.borrow_mut();
        let Ok(view) = usize::try_from(view) else {
            return;
        };
        if view >= state.form.views.len() {
            return;
        }
        state.active = view;
    }
    push_calibration(host);
}

fn canvas_clicked(host: &Rc<RigHost>, fx: f32, fy: f32) {
    let mode = CalibMode::from_index(host.window.get_mode_index());
    let clicked = host.state.borrow_mut().click_marks(mode, [fx, fy]);
    match clicked {
        Ok(true) => push_calibration(host),
        Ok(false) => {}
        Err(problem) => set_error(host, &problem),
    }
}

fn edit_marks(host: &Rc<RigHost>, edit: Edit) {
    let mode = CalibMode::from_index(host.window.get_mode_index());
    if host.state.borrow_mut().edit_marks_of(mode, edit) {
        push_calibration(host);
    }
}

mod calibration;
mod question;
mod state;

#[cfg(test)]
mod tests;
