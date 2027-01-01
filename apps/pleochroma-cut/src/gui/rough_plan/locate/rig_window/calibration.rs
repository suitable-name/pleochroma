//! The calibration job of the rig window and Save Calibrated. A pure child of the window
//! module, which owns the state these steps read and write.

use super::{
    CalibFields, CalibReport, CalibStamp, RigHost, on_rigs, push_calibration, push_header,
    push_rows, read_header, set_error, set_message, store_or_ask,
};
use crate::{
    gui::rough_plan::locate::jobs,
    locate_io::{
        calib_marks::CalibMarks,
        report::calibration_rows,
        rig_form::{cube_from_texts, focal_sigma_from_percent},
    },
};
use pleochroma_cut_core::rough_plan::locate::{
    Calibrated, CalibrationOptions, CubeSpec, RigProfile, ViewPose, calibrate_rig,
};
use std::{
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

/// The next job ticket, process-wide (see the locate window).
static NEXT_TICKET: AtomicU64 = AtomicU64::new(1);

fn end_job(host: &RigHost) {
    host.state.borrow_mut().job = None;
    host.window.set_busy(false);
    host.window.set_busy_text("".into());
}

/// The calibration fields of the window as they read now (the cube, the focal sigma, the
/// diagonal): the part of a calibration's stamp that does not live in the rig form.
pub(super) fn calib_fields(host: &RigHost) -> CalibFields {
    let window = &host.window;
    [
        window.get_cube_edge().to_string(),
        window.get_cube_tolerance().to_string(),
        window.get_cube_n().to_string(),
        window.get_focal_sigma().to_string(),
        window.get_diag_axis_index().to_string(),
        window.get_diag_mirrored().to_string(),
    ]
}

/// The inputs of a calibration, read on the UI thread.
type CalibrationInputs = (RigProfile, CubeSpec, CalibrationOptions, CalibMarks);

pub(super) fn prepare_calibration(host: &RigHost) -> Result<CalibrationInputs, String> {
    read_header(host);
    let window = &host.window;
    let cube = cube_from_texts(
        window.get_cube_edge().as_str(),
        window.get_cube_tolerance().as_str(),
        window.get_cube_n().as_str(),
        window.get_diag_axis_index(),
        window.get_diag_mirrored(),
    )?;
    let options = CalibrationOptions {
        focal_sigma: focal_sigma_from_percent(window.get_focal_sigma().as_str())?,
        ..CalibrationOptions::default()
    };
    let state = host.state.borrow();
    let rig = state.form.to_profile(state.original.as_ref())?;
    if let Some(problem) = state.marked_misfit() {
        return Err(problem);
    }
    let marks = state.marks.clone();
    if marks.observations(&rig.views).is_empty() {
        return Err(
            "Mark the cube's outer edges in the photos first (the Edge tool, two clicks per edge)."
                .to_owned(),
        );
    }
    Ok((rig, cube, options, marks))
}

pub(super) fn start_calibration(host: &Rc<RigHost>) {
    set_message(host, "");
    let prepared = prepare_calibration(host);
    let (rig, cube, options, marks) = match prepared {
        Ok(prepared) => prepared,
        Err(message) => {
            set_error(host, &message);
            return;
        }
    };
    let views = rig.views.clone();
    // What the calibration is computed from: Save Calibrated compares against it.
    let stamp = CalibStamp {
        form: host.state.borrow().form.clone(),
        fields: calib_fields(host),
    };
    let ticket = NEXT_TICKET.fetch_add(1, Ordering::Relaxed);
    host.state.borrow_mut().job = Some(ticket);
    host.window.set_busy(true);
    host.window.set_busy_text("Calibrating the rig...".into());
    jobs::spawn(
        &host.window,
        move || {
            calibrate_rig(
                &rig,
                &cube,
                &marks.observations(&rig.views),
                &marks.diagonal_lines(&rig.views),
                &options,
            )
            .map_err(|error| error.to_string())
        },
        move |result| on_rigs(|host| calibration_done(host, ticket, &views, stamp, result)),
    );
}

fn calibration_done(
    host: &Rc<RigHost>,
    ticket: u64,
    views: &[ViewPose],
    stamp: CalibStamp,
    result: Result<Calibrated, String>,
) {
    if host.state.borrow().job != Some(ticket) {
        return;
    }
    end_job(host);
    match result {
        Ok(calibrated) => {
            let text = if calibrated.result.scale_within_tolerance {
                "Calibrated. Save the calibrated rig to keep the refined poses."
            } else {
                "Calibrated, but the fitted cube size is outside the datasheet's tolerance: see the scale line."
            };
            {
                let mut state = host.state.borrow_mut();
                state.report = CalibReport {
                    text: text.to_owned(),
                    rows: calibration_rows(&calibrated, views),
                };
                state.calibrated = Some(calibrated);
                state.calibrated_from = Some(stamp);
            }
            push_calibration(host);
        }
        Err(message) => {
            host.state.borrow_mut().forget_calibration();
            set_error(host, &format!("Calibration failed: {message}"));
            push_calibration(host);
        }
    }
}

/// Stores the calibrated rig. `false` when nothing was stored (the error line says why, or a
/// question is up first); then nothing else changed.
pub(super) fn save_calibrated(host: &Rc<RigHost>) -> bool {
    read_header(host);
    let fields = calib_fields(host);
    let calibrated = host.state.borrow().calibrated_to_save(&fields);
    let calibrated = match calibrated {
        Ok(calibrated) => calibrated,
        Err(message) => {
            set_error(host, &message);
            return false;
        }
    };
    let said = "Saved the calibrated rig";
    if !store_or_ask(host, calibrated.rig.clone(), said, true) {
        return false;
    }
    calibrated_stored(host, &calibrated.rig);
    true
}

/// The calibrated `rig` was stored: the refined poses become the form, so the table shows what
/// was stored.
pub(super) fn calibrated_stored(host: &RigHost, rig: &RigProfile) {
    host.state.borrow_mut().calibration_saved(rig);
    push_header(host);
    push_rows(host);
    push_calibration(host);
}
