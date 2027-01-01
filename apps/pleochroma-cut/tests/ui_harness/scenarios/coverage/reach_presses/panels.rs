//! Targeted presses of the library design held view-only, the Parameters dock's Stone tab,
//! Preferences and the remote pairing link.

use super::{
    super::{
        super::dialogs,
        overlay_states::{Base, edit_tab, parameters, parameters_stone_open, type_text},
        common::{design_with_axis, show_held_row},
        rows_color::custom_color_on_sapphire,
    },
    PREFERENCES, design_settled, end_step, launch, press_for, press_opens, scroll_to_control, touch,
};
use crate::support::{
    Ctx, HarnessApp,
    app::{pump, wait_until},
};
use pleochroma_cut::{
    BodyColorEditorModel, ColorEditorHost, EditorModel, FacetingMachineModel, LibraryModel, MainWindow,
    ParametersModel, PreferencesModel, RemoteAvailabilityItem, RemoteWorkerModel,
    RenderEffectsModel, SettingsModel, ViewportModel, harness_routes::control::Control,
    harness_support,
};
use pleochroma_editor::long_jobs::LongJob;
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// A library design held view-only: the open design has unsaved changes and another row is
/// clicked, so the Tiers tab says "This library design is shown view-only: ..." with "Back to
/// <name>" (the picture goes back to the editor's design, nothing is loaded) and "Edit This
/// Design" (Load Selected, which asks what to do with the unsaved changes).
pub(super) fn held_library_design(ctx: &mut Ctx<'_>) {
    let what = "library design held view-only";
    if !launch(ctx, Base::Library, what) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let viewport = ui.global::<ViewportModel>();
    let library = ui.global::<LibraryModel>();
    // The base's click opened the first row for editing; one edit makes it unsaved.
    if !design_settled(ctx, what) {
        return;
    }
    let edited = dialogs::nudge_first_tier(&ui);
    ctx.expect(
        edited,
        "coverage-reach",
        "library design held view-only: tier 0 could not be edited",
    );
    let other = library.get_diagram_list().row_data(1).map(|row| row.id);
    let Some(other) = other else {
        ctx.expect(
            false,
            "coverage-reach",
            "library design held view-only: the library lists no second design",
        );
        return;
    };
    let name = editor.get_design_label().to_string();
    for step in ["Edit This Design", "Back to the open design"] {
        if let Err(why) = show_held_row(&ui, other) {
            ctx.expect(
                false,
                "coverage-reach",
                format!("library design held view-only: {why}"),
            );
            return;
        }
        pump(300);
        if step == "Edit This Design" {
            press_for(
                ctx,
                what,
                Control::named(step).kind("KitButton"),
                "the question about the unsaved changes is open",
                |_| editor.get_unsaved_dialog_open(),
            );
            editor.invoke_unsaved_dialog_cancel();
            pump(300);
        } else {
            let back = format!("Back to {name}");
            press_for(
                ctx,
                what,
                Control::named(&back).kind("KitButton"),
                "the picture is the editor's design again",
                |_| viewport.get_view_owner() == 1 && viewport.get_view_only_reason() == 0,
            );
        }
    }
    press_edit_after_a_run(ctx, what, &ui, other);
    end_step(ctx, "Library design held view-only");
}

/// "Edit This Design" of a row that was held for a run which has ended: the open design is
/// saved again, so the row opens without a question.
fn press_edit_after_a_run(ctx: &mut Ctx<'_>, what: &str, ui: &MainWindow, other: i32) {
    let viewport = ui.global::<ViewportModel>();
    ui.global::<EditorModel>().invoke_undo();
    pump(300);
    let run = harness_support::hold_long_job(ui, LongJob::Optimize);
    ui.global::<LibraryModel>().invoke_select_diagram(other);
    let held = wait_until(Duration::from_secs(10), || {
        viewport.get_view_only_reason() == 2 && viewport.get_view_owner() == 2
    });
    drop(run);
    let ended = held
        && wait_until(Duration::from_secs(10), || {
            viewport.get_view_only_reason() == 5
        });
    if !ctx.expect(
        ended,
        "coverage-reach",
        format!(
            "{what}: after the end of a run view_only_reason is {}, not 5",
            viewport.get_view_only_reason()
        ),
    ) {
        return;
    }
    pump(300);
    press_for(
        ctx,
        what,
        Control::named("Edit This Design").kind("KitButton"),
        "the row is opened",
        |_| viewport.get_view_owner() == 1 && viewport.get_view_only_reason() == 0,
    );
}

/// Presses `control`, which must open the Material Reference as a visible window, and hides it.
fn press_reference(ctx: &mut Ctx<'_>, what: &str, control: Control<'_>) {
    press_for(
        ctx,
        what,
        control,
        "a visible Material Reference window opens",
        |_| {
            harness_support::material_reference_window()
                .is_some_and(|window| window.window().is_visible())
        },
    );
    if let Some(window) = harness_support::material_reference_window() {
        let _ = window.hide();
    }
    pump(200);
}

/// Presses the Stone tab's "Material Menu" button at the top of the identity card.
///
/// The button sits at the right end of the card, and the card is as wide as the tab's widest
/// fixed-width row. A row wider than the panel makes the tab scroll sideways and pushes the
/// button out of the scroll area, where it is not enumerated. Scrolling down or mounting the tab
/// again cannot bring it back. So a miss writes a note with the widths: a Stone tab wider than
/// its panel is that overflow, and a bug of the tab.
fn press_material_menu(ctx: &mut Ctx<'_>, what: &str) -> bool {
    let label = "Material Menu";
    if press_for(
        ctx,
        what,
        Control::named(label),
        "the menu shows Material Reference",
        |app| app.main_view().has("Material Reference..."),
    ) {
        return true;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let viewport = ui.global::<ViewportModel>();
    let dock = ui.global::<ParametersModel>();
    let view = ctx.app.main_view();
    let labelled = view.by_label(label).len();
    let width_of = |component: &str| {
        view.root
            .query_descendants()
            .match_inherits(component)
            .find_first()
            .map_or_else(
                || "not in the window".to_owned(),
                |element| format!("{:.0} px wide", element.size().width),
            )
    };
    ctx.report.note(format!(
        "coverage reach: {what}: {label} is missing with EditorModel.enabled {}, has_design {}, \
         ViewportModel.shows_editor_design {}, previewing {}, ParametersModel.open {}, \
         active_tab {}; ParametersPanel {}, StoneTab {} (wider than the panel: the tab scrolls \
         sideways and the button is outside the view); {labelled} element(s) carry the label",
        editor.get_enabled(),
        editor.get_has_design(),
        viewport.get_shows_editor_design(),
        viewport.get_previewing(),
        dock.get_open(),
        dock.get_active_tab(),
        width_of("ParametersPanel"),
        width_of("StoneTab"),
    ));
    false
}

/// The Stone tab: the material guess (Set Material), the empty gem data link (add it in the Material Editor),
/// Material Details... and the menu's Material Reference... (the click-through passes deny both:
/// they open a second window, hidden again here), the preview's Preview Color row and its color
/// control, and the Render tab's "This Machine Renders a Share Too" with a remote configured.
/// The preview's color control is found by its element id
/// `preview-color-control` (`stone_tab.slint`), not by a source line number.
pub(super) fn stone_tab(ctx: &mut Ctx<'_>) {
    let what = "stone tab";
    if !launch(ctx, Base::Design, what) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let viewport = ui.global::<ViewportModel>();
    // The identity card with the menu button is the open design's (`design_shown`): the design
    // must own the viewport and no solve may be about to refresh the tab.
    if !design_settled(ctx, what) {
        return;
    }
    if let Err(why) = parameters_stone_open(ctx.app) {
        ctx.expect(false, "coverage-reach", why);
        return;
    }
    pump(400);

    // The menu comes first, on the untouched design: the steps further down write properties
    // and change the design's material, and a refresh after them can take the card away.
    stone_menu(ctx, what, &viewport);
    // The tab is mounted again: that closes the menu and the color control's popup.
    if let Err(why) = parameters_stone_open(ctx.app) {
        ctx.expect(false, "coverage-reach", why);
        return;
    }
    pump(300);
    stone_links(ctx, what, &editor, &viewport);
    choose_color_button(ctx, what, &ui);
    inclusions_none(ctx, what, &ui);
    render_tab_share(ctx, &ui, what);
}

/// The "Material Menu" of the identity card: Material Reference..., New/Edit Material..., and
/// for a preview its Preview Color row, color control and Back to Design.
fn stone_menu(ctx: &mut Ctx<'_>, what: &str, viewport: &ViewportModel<'_>) {
    if press_material_menu(ctx, what) {
        press_reference(ctx, what, Control::named("Material Reference..."));
    }
    end_step(ctx, "Stone tab, Material Reference");
    if press_material_menu(ctx, what)
        && press_for(
            ctx,
            what,
            Control::named("New/Edit Material..."),
            "the Material Editor is open",
            |_| viewport.get_material_editor_open(),
        )
    {
        viewport.set_material_editor_open(false);
        pump(250);
    }
    end_step(ctx, "Stone tab, New/Edit Material");

    // A viewport material that is not the design's is a preview: the menu gains Preview Color,
    // which shows the preview's own color control under the menu.
    viewport.set_viewport_material_linked(false);
    pump(300);
    let preview = Control::element("preview-color-control");
    if press_material_menu(ctx, what)
        && press_for(
            ctx,
            what,
            Control::named("Preview Color").kind("StoneMenuItem"),
            "the preview's color control is on screen",
            |app| !preview.find_all(&app.main_view()).is_empty(),
        )
    {
        let before = ctx.app.main_view().controls().len();
        if press_for(
            ctx,
            what,
            preview,
            "the color control's popup adds controls",
            |app| app.main_view().controls().len() > before,
        ) {
            press_for(
                ctx,
                what,
                Control::named("Back to Design"),
                "the preview ends",
                |_| !viewport.get_previewing(),
            );
        }
    }
    viewport.set_viewport_material_linked(true);
    pump(300);
    end_step(ctx, "Stone tab, preview color");
}

/// The links of the Stone tab: the material guess (Set Material), the gem data link and Material
/// Details....
fn stone_links(
    ctx: &mut Ctx<'_>,
    what: &str,
    editor: &EditorModel<'_>,
    viewport: &ViewportModel<'_>,
) {
    // The inferred-material badge: the properties Rust writes for a design that names none.
    editor.set_material_guess_name("Quartz".into());
    editor.set_material_guess_text("Quartz?".into());
    editor.set_material_guess_applied(false);
    pump(300);
    press_for(
        ctx,
        what,
        Control::named("Set Material").kind("KitButton"),
        "the stone is Quartz",
        |_| {
            harness_support::editor_stone_state()
                .and_then(|(_, name)| name)
                .is_some_and(|name| name == "Quartz")
        },
    );

    // The gem facts of a material without gem data: one line with the link to the editor.
    editor.set_gem_name("Diamond".into());
    editor.set_gem_card_shown(true);
    editor.set_gem_empty(true);
    pump(300);
    if press_for(
        ctx,
        what,
        Control::named("add it in the Material Editor"),
        "the Material Editor is open",
        |_| viewport.get_material_editor_open(),
    ) {
        viewport.set_material_editor_open(false);
        pump(250);
    }
    editor.set_gem_empty(false);
    editor.set_gem_card_shown(true);
    pump(300);
    press_reference(
        ctx,
        what,
        Control::named("Material Details...").kind("KitButton"),
    );
    end_step(ctx, "Stone tab, material links");
}

/// A design on a Custom Color sits on the last Body Color entry; its "Choose Color..." button
/// opens the color editor.
fn choose_color_button(ctx: &mut Ctx<'_>, what: &str, ui: &MainWindow) {
    if let Err(message) = custom_color_on_sapphire(ui) {
        ctx.expect(false, "custom-color", message);
        return;
    }
    ui.global::<BodyColorEditorModel>()
        .invoke_close_requested(ColorEditorHost::StoneTab);
    pump(200);
    scroll_to_control(ctx.app, "ParametersPanel", |label| {
        label == "Choose Color..."
    });
    press_for(
        ctx,
        what,
        Control::named("Choose Color..."),
        "the color editor is inside the Stone tab",
        |app| {
            app.main_view()
                .root
                .query_descendants()
                .match_inherits("StoneTab")
                .find_first()
                .is_some_and(|tab| {
                    tab.query_descendants()
                        .match_inherits("LchEditor")
                        .find_first()
                        .is_some()
                })
        },
    );
    end_step(ctx, "Stone tab, Choose Color");
}

/// A sapphire has inclusion presets; choosing one shows the "None" pill that clears it.
fn inclusions_none(ctx: &mut Ctx<'_>, what: &str, ui: &MainWindow) {
    if let Err(why) = design_with_axis(ui, "sapphire") {
        ctx.expect(false, "coverage-reach", why);
        return;
    }
    if let Err(why) = parameters_stone_open(ctx.app) {
        ctx.expect(false, "coverage-reach", why);
        return;
    }
    pump(200);
    let effects = ui.global::<RenderEffectsModel>();
    effects.invoke_refresh();
    if !ctx.wait_for(
        "a sapphire lists its inclusion presets",
        Duration::from_secs(8),
        || effects.get_inclusion_preset_names().row_count() > 0,
    ) {
        return;
    }
    if let Some(name) = effects.get_inclusion_preset_names().row_data(0) {
        effects.invoke_inclusion_preset_chosen(name);
        pump(200);
    }
    scroll_to_control(ctx.app, "ParametersPanel", |label| label == "None");
    press_for(
        ctx,
        what,
        Control::named("None"),
        "no inclusion preset is chosen",
        |_| effects.get_inclusion_preset().is_empty(),
    );
    end_step(ctx, "Stone tab, Inclusions None");
}

/// The figures card's help popover: opened from `ViewportModel.figures_help_open` and closed by
/// its Close button.
pub(super) fn figures_help(ctx: &mut Ctx<'_>) {
    let what = "figures help";
    if !launch(ctx, Base::Design, what) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    if !design_settled(ctx, what) {
        return;
    }
    edit_tab(ctx.app);
    ui.global::<ViewportModel>().set_figures_help_open(true);
    pump(400);
    let viewport = ui.global::<ViewportModel>();
    press_for(
        ctx,
        what,
        Control::named("Close"),
        "the popover is closed",
        |_| !viewport.get_figures_help_open(),
    );
    end_step(ctx, "Figures help popover, Close");
}

/// The Render tab's Compute card with a remote coordinator configured: "This Machine Renders a
/// Share Too". A coordinator is what a test machine cannot have, so it is written by hand.
fn render_tab_share(ctx: &mut Ctx<'_>, ui: &MainWindow, what: &str) {
    let remote = ui.global::<RemoteWorkerModel>();
    remote.set_configured(true);
    remote.set_availability(RemoteAvailabilityItem {
        configured: true,
        reachable_render_capable: true,
    });
    parameters(ctx.app, 2);
    pump(300);
    let share = "Final-Picture Exports: This Machine Renders a Share Too";
    let shown = |app: &HarnessApp| {
        app.main_view()
            .controls()
            .iter()
            .any(|control| control.label.starts_with(share))
    };
    if !shown(&*ctx.app) {
        // The Compute card is folded.
        press_for(
            ctx,
            what,
            Control::named("Compute"),
            "the Compute card shows the share row",
            shown,
        );
    }
    let settings = ui.global::<SettingsModel>();
    let before = settings.get_contribute_to_final_picture();
    press_for(
        ctx,
        what,
        Control::starting(share),
        "the share choice changes",
        |_| settings.get_contribute_to_final_picture() != before,
    );
    end_step(ctx, "Render tab, final-picture share");
}

/// Preferences with the path cache rows shown. The app's default estimator (exit collection) has
/// no path cache, so `seed_path_cache` hides the rows; the flag is set the way a Branching build
/// sets it, as the Export dialog's path cache states do.
pub(super) fn preferences_path_cache(ctx: &mut Ctx<'_>) {
    let what = "preferences path cache";
    if !launch(ctx, Base::Startup, what) {
        return;
    }
    let prefs = ctx.app.ui().global::<PreferencesModel>();
    prefs.set_dialog_open(true);
    pump(250);
    prefs.set_path_cache_available(true);
    pump(300);
    // The rows sit in the middle of the dialog's list, which shows about 500 px at a time: each
    // is scrolled to before it is pressed.
    let switch = "Speed Up Still Views With a Path Cache";
    scroll_to_control(ctx.app, PREFERENCES, |label| label.starts_with(switch));
    let ui = ctx.app.ui().clone_strong();
    let prefs = ui.global::<PreferencesModel>();
    let before = prefs.get_path_cache_viewport();
    press_for(
        ctx,
        what,
        Control::starting(switch),
        "the path cache choice changes",
        |_| prefs.get_path_cache_viewport() != before,
    );
    let limit = "Path Cache Disk Limit in Gigabytes";
    scroll_to_control(ctx.app, PREFERENCES, |label| label == limit);
    touch(ctx, what, limit);
    scroll_to_control(ctx.app, PREFERENCES, |text| text == "Open Folder");
    let folder = prefs.get_path_cache_dir();
    ctx.expect(
        !folder.is_empty(),
        "coverage-reach",
        "preferences path cache: no path cache folder is shown",
    );
    press_opens(ctx, what, Control::named("Open Folder"), &folder);
    scroll_to_control(ctx.app, PREFERENCES, |text| text == "Clear Path Cache");
    if press_for(
        ctx,
        what,
        Control::named("Clear Path Cache"),
        "the clear question is open",
        |app| {
            !Control::named("Clear")
                .inside_component("ConfirmActionDialog")
                .find_all(&app.main_view())
                .is_empty()
        },
    ) {
        press_for(
            ctx,
            what,
            Control::named("Clear").inside_component("ConfirmActionDialog"),
            "the path cache status is told",
            |_| !prefs.get_path_cache_status().is_empty(),
        );
    }
    end_step(ctx, "Preferences, path cache rows");
}

/// The Faceting Machine section of Preferences with the mast to the side and a custom sweep: the
/// Mast Position slider and the two sweep radius sliders show only then, and the section is
/// taller than the dialog's list, so each slider is scrolled to before it is touched.
pub(super) fn preferences_machine(ctx: &mut Ctx<'_>) {
    let what = "preferences faceting machine";
    if !launch(ctx, Base::Startup, what) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    ui.global::<PreferencesModel>().set_dialog_open(true);
    pump(250);
    let machine = ui.global::<FacetingMachineModel>();
    machine.set_mast_distance_mm(30.0);
    machine.invoke_value_changed();
    machine.invoke_sweep_preset_chosen(3);
    pump(300);
    for label in [
        "Mast Position in Millimeters",
        "Sweep Inner Radius in Millimeters",
        "Sweep Outer Radius in Millimeters",
    ] {
        scroll_to_control(ctx.app, PREFERENCES, |text| text == label);
        touch(ctx, what, label);
    }
    end_step(ctx, "Preferences, faceting machine sliders");
}

/// The Remote Coordinator dialog's pairing link: Review is enabled once the field holds text. The
/// text is no pairing link, so nothing is offered and nothing connects.
pub(super) fn remote_pairing(ctx: &mut Ctx<'_>) {
    let what = "remote pairing link";
    if !launch(ctx, Base::Startup, what) {
        return;
    }
    let remote = ctx.app.ui().global::<RemoteWorkerModel>();
    remote.invoke_open_dialog();
    pump(300);
    if let Err(why) = type_text(ctx.app, "Pairing Link", "harness-not-a-pairing-link") {
        ctx.expect(false, "coverage-reach", format!("{what}: {why}"));
    }
    pump(200);
    let ui = ctx.app.ui().clone_strong();
    let pairing = ui.global::<RemoteWorkerModel>();
    press_for(
        ctx,
        what,
        Control::named("Review"),
        "the link is refused in the form",
        |_| !pairing.get_pair_error().is_empty() && pairing.get_pair_stage() == 0,
    );
    pairing.invoke_cancel_pairing();
    end_step(ctx, "Remote Coordinator, pairing link");
}
