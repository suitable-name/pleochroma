//! The states of the Tiers tab over a library design that is held view-only.

use super::super::{
    common,
    overlay_states::{
        self, Base, NONE, Scope, State, design_tab, seen, shows, text_mark, to_mark,
        wait_solved,
    },
};
use crate::support::{Ctx, HarnessApp, app::pump, reach};
use pleochroma_cut::{
    LibraryModel, RenderJobsModel, ViewportModel, harness_routes::control::Control, harness_support,
};
use pleochroma_editor::long_jobs::LongJob;
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

const EDIT_DESIGN: &str = "Edit This Design";

/// Another library row is clicked while the open design is unsaved (one edit made) or an action
/// runs: the click is held back (`ViewportModel.view_only_reason` 1 or 2) and the row's design
/// shows on the picture, view-only. The route is the app's own: the selection, the 250 ms rest,
/// `open_selection_if_safe`. Reason 5 is a row held for a run that has ended since.
fn held_row(a: &HarnessApp, reason: i32) -> Result<(), String> {
    design_tab(a);
    wait_solved(a)?;
    let ui = a.ui();
    // Reason 1 is the row held for unsaved changes.
    if reason == 1 {
        return common::library_view(ui);
    }
    let viewport = ui.global::<ViewportModel>();
    let library = ui.global::<LibraryModel>();
    let hold = harness_support::hold_long_job(ui, LongJob::Optimize);
    let run = if reason == 5 {
        Some(hold)
    } else {
        hold.for_scenario();
        None
    };
    let row = library
        .get_diagram_list()
        .row_data(1)
        .ok_or("the library lists no second design")?;
    library.invoke_select_diagram(row.id);
    // Only the row held for a run has a run to end.
    run.map_or(Ok(()), |run| {
        let held_for_the_run = reach(
            "the click is held back for the run",
            Duration::from_secs(10),
            || viewport.get_view_only_reason() == 2 && viewport.get_view_owner() == 2,
        );
        drop(run);
        held_for_the_run
    })?;
    reach("the row is held back", Duration::from_secs(10), || {
        viewport.get_view_only_reason() == reason && viewport.get_view_owner() == 2
    })?;
    pump(300);
    Ok(())
}

/// A library design on the picture with `reason` and its text written, which no route of the
/// passes reaches.
fn written_reason(a: &HarnessApp, reason: i32, text: &str) -> Result<(), String> {
    common::library_view(a.ui())?;
    crate::support::effects::synthetic(&format!("view-only reason {reason}"));
    let viewport = a.ui().global::<ViewportModel>();
    viewport.set_view_only_text(text.into());
    viewport.set_view_only_reason(reason);
    pump(300);
    Ok(())
}

/// The view of a render job: its title and "Back to My View".
fn job_view(a: &HarnessApp) -> Result<(), String> {
    design_tab(a);
    wait_solved(a)?;
    let jobs = a.ui().global::<RenderJobsModel>();
    jobs.set_job_view_title("Showing the view of job 1".into());
    jobs.set_job_view_id(1);
    let viewport = a.ui().global::<ViewportModel>();
    viewport.set_view_owner(3);
    viewport.set_shows_editor_design(false);
    viewport.set_view_only_reason(4);
    pump(300);
    Ok(())
}

/// A state of the library design's Tiers tab.
fn state(name: &'static str, open: fn(&HarnessApp) -> Result<(), String>) -> State {
    overlay_states::state(
        name,
        Base::Library,
        Scope::Component("LibraryTiersView"),
        NONE,
        open,
    )
}

/// The Tiers tab of a library design that is not the editor's: the steps as a read-only list, and
/// the line that says why the design was not opened, with its buttons.
pub(super) fn view_only_states() -> Vec<State> {
    vec![
        // "Back to <name>" shows the open design again; "Edit This Design" is Load Selected,
        // which asks what to do with the unsaved changes.
        state(
            "Side panel: Tiers, library design held for unsaved changes",
            |a| to_mark(a, Control::named(EDIT_DESIGN), |a| held_row(a, 1)),
        ),
        // Only "Back to <name>".
        state(
            "Side panel: Tiers, library design held while an action runs",
            |a| {
                let back = Control::starting("Back to ").inside_component("LibraryTiersView");
                to_mark(a, back, |a| held_row(a, 2))?;
                common::require(
                    !shows(a, Control::named(EDIT_DESIGN)),
                    "\"Edit This Design\" shows while an action runs",
                )
            },
        ),
        // "Back to <name>" and "Edit This Design".
        state(
            "Side panel: Tiers, library design held after the run ended",
            |a| {
                to_mark(a, Control::named(EDIT_DESIGN), |a| held_row(a, 5))?;
                let reason = a.ui().global::<ViewportModel>().get_view_only_reason();
                (reason == 5)
                    .then_some(())
                    .ok_or_else(|| format!("the line gives reason {reason}, not 5"))
            },
        ),
        // The loader's sentence for a design that cannot be opened, and "Back to <name>" while a
        // design is open.
        state(
            "Side panel: Tiers, library design that cannot be opened",
            |a| {
                let said = text_mark("This design file could not be read.");
                to_mark(a, said, |a| {
                    written_reason(a, 3, "This design file could not be read.")
                })
            },
        ),
        state("Side panel: Tiers, render job's view", |a| {
            to_mark(a, Control::named("Back to My View"), job_view)
        }),
    ]
}

/// Without a reason there is only a read-only list, with no control for a click sweep.
pub(super) fn no_reason_piece() -> super::Piece {
    super::Piece::new(
        "overlay:popups-view-only:Side panel: Tiers, library design without a reason line",
        super::existing_install,
        no_reason,
    )
}

fn no_reason(ctx: &mut Ctx<'_>) {
    let result = super::super::overlays::launch_base(ctx.app, ctx.profile, &ctx.seed, Base::Library)
        .and_then(|()| check_read_only_tiers(ctx.app));
    if let Err(why) = result {
        ctx.expect(false, "library-tiers-read-only", why);
    }
    ctx.check_health("library design without a reason line");
}

fn check_read_only_tiers(a: &HarnessApp) -> Result<(), String> {
    held_row(a, 1)?;
    let edit = Control::named(EDIT_DESIGN).inside_component("LibraryTiersView");
    seen(a, edit)?;
    let library = a.ui().global::<LibraryModel>();
    let first = library.get_current_angles().row_data(0).ok_or("the held design has no cutting steps")?;
    written_reason(a, 0, "")?;
    let list = Control::named("Cutting Instruction Steps")
        .role(AccessibleRole::List)
        .inside_component("LibraryTiersView");
    seen(a, list)?;
    let first_step = format!("Step {}: facet {}, angle {}", first.order_idx + 1, first.code, first.angle);
    seen(
        a,
        Control::starting(&first_step).role(AccessibleRole::ListItem).inside_component("LibraryTiersView"),
    )?;
    let viewport = a.ui().global::<ViewportModel>();
    common::require(
        viewport.get_view_owner() == 2 && viewport.get_view_only()
            && viewport.get_view_only_reason() == 0
            && !shows(a, edit)
            && !shows(a, Control::starting("Back to ").inside_component("LibraryTiersView"))
            && !shows(a, text_mark("This design file could not be read.").inside_component("LibraryTiersView")),
        "the view-only library list should have its steps without a reason or actions",
    )
}
