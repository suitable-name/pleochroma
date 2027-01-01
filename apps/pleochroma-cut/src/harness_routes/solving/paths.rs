//! Explore Paths: sense the design, run a Quick search, preview a path and apply it.

use super::{
    super::{
        control::Control,
        operator::{Operator, Pause},
        table::Step,
    },
    open_inspector_tab, scroll, tier_angles,
};
use crate::{PathsAlone, PathsModel};
use slint::{ComponentHandle, Model};
use std::{fmt::Write as _, time::Duration};
use uiprobe::AccessibleRole;

/// How long a "Look at This Design" sensing may take.
const SENSE_TIMEOUT: Duration = Duration::from_secs(120);
/// How long a Quick run may take.
const EXPLORE_TIMEOUT: Duration = Duration::from_secs(600);
/// The `PathsModel.size` of the Quick tile.
const QUICK: i32 = 0;

/// Anything in the Paths view's form.
const INSPECTOR: scroll::Area<'static> = scroll::Area::Inspector(None);
/// The gallery's list of cards: a card's buttons can lie below its visible part.
const CARDS: scroll::Area<'static> = scroll::Area::Element("PathsGallery::grid_scroll");

/// The control `label` of the Paths view; the Optical Diagnostics panel and the Optimize tab
/// have buttons of the same names.
const fn in_paths(label: &str) -> Control<'_> {
    Control::named(label).inside_component("PathsView")
}

/// Shows the Optimize tab's Paths view.
fn show_paths(op: &mut dyn Operator) -> Result<(), String> {
    open_inspector_tab(op, 2)?;
    let ui = op.ui();
    let paths = ui.global::<PathsModel>();
    if paths.get_active() {
        return Ok(());
    }
    scroll::press(op, Control::named("Paths").kind("KitSegment"), INSPECTOR)?;
    op.wait_for("the Paths segment did not open the Paths view", &mut || {
        paths.get_active()
    })
}

/// The title of the first card of the result.
fn first_title(op: &dyn Operator) -> Result<String, String> {
    op.ui()
        .global::<PathsModel>()
        .get_cards()
        .row_data(0)
        .map(|card| card.title.to_string())
        .ok_or_else(|| "the run found no path, so there is no first card".to_owned())
}

/// What the app says about a run that returned no path.
fn no_path(paths: &PathsModel<'_>) -> String {
    let mut text = format!(
        "the Quick run found no path on the lesson design: {}",
        paths.get_summary()
    );
    for (name, value) in [
        ("status", paths.get_status()),
        ("notice", paths.get_notice()),
        ("what was tried", paths.get_tried_line()),
        ("held back", paths.get_held_back()),
    ] {
        if !value.is_empty() {
            let _ = write!(text, " | {name}: {value}");
        }
    }
    text
}

/// Opens the Paths view and clicks Look at This Design.
pub(super) fn sense(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    show_paths(op)?;
    scroll::press(op, in_paths("Look at This Design"), INSPECTOR)?;
    let ui = op.ui();
    let paths = ui.global::<PathsModel>();
    op.wait_within(
        SENSE_TIMEOUT,
        "the sensing did not land in time",
        &mut || paths.get_has_sensing() && !paths.get_looking(),
    )?;
    op.credit("PathsModel.look_at_design");
    op.pause(Pause::Result)
}

/// Picks Quick, clicks Explore Paths and waits for the cards.
pub(super) fn explore(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    show_paths(op)?;
    scroll::press(op, in_paths("Quick"), INSPECTOR)?;
    let ui = op.ui();
    let paths = ui.global::<PathsModel>();
    if paths.get_size() != QUICK {
        return Err(format!(
            "the Quick tile did not select the Quick run size: size={}",
            paths.get_size()
        ));
    }
    op.pause(Pause::Menu)?;
    scroll::press(op, in_paths("Explore Paths"), INSPECTOR)?;
    op.wait_within(
        EXPLORE_TIMEOUT,
        "the Design Paths run did not end in time",
        &mut || !paths.get_running() && paths.get_has_result(),
    )?;
    if paths.get_cards().row_count() == 0 {
        return Err(no_path(&paths));
    }
    op.credit("PathsModel.explore");
    op.pause(Pause::Result)
}

/// Goes back from the viewport-alone preview to the cards, when the preview bar is up.
///
/// # Errors
///
/// Back to Paths does not bring the cards back.
pub fn leave_preview_bar(op: &mut dyn Operator) -> Result<(), String> {
    let ui = op.ui();
    let paths = ui.global::<PathsModel>();
    if paths.get_alone() == PathsAlone::No {
        return Ok(());
    }
    op.press(Control::named("Back to Paths"))?;
    op.wait_for("Back to Paths did not bring the cards back", &mut || {
        paths.get_alone() == PathsAlone::No
    })
}

/// Previews the first card and comes back to the cards.
pub(super) fn preview(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    let title = first_title(op)?;
    let label = format!("Preview {title}");
    scroll::press(
        op,
        Control::named(&label).role(AccessibleRole::Button),
        CARDS,
    )?;
    let ui = op.ui();
    let paths = ui.global::<PathsModel>();
    op.wait_for("the preview of the first path did not come on", &mut || {
        paths.get_previewed() == 0
    })?;
    op.credit("PathsModel.preview");
    op.pause(Pause::Result)?;
    leave_preview_bar(op)
}

/// Applies the first card.
pub(super) fn apply(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    let title = first_title(op)?;
    leave_preview_bar(op)?;
    let label = format!("Apply {title}");
    let ui = op.ui();
    let before = tier_angles(&ui);
    scroll::press(
        op,
        Control::named(&label).role(AccessibleRole::Button),
        CARDS,
    )?;
    op.wait_for("Apply changed no tier angle", &mut || {
        tier_angles(&ui) != before
    })?;
    op.credit("PathsModel.apply");
    Ok(())
}
