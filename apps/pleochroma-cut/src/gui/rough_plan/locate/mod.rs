//! "Locate inclusion from photos..." (the Rough planner) and the camera rigs it needs.
//!
//! Two windows, both opened from the planner and both hidden (never destroyed) when closed,
//! like the planner itself:
//!
//! - [`window`]: the locate window. Photos of a mesh rough on a fixed rig, the alignment of the
//!   mesh to the rig, the marks, the solve with its checks, and Accept, which adds the point as
//!   a shell through the planner's inclusion hook (one undo step).
//! - [`rig_window`]: the rig editor and the beam-splitter-cube calibration.
//!
//! The decisions that are not drawing (parsing a rig form, the clicks, the words of a report,
//! the worker pipelines) are in [`crate::locate_io`], where their tests run. What is here is
//! the Slint wiring: every heavy step (decoding a photo, calibrating, aligning, solving) runs
//! on a worker thread, and no `RefCell` borrow is held across a file dialog or a job.

mod canvas;
mod jobs;
mod photo;
mod rig_window;
mod window;

#[cfg(feature = "ui-harness")]
pub use rig_window::harness_window as harness_rig_window;
#[cfg(feature = "ui-harness")]
pub use window::harness_window as harness_locate_window;

use super::host::Host;
use crate::{RoughPlanModel, locate_io::rig_form::default_stone_n, settings::SettingsPersister};
use pleochroma_cut_core::rough_plan::locate::RigProfile;
use slint::ComponentHandle;
use std::rc::Rc;

/// Opens the locate window (the planner's "Locate inclusion from photos..." button).
pub(super) fn open_locate(_planner: &Rc<Host>) {
    window::open();
}

/// The locate window's alignment and photos (the Rough color wizard reads
/// them), or `None` when the window was never opened or nothing is aligned.
pub(super) fn alignment_snapshot()
-> Option<crate::gui::rough_colour::wizard::context::AlignmentSnapshot> {
    window::alignment_snapshot()
}

/// What closing the program would lose in the rig window (the close question names it).
pub(super) fn rig_work_at_risk() -> Option<String> {
    rig_window::work_at_risk()
}

/// Closes both windows for good, with the planner. Called wherever the main window hides.
pub(super) fn close_windows() {
    window::close();
    rig_window::close();
}

/// The camera rigs stored in the settings file.
fn stored_rigs() -> Vec<RigProfile> {
    SettingsPersister::installed_for_this_thread()
        .map_or_default(|persister| persister.snapshot().rig_profiles)
}

/// Changes the stored rigs through the settings persister (the only writer of the file).
/// Returns whether there was a persister to write through.
fn update_rigs(change: impl FnOnce(&mut Vec<RigProfile>)) -> bool {
    SettingsPersister::installed_for_this_thread().is_some_and(|persister| {
        persister.update(|file| change(&mut file.rig_profiles));
        true
    })
}

/// The refractive index of the planner's current material, the default stone index of a rig.
fn planner_stone_n(planner: &Host) -> f64 {
    let index = planner
        .window
        .global::<RoughPlanModel>()
        .get_material_index();
    let name = usize::try_from(index).ok().and_then(|i| {
        planner
            .session
            .borrow()
            .choices
            .get(i)
            .map(|c| c.name.clone())
    });
    name.map_or_else(|| default_stone_n(""), |name| default_stone_n(&name))
}

#[cfg(test)]
mod tests {
    use super::{rig_window, window};
    use crate::gui::{
        rough_plan::{
            editor_link::tests::memory_db,
            host::{close_planner_window, host_for_test, open_planner, with_host},
        },
        window_front::raised_windows,
    };
    use slint::ComponentHandle;
    use std::rc::Rc;

    #[test]
    fn a_planner_window_that_is_open_is_raised_again() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let (main, host) = host_for_test(&memory_db());
            assert_eq!(raised_windows(), [] as [&str; 0]);
            for _ in 0..2 {
                open_planner(&main, &host.db, &host.source, &host.color_presets);
            }
            for _ in 0..2 {
                window::open();
            }
            for _ in 0..2 {
                rig_window::open();
            }
            assert_eq!(
                raised_windows(),
                [
                    "RoughPlannerWindow",
                    "RoughPlannerWindow",
                    "LocateWindow",
                    "LocateWindow",
                    "RigWindow",
                    "RigWindow",
                ]
            );
            assert!(host.window.window().is_visible());
            assert!(with_host(Rc::clone).is_some_and(|held| Rc::ptr_eq(&held, &host)));
            close_planner_window();
        });
    }
}
