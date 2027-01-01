//! A regeneration question opens at once and fills when the library has been counted.

use super::super::{Scenario, existing_install};
use crate::support::{Ctx, app::pump, library_designs};
use pleochroma_cut::{BatchModel, LibraryModel, MainWindow, harness_support};
use slint::ComponentHandle;
use std::time::Duration;

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "the_question_fills_in_when_the_count_lands",
        seed: existing_install,
        run: question_fills_in_when_the_count_lands,
    }]
}

/// The wired window with a real counting thread: the question is there at once without a count,
/// and fills with the designs of the library.
fn question_fills_in_when_the_count_lands(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    ctx.wait_for("startup-offer-delivered", Duration::from_secs(20), || {
        !harness_support::startup_preview_scan_pending()
    });
    pump(300);
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let batch = ui.global::<BatchModel>();
    let library = ui.global::<LibraryModel>();
    if batch.get_preview_confirming() || batch.get_preview_visible() {
        batch.invoke_preview_dismiss_offer();
        pump(200);
    }
    let designs = library_designs().len();
    let count = i32::try_from(designs).unwrap_or(i32::MAX);
    let all = format!("All Designs ({designs})");

    library.invoke_regenerate_all_tilt_curves();
    ctx.expect(
        batch.get_tilt_confirming() && batch.get_tilt_offer_count() == -1,
        "tilt-question-at-once",
        format!(
            "at the press the question holds {} designs",
            batch.get_tilt_offer_count()
        ),
    );
    ctx.wait_for("tilt-count-lands", Duration::from_secs(20), || {
        batch.get_tilt_offer_count() >= 0
    });
    ctx.expect(
        batch.get_tilt_offer_count() == count && batch.get_tilt_offer_all_label() == all.as_str(),
        "tilt-question-filled",
        format!("the label reads {:?}", batch.get_tilt_offer_all_label()),
    );
    batch.invoke_tilt_dismiss_offer();
    pump(200);

    library.invoke_regenerate_all_previews();
    ctx.expect(
        batch.get_preview_confirming() && batch.get_preview_offer_count() == -1,
        "preview-question-at-once",
        format!(
            "at the press the question holds {} designs",
            batch.get_preview_offer_count()
        ),
    );
    ctx.wait_for("preview-count-lands", Duration::from_secs(20), || {
        batch.get_preview_offer_count() >= 0
    });
    ctx.expect(
        batch.get_preview_offer_count() == count
            && batch.get_preview_offer_all_label() == all.as_str(),
        "preview-question-filled",
        format!("the label reads {:?}", batch.get_preview_offer_all_label()),
    );
    batch.invoke_preview_dismiss_offer();
    pump(200);
}
