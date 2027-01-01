//! The fixed sentences of Design Paths in the wired windows.

use crate::support::{Ctx, app::pump};
use pleochroma_cut::{PathsModel, harness_support};
use pleochroma_editor::explore_view::{
    form::TILT_RATING_HINT,
    text::{INSPECTOR_RUNNING_TEXT, LOOK_NOTE_TEXT, PICTURES_FOOTER_TEXT},
};
use slint::ComponentHandle;

/// The names of the four sentences with what each must read.
const WANTED: [(&str, &str); 4] = [
    ("the tilt rating hint", TILT_RATING_HINT),
    ("the running line", INSPECTOR_RUNNING_TEXT),
    ("the look note", LOOK_NOTE_TEXT),
    ("the gallery's footer", PICTURES_FOOTER_TEXT),
];

/// Records a finding for each sentence of `model` that is not the crate's.
fn check(ctx: &mut Ctx<'_>, model: &PathsModel<'_>, window: &str) {
    let shown = [
        model.get_tilt_rating_hint(),
        model.get_inspector_running_text(),
        model.get_look_note(),
        model.get_footer_text(),
    ];
    for ((what, wanted), shown) in WANTED.into_iter().zip(shown) {
        ctx.expect(
            shown.as_str() == wanted,
            "paths-fixed-texts",
            format!("{what} of {window} reads {shown:?}, not {wanted:?}"),
        );
    }
}

/// "Pop Out": both instances of the model hold the fixed sentences.
pub(super) fn popped_out_gallery_has_its_fixed_texts(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<PathsModel>();
    model.invoke_pop_out();
    pump(500);
    let Some(window) = harness_support::paths_window() else {
        ctx.expect(false, "paths-fixed-texts", "\"Pop Out\" opened no window");
        return;
    };
    check(ctx, &model, "the main window");
    check(ctx, &window.global::<PathsModel>(), "the Paths window");
    model.invoke_dock();
    pump(300);
}
