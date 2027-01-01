//! Answers the command table of a unit, for the controls that ask it.

use pleochroma_cut_ui_units::CommandModel;
use slint::{ComponentHandle, SharedString};

/// Answers `CommandModel.reason`: the sentence of a refused id, "" for every other id.
pub fn answer_commands<C>(ui: &C, refused: &[(&str, &str)])
where
    C: ComponentHandle,
    for<'a> CommandModel<'a>: slint::Global<'a, C>,
{
    let refused: Vec<(String, String)> = refused
        .iter()
        .map(|(id, why)| ((*id).to_owned(), (*why).to_owned()))
        .collect();
    let model = ui.global::<CommandModel>();
    model.on_reason(move |id| {
        refused
            .iter()
            .find(|(known, _)| *known == id.as_str())
            .map_or_default(|(_, why)| SharedString::from(why.as_str()))
    });
    model.set_ready(false);
    model.set_ready(true); // every binding asks again
}
