//! Secondary-window states of the Color Pattern window and the Material Reference window.
//!
//! Proves: in each state every enabled control of the window is pressed once and every field
//! touched (the overlay engine with `smoke::COMMON_DENY`), without a panic, an unexpected file
//! dialog or an error toast, so that a control added to one of the two windows is a finding
//! until a state shows it.
//!
//! A state that needs stored data relaunches the app inside its preparation (`relaunch: false`).

use super::{
    super::{
        Piece,
        editor::{Card, try_template},
        existing_install,
        pattern_layers::layer_id,
    },
    common::give_material,
    overlay_states::deny,
    overlays,
    windows_reach::{WindowScope, press_to_show, run_window_scoped},
};
use crate::support::{
    Ctx, HarnessApp, Profile, SecondaryWindow, SettingsSeed,
    app::pump,
    effects::Credit,
    driving, library_designs, reach, relaunch_on_designs,
    smoke::{DenyMatch, DenyRule},
};
use pleochroma_cut::{
    ColorPatternModel, ColorPatternWindow, DesignRow, DesignsState, EditorModel, HelpModel,
    MaterialReferenceModel, MaterialReferenceWindow, PreferencesModel,
    harness_routes::control::Control, harness_support,
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The Color Pattern window.
const PATTERN: SecondaryWindow = SecondaryWindow::ColorPattern;
/// The Material Reference window.
const REFERENCE: SecondaryWindow = SecondaryWindow::MaterialReference;
/// The user's own material of the states that need one.
const OWN: &str = "Harness Melon";
/// How long a state may take to appear.
const SHOWN: Duration = Duration::from_secs(10);

/// What the passes over the Color Pattern window never press.
const DENY_PATTERN: &[DenyRule] = &[deny(
    DenyMatch::Contains,
    "save to material",
    "needs a stored material; the scenario color_pattern_is_saved_to_its_material presses it",
)];

/// What the passes over the Material Reference never press.
const DENY_REFERENCE: &[DenyRule] = &[deny(
    DenyMatch::Exact,
    "compute",
    "long job: starts the RI range batch over the whole library",
)];

/// Builds one state; the profile and the settings are for a state that relaunches by itself.
type Prepare = fn(&mut HarnessApp, &Profile, &SettingsSeed) -> Result<(), String>;

/// One state of a window.
#[derive(Clone, Copy)]
struct State {
    label: &'static str,
    /// False when `prepare` launches the app itself.
    relaunch: bool,
    prepare: Prepare,
    scope: WindowScope,
}

impl State {
    const fn inside(mut self, component: &'static str) -> Self {
        self.scope = WindowScope::Component(component);
        self
    }

    const fn menu(mut self, title: &'static str) -> Self {
        self.scope = WindowScope::Menu(title);
        self
    }
}

const fn state(label: &'static str, prepare: Prepare) -> State {
    State {
        label,
        relaunch: true,
        prepare,
        scope: WindowScope::Window,
    }
}

const fn relaunching(label: &'static str, prepare: Prepare) -> State {
    State {
        label,
        relaunch: false,
        prepare,
        scope: WindowScope::Window,
    }
}

/// The states of the Color Pattern window.
const PATTERN_STATES: [State; 9] = [
    state("settings, Advanced", settings_advanced),
    state("settings, custom axis", custom_axis),
    state("settings, Simple", settings_simple),
    state("Start From gallery", gallery).inside("PatternGallery"),
    relaunching("unreadable preset, question", unreadable_preset).inside("PatternGallery"),
    state("color picker", color_picker).inside("PatternPicker"),
    state("Add menu", add_menu).menu("Add a Layer"),
    state("layer menu", layer_menu).menu("Layer Menu"),
    state("discard question", discard_question),
];

/// The states of the Material Reference window.
const REFERENCE_STATES: [State; 5] = [
    state("table", table),
    relaunching("table, own material", table_own_material),
    state("details, variant selected", details_variant),
    relaunching("details, no RI ranges yet", details_without_ranges),
    relaunching("details, designs that work here", details_with_designs),
];

/// The pieces of this file: one `window:color-pattern:<state>` and one
/// `window:material-reference:<state>` piece per state.
pub fn pieces() -> Vec<Piece> {
    let pattern = PATTERN_STATES
        .into_iter()
        .map(|state| piece("color-pattern", PATTERN, DENY_PATTERN, state));
    let reference = REFERENCE_STATES
        .into_iter()
        .map(|state| piece("material-reference", REFERENCE, DENY_REFERENCE, state));
    pattern.chain(reference).chain([
        Piece::new("window:color-pattern:renaming a layer", existing_install, rename_layer_pass),
        Piece::new("material_reference_manual_and_variant_buttons", existing_install, manual_and_variant_buttons),
    ]).collect()
}

fn piece(
    window: &str,
    which: SecondaryWindow,
    deny_rules: &'static [DenyRule],
    state: State,
) -> Piece {
    Piece::new(
        format!("window:{window}:{}", state.label),
        existing_install,
        move |ctx: &mut Ctx<'_>| pass(ctx, which, deny_rules, state),
    )
}

fn pass(ctx: &mut Ctx<'_>, which: SecondaryWindow, deny_rules: &'static [DenyRule], state: State) {
    let profile: &Profile = ctx.profile;
    let seed = ctx.seed.clone();
    let mut prepare = |app: &mut HarnessApp| (state.prepare)(app, profile, &seed);
    run_window_scoped(
        ctx,
        which,
        state.label,
        state.relaunch,
        deny_rules,
        state.scope,
        &mut prepare,
    );
}

fn interface(app: &HarnessApp, simple: bool) {
    let prefs = app.ui().global::<PreferencesModel>();
    prefs.set_simple_mode(simple);
    prefs.invoke_simple_mode_changed(simple);
    pump(250);
}

fn brilliant_design(app: &HarnessApp) -> Result<(), String> {
    try_template(app, Card::First)
        .map_err(|why| format!("no design could be created from a template: {why}"))
}

/// Opens the Color Pattern window on the seeded pattern.
fn pattern_window(app: &HarnessApp) -> Result<ColorPatternWindow, String> {
    harness_support::open_color_pattern_window(app.ui());
    if !overlays::wait_open(PATTERN) {
        return Err("the Color Pattern window did not open".to_owned());
    }
    pump(300);
    harness_support::color_pattern_window()
        .ok_or_else(|| "the Color Pattern window is not there".to_owned())
}

/// Selects the layer of `row` in the list, the top layer being row 0.
fn select_row(window: &ColorPatternWindow, row: usize) {
    let model = window.global::<ColorPatternModel>();
    model.invoke_select_layer(layer_id(&model, row));
    pump(300);
}

fn settings_advanced(
    app: &mut HarnessApp,
    _: &Profile,
    _: &SettingsSeed,
) -> Result<(), String> {
    interface(app, false);
    brilliant_design(app)?;
    let window = pattern_window(app)?;
    let model = window.global::<ColorPatternModel>();
    let axis = i32::from(model.get_axis_index() == 0);
    if model.get_axis_options().row_count() < 2 {
        return Err("the pattern offers no other axis".to_owned());
    }
    model.invoke_axis_changed(axis);
    reach("the changed pattern axis", SHOWN, || {
        model.get_axis_index() == axis && model.get_can_undo()
    })?;
    let relative = model.get_scales_with_stone();
    model.invoke_scale_mode_changed(!relative);
    reach("the changed scale mode", SHOWN, || model.get_scales_with_stone() != relative)?;
    model.invoke_undo();
    select_row(&window, model.get_zone_rows().row_count().saturating_sub(1));
    reach("Undo restores the scale mode and keeps the separate axis edit", SHOWN, || {
        model.get_axis_index() == axis
            && model.get_scales_with_stone() == relative
            && model.get_can_undo() && model.get_can_redo()
    })
}

fn custom_axis(app: &mut HarnessApp, _: &Profile, _: &SettingsSeed) -> Result<(), String> {
    interface(app, false);
    let window = pattern_window(app)?;
    select_row(&window, 0);
    let model = window.global::<ColorPatternModel>();
    model.invoke_axis_changed(3);
    reach("the Custom axis", SHOWN, || model.get_axis_index() == 3)
}

fn settings_simple(app: &mut HarnessApp, _: &Profile, _: &SettingsSeed) -> Result<(), String> {
    interface(app, true);
    let window = pattern_window(app)?;
    let model = window.global::<ColorPatternModel>();
    reach("the Simple interface", SHOWN, || !model.get_show_advanced())
}

fn gallery(app: &mut HarnessApp, _: &Profile, _: &SettingsSeed) -> Result<(), String> {
    let window = pattern_window(app)?;
    let model = window.global::<ColorPatternModel>();
    model.invoke_open_gallery();
    pump(200);
    model.invoke_save_preset();
    reach("the gallery with the name field", SHOWN, || {
        model.get_gallery_open() && model.get_preset_naming()
    })
}

fn unreadable_preset(
    app: &mut HarnessApp,
    profile: &Profile,
    seed: &SettingsSeed,
) -> Result<(), String> {
    app.relaunch_with(profile, seed, |_| {
        harness_support::seed_color_pattern_presets()
    })?;
    let window = pattern_window(app)?;
    let model = window.global::<ColorPatternModel>();
    model.invoke_open_gallery();
    pump(300);
    model.invoke_preset_delete("Broken".into());
    reach("the question about the preset", SHOWN, || {
        !model.get_preset_delete_prompt().is_empty()
    })
}

fn color_picker(app: &mut HarnessApp, _: &Profile, _: &SettingsSeed) -> Result<(), String> {
    let window = pattern_window(app)?;
    select_row(&window, 0);
    let model = window.global::<ColorPatternModel>();
    let slot = model
        .get_color_tiles()
        .row_data(0)
        .map(|tile| tile.slot)
        .ok_or("the selected layer offers no color tile")?;
    model.invoke_open_picker(slot);
    reach("the color picker", SHOWN, || model.get_picker_open())
}

fn add_menu(app: &mut HarnessApp, _: &Profile, _: &SettingsSeed) -> Result<(), String> {
    let window = pattern_window(app)?;
    let shape = window
        .global::<ColorPatternModel>()
        .get_shape_options()
        .row_data(0)
        .ok_or("the pattern offers no shape")?;
    press_to_show(app, PATTERN, Control::named("Add"), &shape)
}

/// Adds layers until three lie above the base.
fn three_layers(window: &ColorPatternWindow) {
    let model = window.global::<ColorPatternModel>();
    for _ in 0..3 {
        if model.get_zone_rows().row_count() >= 4 {
            break;
        }
        model.invoke_add_zone(1);
        pump(200);
    }
}

/// Opens the menu of the second layer, where every entry is enabled.
fn open_second_layer_menu() -> Result<(), String> {
    overlays::grow(PATTERN);
    let view = overlays::secondary_view(PATTERN).ok_or("the Color Pattern window is not there")?;
    let button = view
        .by_label("Layer menu")
        .into_iter()
        .filter(|element| element.accessible_role() == Some(AccessibleRole::Button))
        .nth(1)
        .ok_or("there is no second \"Layer menu\" button")?;
    let credit = Credit::pressed(&view.root, &button);
    button.invoke_accessible_default_action();
    let shown = reach("the layer menu", SHOWN, || {
        overlays::secondary_view(PATTERN).is_some_and(|view| view.has("Move Down"))
    });
    credit.judge(shown.is_ok());
    shown
}

fn layer_menu(app: &mut HarnessApp, _: &Profile, _: &SettingsSeed) -> Result<(), String> {
    let window = pattern_window(app)?;
    three_layers(&window);
    open_second_layer_menu()
}

fn rename_layer_pass(ctx: &mut Ctx<'_>) {
    if let Err(why) = renaming_a_layer(ctx.app) {
        ctx.expect(false, "pattern-layer-name", why);
    }
    ctx.check_health("renaming a Color Pattern layer");
}

fn renaming_a_layer(app: &HarnessApp) -> Result<(), String> {
    const DRAFT: &str = "Uncommitted second layer name";
    let window = pattern_window(app)?;
    three_layers(&window);
    overlays::grow(PATTERN);
    let model = window.global::<ColorPatternModel>();
    let layer = model.get_zone_rows().row_data(1).ok_or("the second layer is missing")?;
    let card = format!("{}: {}", layer.title, layer.name);
    let menu = Control::named("Layer menu").inside_labelled(&card).in_window(PATTERN);
    let opened = driving::press(app, menu)?;
    let rename = Control::named("Rename").inside_labelled("Layer Menu").in_window(PATTERN);
    let shown = reach("the second layer's menu offers Rename", SHOWN, || {
        overlays::secondary_view(PATTERN).is_some_and(|view| !rename.find_all(&view).is_empty())
    });
    opened.judge(shown.is_ok());
    shown?;

    let renamed = driving::press(app, rename)?.drives("ColorPatternModel.start_rename");
    let field = Control::named("Layer Name").inside_labelled(&card).in_window(PATTERN);
    let ready = reach("the second layer owns the focused name field", SHOWN, || {
        model.get_rename_id() == layer.id && driving::field_text(app, field).as_deref() == Some(layer.name.as_str())
            && overlays::secondary_view(PATTERN).is_some_and(|view| {
                view.by_label("Layer Name").iter().any(|entry| harness_support::focus_is_in(window.window(), entry))
            })
    });
    renamed.judge(ready.is_ok());
    ready?;
    let typed = driving::type_into(app, field, DRAFT)?;
    let draft = model.get_rename_id() == layer.id && model.get_rename_text() == DRAFT;
    typed.judge(draft);
    if !draft {
        return Err("typing did not leave the draft on the second layer".to_owned());
    }
    driving::stroke(window.window(), slint::platform::Key::Escape);
    reach("Escape drops the draft and keeps the original second layer", SHOWN, || {
        model.get_rename_id() < 0 && driving::field_text(app, field).is_none()
            && model.get_zone_rows().row_data(1).is_some_and(|row| row.id == layer.id && row.name == layer.name)
    })
}

fn discard_question(app: &mut HarnessApp, _: &Profile, _: &SettingsSeed) -> Result<(), String> {
    let window = pattern_window(app)?;
    let model = window.global::<ColorPatternModel>();
    model.invoke_add_zone(1);
    pump(200);
    model.invoke_cancel();
    reach("the discard question", SHOWN, || model.get_confirm_discard())
}

/// Opens the Material Reference on `material`.
fn reference_window(app: &HarnessApp, material: &str) -> Result<MaterialReferenceWindow, String> {
    app.ui()
        .global::<EditorModel>()
        .invoke_open_material_reference(material.into());
    reach("the Material Reference window", SHOWN, || {
        harness_support::material_reference_window().is_some()
    })?;
    pump(300);
    harness_support::material_reference_window()
        .ok_or_else(|| "the Material Reference window is not there".to_owned())
}

/// Waits until the window shows the control `label`.
fn shows(label: &str) -> Result<(), String> {
    overlays::grow(REFERENCE);
    reach(&format!("{label:?}"), SHOWN, || {
        overlays::secondary_view(REFERENCE).is_some_and(|view| view.has(label))
    })
}

/// The details page of the chosen material.
fn details(window: &MaterialReferenceWindow) {
    let model = window.global::<MaterialReferenceModel>();
    model.invoke_row_opened(model.get_selected());
    pump(400);
}

fn table(app: &mut HarnessApp, _: &Profile, _: &SettingsSeed) -> Result<(), String> {
    brilliant_design(app)?;
    reference_window(app, "Diamond")?;
    shows("Duplicate as Custom...")
}

fn table_own_material(
    app: &mut HarnessApp,
    profile: &Profile,
    seed: &SettingsSeed,
) -> Result<(), String> {
    app.relaunch_with(profile, seed, |_| {
        harness_support::seed_patterned_material(OWN)
    })?;
    reference_window(app, OWN)?;
    shows("Edit Material...")
}

fn details_variant(app: &mut HarnessApp, _: &Profile, _: &SettingsSeed) -> Result<(), String> {
    let window = sapphire_reference(app)?;
    let _ = second_sapphire_variant(&window)?;
    shows("Use for Design")
}

fn sapphire_reference(app: &HarnessApp) -> Result<MaterialReferenceWindow, String> {
    interface(app, false);
    brilliant_design(app)?;
    give_material(app.ui(), "Sapphire")?;
    let window = reference_window(app, "Sapphire")?;
    let model = window.global::<MaterialReferenceModel>();
    // The table refresh and requested selection arrive independently.
    reach("the table is on the built-in Sapphire row", SHOWN, || {
        model.get_page() == 0
            && usize::try_from(model.get_selected()).ok()
                .and_then(|index| model.get_rows().row_data(index))
                .is_some_and(|row| row.name.as_str() == "Sapphire" && row.tag.as_str() != "Mine")
    })?;
    Ok(window)
}

fn second_sapphire_variant(window: &MaterialReferenceWindow) -> Result<slint::SharedString, String> {
    let model = window.global::<MaterialReferenceModel>();
    model.invoke_row_opened(model.get_selected());
    reach("the Sapphire details have two color variants", SHOWN, || {
        model.get_page() == 1 && model.get_header().name.as_str() == "Sapphire"
            && model.get_variant_rows().row_count() > 1
    })?;
    let key = model.get_variant_rows().row_data(1)
        .filter(|row| !row.key.is_empty())
        .ok_or("the second Sapphire color variant has no key")?.key;
    model.invoke_variant_selected(key.clone());
    reach("Sapphire's second color is the selected variant", SHOWN, || {
        model.get_page() == 1 && model.get_header().name.as_str() == "Sapphire"
            && model.get_selected_variant() == key
    })?;
    Ok(key)
}

/// Each page's own Manual opens the materials chapter, then the variant button applies its key.
fn manual_and_variant_buttons(ctx: &mut Ctx<'_>) {
    if let Err(why) = check_reference_buttons(ctx.app) {
        ctx.expect(false, "reference-manual-and-variant-buttons", why);
    }
    ctx.check_health("Material Reference manual and variant buttons");
}

fn check_reference_buttons(app: &HarnessApp) -> Result<(), String> {
    let window = sapphire_reference(app)?;
    open_material_manual(app, "ReferencePage")?;
    let variant = second_sapphire_variant(&window)?;
    open_material_manual(app, "DetailPage")?;
    let before = harness_support::editor_design().ok_or("the editor has no design to color")?;
    if before.material.name.as_deref() != Some("Sapphire")
        || before.material.color_variant_override.is_some()
    {
        return Err("the Sapphire design must start with its own color".to_owned());
    }
    let control = Control::named("Use for Design").in_window(REFERENCE).inside_component("VariantsCard");
    driving::scroll_to(app, "DetailPage", control)?;
    let credit = driving::press(app, control)?;
    let applied = reach("the open Sapphire design holds the chosen color variant", SHOWN, || {
        harness_support::editor_design().is_some_and(|design| {
            design.material.name.as_deref() == Some("Sapphire")
                && design.material.color_variant_override.as_ref()
                    .is_some_and(|color| color.key.as_str() == variant.as_str())
        })
    });
    credit.judge(applied.is_ok());
    applied
}

fn open_material_manual(app: &HarnessApp, page: &str) -> Result<(), String> {
    let button = Control::named("Help: Open the manual page on materials and the Material Reference")
        .in_window(REFERENCE).inside_component(page);
    let credit = driving::press(app, button)?;
    let shown = reach("the manual is on its materials chapter", SHOWN, || {
        harness_support::help_window().is_some_and(|help| {
            help.window().is_visible() && help.global::<HelpModel>().get_nav().iter().any(|row| {
                row.current && row.topic.as_str() == "06-materials-and-refractive-index"
            })
        })
    });
    credit.judge(shown.is_ok());
    shown?;
    let help = harness_support::help_window().ok_or("the manual was lost")?;
    help.global::<HelpModel>().invoke_close_window();
    reach("the manual hides before returning to Material Reference", SHOWN, || {
        !help.window().is_visible()
    })
}

/// The details page of a material over a library that has no RI range yet.
fn page_without_ranges(
    app: &mut HarnessApp,
    profile: &Profile,
    seed: &SettingsSeed,
) -> Result<MaterialReferenceWindow, String> {
    relaunch_on_designs(app, profile, seed, &library_designs())?;
    let window = reference_window(app, "Diamond")?;
    details(&window);
    shows("Compute RI Ranges...")?;
    Ok(window)
}

fn details_without_ranges(
    app: &mut HarnessApp,
    profile: &Profile,
    seed: &SettingsSeed,
) -> Result<(), String> {
    page_without_ranges(app, profile, seed).map(|_| ())
}

/// The ranges take a long batch, so the list of the designs is set directly.
fn details_with_designs(
    app: &mut HarnessApp,
    profile: &Profile,
    seed: &SettingsSeed,
) -> Result<(), String> {
    let window = page_without_ranges(app, profile, seed)?;
    let model = window.global::<MaterialReferenceModel>();
    let rows: Vec<DesignRow> = [(1, "Harness design A"), (2, "Harness design B")]
        .into_iter()
        .map(|(id, title)| DesignRow {
            id,
            title: title.into(),
            range: "RI 1.63 and up (estimate)".into(),
        })
        .collect();
    model.set_design_rows(ModelRc::new(VecModel::from(rows)));
    model.set_design_state(DesignsState::List);
    pump(300);
    shows("Harness design A")
}
