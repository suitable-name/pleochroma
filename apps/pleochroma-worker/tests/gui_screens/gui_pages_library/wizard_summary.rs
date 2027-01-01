//! The last step of the wizard lists what an existing coordinator folder brings along.

use crate::{
    dialogs::wizard_at,
    gui_parts::{expect, labelled, window},
};
use pleochroma_worker::gui::app::WizardState;
use slint::ComponentHandle;
use uiprobe::prelude::*;

/// The row's label and its value.
const LABEL: &str = "Taken over";
const VALUE: &str = "Its settings, certificates and paired devices";

/// "Taken over" shows on the summary only for the existing folder (library kind 2), and the
/// library row then names that folder.
pub(super) fn taken_over_row_follows_the_library_choice() -> Result<(), Finding> {
    let window = window(0)?;
    wizard_at(&window, 5, 0);
    let state = window.global::<WizardState>();
    state.set_folder_path("D:\\Pleochroma\\coordinator".into());
    for kind in [0, 1] {
        state.set_library_kind(kind);
        pump(300);
        expect(
            labelled(&window, LABEL).is_empty() && labelled(&window, VALUE).is_empty(),
            "the summary lists a take-over without an existing folder",
        )?;
    }
    state.set_library_kind(2);
    pump(300);
    expect(
        !labelled(&window, LABEL).is_empty() && !labelled(&window, VALUE).is_empty(),
        "the summary does not list what is taken over from the existing folder",
    )?;
    expect(
        !labelled(&window, "D:\\Pleochroma\\coordinator").is_empty(),
        "the Library row does not name the existing folder",
    )
}
