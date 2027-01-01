//! Scenario: a colored plan whose material is no longer in the library shows its color, and only
//! "Use Color" is refused, naming the material.

use super::{open_seeded_plan_after, vault_materials};
use crate::support::{Ctx, SecondaryWindow, driving};
use pleochroma_cut::{
    MessageModel, RoughPlanModel, harness_routes::control::Control, harness_support,
};
use slint::{ComponentHandle, Model};

/// The material the seeded plan names once [`lose_the_plans_material`] ran.
const LOST_MATERIAL: &str = "Lost Garnet";

/// Leaves the seeded plan naming a custom material the library no longer has.
fn lose_the_plans_material() -> Result<(), rusqlite::Error> {
    let library = rusqlite::Connection::open(harness_support::database_path())?;
    let changed = library.execute(
        "UPDATE saved_rough_plans SET payload = replace(payload, '\"Amethyst\"', ?1)",
        [format!("\"{LOST_MATERIAL}\"")],
    )?;
    if changed == 0 {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    }
    Ok(())
}

/// The color of a plan is shown without its material, and only Use Color needs it.
pub(super) fn a_colored_plan_without_its_material(ctx: &mut Ctx<'_>) {
    let Some(planner) = open_seeded_plan_after(ctx, lose_the_plans_material) else {
        ctx.expect(
            false,
            "color-without-material",
            "the plan did not show its color without its material",
        );
        return;
    };
    let vault = vault_materials().ok();
    let plan = planner.global::<RoughPlanModel>();
    plan.invoke_select_result(0);
    let Some(name) = plan.get_results().row_data(0)
        .and_then(|layout| layout.groups.row_data(0))
        .map(|group| group.name.to_string())
    else {
        ctx.expect(false, "color-without-material-layout", "the plan's first layout has no design");
        return;
    };
    let menu_name = format!("Menu of {name}");
    let menu = Control::named(&menu_name).in_window(SecondaryWindow::RoughPlanner);
    let opened = match driving::press(ctx.app, menu) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "color-without-material-menu", why);
            return;
        }
    };
    let choice = format!("Use Color: {name}");
    let visible = crate::support::WindowView::of("RoughPlannerWindow", &planner).has(&choice);
    opened.judge(visible);
    if !ctx.expect(visible, "color-without-material-menu", "the design menu offers no Use Color") {
        return;
    }
    let mark = harness_support::message_mark();
    let use_color = Control::named(&choice).in_window(SecondaryWindow::RoughPlanner);
    let pressed = match driving::press(ctx.app, use_color) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "color-without-material-button", why);
            return;
        }
    };
    let expected = format!(
        "The plan's material '{LOST_MATERIAL}' is not in the library, so the color of this stone \
         cannot be made into a material."
    );
    let arrived = || harness_support::message_after(mark, "error", &expected);
    let refused = ctx.wait_for(
        "Use Color refuses the missing material",
        std::time::Duration::from_secs(30),
        || arrived().is_some(),
    );
    let routed = arrived().is_some_and(|message| message.window == "RoughPlannerWindow");
    let stacked = planner.global::<MessageModel>().get_rows().iter().any(|row| row.text.as_str() == expected);
    pressed.judge(refused && routed && stacked);
    ctx.expect(
        routed && stacked,
        "color-without-material-message-window",
        format!("the refusal was drawn in the Rough Planner: recorded {:?}, stacked {stacked}", arrived()),
    );
    if refused {
        ctx.expect_message(mark, "error", &expected);
    }
    ctx.expect(
        vault.is_some() && vault_materials().ok() == vault,
        "missing-material-keeps-library",
        "the refused Use Color changed the library",
    );
}
