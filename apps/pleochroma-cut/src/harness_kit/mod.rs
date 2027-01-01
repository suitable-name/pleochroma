//! Pleochroma glue around the published `uiprobe` crate: launch and shutdown of the real
//! `MainWindow`, the throw-away profile's settings seeding, fixtures, the secondary-window
//! operations and the click-everything hosts. The engine itself (element queries, the
//! invariant sweep, the smoke pass, coverage, key chords, the report) lives in `uiprobe`
//! and is re-exported here under the paths the scenarios already use.
//!
//! [`run::run_scenario`] reports failures, ends scenario seams and closes the app before
//! returning a [`ScenarioEnd`]. Use [`Ctx::expect`] for a state the app did not reach and
//! [`Ctx::skip`] for a missing build or machine requirement. Findings take precedence over skips.
//!
//! Bind faults and holds to named guards so they release on return and unwind; a guard named
//! `_` is dropped at once. Use
//! [`Ctx::wait_for`] or [`reach`] for worker results, [`stays`] to check that a condition
//! persists, and [`app::pump`] for timers and animations. Settle each [`effects::Credit`] with
//! `verified()` or `failed()`. Generated callback rows may finish with `reached()`.

pub mod app;
pub mod ctx;
pub mod driving;
pub mod effects;
pub mod finish;
pub mod fixtures;
pub mod hdr_map;
pub mod launch;
pub mod leftovers;
pub mod lesson_library;
pub mod library_source;
pub mod material_editor;
pub mod part;
pub mod privacy;
pub mod profile;
pub mod remote_seed;
pub mod rough_color_seed;
pub mod run;
pub mod said;
pub mod samples;
pub mod secondary;
pub mod smoke;
pub mod waits;

/// The coverage recorder entry points and the gate configuration of the crate.
pub use uiprobe::coverage;
/// Element queries and key chords of the crate, under the paths the scenarios use.
pub use uiprobe::keys;
pub use uiprobe::{report, view as query};

pub use crate::harness_effects::ends::{ScenarioEnd, Skip};
pub use crate::harness_effects::pictures::one_pixel_hdr;
pub use crate::harness_support::SecondaryWindow;
pub use app::{HarnessApp, pump, wait_until};
pub use ctx::Ctx;
pub use hdr_map::choose_hdr_map;
pub use leftovers::Leftovers;
pub use material_editor::{save_custom_material, save_over};
pub use fixtures::{
    FixtureDesign, library_designs, published_designs, relaunch_on_designs, sample_designs,
    seed_catalog, seed_library,
};
pub use profile::{Profile, ProfileExt, SettingsSeed};
pub use waits::{reach, settle_solid_view, stays, wait_real};
pub use uiprobe::{
    ElementHandle,
    checks::{SweepOptions, sweep},
    report::{Finding, Report},
    view::{Control, WindowView},
};

/// The sweep thresholds of every Pleochroma sweep.
///
/// The sweeps are the main window, the secondary windows and every scenario sweep. The
/// thresholds are the crate defaults plus the floating layers the UI draws above the
/// content on purpose. A control inside a layer never overlaps a control outside it or in
/// another layer; overlaps inside one layer are still reported. The side panel mounts its look
/// tabs as a `ParametersPanel`, so their controls are exempt against outside controls too
/// (accepted).
#[must_use]
pub fn sweep_options() -> SweepOptions {
    SweepOptions {
        floating_layers: [
            "Toast",
            "PopupWindow",
            "GuideOverlayLayer",
            "ParametersPanel",
        ]
        .map(String::from)
        .to_vec(),
        ..SweepOptions::default()
    }
}

/// `find`-style queries return a `Result<ElementHandle, Finding>`.
///
/// `must` turns a missing control into a panic, which ends the scenario as a finding with the
/// near-label hint. Never use `?` instead: it would make the finding `not-found` and let the
/// scenario go on.
pub trait Must {
    /// The element, or a panic with the finding's detail.
    fn must(self) -> ElementHandle;
}

impl Must for Result<ElementHandle, Finding> {
    fn must(self) -> ElementHandle {
        match self {
            Ok(element) => element,
            Err(finding) => panic!("{}", finding.detail),
        }
    }
}
