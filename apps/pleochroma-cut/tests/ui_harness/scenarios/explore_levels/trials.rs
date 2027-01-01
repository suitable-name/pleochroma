//! Trials created from Paths and the preview owned by each view.

use super::{PAGE_WAIT, open_staged, stage};
use crate::{
    scenarios::design_helpers::raise_inspector,
    support::{Ctx, driving},
};
use pleochroma_cut::{
    EditorModel, MainWindow, PathsModel, SolidPreviewModel, TrialsModel, VariantsModel,
    gui::{PreviewStatus, harness_stone_status},
    harness_routes::control::Control,
    harness_support,
};
use pleochroma_editor::{
    guide::{HistoryView, InspectorTab},
    trials::PREVIEW_SHOWN_TEXT,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

const BEFORE_PATHS: &str = "Before Design Paths";
const DESIGN_PATH: &str = "Design Path";

fn press_and_wait(
    ctx: &mut Ctx<'_>,
    control: Control<'_>,
    what: &str,
    seen: impl FnMut() -> bool,
) -> bool {
    match driving::press(ctx.app, control) {
        Ok(credit) => {
            let reached = ctx.wait_for(what, Duration::from_secs(5), seen);
            credit.judge(reached);
            reached
        }
        Err(why) => {
            ctx.expect(false, "paths-trials-control", format!("{what}: {why}"));
            false
        }
    }
}

/// The Trials list is filled only while its History view is shown.
fn open_trials(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    raise_inspector(ctx.app);
    let editor = ui.global::<EditorModel>();
    if !press_and_wait(
        ctx,
        Control::named("History")
            .role(AccessibleRole::Tab)
            .inside_component("EditorInspector"),
        "the History tab is open",
        || {
            editor.get_inspector_tab() == InspectorTab::History.index()
                && !editor.get_inspector_collapsed()
        },
    ) {
        return false;
    }
    press_and_wait(
        ctx,
        Control::named("Trials")
            .role(AccessibleRole::RadioButton)
            .inside_component("HistoryTab"),
        "the Trials view is open",
        || ui.global::<VariantsModel>().get_view() == HistoryView::Trials.index(),
    )
}

fn trial_from(trials: &TrialsModel<'_>, origin: &str) -> Option<i32> {
    let rows = trials.get_rows();
    let mut matching = rows.iter().filter(|row| row.origin.as_str() == origin);
    let number = matching.next()?.number;
    (number > 0 && matching.next().is_none()).then_some(number)
}

fn wait_for_trial(ctx: &mut Ctx<'_>, trials: &TrialsModel<'_>, origin: &str) -> Option<i32> {
    let ready = ctx.wait_for(&format!("one {origin} trial is listed"), PAGE_WAIT, || {
        trial_from(trials, origin).is_some()
    });
    if !ready {
        let rows: Vec<_> = trials
            .get_rows()
            .iter()
            .map(|row| (row.number, row.origin))
            .collect();
        ctx.expect(
            false,
            "paths-trial-origin",
            format!("wanted {origin:?}; listed {rows:?}"),
        );
    }
    trial_from(trials, origin)
}

fn select_trial(ctx: &mut Ctx<'_>, trials: &TrialsModel<'_>, number: i32) -> bool {
    let label = format!("Trial {number}, ");
    press_and_wait(
        ctx,
        Control::starting(&label)
            .role(AccessibleRole::ListItem)
            .inside_component("TrialsView"),
        &format!("Trial {number} is selected"),
        || trials.get_selected() == number,
    )
}

fn tilt_brilliance(trials: &TrialsModel<'_>) -> Option<(String, String)> {
    let group = trials
        .get_selected_figures()
        .iter()
        .find(|group| group.title.starts_with("Rated tilt"))?;
    let row = group
        .rows
        .iter()
        .find(|row| row.label.as_str() == "Brilliance")?;
    (!row.value.is_empty()).then(|| (row.value.to_string(), row.change.to_string()))
}

fn check_figures(
    ctx: &mut Ctx<'_>,
    trials: &TrialsModel<'_>,
    origin: &str,
    value: &str,
    change: impl Fn(&str) -> bool,
) {
    let Some(number) = wait_for_trial(ctx, trials, origin) else {
        return;
    };
    if !select_trial(ctx, trials, number) {
        return;
    }
    let ready = ctx.wait_for(
        &format!("Trial {number}'s tilt brilliance is shown"),
        PAGE_WAIT,
        || trials.get_selected() == number && tilt_brilliance(trials).is_some(),
    );
    let row = tilt_brilliance(trials);
    ctx.expect(
        ready && row.as_ref().is_some_and(|(shown, delta)| shown == value && change(delta)),
        "paths-trial-tilt",
        format!("{origin}, Trial {number}: expected brilliance {value:?} and its change, got {row:?}"),
    );
}

pub(super) fn further_apply_trials(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_staged(ctx, 2) else {
        return;
    };
    if !stage(ctx, &ui, 2, true) {
        return;
    }
    if !apply_second_further_path(ctx, &ui) || !open_trials(ctx, &ui) {
        return;
    }
    let trials = ui.global::<TrialsModel>();
    check_figures(ctx, &trials, BEFORE_PATHS, "70.0 %", |change| {
        change.is_empty() || change == "same"
    });
    check_figures(ctx, &trials, DESIGN_PATH, "73.0 %", |change| change == "+3.0");
    ctx.check_health("Paths trials of an applied further path");
}

/// The staged second level follows the first one-step path. Its second card adds two
/// more half-degree steps, making the displayed gain clear of the tilt band from Start.
fn apply_second_further_path(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let paths = ui.global::<PathsModel>();
    let cards: Vec<_> = paths.get_cards().iter().map(|card| card.id).collect();
    let breadcrumb = paths.get_breadcrumb();
    if !ctx.expect(
        breadcrumb == "Culet facets" && cards == [1, 2],
        "second-level-paths",
        format!("the staged further level has breadcrumb {breadcrumb:?}, card IDs {cards:?}"),
    ) {
        return false;
    }
    let Some(open) = harness_support::editor_design() else {
        return ctx.expect(false, "paths-trial-original", "the original design is absent");
    };
    let Some((tier, before)) = open.tiers.iter().enumerate().find(|(_, tier)| tier.angle_deg < 0.0)
    else {
        return ctx.expect(false, "paths-trial-original", "the original design has no pavilion tier");
    };
    let expected = before.angle_deg - 1.5;
    paths.invoke_apply(1);
    let landed = ctx.wait_for("the second further path's geometry is applied", PAGE_WAIT, || {
        harness_support::editor_design()
            .and_then(|design| design.tiers.get(tier).map(|pavilion| pavilion.angle_deg))
            .is_some_and(|angle| (angle - expected).abs() < 1e-8)
    });
    if !landed {
        let angle = harness_support::editor_design()
            .and_then(|design| design.tiers.get(tier).map(|pavilion| pavilion.angle_deg));
        ctx.expect(
            false,
            "paths-trial-applied",
            format!("pavilion tier {tier}: expected {expected} for card 2, got {angle:?}"),
        );
    }
    landed
}

fn path_shown(ui: &MainWindow, paths: &PathsModel<'_>) -> Option<String> {
    (paths.get_previewed() == 0 && paths.get_preview_shown())
        .then(|| harness_stone_status(ui))
        .flatten()
        .filter(|(owner, status)| owner.starts_with("Path ") && *status == PreviewStatus::Shown)
        .map(|(owner, _)| owner)
}

pub(super) fn trial_takes_the_preview(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_staged(ctx, 2) else {
        return;
    };
    let paths = ui.global::<PathsModel>();
    let trials = ui.global::<TrialsModel>();
    let solid = ui.global::<SolidPreviewModel>();
    solid.set_view_mode(0);
    paths.invoke_keep_as_trial(0);
    if !open_trials(ctx, &ui) {
        return;
    }
    let Some(number) = wait_for_trial(ctx, &trials, DESIGN_PATH) else {
        return;
    };
    paths.invoke_preview(0);
    if !ctx.wait_for("card 0 owns the shown preview", PAGE_WAIT, || {
        path_shown(&ui, &paths).is_some()
    }) {
        return;
    }
    let Some(path_owner) = path_shown(&ui, &paths) else {
        return;
    };
    if !select_trial(ctx, &trials, number) {
        return;
    }
    let trial_owner = format!("Trial {number}");
    if !ctx.wait_for(
        "the selected trial takes the stone from the path",
        PAGE_WAIT,
        || {
            trials.get_selected() == number
                && trials.get_selected_preview() == PREVIEW_SHOWN_TEXT
                && paths.get_previewed() == -1
                && harness_stone_status(&ui).is_some_and(|(owner, status)| {
                    owner == trial_owner && status == PreviewStatus::Shown
                })
        },
    ) {
        return;
    }
    // Keep History open so the competing trial remains selected during the transfer back.
    paths.invoke_preview(0);
    if !ctx.wait_for(
        "the same path takes the stone back from the selected trial",
        PAGE_WAIT,
        || {
            path_shown(&ui, &paths).as_deref() == Some(path_owner.as_str())
                && trials.get_selected() == number
                && trials.get_selected_preview().is_empty()
        },
    ) {
        return;
    }
    solid.set_view_mode(1);
    solid.invoke_view_mode_changed(1);
    ctx.wait_for(
        "the path stays picked and its preview leaves the traced view",
        PAGE_WAIT,
        || {
            paths.get_previewed() == 0
                && !paths.get_preview_shown()
                && harness_stone_status(&ui).is_some_and(|(owner, status)| {
                    owner == path_owner && status == PreviewStatus::OtherView
                })
        },
    );
    ctx.check_health("Paths preview handed to a trial and back");
}
