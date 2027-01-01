//! The critical-angle margin bar of the Tier form in the real font, at the narrowest dock: the
//! verdict has the room it wants, the tooltip explains it and a crown tier says it is an
//! estimate. The bar rates the loaded tier on its own side and follows the selection and the
//! design.

use super::{
    super::{
        Scenario,
        design_helpers::{ANGLE_FIELD, open_tier_form, type_into},
        editor::reach_tier_row,
        existing_install,
        tooltips::{leave, opened_over},
    },
    focus_field,
};
use crate::support::{Ctx, app::pump, driving, effects::Credit};
use pleochroma_cut::{EditorModel, MainWindow, TierDraft};
use slint::{ComponentHandle, Model, platform::Key};
use std::time::Duration;
use uiprobe::AccessibleRole;

slint::slint! {
    #[edition = "1.19"]
    // The width the verdict wants, in the face and size the bar draws it.
    export component VerdictProbe inherits Window {
        in property <string> text;
        out property <length> wanted: label.preferred-width;
        default-font-family: "Segoe UI";
        label := Text { text: root.text; font-size: 10px; }
    }
}

const LABEL_START: &str = "Margin over the critical angle ";

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "the_margin_bar_can_be_read_whole",
            seed: existing_install,
            run: the_margin_bar_can_be_read_whole,
        },
        Scenario {
            name: "the_margin_bar_rates_the_loaded_tier",
            seed: existing_install,
            run: the_margin_bar_rates_the_loaded_tier,
        },
        Scenario {
            name: "the_margin_bar_follows_the_selection_and_the_design",
            seed: existing_install,
            run: the_margin_bar_follows_the_selection_and_the_design,
        },
    ]
}

/// The row of the first named tier of `block` whose angle follows no relation.
fn free_row(ui: &MainWindow, block: &str) -> Option<i32> {
    ui.global::<EditorModel>()
        .get_tiers()
        .iter()
        .position(|tier| {
            tier.block == block && tier.relation_text.is_empty() && !tier.name.is_empty()
        })
        .and_then(|at| i32::try_from(at).ok())
}

/// Types `text` into the Angle field and leaves it with Enter.
fn commit_angle(ctx: &mut Ctx<'_>, ui: &MainWindow, text: &str) -> bool {
    let typed = focus_field(ctx.app, "Angle in Degrees") && type_into(ctx, ANGLE_FIELD, text);
    driving::stroke(ui.window(), Key::Return);
    pump(400);
    ctx.expect(typed, "margin-angle-committed", "the Angle field was not found")
}

/// A calculation typed for a pavilion tier is rated on the pavilion side, and a crown tier's
/// bar shows without a keystroke.
fn the_margin_bar_rates_the_loaded_tier(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let (Some(pavilion), Some(crown)) = (free_row(&ui, "Pavilion"), free_row(&ui, "Crown")) else {
        ctx.expect(false, "margin-tiers", "the template has no free pavilion and crown tier");
        return;
    };
    editor.set_selected_tier_index(pavilion);
    pump(400);
    if !type_into(ctx, ANGLE_FIELD, "41.5+0.3") {
        return;
    }
    let calculated = editor.get_angle_live_margin_text();
    let estimate = editor.get_angle_live_margin_is_estimate();
    ctx.expect(
        !estimate && !calculated.is_empty(),
        "margin-pavilion-side",
        format!("the bar reads {calculated:?}, estimate {estimate}"),
    );
    if !commit_angle(ctx, &ui, "41.8") {
        return;
    }
    let typed = editor.get_angle_live_margin_text();
    let saved = usize::try_from(pavilion)
        .ok()
        .and_then(|at| editor.get_tiers().row_data(at))
        .map(|tier| tier.margin_text);
    ctx.expect(
        typed == calculated && saved.as_ref() == Some(&typed),
        "margin-equals-row",
        format!("calculation {calculated:?}, number {typed:?}, row {saved:?}"),
    );

    editor.set_selected_tier_index(crown);
    pump(400);
    ctx.expect(
        editor.get_angle_live_margin_is_estimate(),
        "margin-follows-selection",
        format!(
            "the crown tier's bar reads {:?}",
            editor.get_angle_live_margin_text()
        ),
    );
    ctx.check_health("margin bar of the loaded tier");
}

/// The bar of a tier that follows a relation moves when the tier it reads moves.
fn the_margin_bar_follows_the_selection_and_the_design(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let (Some(follower), Some(driver)) = (free_row(&ui, "Pavilion"), free_row(&ui, "Crown")) else {
        ctx.expect(false, "margin-tiers", "the template has no free pavilion and crown tier");
        return;
    };
    let Some(name) = usize::try_from(driver)
        .ok()
        .and_then(|at| editor.get_tiers().row_data(at))
        .map(|tier| tier.name)
    else {
        ctx.expect(false, "margin-driver", "the driver tier has no row");
        return;
    };
    editor.set_selected_tier_index(follower);
    pump(400);
    if !commit_angle(ctx, &ui, &format!("=[{name}]+7")) {
        return;
    }
    let before = editor.get_angle_live_margin_text();
    ctx.expect(
        !before.is_empty(),
        "margin-relation-bar",
        "the tier with a relation shows no bar",
    );
    editor.invoke_nudge_angle(driver, 0.5);
    ctx.wait_for("the bar follows the design", Duration::from_secs(10), || {
        editor.get_angle_live_margin_text() != before
    });
    ctx.expect(
        editor.get_angle_live_margin_text() != before,
        "margin-follows-design",
        format!("the bar still reads {before:?}"),
    );
    ctx.check_health("margin bar after a design change");
}

/// The accessible label of the bar, `None` when no bar shows.
///
/// Asked of the bar itself: the margin mark of a tier's row begins with the same words.
fn bar_label(ctx: &Ctx<'_>) -> Option<String> {
    ctx.app
        .main_view()
        .root
        .query_descendants()
        .match_inherits("CriticalAngleBar")
        .find_all()
        .into_iter()
        .filter(|bar| bar.size().height > 0.0)
        .find_map(|bar| {
            bar.accessible_label()
                .filter(|label| label.starts_with(LABEL_START))
                .map(|label| label.to_string())
        })
}

/// The verdict is whole, and the pointer over the bar opens one tooltip.
fn read_bar(ctx: &mut Ctx<'_>, ui: &MainWindow, probe: &VerdictProbe, case: &str) {
    let Some(label) = bar_label(ctx) else {
        ctx.expect(false, "margin-bar", format!("{case}: no margin bar shows"));
        return;
    };
    let verdict = [
        "Windows: light leaks out",
        "Marginal: under 2\u{b0} to spare",
        "Safe",
    ]
    .into_iter()
    .find(|verdict| label.contains(&format!("\u{b0}. {verdict}.")));
    let Some(verdict) = verdict else {
        ctx.expect(false, "margin-verdict", format!("{case}: {label:?}"));
        return;
    };
    probe.set_text(verdict.into());
    let wanted = probe.get_wanted();
    let drawn = ctx
        .app
        .main_view()
        .root
        .query_descendants()
        .match_id("CriticalAngleBar::verdict-text")
        .find_all();
    let width = drawn.first().map_or(0.0, |text| text.size().width);
    ctx.expect(
        width + 0.5 >= wanted,
        "margin-verdict-whole",
        format!("{case}: {verdict:?} wants {wanted} px and has {width} px"),
    );
    let bar = ctx
        .app
        .main_view()
        .by_label(&label)
        .into_iter()
        .find(|element| element.accessible_role() == Some(AccessibleRole::Text));
    let tooltips = bar.map(|bar| opened_over(ui, &bar));
    ctx.expect(
        tooltips == Some(1),
        "margin-tooltip",
        format!("{case}: {tooltips:?} tooltips over the bar"),
    );
    leave(ui);
}

/// The margin the bar states, in degrees.
fn stated_margin(ctx: &Ctx<'_>) -> Option<f64> {
    let label = bar_label(ctx)?;
    let (number, _) = label.strip_prefix(LABEL_START)?.split_once('\u{b0}')?;
    number.parse().ok()
}

fn load_margin_row(ctx: &mut Ctx<'_>, ui: &MainWindow, index: i32) -> bool {
    let editor = ui.global::<EditorModel>();
    let draft = ui.global::<TierDraft>();
    let Ok(position) = usize::try_from(index) else {
        return ctx.expect(false, "margin-tier-selection", "the requested tier index is negative");
    };
    let identity = editor.get_tier_form_identities().row_data(position);
    let row = match reach_tier_row(ctx.app, position) {
        Ok(row) => row,
        Err(why) => return ctx.expect(false, "margin-tier-selection", why),
    };
    let pressed = Credit::pressed(&ctx.app.main_view().root, &row);
    row.invoke_accessible_default_action();
    let loaded = ctx.wait_for("the selected tier is loaded in the Angle form", Duration::from_secs(5), || {
        editor.get_selected_tier_index() == index && draft.get_loaded_tier_index() == index
            && identity.as_ref().is_some_and(|id| !id.is_empty() && *id == draft.get_loaded_tier_identity())
    });
    pressed.judge(loaded);
    loaded
}

/// A pavilion tier below, one degree past and five degrees past the critical angle, then a
/// crown tier.
fn the_margin_bar_can_be_read_whole(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    let probe = match VerdictProbe::new() {
        Ok(probe) => probe,
        Err(error) => {
            ctx.expect(false, "verdict-probe", format!("no probe window: {error}"));
            return;
        }
    };
    let editor = ui.global::<EditorModel>();
    editor.set_dock_width(0.0);
    let find = |block: &str| {
        editor
            .get_tiers()
            .iter()
            .position(|tier| tier.block == block && tier.relation_text.is_empty())
            .and_then(|at| i32::try_from(at).ok())
    };
    let (Some(pavilion), Some(crown)) = (find("Pavilion"), find("Crown")) else {
        ctx.expect(false, "margin-tiers", "the template has no free pavilion and crown tier");
        return;
    };
    if !load_margin_row(ctx, &ui, pavilion) {
        return;
    }
    // Far below any critical angle, so the bar states how far.
    if !type_into(ctx, ANGLE_FIELD, "15") {
        return;
    }
    let Some(margin) = stated_margin(ctx) else {
        ctx.expect(false, "margin-stated", "the bar states no margin at 15 degrees");
        return;
    };
    let critical = 15.0 - margin;
    read_bar(ctx, &ui, &probe, "below");
    for past in [1.0, 5.0] {
        if !type_into(ctx, ANGLE_FIELD, &format!("{:.2}", critical + past)) {
            return;
        }
        read_bar(ctx, &ui, &probe, &format!("{past} past"));
    }

    let draft = ui.global::<TierDraft>();
    let saved_angle = || usize::try_from(pavilion).ok()
        .and_then(|row| editor.get_tiers().row_data(row))
        .and_then(|tier| tier.angle_full.parse::<f64>().ok());
    let mut typed_angle = draft.get_tier_angle().parse::<f64>().ok();
    // If the original happened to be five degrees past critical, leave a different valid draft.
    if typed_angle.zip(saved_angle()).is_some_and(|(typed, stored)| (typed - stored).abs() < 1e-8) {
        if !type_into(ctx, ANGLE_FIELD, &format!("{:.2}", critical + 5.25)) {
            return;
        }
        typed_angle = draft.get_tier_angle().parse::<f64>().ok();
    }
    if !ctx.expect(
        draft.get_loaded_tier_index() == pavilion
            && typed_angle.zip(saved_angle()).is_some_and(|(typed, stored)| (typed - stored).abs() >= 1e-8),
        "margin-pavilion-draft", "a different valid Angle must still be in the pavilion form",
    ) || !load_margin_row(ctx, &ui, crown) {
        return;
    }
    ctx.expect(
        typed_angle.zip(saved_angle()).is_some_and(|(typed, stored)| (typed - stored).abs() < 1e-8),
        "margin-pavilion-committed",
        format!("the row press must apply the pavilion draft {typed_angle:?}, saved {:?}", saved_angle()),
    );
    let label = bar_label(ctx);
    ctx.expect(
        label.as_deref().is_some_and(|label| label.contains("estimate")),
        "margin-crown-estimate",
        format!("the crown tier's bar reads {label:?}"),
    );
    read_bar(ctx, &ui, &probe, "crown");
    ctx.check_health("margin bar");
}
