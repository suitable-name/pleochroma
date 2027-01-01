//! Scenarios: a Design Paths result says when the design changed since it was made, is current
//! again after Undo, and names the base of a further level for what it is.

use super::{
    super::{Scenario, dialogs::nudge_first_tier, existing_install},
    open_staged, pop_out, stage,
};
use crate::support::{Ctx, ElementHandle, WindowView, app::pump};
use pleochroma_cut::{
    EditorModel, MainWindow, PathsModel, PathsWindow, harness_routes::control::Control,
};
use pleochroma_editor::explore_view::text::STALE_TEXT;
use slint::{ComponentHandle, Model};
use uiprobe::AccessibleRole;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "an_edit_marks_the_result_and_undo_takes_the_mark_away",
            seed: existing_install,
            run: edit_marks_and_undo_unmarks,
        },
        Scenario {
            name: "a_further_level_never_calls_the_path_your_design",
            seed: existing_install,
            run: further_level_names,
        },
    ]
}

/// The "Apply" button of the first card of the gallery in `window`.
fn apply_button(window: &PathsWindow) -> Option<ElementHandle> {
    let title = window.global::<PathsModel>().get_cards().row_data(0)?.title;
    WindowView::of("PathsWindow", window)
        .by_label(&format!("Apply {title}"))
        .into_iter()
        .find(|element| element.accessible_role() == Some(AccessibleRole::Button))
}

/// Records a finding unless the panel's facts and the first card's "Apply" say what a result of
/// an edited (`stale`) or of the open design says.
fn expect_marked(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    window: &PathsWindow,
    stale: bool,
    when: &str,
) {
    pump(300);
    let model = ui.global::<PathsModel>();
    let (title, column, name, map_label) = if stale {
        (
            "Your design at the run",
            "AT THE RUN",
            "your design at the run",
            "Your design at the run",
        )
    } else {
        (
            "Your design now",
            "YOUR DESIGN",
            "your design",
            "Your design",
        )
    };
    let refusal = if stale { STALE_TEXT } else { "" };
    ctx.expect(
        model.get_stale() == stale
            && model.get_refusal().as_str() == refusal
            && model.get_base_tile().title.as_str() == title
            && model.get_base_column().as_str() == column
            && model.get_base_name().as_str() == name
            && model.get_map_base_label().as_str() == map_label
            && model.get_has_sensing() != stale
            && model.get_cards().row_count() == 2,
        "paths-stale-facts",
        format!(
            "{when}: stale {}, tile {:?}, column {:?}, sensing {}",
            model.get_stale(),
            model.get_base_tile().title,
            model.get_base_column(),
            model.get_has_sensing()
        ),
    );
    let button = apply_button(window).map(|button| {
        (
            button.accessible_enabled(),
            button.accessible_description().unwrap_or_default(),
        )
    });
    ctx.expect(
        button.as_ref().is_some_and(|(enabled, said)| {
            *enabled == Some(!stale) && (!stale || said.as_str() == STALE_TEXT)
        }),
        "paths-stale-apply",
        format!("{when}: \"Apply\" reads {button:?}"),
    );
}

/// Takes the last edit back, by the button or else by its callback.
fn undo(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let credit = ctx.press_or_drive(Control::named("Undo"), |app| {
        app.ui().global::<EditorModel>().invoke_undo();
    });
    pump(300);
    if let Some(credit) = credit {
        credit.judge(!ui.global::<PathsModel>().get_stale());
    }
}

fn edit_marks_and_undo_unmarks(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_staged(ctx, 2) else {
        return;
    };
    let Some(window) = pop_out(ctx, &ui) else {
        return;
    };
    let nudged = nudge_first_tier(&ui);
    if !ctx.expect(nudged, "paths-stale-edit", "the nudge changed nothing") {
        return;
    }
    expect_marked(ctx, &ui, &window, true, "after the nudge");
    undo(ctx, &ui);
    expect_marked(ctx, &ui, &window, false, "after Undo");
    ctx.check_health("Paths result across an edit and Undo");
}

/// Records a finding unless the second level names its base "The path before", `stale` or not.
fn expect_path_before(ctx: &mut Ctx<'_>, ui: &MainWindow, stale: bool) {
    pump(300);
    let model = ui.global::<PathsModel>();
    let texts = [
        model.get_base_tile().title,
        model.get_base_column(),
        model.get_base_name(),
        model.get_map_base_label(),
        model.get_hover_label(),
        model.get_sensing_note(),
    ]
    .map(|text| text.to_string());
    let wanted = [
        "The path before: Culet facets",
        "PATH BEFORE",
        "the path before",
        "The path before",
        "The path before, rocked 10\u{b0}",
        "Of the path before: Culet facets.",
    ];
    ctx.expect(
        texts == wanted && model.get_stale() == stale,
        "paths-path-before",
        format!("stale {}: the further level reads {texts:?}", model.get_stale()),
    );
}

fn further_level_names(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_staged(ctx, 2) else {
        return;
    };
    if !stage(ctx, &ui, 2, true) {
        return;
    }
    expect_path_before(ctx, &ui, false);
    let nudged = nudge_first_tier(&ui);
    if !ctx.expect(nudged, "paths-stale-edit", "the nudge changed nothing") {
        return;
    }
    expect_path_before(ctx, &ui, true);
    ctx.check_health("Paths further level across an edit");
}
