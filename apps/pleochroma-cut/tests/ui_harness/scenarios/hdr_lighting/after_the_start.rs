//! Scenario: the name of the saved HDR map after a restart of the program.

use super::{WAIT, expect_stored, template, traces, write_map};
use crate::support::{Ctx, choose_hdr_map};
use pleochroma_cut::ViewportModel;
use slint::ComponentHandle;

/// Fails when the start does not name the saved map it reloads.
pub(super) fn shows_the_name(ctx: &mut Ctx<'_>) {
    if !template(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let Some(map) = write_map(ctx, "hdr_named.hdr", 0x40) else {
        return;
    };
    choose_hdr_map(&ui, &map.path);
    let stored = ctx.wait_for("the map is traced", WAIT, || traces(&map))
        && expect_stored(ctx, Some(&map));
    if !stored {
        return;
    }
    // A window that is still referenced stays open over the restart.
    drop(ui);
    if !ctx.restart("start with a saved map", || Ok(())) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    if !ctx.wait_for("the saved map is traced", WAIT, || traces(&map)) {
        return;
    }
    let name = ui.global::<ViewportModel>().get_env_map_name();
    ctx.expect(
        name.as_str() == map.name,
        "name-after-the-start",
        format!("the name is {name:?}"),
    );
    ctx.check_health("the saved map after a start");
}
