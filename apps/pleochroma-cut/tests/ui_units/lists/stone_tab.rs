//! The chips of the Stone tab's Color Zoning card keep the keyboard, and each folding card of
//! the tab opens by its own bit.

mod job_view;
mod material_fields;

use crate::drafts::answer_drafts;
use pleochroma_cut_ui_units::{
    AccessibleRole, BodyColorEditorModel, Calls, ColorEditorHost,
    EditorModel, GuideAllow, GuideModel, GuideStepData, ParametersModel, PhysicscolorModel,
    PreferencesModel, RenderEffectsModel, StoneTabUnit, ViewportModel,
    Zoning, click, exists, find,
    focus_path, keyboard_is_held, keys, on_ui_thread, pump,
};
use slint::{Color, ComponentHandle, ModelRc, SharedString, VecModel};
use uiprobe::ElementRoot;

const RI_FIELD: &str = "Refractive Index Override";

fn strings(items: &[&str]) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        items.iter().copied().map(SharedString::from).collect::<Vec<_>>(),
    ))
}

/// Mounts the tab on an open design with a list of materials and of body colors. The caller
/// unmounted the tab first, so that its handlers are set before the tab reads them.
fn show_design(ui: &StoneTabUnit) {
    let editor = ui.global::<EditorModel>();
    editor.set_enabled(true);
    editor.set_has_design(true);
    let viewport = ui.global::<ViewportModel>();
    viewport.set_view_owner(1);
    viewport.set_shows_editor_design(true);
    editor.set_material_combo_options(strings(&[
        "(none)",
        "Quartz",
        "Sapphire",
        "Custom RI...",
    ]));
    let colors = ["Material Default", "Blue", "Custom..."];
    editor.set_body_color_options(strings(&colors));
    editor.set_body_color_tips(strings(&colors));
    editor.set_body_color_swatches(ModelRc::new(VecModel::from(vec![Color::default(); 3])));
    editor.set_body_color_index(0);
    ui.set_mounted(true);
    pump(0);
}

/// Opens and closes the color editor as Rust does.
fn answer_color_editor(ui: &StoneTabUnit) {
    let model = ui.global::<BodyColorEditorModel>();
    let weak = ui.as_weak();
    model.on_open_requested(move |host| {
        if let Some(ui) = weak.upgrade() {
            ui.global::<BodyColorEditorModel>().set_open_host(host);
        }
    });
    let weak = ui.as_weak();
    model.on_close_requested(move |_| {
        if let Some(ui) = weak.upgrade() {
            ui.global::<BodyColorEditorModel>()
                .set_open_host(ColorEditorHost::None);
        }
    });
}

fn tile_checked(ui: &StoneTabUnit, label: &str) -> Option<bool> {
    find(ui, AccessibleRole::RadioButton, label).accessible_checked()
}

#[test]
fn the_custom_tile_is_lit_by_the_open_editor_only() {
    on_ui_thread(|| {
        let ui = StoneTabUnit::new().expect("the unit is built");
        ui.set_mounted(false);
        answer_color_editor(&ui);
        let picked = Calls::<i32>::default();
        let editor = ui.global::<EditorModel>();
        editor.on_body_color_picked(picked.sink());
        show_design(&ui);
        let click_tile = |label: &str| {
            click(&find(&ui, AccessibleRole::RadioButton, label));
            pump(0);
        };

        click_tile("Custom...");
        assert_eq!(tile_checked(&ui, "Custom..."), Some(true));
        assert_eq!(tile_checked(&ui, "Material Default"), Some(false));
        assert_eq!(picked.take(), Vec::<i32>::new());

        click(&find(&ui, AccessibleRole::Button, "Cancel"));
        pump(0);
        assert_eq!(tile_checked(&ui, "Material Default"), Some(true));
        assert!(!exists(&ui, "Choose Color..."));
        assert_eq!(editor.get_body_color_index(), 0);

        click_tile("Custom...");
        ui.set_mounted(false);
        ui.global::<BodyColorEditorModel>()
            .set_open_host(ColorEditorHost::None);
        ui.set_mounted(true);
        pump(0);
        assert_eq!(tile_checked(&ui, "Material Default"), Some(true));
        assert!(!exists(&ui, "Choose Color..."));
        assert_eq!(editor.get_body_color_index(), 0);

        click_tile("Blue");
        assert_eq!(picked.take(), [1]);
        assert_eq!(editor.get_body_color_index(), 0);
        assert_eq!(tile_checked(&ui, "Material Default"), Some(true));

        editor.set_body_color_index(1);
        pump(0);
        assert_eq!(tile_checked(&ui, "Blue"), Some(true));
    });
}

/// Whether the guide's step leaves the design's settings alone, as the lock of a running guide.
fn set_locked(ui: &StoneTabUnit, locked: bool) {
    let guide = ui.global::<GuideModel>();
    guide.set_steps(ModelRc::new(VecModel::from(vec![GuideStepData {
        allow: GuideAllow {
            design_settings: false,
            ..GuideAllow::default()
        },
        ..GuideStepData::default()
    }])));
    guide.set_open(locked);
    pump(0);
}

/// Whether the control is on, and what a screen reader hears after its label.
fn state_of(ui: &StoneTabUnit, role: AccessibleRole, label: &str) -> (Option<bool>, String) {
    let control = find(ui, role, label);
    (
        control.accessible_enabled(),
        control
            .accessible_description()
            .map_or_default(|text| text.to_string()),
    )
}

/// Fails when the control is on, or says something else than `reason`.
#[track_caller]
fn assert_greyed(ui: &StoneTabUnit, role: AccessibleRole, label: &str, reason: &str) {
    assert_eq!(
        state_of(ui, role, label),
        (Some(false), reason.to_owned()),
        "{label}"
    );
}

/// The buttons of the Color Pattern card name what stands in their way: the open window, a
/// running match, and a stone that has no pattern.
fn assert_pattern_reasons(ui: &StoneTabUnit) {
    let zoning = ui.global::<Zoning>();
    zoning.set_pattern_editor_open(true);
    pump(0);
    assert_greyed(
        ui,
        AccessibleRole::Button,
        "Color Pattern...",
        "Close the Color Pattern window first.",
    );
    zoning.set_pattern_editor_open(false);
    zoning.set_typical_pattern_busy(true);
    pump(0);
    assert_greyed(
        ui,
        AccessibleRole::Button,
        "Bands",
        "The pattern is being matched to this stone.",
    );
    zoning.set_typical_pattern_busy(false);
    zoning.set_stone_pattern_enabled(false);
    zoning.set_stone_pattern_hint("Give the stone a material first.".into());
    pump(0);
    assert_greyed(
        ui,
        AccessibleRole::Button,
        "Color Pattern...",
        "Give the stone a material first.",
    );
}

#[test]
fn a_locked_stone_tab_says_why() {
    const PHYSICAL: &str =
        "A color override is set and replaces this material's physical color. ";
    on_ui_thread(|| {
        let ui = StoneTabUnit::new().expect("the unit is built");
        ui.set_mounted(false);
        ui.global::<PreferencesModel>().set_simple_mode(false);
        ui.global::<PhysicscolorModel>().set_ui_enabled(true);
        let zoning = ui.global::<Zoning>();
        zoning.set_stone_pattern_enabled(true);
        zoning.set_typical_pattern_labels(ModelRc::new(VecModel::from(vec![
            SharedString::from("Bands"),
        ])));
        zoning.set_typical_pattern_index(-1);
        let _drafts = answer_drafts(&ui);
        show_design(&ui);
        click(&find(
            &ui,
            AccessibleRole::Button,
            "Effective Refractive Index not known",
        ));
        click(&find(&ui, AccessibleRole::Button, "Material Menu"));
        pump(0);
        let editor = ui.global::<EditorModel>();
        let locked = ui.global::<GuideModel>().get_locked_hint().to_string();

        set_locked(&ui, true);
        for (role, label) in [
            (AccessibleRole::Combobox, "Material"),
            (AccessibleRole::Combobox, "Preview as Another Material"),
            (AccessibleRole::RadioButton, "Material Default"),
            (AccessibleRole::RadioButton, "Blue"),
            (AccessibleRole::TextInput, RI_FIELD),
            (AccessibleRole::TextInput, "Girdle Width in Millimeters"),
            (AccessibleRole::Button, "New/Edit Material..."),
            (AccessibleRole::Button, "Color Pattern..."),
            (AccessibleRole::Button, "Bands"),
        ] {
            assert_greyed(&ui, role, label, &locked);
        }

        set_locked(&ui, false);
        editor.set_design_material_is_zoned(true);
        pump(0);
        let zone = "This material's color comes from its zones. Use Color Pattern below to change this stone's zones.";
        assert_greyed(&ui, AccessibleRole::RadioButton, "Material Default", zone);
        assert_greyed(&ui, AccessibleRole::RadioButton, "Blue", zone);
        assert!(exists(&ui, zone));
        assert_eq!(
            state_of(&ui, AccessibleRole::Combobox, "Material"),
            (
                Some(true),
                "The design's material. Changing it applies at once and can be undone.".to_owned()
            )
        );

        editor.set_design_material_is_zoned(false);
        editor.set_design_material_is_physics(true);
        editor.set_physics_override_conflict(true);
        pump(0);
        let choose = format!("{PHYSICAL}Choose \"Default\" in the color tiles to restore it.");
        assert_ne!(
            state_of(&ui, AccessibleRole::RadioButton, "Material Default").0,
            Some(false)
        );
        assert_greyed(&ui, AccessibleRole::RadioButton, "Blue", &choose);
        set_locked(&ui, true);
        assert_greyed(&ui, AccessibleRole::RadioButton, "Blue", &locked);
        assert!(exists(&ui, &format!("{PHYSICAL}{locked}")));
        let unlock = ui
            .root_element()
            .query_descendants()
            .find_all()
            .iter()
            .flat_map(|element| [element.accessible_label(), element.accessible_description()])
            .flatten()
            .any(|text| text.contains("Unlock"));
        assert!(!unlock);

        set_locked(&ui, false);
        editor.set_design_material_is_physics(false);
        editor.set_physics_override_conflict(false);
        assert_pattern_reasons(&ui);
    });
}

#[test]
fn the_menu_tooltip_follows_the_interface() {
    on_ui_thread(|| {
        let ui = StoneTabUnit::new().expect("the unit is built");
        ui.set_mounted(false);
        let preferences = ui.global::<PreferencesModel>();
        preferences.set_simple_mode(false);
        show_design(&ui);
        click(&find(&ui, AccessibleRole::Button, "Material Menu"));
        pump(0);
        for (simple, start) in [
            (false, "RI Override, New/Edit Material"),
            (true, "New/Edit Material"),
        ] {
            preferences.set_simple_mode(simple);
            pump(0);
            let (_, said) = state_of(&ui, AccessibleRole::Button, "Material Menu");
            assert!(said.starts_with(start), "{said}");
            assert_eq!(exists(&ui, "RI Override"), !simple);
        }
    });
}

/// The labels of the two chips, in a list of its own.
fn chips() -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(vec![
        SharedString::from("Hexagonal Banding"),
        SharedString::from("Parti Color"),
    ]))
}

/// Presses Tab until Space on a chip asks for a typical zoning; answers what it asked for.
fn walk_to_a_typical_chip(ui: &StoneTabUnit, applied: &Calls<i32>) -> Vec<i32> {
    for _ in 0..200 {
        keys(ui, "Tab");
        if focus_path(ui).iter().any(|name| name == "ChipToggle::press") {
            keys(ui, "Space");
            let asked = applied.take();
            if !asked.is_empty() {
                return asked;
            }
        }
    }
    Vec::new()
}

/// Whether the card header called `title` says it is open.
fn expanded(ui: &StoneTabUnit, title: &str) -> Option<bool> {
    find(ui, AccessibleRole::Button, title).accessible_expanded()
}

/// Mounts the tab again with `mask`, which it reads when it mounts.
fn remount(ui: &StoneTabUnit, mask: i32) {
    ui.set_mounted(false);
    pump(0);
    ui.global::<ParametersModel>().set_stone_folds(mask);
    ui.set_mounted(true);
    pump(0);
}

/// The link to the gem data is live in the design's card, greyed while a guide locks the
/// design, and not there in the card of a library design.
#[test]
fn the_gem_data_link_is_a_link_only_where_it_works() {
    const LINK: &str = "add it in the Material Editor";

    on_ui_thread(|| {
        let ui = StoneTabUnit::new().expect("the unit is built");
        let editor = ui.global::<EditorModel>();
        editor.set_has_design(true);
        editor.set_enabled(true);
        editor.set_gem_empty(true);
        editor.set_gem_card_shown(true);
        let viewport = ui.global::<ViewportModel>();
        viewport.set_view_owner(1);
        // The editor reads its values each time it is opened, and opens when they are read.
        let opened = Calls::<()>::default();
        let sink = opened.sink();
        viewport.on_open_material_editor_on(move |_, _, _, _| sink(()));
        pump(0);

        assert!(exists(&ui, "No gem data yet \u{2014}"));
        let reached = (0..200).any(|_| {
            keys(&ui, "Tab");
            focus_path(&ui).iter().any(|name| name.contains("TextLink"))
        });
        assert!(reached, "{:?}", focus_path(&ui));
        keys(&ui, "Space");
        assert_eq!(opened.take().len(), 1);

        let guide = ui.global::<GuideModel>();
        guide.set_steps(ModelRc::new(VecModel::from(vec![GuideStepData {
            allow: GuideAllow {
                design_settings: false,
                ..GuideAllow::default()
            },
            ..GuideStepData::default()
        }])));
        guide.set_open(true);
        pump(0);
        let link = find(&ui, AccessibleRole::Button, LINK);
        assert_eq!(link.accessible_enabled(), Some(false));
        assert_eq!(
            link.accessible_description(),
            Some(guide.get_locked_hint())
        );
        click(&link);
        assert!(!viewport.get_material_editor_open());
        assert_eq!(opened.take(), [] as [(); 0]);

        guide.set_open(false);
        viewport.set_view_owner(2);
        viewport.set_job_material_name("Sapphire".into());
        editor.set_gem_name("Sapphire".into());
        pump(0);
        assert!(exists(&ui, "No gem data yet"));
        assert!(!exists(&ui, LINK));
    });
}

/// A stored variant closes the open editor; the lock of a running save and a closed editor do
/// not.
#[test]
fn a_stored_variant_closes_the_stone_tabs_editor() {
    on_ui_thread(|| {
        let ui = StoneTabUnit::new().expect("the unit is built");
        ui.set_mounted(false);
        let editor = ui.global::<EditorModel>();
        editor.set_enabled(true);
        editor.set_has_design(true);
        let options: Vec<SharedString> = ["Material Default", "Blue", "Custom..."]
            .into_iter()
            .map(SharedString::from)
            .collect();
        editor.set_body_color_tips(ModelRc::new(VecModel::from(options.clone())));
        editor.set_body_color_options(ModelRc::new(VecModel::from(options)));
        editor.set_body_color_swatches(ModelRc::new(VecModel::from(vec![Color::default(); 3])));
        editor.set_body_color_index(2);
        ui.global::<ViewportModel>().set_shows_editor_design(true);
        ui.set_mounted(true);
        pump(0);
        let colour = ui.global::<BodyColorEditorModel>();
        let weak = ui.as_weak();
        colour.on_open_requested(move |host| {
            if let Some(ui) = weak.upgrade() {
                ui.global::<BodyColorEditorModel>().set_open_host(host);
            }
        });
        let weak = ui.as_weak();
        colour.on_close_requested(move |_| {
            if let Some(ui) = weak.upgrade() {
                ui.global::<BodyColorEditorModel>()
                    .set_open_host(ColorEditorHost::None);
            }
        });

        click(&find(&ui, AccessibleRole::Button, "Choose Color..."));
        pump(0);
        assert!(exists(&ui, "Apply Color"));
        colour.set_saving_variant(true);
        pump(0);
        colour.set_saving_variant(false);
        pump(0);
        assert!(exists(&ui, "Apply Color"));

        // The counter alone closes nothing: the save asks Rust to close the editor.
        colour.set_variants_saved(1);
        pump(0);
        assert!(exists(&ui, "Apply Color"));
        colour.invoke_close_requested(ColorEditorHost::StoneTab);
        pump(0);
        assert!(!exists(&ui, "Apply Color"));
        assert!(exists(&ui, "Choose Color..."));
    });
}

#[test]
fn the_choose_color_button_keeps_its_name_while_another_editor_matches() {
    on_ui_thread(|| {
        let ui = StoneTabUnit::new().expect("the unit is built");
        ui.set_mounted(false);
        answer_color_editor(&ui);
        show_design(&ui);
        ui.global::<EditorModel>().set_body_color_index(2);
        let colour = ui.global::<BodyColorEditorModel>();

        colour.set_busy(true);
        pump(0);
        assert!(exists(&ui, "Choose Color..."));
        assert!(!exists(&ui, "Matching..."));

        click(&find(&ui, AccessibleRole::Button, "Choose Color..."));
        pump(0);
        assert!(exists(&ui, "Matching..."));

        colour.set_busy(false);
        pump(0);
        assert!(!exists(&ui, "Matching..."));
    });
}

#[test]
fn each_card_of_the_stone_tab_opens_by_its_bit() {
    const TITLES: [&str; 4] = ["Crystal Axis", "Girdle & Edges", "Clarity", "Schiller"];
    on_ui_thread(|| {
        let ui = StoneTabUnit::new().expect("the unit is built");
        let editor = ui.global::<EditorModel>();
        editor.set_has_design(true);
        editor.set_enabled(true);
        ui.global::<ViewportModel>().set_view_owner(1);
        let effects = ui.global::<RenderEffectsModel>();
        effects.set_structure_available(true);
        effects.set_structure_title("Schiller".into());

        for (mask, open) in [
            (0, [false, false, false, false]),
            (1, [true, false, false, false]),
            (2, [false, true, false, false]),
            (4, [false, false, true, false]),
            (8, [false, false, false, true]),
            (15, [true, true, true, true]),
            (16, [false, false, false, false]),
        ] {
            remount(&ui, mask);
            for (title, open) in TITLES.into_iter().zip(open) {
                assert_eq!(expanded(&ui, title), Some(open), "{mask}: {title}");
            }
        }

        let calls = Calls::<(i32, bool)>::default();
        let sink = calls.sink();
        ui.global::<ParametersModel>()
            .on_stone_fold_set(move |bit, open| sink((bit, open)));
        remount(&ui, 0);
        for title in TITLES {
            click(&find(&ui, AccessibleRole::Button, title));
            pump(0);
        }
        assert_eq!(calls.take(), [(1, true), (2, true), (4, true), (8, true)]);

        effects.set_structure_available(false);
        effects.set_structure_own(false);
        remount(&ui, 15);
        assert!(!exists(&ui, "Schiller"));
        assert!(!exists(&ui, "Play-of-Color"));
        for title in &TITLES[..3] {
            assert_eq!(expanded(&ui, title), Some(true), "{title}");
        }
    });
}

#[test]
fn a_chip_keeps_the_keyboard_when_its_result_arrives() {
    on_ui_thread(|| {
        let ui = StoneTabUnit::new().expect("the unit is built");
        let editor = ui.global::<EditorModel>();
        editor.set_has_design(true);
        editor.set_enabled(true);
        ui.global::<ViewportModel>().set_view_owner(1);
        let zoning = ui.global::<Zoning>();
        zoning.set_stone_pattern_enabled(true);
        zoning.set_typical_pattern_labels(chips());
        zoning.set_typical_pattern_index(-1);
        let applied = Calls::<i32>::default();
        zoning.on_apply_typical_pattern(applied.sink());
        pump(0);

        click(&find(&ui, AccessibleRole::Button, "Hexagonal Banding"));
        assert_eq!(applied.take(), [0]);
        assert_eq!(walk_to_a_typical_chip(&ui, &applied), [0]);
        let held = focus_path(&ui);

        zoning.set_typical_pattern_busy(true);
        pump(0);
        zoning.set_typical_pattern_busy(false);
        zoning.set_typical_pattern_index(0);
        pump(0);
        assert!(keyboard_is_held(&ui));
        assert_eq!(focus_path(&ui), held);

        // Another list with the same labels builds new chips, and the keyboard is gone.
        zoning.set_typical_pattern_labels(chips());
        pump(0);
        assert!(!keyboard_is_held(&ui));
    });
}

/// Puts the design on screen (`true`) or a library design (`false`).
fn show_owner(ui: &StoneTabUnit, design: bool) {
    let viewport = ui.global::<ViewportModel>();
    viewport.set_shows_editor_design(design);
    viewport.set_view_owner(if design { 1 } else { 2 });
    pump(0);
}

#[test]
fn the_open_menu_of_a_design_survives_a_look_at_a_library_design() {
    const MENU_ENTRY: &str = "Material Reference...";

    on_ui_thread(|| {
        let ui = StoneTabUnit::new().expect("the unit is built");
        ui.set_mounted(false);
        ui.global::<PreferencesModel>().set_simple_mode(false);
        show_design(&ui);
        click(&find(&ui, AccessibleRole::Button, "Material Menu"));
        pump(600);
        click(&find(&ui, AccessibleRole::Button, "RI Override"));
        pump(600);
        assert!(exists(&ui, MENU_ENTRY));
        assert!(exists(&ui, RI_FIELD));

        show_owner(&ui, false);
        assert!(!exists(&ui, MENU_ENTRY));
        assert!(!exists(&ui, RI_FIELD));

        show_owner(&ui, true);
        assert!(exists(&ui, MENU_ENTRY));
        assert!(exists(&ui, RI_FIELD));

        // A new tab starts closed.
        ui.set_mounted(false);
        pump(0);
        ui.set_mounted(true);
        pump(0);
        assert!(!exists(&ui, MENU_ENTRY));
        assert!(!exists(&ui, RI_FIELD));
    });
}
