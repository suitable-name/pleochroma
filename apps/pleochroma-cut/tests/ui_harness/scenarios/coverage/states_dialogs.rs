//! Dialog and panel states that the other click-through states do not reach.
//!
//! The material editor's sub-pages, the import form of the preview batch, the Preferences tutorial
//! buttons, the empty state's recent file, saved lightings, the live-compute link, the Angle Sweep
//! results and the Guide panel's Back button.
//!
//! Every state reaches its page the way a user would: model flags first, then the opener button.
//! Everything below is an `in` / `in-out` property or a callback of a global in `ui/models/`.
//! A page that only exists after a long job (a finished sweep) is prepared here, outside the pass,
//! with the smallest input that makes it (three angles); the pass itself keeps the long-job
//! controls (Run Sweep, Full Render, Generate) denied.

use super::{
    super::{
        Piece,
        editor::{Card, try_template},
        existing_install,
    },
    common,
    overlay_states::{
        Base, DENY_SWEEP, DENY_UPDATE_CHECK, NONE, Scope, State, deny, edit_tab, parameters,
        press_until, seen, shows, state, to_mark,
    },
    state_pieces,
};
use crate::support::{
    Ctx, HarnessApp,
    app::pump,
    driving, effects, reach,
    smoke::{DenyMatch, DenyRule},
};
use pleochroma_cut::{
    BatchModel, DesignLightingModel, EditorModel, GuideModel, PreferencesModel,
    RecentDesignsModel, RemoteAvailabilityItem, RemoteWorkerModel, SettingsModel, SolidPreviewModel,
    SweepModel, ViewportModel, harness_routes::control::Control, harness_support,
};
use pleochroma_formats::native::design::DESIGN_EXTENSION;
use slint::{ComponentHandle, Model};
use std::{path::PathBuf, time::Duration};
use uiprobe::AccessibleRole;

mod material;
use material::material_editor_states;
pub(super) use material::{DENY_COPY_FROM, material_open, saved_material};

/// The pieces of this file: one `overlay:dialogs-*:<state>` piece per state.
pub fn pieces() -> Vec<Piece> {
    let groups: [super::StateGroup; 5] = [
        ("dialogs-material-editor", material_editor_states),
        ("dialogs-batch-preferences", batch_and_preferences_states),
        ("dialogs-empty-guide", empty_state_and_guide_states),
        ("dialogs-lighting-compute", lighting_and_compute_states),
        ("dialogs-sweep", sweep_states),
    ];
    let mut all = Vec::new();
    for (group, states) in groups {
        all.extend(state_pieces(group, existing_install, states));
    }
    all.push(Piece::new(
        "overlay:dialogs-material-editor:Material editor, zoned material",
        existing_install,
        zoned_material_pass,
    ));
    all.push(Piece::new(
        "coverage_recent_file_opens_from_start",
        existing_install,
        recent_file_opens,
    ));
    all
}

fn zoned_material_pass(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_seeded("seed a stored zoned material", |_| {
        harness_support::seed_relative_zoned_material(material::ZONED_MATERIAL)?;
        material::seed_zones_without_pattern()
    }) {
        return;
    }
    let result = try_template(ctx.app, Card::First)
        .and_then(|()| material::exercise_zoned_material(ctx.app));
    if let Err(why) = result {
        ctx.expect(false, "stored-zones", why);
    }
    ctx.check_health("editor of a stored zoned material");
}

// ---------------------------------------------------------------------------------------------
// Deny lists
// ---------------------------------------------------------------------------------------------

/// The preview batch offered after an import. The long routes ("Full Render", "Quick (Solid)" and
/// "Quick (Ray-Traced)") are in `smoke::COMMON_DENY`; "generate" stays here because the label is
/// too broad for every window.
const DENY_IMPORT_BATCH: &[DenyRule] = &[deny(
    DenyMatch::Contains,
    "generate",
    "long job: renders previews for the whole set",
)];

// ---------------------------------------------------------------------------------------------
// Preview batch from an import, Preferences tutorials
// ---------------------------------------------------------------------------------------------

fn batch_and_preferences_states() -> Vec<State> {
    vec![
        state(
            "Preview batch, offered after an import",
            Base::Library,
            Scope::Component("PreviewBatchDialog"),
            DENY_IMPORT_BATCH,
            |a| {
                // The import offer adds "Quick (Solid)", "Full Render", "Skip" and the "Remember
                // My Choice" box to the confirm step.
                to_mark(a, Control::named("Skip"), |a| {
                    let batch = a.ui().global::<BatchModel>();
                    batch.set_preview_confirming(true);
                    batch.set_preview_offer_count(2);
                    batch.set_preview_offer_from_import(true);
                    batch.set_preview_visible(true);
                    Ok(())
                })
            },
        ),
        state(
            "Preview batch, offered at startup",
            Base::Library,
            Scope::Component("PreviewBatchDialog"),
            DENY_IMPORT_BATCH,
            |a| {
                // The startup offer (also the shape of the Regenerate offer's quality block): no
                // import extras, but the same "Picture Quality" sliders. Moving one counts the
                // library again with the new values; "Generate" stays off while it counts.
                to_mark(a, Control::named("Not Now"), |a| {
                    let batch = a.ui().global::<BatchModel>();
                    batch.set_preview_confirming(true);
                    batch.set_preview_offer_count(2);
                    batch.set_preview_offer_from_import(false);
                    batch.set_preview_offer_regenerate(false);
                    batch.set_preview_visible(true);
                    Ok(())
                })
            },
        ),
        state(
            "Preferences, tutorials section",
            Base::Startup,
            Scope::Component("PreferencesDialog"),
            DENY_UPDATE_CHECK,
            |a| {
                // "Reset Tutorial Progress" and "Show the Welcome Tour Again" are the last rows
                // of the dialog's scroll area, below the 600 px card.
                a.ui().global::<PreferencesModel>().set_dialog_open(true);
                pump(250);
                let reset = Control::named("Reset Tutorial Progress");
                driving::scroll_to(a, "PreferencesDialog", reset)?;
                seen(a, reset)
            },
        ),
    ]
}

// ---------------------------------------------------------------------------------------------
// Empty state with a recent file, Guide panel after one step
// ---------------------------------------------------------------------------------------------

/// A saved design file listed under "Open Recent" while no design is showing: the design is made
/// and saved into the profile (which records it as a recent file), then the editor is put back to
/// "no design", so the empty state's recent entry opens a real file when it is pressed.
fn empty_with_recent_file(a: &HarnessApp) -> Result<(), String> {
    prepare_recent_file(a).map(drop)
}

fn prepare_recent_file(a: &HarnessApp) -> Result<(PathBuf, String), String> {
    edit_tab(a);
    let ui = a.ui();
    try_template(a, Card::First)?;
    let path = common::save_design(ui, &format!("harness_recent.{DESIGN_EXTENSION}"))?;
    let wanted = path.display().to_string();
    reach(
        "the saved file is in Open Recent",
        Duration::from_secs(15),
        || {
            ui.get_recent_native_files()
                .iter()
                .any(|listed| listed.as_str() == wanted)
        },
    )?;
    let editor = ui.global::<EditorModel>();
    effects::synthetic("start page after a saved design");
    editor.set_has_design(false);
    // The start cards show only while the picture's owner is the placeholder
    // (`EditorViewportOverlay`: `has_design` false and `view_owner` 0); the saved design left
    // the editor as the owner.
    ui.global::<ViewportModel>().set_view_owner(0);
    pump(300);
    check_cards_under_the_toolbar(a)?;
    let recent = ui.global::<RecentDesignsModel>().get_shown().iter()
        .find(|listed| listed.path == wanted.as_str())
        .ok_or("the start card does not list the exact saved path")?;
    let name = path.file_name().and_then(|part| part.to_str()).ok_or("the saved file has no UTF-8 name")?;
    let folder = path.parent().and_then(|dir| dir.to_str()).ok_or("the saved file has no UTF-8 folder")?;
    if recent.name != name || recent.folder != folder {
        return Err("the start card split the saved name and folder incorrectly".to_owned());
    }
    let label = format!("{name}, {folder}");
    let card = Control::named(&label).role(AccessibleRole::Button).inside_component("EmptyState");
    driving::scroll_to(a, "EmptyState", card)?;
    let checked = card.find_all(&a.main_view()).iter().any(|entry| {
        entry.accessible_description().is_some_and(|text| text.lines().last() == Some(wanted.as_str()))
    });
    common::require(checked, "the rendered Open Recent card does not describe the exact saved path")?;
    Ok((path, label))
}

fn recent_file_opens(ctx: &mut Ctx<'_>) {
    let (path, label) = match prepare_recent_file(ctx.app) {
        Ok(recent) => recent,
        Err(reason) => {
            ctx.expect(false, "recent-file-setup", reason);
            return;
        }
    };
    let ui = ctx.app.ui().clone_strong();
    let before = harness_support::design_revision().map(|(epoch, _)| epoch);
    let card = Control::named(&label).role(AccessibleRole::Button).inside_component("EmptyState");
    let opened = press_until(ctx.app, card, "the recent file opens as a new document", || {
        let epoch = harness_support::design_revision().map(|(epoch, _)| epoch);
        epoch.is_some() && epoch != before
            && ui.global::<EditorModel>().get_has_design()
            && harness_support::restart_design_file().as_deref() == Some(path.as_path())
    });
    if let Err(why) = opened {
        ctx.expect(false, "recent-file-reopens", why);
    }
    ctx.check_health("open the recent file from the start card");
}

/// The start cards begin 12 px below the toolbar of the view: 104 px below the top of the
/// picture in the Solid view, 60 px in the Path-Traced view, which lists no overlay.
fn check_cards_under_the_toolbar(a: &HarnessApp) -> Result<(), String> {
    let preview = a.ui().global::<SolidPreviewModel>();
    let before = preview.get_view_mode();
    let size_before = a.ui().window().size();
    // Wide enough that the picture keeps the toolbar in two rows beside the library list.
    a.set_size(2400, 900);
    let mut misplaced = Vec::new();
    for (mode, wanted) in [(0, 104.0_f32), (1, 60.0)] {
        preview.set_view_mode(mode);
        pump(300);
        let view = a.main_view();
        let top = |component: &str| {
            view.root
                .query_descendants()
                .match_inherits(component)
                .find_first()
                .map(|element| element.absolute_position().y)
        };
        let below = top("EmptyState")
            .zip(top("SolidViewportView"))
            .map(|(cards, picture)| cards - picture);
        if below.is_none_or(|below| (below - wanted).abs() > 0.5) {
            misplaced.push(format!(
                "view {mode}: the cards begin {below:?} px down, not {wanted}"
            ));
        }
    }
    preview.set_view_mode(before);
    // The states after this one are measured in the window they were given.
    a.ui().window().set_size(size_before);
    pump(300);
    common::require(misplaced.is_empty(), &misplaced.join("; "))
}

/// The Welcome Tour's second step: Back is enabled.
fn guide_second_step(a: &HarnessApp) -> Result<(), String> {
    let back = Control::named("Back").inside_component("GuidePanel");
    to_mark(a, back, |a| {
        let guide = a.ui().global::<GuideModel>();
        guide.invoke_start_guide("welcome-tour".into());
        reach("the tour is open", Duration::from_secs(10), || {
            guide.get_open()
        })?;
        guide.invoke_next();
        pump(300);
        Ok(())
    })
}

fn empty_state_and_guide_states() -> Vec<State> {
    vec![
        state(
            "Empty state, recent file listed",
            Base::Startup,
            Scope::Component("EmptyState"),
            NONE,
            empty_with_recent_file,
        ),
        state(
            "Guide panel, second step",
            Base::Startup,
            Scope::Component("GuidePanel"),
            NONE,
            guide_second_step,
        ),
    ]
}

// ---------------------------------------------------------------------------------------------
// Saved lightings, live compute with a remote
// ---------------------------------------------------------------------------------------------

/// The Lighting tab with one lighting of the user's own saved and remembered for the design, so
/// its "..." menu (Rename, Usable for Export, Delete) and "Forget for This Design" exist.
/// `renaming` presses Rename, which opens the name field.
fn saved_lighting(a: &HarnessApp, renaming: bool) -> Result<(), String> {
    let viewport = a.ui().global::<ViewportModel>();
    // Replaces: an earlier state may have saved the name.
    viewport.invoke_save_lighting("Harness lighting".into(), false, true);
    reach("the lighting is saved", Duration::from_secs(5), || {
        viewport
            .get_lighting_presets()
            .iter()
            .any(|preset| !preset.built_in)
    })?;
    let design = a.ui().global::<DesignLightingModel>();
    design.invoke_use_for_design();
    reach(
        "the lighting is remembered for the design",
        Duration::from_secs(5),
        || design.get_has_saved(),
    )?;
    parameters(a, 1);
    // The saved lighting's rename, Usable for Export and delete are in its "..." menu
    // ("Saved Lighting Options <name>"): open it first. `renaming` then presses Rename, which
    // opens the name field; otherwise the menu itself stays open for the sweep.
    let rename = Control::named("Rename this saved lighting");
    press_until(
        a,
        Control::named("Saved Lighting Options Harness lighting"),
        "the lighting menu is open",
        || shows(a, rename),
    )?;
    if renaming {
        let name = Control::starting("New Name for Saved Lighting ")
            .role(AccessibleRole::TextInput);
        press_until(a, rename, "the name field is open", || shows(a, name))?;
    }
    Ok(())
}

fn lighting_and_compute_states() -> Vec<State> {
    vec![
        state(
            "Parameters: Lighting, saved lighting and design lighting",
            Base::Design,
            Scope::Component("ParametersPanel"),
            NONE,
            |a| {
                let rename = Control::named("Rename this saved lighting");
                to_mark(a, rename, |a| saved_lighting(a, false))
            },
        ),
        state(
            "Parameters: Lighting, renaming a saved lighting",
            Base::Design,
            Scope::Component("ParametersPanel"),
            NONE,
            |a| {
                let name = Control::starting("New Name for Saved Lighting ")
                    .role(AccessibleRole::TextInput);
                to_mark(a, name, |a| saved_lighting(a, true))
            },
        ),
        state(
            "Parameters: Render and Output, live compute on the remote",
            Base::Design,
            Scope::Component("ParametersPanel"),
            NONE,
            |a| {
                // "Open Remote Settings..." shows with a remote in the loop (Remote Only or
                // Local + Remote). The index is set directly: its change callback would start
                // the remote path.
                let only = Control::named("Remote Only").inside_component("ParametersPanel");
                to_mark(a, only, |a| {
                    a.ui()
                        .global::<RemoteWorkerModel>()
                        .set_availability(RemoteAvailabilityItem {
                            configured: true,
                            reachable_render_capable: true,
                        });
                    a.ui()
                        .global::<SettingsModel>()
                        .set_live_compute_target_index(2);
                    parameters(a, 2);
                    // The Compute card starts folded.
                    press_until(a, Control::named("Compute"), "the Compute card is open", || {
                        shows(a, only)
                    })
                })
            },
        ),
    ]
}

// ---------------------------------------------------------------------------------------------
// Angle Sweep
// ---------------------------------------------------------------------------------------------

/// The Angle Sweep dialog after a finished three-angle sweep with a usable row selected: the
/// figure pills, the chart, the table and the CSV / "Use This Angle" buttons need results. The
/// sweep is run here, outside the pass, over one degree in half-degree steps (a few solves).
fn sweep_with_results(a: &HarnessApp) -> Result<(), String> {
    let copy = Control::named("Copy CSV").inside_component("SweepDialog");
    to_mark(a, copy, |a| {
        edit_tab(a);
        let sweep = a.ui().global::<SweepModel>();
        sweep.invoke_open_dialog();
        pump(300);
        common::require(sweep.get_dialog_open(), "the Angle Sweep dialog did not open")?;
        let from: f64 = sweep
            .get_from_text()
            .as_str()
            .trim()
            .parse()
            .map_err(|error| format!("the From field holds no number: {error}"))?;
        sweep.set_to_text(format!("{:.1}", from + 1.0).into());
        sweep.set_step_text("0.5".into());
        sweep.invoke_form_changed();
        pump(100);
        common::require(sweep.get_form_ok(), "the three-angle sweep cannot run")?;
        sweep.invoke_run();
        reach("the sweep has ended", Duration::from_secs(90), || {
            sweep.get_has_results() && !sweep.get_running()
        })?;
        let usable = sweep
            .get_rows()
            .iter()
            .position(|row| row.is_valid && !row.is_current)
            .and_then(|row| i32::try_from(row).ok())
            .ok_or("the sweep has no usable row")?;
        sweep.invoke_select_row(usable);
        pump(250);
        common::require(sweep.get_selected_usable(), "the selected row cannot be used")
    })
}

fn sweep_states() -> Vec<State> {
    vec![
        state(
            "Angle sweep, finished sweep",
            Base::Design,
            Scope::Component("SweepDialog"),
            DENY_SWEEP,
            sweep_with_results,
        ),
    ]
}
