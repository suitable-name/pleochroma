//! The "?" of the gallery opens the manual on Design Paths, from the main window and from the
//! pop-out window.

use super::{
    super::{Scenario, existing_install},
    open_staged, pop_out,
};
use crate::support::{Ctx, SecondaryWindow, app::pump, driving, effects::Credit};
use pleochroma_cut::{
    EditorModel, HelpModel, PathsModel, gui::help::close_help_window,
    harness_routes::control::Control, harness_support,
};
use pleochroma_editor::guide::InspectorTab;
use slint::{ComponentHandle, Model};
use std::time::Duration;

const BUTTON: &str = "Help: Open the manual page on Design Paths";
const CHAPTER: &str = "31. Design Paths";
/// How long the manual may take.
const WAIT: Duration = Duration::from_mins(1);

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "the_gallery_has_a_way_to_its_chapter_in_both_windows",
        seed: existing_install,
        run: gallery_opens_its_chapter,
    }]
}

/// Records a finding unless the press was made and the help window shows the chapter; closes
/// the help window.
fn expect_chapter(ctx: &mut Ctx<'_>, pressed: Result<Credit, String>, from: &str) {
    ctx.wait_for("the manual's page", WAIT, || {
        harness_support::help_window()
            .is_some_and(|window| window.global::<HelpModel>().get_blocks().row_count() > 0)
    });
    let shown = harness_support::help_window()
        .map(|window| window.global::<HelpModel>().get_chapter_title().to_string());
    let seen = shown.as_deref() == Some(CHAPTER);
    let why = pressed.as_ref().err().cloned();
    ctx.expect(
        why.is_none() && seen,
        "paths-help",
        format!("{from}: press {why:?}, chapter {shown:?}"),
    );
    if let Ok(credit) = pressed {
        credit.judge(seen);
    }
    close_help_window();
    pump(200);
}

fn gallery_opens_its_chapter(ctx: &mut Ctx<'_>) {
    ctx.app.set_size(1366, 768);
    let Some(ui) = open_staged(ctx, 2) else {
        return;
    };
    // The "?" of the inspector has the same words while its Paths view shows.
    ui.global::<EditorModel>()
        .set_inspector_tab(InspectorTab::History.index());
    ui.global::<PathsModel>().set_gallery_open(true);
    pump(500);
    let pressed = driving::press(ctx.app, Control::named(BUTTON));
    pump(300);
    expect_chapter(ctx, pressed, "the main window");

    if pop_out(ctx, &ui).is_none() {
        return;
    }
    let pressed = driving::press(
        ctx.app,
        Control::named(BUTTON).in_window(SecondaryWindow::Paths),
    );
    pump(300);
    expect_chapter(ctx, pressed, "the pop-out window");
    ctx.check_health("the manual from the Paths gallery");
}
