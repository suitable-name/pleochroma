//! The manually triggered scan for designs with missing or outdated tilt curves.
//!
//! It never runs automatically (see [`spawn_missing_tilt_curve_scan`]).

use crate::{
    MainWindow,
    gui::{
        batch::{
            ScanDb,
            frosting_scan::{Unread, read_or_say},
            regenerate_all::{Counted, OfferScope, count_scope},
            stored_materials::StoredMaterials,
        },
        thread_start::{refusal_sentence, start_or_tell},
    },
};
use pleochroma_vault::db::sqlite::Database;
use slint::Weak;
use std::sync::{Arc, Mutex};

/// The text a scan compares a design with when the library does not know the overrides of its
/// own file yet: no stored fingerprint is this text, so the design is listed.
const UNKNOWN_OVERRIDE_FINGERPRINT: &str = "design-override-unknown";

/// The entry ids whose tilt curves are missing, or stored under a fingerprint the design no
/// longer has. It runs off the UI thread (see [`spawn_missing_tilt_curve_scan`]).
///
/// The fingerprint compared with each row is built from the design's persisted material
/// state, as the preview scan builds it (`FingerprintMaterial::from_state`).
pub(super) fn scan_missing_tilt_curve_ids(db: &Database) -> Result<Vec<i64>, Unread> {
    // A frosted design's curves are stored under a fingerprint naming its frosting:
    // `gui::batch::frosting_scan` judges each design by its own, as the preview scan does.
    let mut unread = Unread::default();
    let materials = unread.take(StoredMaterials::read_from(db).map_err(|e| format!("{e:#}")));

    crate::gui::batch::frosting_scan::outdated_ids_with_effects(
        db,
        &materials,
        unread,
        None,
        |state, frosting, design_axis, _effects, design_override| {
            // A design whose overrides the library does not know yet (an old row) is listed
            // until a save has settled it, as the preview scan does.
            let Some(design_override) = design_override else {
                return UNKNOWN_OVERRIDE_FINGERPRINT.to_owned();
            };
            crate::bridge::preview_render::cache_fingerprint(
                crate::bridge::preview_render::CacheKind::TiltCurves,
                crate::bridge::preview_render::FingerprintMaterial::from_state(state)
                    .with_frosting(frosting)
                    .with_axis(design_axis)
                    .with_optics(materials.stamp(state.name.as_deref()))
                    .with_design_override(design_override),
            )
        },
        |db, fingerprint| db.entry_ids_missing_tilt_curves_with(fingerprint),
    )
}

/// Shows what a scan came to: the designs to `on_result`, or why it listed none. Never both.
fn land_scan(
    ui: &MainWindow,
    found: Result<Counted, Unread>,
    generation: Option<u64>,
    on_result: impl FnOnce(&MainWindow, Counted),
) {
    match found {
        Ok(counted) => on_result(ui, counted),
        Err(unread) => {
            super::wiring::show_scan_error(ui, &unread.summary_line("tilt curves"), generation);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};

    #[test]
    fn a_failed_scan_is_told_and_a_good_one_lands() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window builds");
            let got = Rc::new(RefCell::new(Vec::new()));
            let sink = Rc::clone(&got);
            let listed = Counted {
                all: vec![3, 9],
                missing: vec![9],
            };
            land_scan(&ui, Ok(listed), None, move |_, counted| {
                *sink.borrow_mut() = counted.all;
            });
            assert_eq!(*got.borrow(), [3, 9]);
            assert_eq!(ui.get_toast_message().as_str(), "");

            land_scan(
                &ui,
                Err(Unread::of("the frosting could not be read")),
                None,
                |_, _| panic!("nothing was listed"),
            );
            assert_eq!(
                ui.get_toast_message().as_str(),
                "The library scan for tilt curves could not read everything and listed \
                 nothing: the frosting could not be read."
            );
        });
    }
}

#[cfg(test)]
mod bands_tests;
#[cfg(test)]
mod override_tests;

/// Lists `scope` and runs [`scan_missing_tilt_curve_ids`] on its own worker thread, and reports
/// what it counted back to `on_result` on the UI event loop.
///
/// A full-catalogue run is long, so the scan is never offered unprompted. It is started by the
/// filter panel's "Compute Missing Tilt Curves" button and by the count of the regeneration
/// question (`wiring::offer_regeneration`).
pub(super) fn spawn_missing_tilt_curve_scan(
    ui_weak: Weak<MainWindow>,
    db: Arc<Mutex<Database>>,
    scope: OfferScope,
    // The scope generation of the question that waits for the count, so an error of a scan a
    // newer dialog overtook is not shown (`wiring::show_scan_error`).
    generation: Option<u64>,
    on_result: impl FnOnce(&MainWindow, Counted) + Send + 'static,
) {
    // The thread reads a file-backed library through its own read-only connection and takes
    // no strong reference to the window's shared handle (see `ScanDb`): a scan still running
    // when its window is let go must not keep the library open.
    let scan_db = ScanDb::of(&db);
    drop(db);
    let refused = move |ui: &MainWindow, error: &std::io::Error| {
        let line = refusal_sentence("The tilt curves could not be counted", error);
        super::wiring::show_scan_error(ui, &line, generation);
    };
    start_or_tell("tilt-scan", &ui_weak.clone(), refused, move || {
        // A scan that could not read everything lists nothing: the batch's summary line says why
        // instead of an empty list that looks like "all curves are current".
        let found = read_or_say(&scan_db, |db| {
            count_scope(db, &scope, scan_missing_tilt_curve_ids)
        });
        let _ = ui_weak.upgrade_in_event_loop(move |ui| {
            land_scan(&ui, found, generation, on_result);
        });
    });
}
