//! Scenario: click-everything over the library with designs in it and the first one open.

use super::{super::dialogs, open_library};
use crate::support::{
    Ctx, FixtureDesign, HarnessApp, Profile, SettingsSeed, driving,
    fixtures::relaunch_on_designs_with_offer, library_designs, reach, smoke::pleochroma_smoke,
    waits::WORKER,
};
use pleochroma_cut::{LibraryModel, ViewportModel, harness_routes::control::Control};
use slint::{ComponentHandle, Model};
use uiprobe::AccessibleRole;

/// Launches the app on `designs`, opens the library list, selects its first row and waits until
/// that design is open in the editor: the state of the pass, rebuilt after every control that
/// changed something.
///
/// The last wait is needed: a selected design opens by itself after a rest, and when that
/// happens during the pass every press looks like a change and costs a restore.
fn reseed_and_select(
    app: &mut HarnessApp,
    profile: &Profile,
    seed: &SettingsSeed,
    designs: &[FixtureDesign],
) -> Result<(), String> {
    relaunch_on_designs_with_offer(app, profile, seed, designs)?;
    dialogs::close_preview_offer(app)?;
    open_library(app)?;
    let row = app
        .ui()
        .global::<LibraryModel>()
        .get_diagram_list()
        .row_data(0)
        .ok_or_else(|| "the library list is empty".to_owned())?;
    let title = row.title.to_string();
    let credit = driving::press(
        app,
        Control::starting(&title).role(AccessibleRole::ListItem),
    )?;
    let library = app.ui().global::<LibraryModel>();
    let selected = reach("the first design is selected", WORKER, || {
        library.get_selected_entry_id() == row.id
    });
    credit
        .drives("LibraryModel.select_diagram")
        .judge(selected.is_ok());
    selected?;
    let viewport = app.ui().global::<ViewportModel>();
    reach("the first design is open in the editor", WORKER, || {
        viewport.get_view_owner() == 1
    })
}

/// The click-everything pass over the library with seeded designs and the first one selected.
/// Delete and remove controls are skipped by the engine's default deny list.
pub(super) fn library_click_everything_with_data(ctx: &mut Ctx<'_>) {
    let designs = library_designs();
    let profile = ctx.profile;
    let seed = ctx.seed.clone();
    ctx.smoke_main_launching(
        &pleochroma_smoke("library with seeded designs, one selected"),
        &mut |app: &mut HarnessApp| reseed_and_select(app, profile, &seed, &designs),
    );
    ctx.check_health("library click-everything");
}
