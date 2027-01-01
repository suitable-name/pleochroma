//! Window check of the Show / Hide button of "Add a coordinator": the pasted link is masked, Show
//! puts the whole link into the field, Hide masks it again, and a link pasted or cleared after
//! that starts masked. It asserts properties and texts through the harness, never pixels
//! (`cargo test -p pleochroma-worker --test gui_screens -- add_link`).

use super::{
    dialogs::{add_coordinator_link, paste_link},
    gui_parts::{Check, expect, window},
};
use pleochroma_worker::gui::app::AddState;
use slint::ComponentHandle;
use uiprobe::prelude::*;

/// Every check of this file.
pub const CHECKS: [Check; 1] = [(
    "add_link_field_shows_and_hides_the_code",
    add_link_shows_and_hides,
)];

/// Show reveals the code of the accepted link, Hide takes it off the screen again.
fn add_link_shows_and_hides() -> Result<(), Finding> {
    let window = window(0)?;
    add_coordinator_link(&window);
    pump(150);
    let state = window.global::<AddState>();
    expect(
        !state.get_link().contains("GW1-") && !state.get_link_revealed(),
        "the pasted link starts with its code on screen",
    )?;

    state.invoke_reveal_toggled();
    pump(50);
    expect(
        state.get_link().contains("GW1-abcDEF0123456789") && state.get_link_revealed(),
        "Show did not put the whole link into the field",
    )?;
    expect(
        state.get_link_ok(),
        "showing the link made it count as a different link",
    )?;

    state.invoke_reveal_toggled();
    pump(50);
    expect(
        !state.get_link().contains("GW1-") && !state.get_link_revealed(),
        "Hide left the code on screen",
    )?;

    // Show, then the text stops being a link: nothing is left revealed.
    state.invoke_reveal_toggled();
    paste_link(&window, "pleochroma://pa");
    expect(
        !state.get_link_revealed() && state.get_link().as_str() == "pleochroma://pa",
        "text that is no link kept the Show state",
    )
}
