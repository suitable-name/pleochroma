//! The name the open design uses for its own material cannot be saved.

use pleochroma_cut::harness_routes::control::Control;
use uiprobe::AccessibleRole;

use super::{CARRIED, CARRIED_SELECTED, open_carried_design, open_editor, template};
use crate::support::{Ctx, app::pump, driving};

/// Fails if the name the open design uses for its own material can be saved.
pub(super) fn a_name_of_the_open_design_is_refused_in_the_field(ctx: &mut Ctx<'_>) {
    const SENTENCE: &str =
        "Choose a different name. The open design uses this name for its embedded material.";
    let Some(ui) = template(ctx) else {
        return;
    };
    if !ctx.expect(
        open_carried_design(ctx, &ui, CARRIED, 1.768),
        "own-material-setup",
        "the design with its own material did not open",
    ) {
        return;
    }
    if !open_editor(ctx, &ui) {
        return;
    }
    let field = Control::named("Material Name").role(AccessibleRole::TextInput);
    match driving::type_into(ctx.app, field, CARRIED_SELECTED) {
        Ok(credit) => {
            pump(200);
            let controls = ctx.app.main_view().controls();
            let refused = controls
                .iter()
                .rev()
                .find(|control| control.role == AccessibleRole::Button && control.label == "Save")
                .is_some_and(|save| {
                    !save.enabled
                        && save
                            .handle
                            .accessible_description()
                            .is_some_and(|said| said.contains(SENTENCE))
                });
            credit.judge(refused);
            ctx.expect(refused, "design-name-refused", "Save does not name the open design");
        }
        Err(error) => {
            ctx.expect(false, "control-missing", error);
        }
    }
    ctx.check_health("a name of the open design");
}
