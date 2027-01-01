//! The Optimize comparison pane and the Export dialog's Ray-Traced renderer.

use super::super::overlay_states::{
    Base, NONE, Scope, State, state, design_tab, edit_tab, press_until, shows, to_mark,
};
use crate::support::app::pump;
use pleochroma_cut::{CompareModel, ExportModel, harness_routes::control::Control};
use slint::ComponentHandle;

pub(super) fn pane_states() -> Vec<State> {
    vec![
        state(
            "Design place, Optimize comparison pane",
            Base::Design,
            Scope::Component("OptimizerComparePane"),
            NONE,
            // The pane is mounted while `CompareModel.optimizer_inline_open` is up and Apply
            // enabled while `can_keep` is; both are Rust-owned and normally set when a finished
            // Optimize candidate is opened, which needs a long search. The flags are set directly
            // and the handlers behind the buttons work on the (empty) session.
            |a| {
                to_mark(a, Control::named("Discard Preview"), |a| {
                    edit_tab(a);
                    let compare = a.ui().global::<CompareModel>();
                    compare.set_optimizer_inline_open(true);
                    compare.set_keep_problem("".into());
                    pump(300);
                    Ok(())
                })
            },
        ),
        state(
            "Export dialog, Ray-Traced",
            Base::Design,
            Scope::Component("ExportDialog"),
            NONE,
            // The Fire box follows the Ray-Traced pill. Opening the dialog loads the renderer from
            // the saved output defaults (Path-Traced), so a write to `engine_index` before the
            // dialog shows is overwritten: the dialog's own pill is pressed, as a user does, and
            // the pass then lists the box.
            |a| {
                let fire = Control::named("Fire").inside_component("ExportDialog");
                to_mark(a, fire, |a| {
                    design_tab(a);
                    a.ui().global::<ExportModel>().set_is_open(true);
                    pump(300);
                    // The picture toolbar has a pill of the same name that sets the viewport's
                    // mode, not the export's.
                    let pill = Control::named("Ray-Traced").inside_component("ExportDialog");
                    press_until(a, pill, "the Fire box shows", || shows(a, fire))
                })
            },
        ),
    ]
}
