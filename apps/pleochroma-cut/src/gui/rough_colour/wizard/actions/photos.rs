//! The photo and calibration callbacks: loading the files of a view, preparing the views, and
//! choosing the camera and the backlight.

use super::{
    BacklightChoice, CameraChoice, Host, LedKind, Ordering, PHOTO_EXTENSIONS, Path, PathBuf,
    PickerFilter, PickerKind, PickerRequest, Rc, on_host, pick, push_all, set_error, set_status,
    settle::{ready_to_start, settled},
    spawn_job, steps, view_model, work,
};
use std::sync::atomic::AtomicBool;

// --- Photos ----------------------------------------------------------------------------------

fn picker(title: &str, extensions: &[&str], label: &str) -> PickerRequest {
    PickerRequest {
        kind: PickerKind::OpenFile,
        title: Some(title.to_owned()),
        filters: vec![PickerFilter {
            label: label.to_owned(),
            extensions: extensions.iter().map(ToString::to_string).collect(),
        }],
        default_file_name: None,
        start_at: None,
    }
}

pub(super) fn load_file(host: &Rc<Host>, view: i32, kind: i32) {
    let Ok(view) = usize::try_from(view) else {
        return;
    };
    let title = match kind {
        0 => "Load the Stone Photo of This View",
        1 => "Load a White Frame (Empty Rig, Backlight On)",
        2 => "Load a Dark Frame (Backlight Off)",
        _ => "Load a Second, Shorter Exposure of the Stone",
    };
    let request = picker(title, &PHOTO_EXTENSIONS, "Photos (RAW, TIFF, PNG, JPEG)");
    pick(&host.window, request, move |_, path| {
        let Some(path) = path else {
            return;
        };
        on_host(|host| file_picked(host, view, kind, path));
    });
}

/// Takes the file the dialog answered for the button `kind` of `view`.
pub(super) fn file_picked(host: &Rc<Host>, view: usize, kind: i32, path: PathBuf) {
    let mut added = Ok(());
    {
        let mut state = host.state.borrow_mut();
        let taken = state.change_files(view, |files| match kind {
            0 => files.stone = Some(path),
            1 | 2 => added = files.add_frame(kind == 2, path),
            _ => files.second = Some(path),
        });
        if !taken {
            return;
        }
        if added.is_ok() {
            state.active_view = view;
        }
    }
    if let Err(sentence) = added {
        set_error(host, &sentence);
        return;
    }
    push_all(host);
}

pub(super) fn clear_view_files(host: &Rc<Host>, view: i32) {
    let Ok(view) = usize::try_from(view) else {
        return;
    };
    host.state
        .borrow_mut()
        .change_files(view, |files| *files = work::ViewFiles::default());
    push_all(host);
}

/// Forgets the frames of one kind of `view`: 1 the white frames, 2 the dark frames.
pub(super) fn clear_frames(host: &Rc<Host>, view: i32, kind: i32) {
    let Ok(view) = usize::try_from(view) else {
        return;
    };
    if !matches!(kind, 1 | 2) {
        return;
    }
    let changed = host
        .state
        .borrow_mut()
        .change_files(view, |files| match kind {
            1 => files.white.clear(),
            _ => files.dark.clear(),
        });
    if changed {
        push_all(host);
    }
}

pub(super) fn use_locate_photos(host: &Rc<Host>) {
    let photos = (host.link.alignment)().map_or_default(|a| a.photos);
    if photos.iter().all(Option::is_none) {
        set_error(host, "The locate window has no photos loaded.");
        return;
    }
    {
        let mut state = host.state.borrow_mut();
        for (view, photo) in photos.into_iter().enumerate() {
            if let Some(path) = photo {
                state.change_files(view, |files| files.stone = Some(path));
            }
        }
    }
    set_status(host, "Took the stone photos of the locate window.");
    push_all(host);
}

pub(super) fn prepare(host: &Rc<Host>) {
    if !ready_to_start(host) {
        return;
    }
    set_error(host, "");
    let (data, jobs, edge) = {
        let mut state = host.state.borrow_mut();
        let Some(data) = state.scene_data() else {
            drop(state);
            set_error(host, "Align the mesh to the rig first.");
            return;
        };
        let jobs: Vec<(usize, String, work::ViewFiles)> = (0..state.view_count())
            .filter_map(|v| {
                let files = state.files.get(v).filter(|f| f.is_complete())?;
                Some((v, state.view_name(v), files.clone()))
            })
            .collect();
        (data, jobs, state.edge_band_px)
    };
    if jobs.len() < steps::MIN_VIEWS {
        set_error(
            host,
            "Load a stone photo and a white frame for at least two views first.",
        );
        return;
    }
    spawn_job(
        host,
        "Preparing the photos...",
        move |cancel, sink| prepare_jobs(jobs, &data, edge, &cancel, &*sink),
        |host, result| match result {
            Ok(views) => {
                let mut failures = Vec::new();
                {
                    let mut state = host.state.borrow_mut();
                    for (view, outcome) in views {
                        match outcome {
                            // The brush of the view it replaces is kept; a slot the rig no
                            // longer has is not written.
                            Ok(prepared) => {
                                if !state.install_prepared(view, prepared) {
                                    failures.push("The rig changed while the photos were prepared; prepare them again.".to_owned());
                                }
                            }
                            Err(message) => failures.push(message),
                        }
                    }
                    state.calibration = None;
                    state.forget_fit();
                }
                if failures.is_empty() {
                    set_status(host, "Photos prepared. Continue with the calibration.");
                } else {
                    set_error(host, &failures.join(" "));
                }
                push_all(host);
            }
            Err(message) => set_error(host, &message),
        },
    );
}

/// One view of the prepare step: its number, name and files.
pub(super) type PrepareJob = (usize, String, work::ViewFiles);

/// What a prepare step gives back: every view with its prepared data or why it has none.
pub(super) type Prepared = Vec<(usize, Result<work::PreparedView, String>)>;

/// The prepare step's work (worker thread): the views in order, stopping at a Cancel.
pub(super) fn prepare_jobs(
    jobs: Vec<PrepareJob>,
    data: &work::SceneData,
    edge: usize,
    cancel: &AtomicBool,
    sink: &dyn Fn(String, f32),
) -> Result<Prepared, String> {
    let total = jobs.len();
    let mut done = Vec::with_capacity(total);
    for (n, (view, name, files)) in jobs.into_iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled.".to_owned());
        }
        sink(format!("Preparing {name}..."), n as f32 / total as f32);
        done.push((view, work::prepare_view(view, &name, &files, data, edge)));
    }
    Ok(done)
}

// --- Calibration -----------------------------------------------------------------------------

pub(super) fn camera_selected(host: &Rc<Host>, index: i32) {
    if !settled(host) {
        // The list has shown the pick already: it goes back to the choice in use.
        view_model::push_calibration(host);
        return;
    }
    // An unknown index stands for the first entry. The list shows the choice in use already.
    let picked = CameraChoice::from_list(index, None).list_index();
    if picked == host.state.borrow().camera.list_index() {
        return;
    }
    view_model::change_inputs(host, |state| {
        let file = state.camera.file().map(Path::to_path_buf);
        state.camera = CameraChoice::from_list(index, file);
        state.forget_calibration();
    });
    view_model::push_calibration(host);
}

pub(super) fn pick_camera_file(host: &Rc<Host>) {
    if !settled(host) {
        return;
    }
    let request = picker(
        "Choose the Camera File",
        &["csv", "txt", "tsv"],
        "Tables (CSV, Text)",
    );
    pick(&host.window, request, |_, path| {
        let Some(path) = path else {
            return;
        };
        on_host(|host| {
            view_model::change_inputs(host, |state| {
                state.camera = match state.camera {
                    CameraChoice::Filters(_) => CameraChoice::Filters(Some(path)),
                    _ => CameraChoice::Curves(Some(path)),
                };
                state.forget_calibration();
            });
            view_model::push_calibration(host);
        });
    });
}

pub(super) fn backlight_selected(host: &Rc<Host>, index: i32) {
    if !settled(host) {
        view_model::push_calibration(host);
        return;
    }
    let led = host.state.borrow().led;
    let picked = BacklightChoice::from_list(index, led, None).list_index();
    if picked == host.state.borrow().backlight.list_index() {
        return;
    }
    view_model::change_inputs(host, |state| {
        let file = state.backlight.file().map(Path::to_path_buf);
        let led = state.led;
        state.backlight = BacklightChoice::from_list(index, led, file);
        state.forget_calibration();
    });
    view_model::push_calibration(host);
}

pub(super) fn led_selected(host: &Rc<Host>, index: i32) {
    if !settled(host) {
        view_model::push_calibration(host);
        return;
    }
    let Some(&kind) = usize::try_from(index)
        .ok()
        .and_then(|index| LedKind::ALL.get(index))
    else {
        return;
    };
    if view_model::change_inputs(host, |state| state.choose_led(kind)) {
        view_model::push_calibration(host);
    }
}

pub(super) fn pick_backlight_file(host: &Rc<Host>) {
    if !settled(host) {
        return;
    }
    let request = picker(
        "Choose the Backlight Spectrum",
        &["csv", "txt", "tsv"],
        "Tables (CSV, Text)",
    );
    pick(&host.window, request, |_, path| {
        let Some(path) = path else {
            return;
        };
        on_host(|host| {
            view_model::change_inputs(host, |state| {
                state.backlight = BacklightChoice::Csv(Some(path));
                state.forget_calibration();
            });
            view_model::push_calibration(host);
        });
    });
}

pub(super) fn apply_calibration(host: &Rc<Host>) {
    if !ready_to_start(host) {
        return;
    }
    let inputs = {
        let state = host.state.borrow();
        let Some(white) = state.mean_white_rgb() else {
            drop(state);
            set_error(
                host,
                "Prepare the photos first: the white frames set the backlight.",
            );
            return;
        };
        (
            state.camera.clone(),
            state.backlight.clone(),
            white,
            state.raw_camera_colour(),
        )
    };
    let (camera, backlight, white, raw_colour) = inputs;
    if let Some(message) = work::missing_file(&camera, &backlight) {
        set_error(host, message);
        return;
    }
    // Reading the camera and backlight files is off the UI thread; a change of either
    // meanwhile retires the result (`State::forget_calibration`).
    spawn_job(
        host,
        "Applying the calibration...",
        move |_, _| work::build_calibration(&camera, &backlight, white, raw_colour.as_ref()),
        calibration_done,
    );
}

/// Takes the answer of the calibration job.
pub(super) fn calibration_done(host: &Rc<Host>, result: Result<work::Calibration, String>) {
    match result {
        Ok(calibration) => {
            view_model::change_inputs(host, |state| {
                state.calibration = Some(calibration);
                state.forget_fit();
            });
            set_status(host, "Calibration applied.");
        }
        Err(message) => set_error(host, &message),
    }
    view_model::push_calibration(host);
}

#[cfg(test)]
mod tests {
    use super::{PathBuf, file_picked};
    use crate::{
        MessageModel, RoughColourWindow,
        gui::rough_colour::wizard::{
            context::AlignmentSnapshot,
            fitwork::SurfaceChoice,
            state::{Job, State},
            test_fixtures::{Planner, fitted_state, ready_state, wizard},
            view_model::push_all,
            work::{BacklightChoice, CameraChoice, ViewFiles},
        },
    };
    use pleochroma::color::led::LedKind;
    use pleochroma_cut_core::rough_plan::{locate::Rigid, shape::hull};
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::{ComponentHandle as _, Model as _};
    use std::sync::Arc;

    #[test]
    fn the_answer_of_the_dialog_goes_to_its_view_and_kind() {
        on_ui_thread(|| {
            let planner = Planner::default();
            let host = wizard(&planner, State::new());
            for kind in [0, 1, 1, 2, 3] {
                file_picked(&host, 2, kind, "p.png".into());
            }
            {
                let state = host.state.borrow();
                let files = &state.files[2];
                assert!(files.stone.is_some() && files.second.is_some());
                assert_eq!((files.white.len(), files.dark.len()), (2, 1));
                assert_eq!(state.active_view, 2);
            }
            file_picked(&host, 99, 0, "p.png".into());
            assert_eq!(host.state.borrow().active_view, 2);

            host.window.invoke_clear_view_files(2);
            assert_eq!(host.state.borrow().files[2], ViewFiles::default());
            let before = host.state.borrow().files.clone();
            host.window.invoke_clear_view_files(-1);
            assert_eq!(host.state.borrow().files, before);

            host.window.invoke_use_locate_photos();
            assert_eq!(
                host.window.get_error_text().as_str(),
                "The locate window has no photos loaded."
            );
            planner.alignment.replace(Some(AlignmentSnapshot {
                rig_name: "test".to_owned(),
                transform: Rigid::IDENTITY,
                scan: hull::scan_of(1),
                photos: vec![None, Some(PathBuf::from("l.png"))],
            }));
            host.window.invoke_use_locate_photos();
            let state = host.state.borrow();
            assert_eq!(state.files[1].stone, Some(PathBuf::from("l.png")));
            assert_eq!(state.files[0].stone, None);
            assert_eq!(
                host.window.get_status_text().as_str(),
                "Took the stone photos of the locate window."
            );
        });
    }

    /// A shown fit with the calibration of the B3 lamp.
    fn calibrated() -> State {
        let mut state = fitted_state();
        state.calibration = ready_state().calibration;
        state
    }

    /// A calibrated fit with all kinds of files in view 0 and white frames in view 1.
    fn with_frames() -> State {
        let mut state = calibrated();
        state.files[0] = ViewFiles {
            stone: Some("/x/s.png".into()),
            white: vec!["/x/a.png".into(), "/x/b.png".into()],
            dark: vec!["/x/d.png".into()],
            second: Some("/x/t.png".into()),
        };
        state.files[1].white = vec!["/x/e.png".into()];
        state
    }

    #[test]
    fn the_white_frames_go_alone() {
        on_ui_thread(|| {
            let host = wizard(&Planner::default(), with_frames());
            push_all(&host);
            let before = host.state.borrow().files.clone();
            host.window.invoke_clear_frames(0, 1);
            {
                let state = host.state.borrow();
                let mut expected = before;
                expected[0].white.clear();
                assert_eq!(state.files, expected);
                assert!(state.fit.is_none() && state.calibration.is_none());
            }
            let row = host.window.get_slots().row_data(0).expect("a row");
            assert_eq!((row.white_count, row.dark_count), (0, 1));

            host.window.invoke_clear_frames(0, 2);
            assert_eq!(host.state.borrow().files[0].dark, [] as [std::path::PathBuf; 0]);

            let host = wizard(&Planner::default(), with_frames());
            push_all(&host);
            let before = host.state.borrow().files.clone();
            for (view, kind) in [(0, 7), (-1, 1), (99, 1)] {
                host.window.invoke_clear_frames(view, kind);
                let state = host.state.borrow();
                assert_eq!(state.files, before, "{view} {kind}");
                assert!(
                    state.fit.is_some() && state.calibration.is_some(),
                    "{view} {kind}"
                );
            }
        });
    }

    /// The choice in the state, the press, whether the calibration and the fit are left, and
    /// what the state holds afterwards.
    type Row = (
        fn(&mut State),
        fn(&RoughColourWindow),
        bool,
        bool,
        fn(&State) -> bool,
    );

    fn camera_rows() -> [Row; 4] {
        [
            (
                |s| s.camera = CameraChoice::Fallback,
                |w| w.invoke_camera_selected(0),
                true,
                true,
                |s| s.camera == CameraChoice::Fallback,
            ),
            (
                |s| s.camera = CameraChoice::Fallback,
                |w| w.invoke_camera_selected(1),
                false,
                false,
                |s| s.camera == CameraChoice::Curves(None),
            ),
            (
                |s| s.camera = CameraChoice::Curves(Some("a.csv".into())),
                |w| w.invoke_camera_selected(1),
                true,
                true,
                |s| s.camera == CameraChoice::Curves(Some("a.csv".into())),
            ),
            (
                |s| s.camera = CameraChoice::Fallback,
                |w| w.invoke_camera_selected(9),
                true,
                true,
                |s| s.camera == CameraChoice::Fallback,
            ),
        ]
    }

    fn backlight_and_surface_rows() -> [Row; 5] {
        [
            (
                |s| s.backlight = BacklightChoice::Led(LedKind::B3),
                |w| w.invoke_backlight_selected(1),
                true,
                true,
                |s| s.backlight == BacklightChoice::Led(LedKind::B3),
            ),
            (
                |s| s.backlight = BacklightChoice::Led(LedKind::B3),
                |w| w.invoke_backlight_selected(0),
                false,
                false,
                |s| s.backlight == BacklightChoice::Auto,
            ),
            (
                |s| s.backlight = BacklightChoice::Auto,
                |w| w.invoke_backlight_selected(7),
                true,
                true,
                |s| s.backlight == BacklightChoice::Auto,
            ),
            (
                |s| s.surface = SurfaceChoice::Polished,
                |w| w.invoke_surface_selected(0),
                true,
                true,
                |s| s.surface == SurfaceChoice::Polished,
            ),
            (
                |s| s.surface = SurfaceChoice::Polished,
                |w| w.invoke_surface_selected(1),
                true,
                false,
                |s| matches!(s.surface, SurfaceChoice::Frosted(_)),
            ),
        ]
    }

    #[test]
    fn choosing_the_same_camera_backlight_or_surface_keeps_the_fit() {
        on_ui_thread(|| {
            let rows = camera_rows()
                .into_iter()
                .chain(backlight_and_surface_rows());
            for (row, (prepare, press, calibration, fit, after)) in rows.enumerate() {
                let mut state = calibrated();
                prepare(&mut state);
                let host = wizard(&Planner::default(), state);
                push_all(&host);
                let w = &host.window;
                press(w);
                let state = host.state.borrow();
                assert_eq!(state.calibration.is_some(), calibration, "row {row}");
                assert_eq!(state.fit.is_some(), fit, "row {row}");
                assert!(after(&state), "row {row}");
                assert_eq!(w.get_camera_index(), state.camera.list_index(), "row {row}");
                assert_eq!(
                    w.get_backlight_index(),
                    state.backlight.list_index(),
                    "row {row}"
                );
                let pill = i32::from(matches!(state.surface, SurfaceChoice::Frosted(_)));
                assert_eq!(w.get_surface_index(), pill, "row {row}");
            }
        });
    }

    #[test]
    fn a_refused_choice_leaves_the_list_and_the_pill_where_they_were() {
        on_ui_thread(|| {
            const BUSY: &str =
                "A step is still running. Wait for it or press Cancel, then change this.";
            let mut state = ready_state();
            state.backlight = BacklightChoice::Led(LedKind::B3);
            let host = wizard(&Planner::default(), state);
            push_all(&host);
            let w = &host.window;
            let surface = || (w.get_surface_index(), host.state.borrow().surface);

            host.state.borrow_mut().job = Some(Job {
                ticket: 1,
                cancel: Arc::default(),
                epoch: 0,
            });
            w.invoke_surface_selected(2);
            assert_eq!(surface(), (0, SurfaceChoice::Polished));
            assert_eq!(w.global::<MessageModel>().get_text(), BUSY);

            host.state.borrow_mut().job = None;
            w.set_softness_text("abc".into());
            w.invoke_surface_selected(2);
            assert_eq!(surface(), (0, SurfaceChoice::Polished));
            assert_eq!(
                w.get_error_text().as_str(),
                "The softness is not a number."
            );

            // The list has written its index before it calls.
            w.set_camera_index(1);
            w.invoke_camera_selected(1);
            w.set_backlight_index(0);
            w.invoke_backlight_selected(0);
            let state = host.state.borrow();
            assert_eq!(state.camera, CameraChoice::Fallback);
            assert_eq!(w.get_camera_index(), 0);
            assert_eq!(state.backlight, BacklightChoice::Led(LedKind::B3));
            assert_eq!(w.get_backlight_index(), 1);
            assert!(state.calibration.is_some());
        });
    }
}
