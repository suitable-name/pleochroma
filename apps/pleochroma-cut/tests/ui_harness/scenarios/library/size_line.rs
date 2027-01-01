//! The SIZE line of the Stone tab's library card names the width the picture is drawn at.

use super::{dialogs, ensure_library_open, list_titles, select_row};
use crate::support::{Ctx, app::pump, driving, library_designs, seed_library};
use pleochroma_cut::{
    ParametersModel, SettingsModel, ViewportModel, harness_routes::control::Control,
    harness_support,
};
use pleochroma_cut_core::{
    ConstraintTier, Design, PreformSpec, ScheduleMeta,
    native::{DesignExtras, design_to_string},
};
use slint::ComponentHandle;
use std::time::Duration;
use uiprobe::AccessibleRole;

const DEFAULT_SENTENCE: &str =
    "7 mm, the default for a library design. Open the design for editing to set its width.";
const NINE_SENTENCE: &str =
    "9 mm, from the design file. Open the design for editing to change it.";

/// A design file that records a girdle width of 9 mm.
fn nine_millimeter_design() -> Result<String, String> {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.girdle_diameter_mm = Some(9.0);
    design_to_string(&design, None, &DesignExtras::default())
        .map_err(|error| format!("the 9 mm design is not written: {error}"))
}

/// Whether the Stone tab reads `sentence`. A design that opens turns the panel to its Tiers tab,
/// so the Stone tab is shown again first. SIZE stands below the fold of the panel, and a line
/// out of view is not in the element tree, so the panel is scrolled to it.
fn line_reads(ctx: &Ctx<'_>, sentence: &str) -> Result<(), String> {
    let ui = ctx.app.ui();
    ui.global::<ParametersModel>().invoke_show_panel(1);
    pump(200);
    let line = Control::named(sentence).role(AccessibleRole::Text);
    driving::scroll_to(ctx.app, "ParametersPanel", line).map_err(|why| {
        format!(
            "{why}; panel tab {}, view owner {}, width note {:?}",
            ui.global::<ParametersModel>().get_panel_tab(),
            ui.global::<ViewportModel>().get_view_owner(),
            ui.global::<SettingsModel>().get_library_width_note(),
        )
    })
}

/// The placeholder stone and a design without a width show the default; a design whose file
/// records 9 mm shows 9 mm.
pub(super) fn a_library_design_shows_its_own_width(ctx: &mut Ctx<'_>) {
    let designs = library_designs();
    let (Some(first), Some(second)) = (designs.first(), designs.get(1)) else {
        ctx.expect(false, "library-titles", "two plain designs are needed");
        return;
    };
    let plain_titles = [first.title.to_lowercase(), second.title.to_lowercase()];
    let launched = ctx.relaunch_seeded("relaunch with a 9 mm design", |profile| {
        seed_library(profile, &designs[..2])?;
        let nine = nine_millimeter_design()?;
        harness_support::seed_library_native(&[("nine_millimeter.psdd", nine.as_str())])
            .map(|_| ())
    });
    if !launched {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    if !ctx.wait_for("the three seeded designs are listed", Duration::from_secs(20), || {
        list_titles(&ui).len() == 3
    }) {
        return;
    }
    // The start-up offer for preview images covers the window: the wheel would not reach SIZE.
    let closed = dialogs::close_preview_offer(ctx.app);
    if !ctx.expect(closed.is_ok(), "preview-offer", format!("{closed:?}")) {
        return;
    }
    ensure_library_open(ctx);
    let placeholder = line_reads(ctx, DEFAULT_SENTENCE);
    ctx.expect(
        placeholder.is_ok(),
        "size-line-placeholder",
        format!("the SIZE line of the placeholder stone is not the default sentence: {placeholder:?}"),
    );

    let titles = list_titles(&ui);
    let index_of = |wanted: &str| titles.iter().position(|t| t.to_lowercase().contains(wanted));
    let (Some(a), Some(b)) = (index_of(&plain_titles[0]), index_of(&plain_titles[1])) else {
        ctx.expect(false, "library-titles", format!("plain designs missing in {titles:?}"));
        return;
    };
    let Some(nine) = (0..titles.len()).find(|&i| i != a && i != b) else {
        ctx.expect(false, "library-titles", "the 9 mm design is not listed");
        return;
    };

    // An edit of the first design keeps the next rows view-only, so their card stays.
    let viewport = ui.global::<ViewportModel>();
    let opened = select_row(ctx, a).is_some()
        && ctx.wait_for(
            "the clicked design opens in the editor",
            Duration::from_secs(30),
            || viewport.get_view_owner() == 1,
        );
    if !opened || !dialogs::nudge_first_tier(&ui) {
        ctx.expect(false, "library-view-only", "no edit holds the next rows view-only");
        return;
    }
    let settings = ui.global::<SettingsModel>();
    for (row, sentence) in [(nine, NINE_SENTENCE), (b, DEFAULT_SENTENCE)] {
        if select_row(ctx, row).is_none() {
            ctx.expect(false, "library-select", "a row could not be selected");
            return;
        }
        ctx.wait_for(
            "the row's width reaches the panel",
            Duration::from_secs(20),
            || settings.get_library_width_note().as_str() == sentence,
        );
        pump(200);
        let shown = line_reads(ctx, sentence);
        ctx.expect(
            shown.is_ok(),
            "size-line-sentence",
            format!("the SIZE line does not read {sentence:?}: {shown:?}"),
        );
    }
    ctx.check_health("size line of the library card");
}
