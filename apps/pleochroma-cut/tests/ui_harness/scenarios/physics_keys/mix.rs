//! Scenario: a mix step of a garnet leaves a dispersion the cutter set by hand, and the curve
//! mode.

use pleochroma::optics::chromophore::ChromophoreCatalogue;
use pleochroma_cut::{PhysicscolorModel, harness_support};
use slint::{ComponentHandle, Model};
use uiprobe::AccessibleRole;

use super::{
    make_physics_material, reopen_on_material,
    super::{color_intent::stone_tab, settle_typed::editor_element, design_helpers::advanced_mode},
};
use crate::support::{Ctx, app::pump};

/// The label of the Dispersion slider of the Simple curve.
const DISPERSION: &str = "Dispersion (Fire \u{394}nF-C):";

/// A real key step on the dispersion slider, then a mix step of the Almandine slider: the
/// dispersion stays. In the Coefficients mode another mix step leaves the mode alone.
pub(super) fn a_garnet_mix_step_keeps_the_typed_dispersion(ctx: &mut Ctx<'_>) {
    let Some(ui) = stone_tab(ctx) else {
        return;
    };
    let made = make_physics_material(ctx).is_some();
    if !ctx.expect(
        made,
        "physics-material-saved",
        "the Material Editor did not save a physics material",
    ) || !reopen_on_material(ctx, &ui)
    {
        return;
    }
    let Some(garnet) = ChromophoreCatalogue::global()
        .hosts
        .iter()
        .position(|host| host.id == "garnet_pyralspite")
        .and_then(|index| i32::try_from(index).ok())
    else {
        ctx.expect(false, "garnet-host", "the color data have no garnet host");
        return;
    };
    let physics = ui.global::<PhysicscolorModel>();
    let hold = harness_support::hold_physics_section();
    physics.set_show_physics_section(true);
    physics.invoke_host_selected(garnet);
    physics.invoke_set_mode(true, 0);
    pump(200);
    physics.invoke_add_item("almandine".into());
    pump(200);
    advanced_mode(&ui);

    let Some(slider) = editor_element(ctx.app, DISPERSION, Some(AccessibleRole::Slider)) else {
        ctx.expect(false, "dispersion-slider", "no Dispersion slider in the editor");
        return;
    };
    slider.invoke_accessible_increment_action();
    pump(200);
    let value = |row| physics.get_draft_values().row_data(row);
    let (index, dispersion) = (value(0), value(1));
    physics.invoke_amount_changed("almandine".into(), 0.5);
    physics.invoke_amount_released();
    pump(200);
    ctx.expect(
        value(1) == dispersion && value(0) != index,
        "mix-keeps-the-dispersion",
        format!(
            "n_d {index:?} to {:?}, dispersion {dispersion:?} to {:?}",
            value(0),
            value(1)
        ),
    );

    let switched = editor_element(ctx.app, "Coefficients", None).is_some_and(|switch| {
        switch.invoke_accessible_default_action();
        pump(300);
        true
    });
    physics.invoke_amount_changed("almandine".into(), 0.8);
    physics.invoke_amount_released();
    pump(200);
    let curve_choice = physics.get_draft_choices().row_data(2);
    ctx.expect(
        switched && curve_choice == Some(1),
        "mix-keeps-the-curve-mode",
        format!("switched {switched}, curve mode {curve_choice:?}"),
    );
    drop(hold);
    ctx.check_health("a garnet mix step keeps the typed dispersion");
}
