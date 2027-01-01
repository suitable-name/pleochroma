//! The Lighting tab on its own.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ElementHandle, LightingRigRow, LightingTabUnit, PreferencesModel,
    SettingsModel, ViewportModel, click, exists, find, keys, on_ui_thread, pump, type_text,
};
use slint::{ComponentHandle as _, ModelRc, VecModel};

use crate::drafts::answer_drafts;

/// Each of the six boxes stages what is typed under its own id and shows the value's text.
#[test]
fn each_degree_box_is_a_draft_of_its_own() {
    const REFUSAL: &str = "Map Rotation 'abc' is not a number.";

    on_ui_thread(|| {
        let ui = LightingTabUnit::new().expect("the unit is built");
        ui.set_mounted(false);
        pump(0);
        let drafts = answer_drafts(&ui);
        ui.global::<PreferencesModel>().set_simple_mode(false);
        let settings = ui.global::<SettingsModel>();
        settings.on_degree_text(|value| {
            format!("{}", (f64::from(value) * 10.0).round() / 10.0).into()
        });
        let light = Calls::<()>::default();
        let sink = light.sink();
        ui.global::<ViewportModel>()
            .on_light_pos_changed(move |_, _| sink(()));
        let pose = Calls::<()>::default();
        let sink = pose.sink();
        settings.on_stone_pose_changed(move |_, _, _, _| sink(()));
        ui.set_mounted(true);
        pump(0);

        let type_into = |label: &str, text: &str| {
            click(&find(&ui, AccessibleRole::TextInput, label));
            pump(0);
            keys(&ui, "Ctrl+A");
            type_text(&ui, text);
        };
        let staged = |label: &str, id: &str| {
            type_into(label, "77");
            assert_eq!(
                drafts.holds(id),
                Some(("77".to_owned(), String::new())),
                "{id}"
            );
        };
        staged("Light Azimuth in Degrees", "light-azimuth");
        staged("Light Elevation in Degrees", "light-elevation");
        staged("Tilt in Degrees", "stone-tilt");
        staged("Turn in Degrees", "stone-turn");
        staged("Spin in Degrees", "stone-spin");

        settings.set_env_map_loaded(true);
        pump(0);
        assert!(!exists(&ui, "Light Azimuth in Degrees"));
        assert!(!exists(&ui, "Light Elevation in Degrees"));
        staged("Map Rotation in Degrees", "map-rotation");

        type_into("Map Rotation in Degrees", "abc");
        drafts.refuse("map-rotation", REFUSAL);
        keys(&ui, "Return");
        pump(0);
        assert!(exists(&ui, REFUSAL));
        let map_box = find(&ui, AccessibleRole::TextInput, "Map Rotation in Degrees");
        assert_eq!(map_box.accessible_value().as_deref(), Some("abc"));

        settings.set_env_map_loaded(false);
        settings.set_light_yaw_deg(200.0);
        pump(0);
        let azimuth = find(&ui, AccessibleRole::TextInput, "Light Azimuth in Degrees");
        assert_eq!(azimuth.accessible_value().as_deref(), Some("200"));
        assert_eq!(light.take(), [] as [(); 0]);
        assert_eq!(pose.take(), [] as [(); 0]);
    });
}

/// The sentence under a refused pose box makes its row taller instead of lying over the next one.
#[test]
fn a_refused_pose_angle_keeps_its_sentence_above_the_next_row() {
    const REFUSAL: &str = "Tilt 'abc' is not a number.";

    on_ui_thread(|| {
        let ui = LightingTabUnit::new().expect("the unit is built");
        ui.set_mounted(false);
        pump(0);
        let drafts = answer_drafts(&ui);
        ui.global::<PreferencesModel>().set_simple_mode(false);
        ui.set_mounted(true);
        pump(0);

        click(&find(&ui, AccessibleRole::TextInput, "Tilt in Degrees"));
        pump(0);
        keys(&ui, "Ctrl+A");
        type_text(&ui, "abc");
        drafts.refuse("stone-tilt", REFUSAL);
        keys(&ui, "Return");
        pump(0);

        let said = ElementHandle::find_by_accessible_label(&ui, REFUSAL)
            .next()
            .expect("the refusal");
        let turn = find(&ui, AccessibleRole::TextInput, "Turn in Degrees");
        assert!(turn.absolute_position().y >= said.absolute_position().y + said.size().height);
    });
}

/// The description a screen reader hears for the control `label` with this role.
fn said(ui: &LightingTabUnit, role: AccessibleRole, label: &str) -> String {
    find(ui, role, label)
        .accessible_description()
        .unwrap_or_default()
        .to_string()
}

fn assert_starts(ui: &LightingTabUnit, role: AccessibleRole, label: &str, start: &str) {
    let text = said(ui, role, label);
    assert!(text.starts_with(start), "{label}: {text}");
}

/// Each row of the tab gives its hint to a screen reader, and a greyed row shows its reason.
#[test]
fn every_row_of_the_lighting_tab_says_what_it_does() {
    on_ui_thread(|| {
        let ui = LightingTabUnit::new().expect("the unit is built");
        ui.set_mounted(false);
        pump(0);
        ui.global::<PreferencesModel>().set_simple_mode(false);
        let viewport = ui.global::<ViewportModel>();
        viewport.set_lighting_rigs(ModelRc::new(VecModel::from(vec![LightingRigRow {
            stone_shadow: true,
            ..Default::default()
        }])));
        viewport.set_selected_lighting_index(0);
        let settings = ui.global::<SettingsModel>();
        settings.set_backdrop_index(2);
        settings.set_env_map_loaded(true);
        ui.set_mounted(true);
        pump(0);
        click(&find(&ui, AccessibleRole::Button, "Viewer"));
        pump(500);

        let exposure = "Makes the whole picture brighter or darker.";
        assert_starts(
            &ui,
            AccessibleRole::Checkbox,
            "Turns with the Camera",
            "The HDR map turns with you",
        );
        assert_starts(&ui, AccessibleRole::Slider, "Exposure", exposure);

        settings.set_env_map_loaded(false);
        pump(0);
        assert_starts(&ui, AccessibleRole::Checkbox, "Stone Shadow", "The stone casts its shadow");
        assert_starts(&ui, AccessibleRole::Slider, "Exposure", exposure);
        assert_starts(&ui, AccessibleRole::Slider, "Tray Reflection", "How mirror-like the surface");
        assert_starts(&ui, AccessibleRole::Slider, "Surface Glare", "Surface glare: hides");
        assert_starts(&ui, AccessibleRole::Slider, "Head Shadow", "How much of the sky");

        let texts = |label: &str| ElementHandle::find_by_accessible_label(&ui, label).count();
        settings.set_backdrop_index(0);
        pump(0);
        let shadow = find(&ui, AccessibleRole::Checkbox, "Stone Shadow");
        assert_eq!(shadow.accessible_enabled(), Some(false));
        assert_eq!(shadow.accessible_description().as_deref(), Some("needs a backdrop"));
        assert!(
            ElementHandle::find_by_accessible_label(&ui, "Tray Reflection")
                .all(|element| element.accessible_role() != Some(AccessibleRole::Slider)),
            "the greyed slider is not built"
        );
        assert_eq!(texts("needs a backdrop"), 2);

        settings.set_env_map_loaded(true);
        pump(0);
        assert_eq!(texts("not with HDR"), 4);
        assert_starts(&ui, AccessibleRole::Slider, "Exposure", exposure);
    });
}

/// Each backdrop segment sets its own number; with an HDR map loaded none of them does.
#[test]
fn a_backdrop_choice_sets_its_number() {
    const NAMES: [&str; 4] = ["As Lit", "Black", "Gray", "White"];

    on_ui_thread(|| {
        let ui = LightingTabUnit::new().expect("the unit is built");
        let settings = ui.global::<SettingsModel>();
        let picked = Calls::default();
        settings.on_backdrop_changed(picked.sink());
        pump(0);

        for name in NAMES {
            click(&find(&ui, AccessibleRole::RadioButton, name));
        }
        assert_eq!(picked.take(), [0, 3, 1, 2]);

        settings.set_env_map_loaded(true);
        pump(0);
        for name in NAMES {
            let segment = find(&ui, AccessibleRole::RadioButton, name);
            assert_eq!(segment.accessible_enabled(), Some(false), "{name}");
            click(&segment);
        }
        assert_eq!(picked.take(), [] as [i32; 0]);
    });
}

/// The rig card tells before the click what a pick does.
#[test]
fn the_rig_card_says_that_a_pick_unloads_the_map() {
    const BLURB: &str = "Soft light from all around.";
    const UNLOADS: &str = "An HDR map is the light. Picking a rig unloads it.";

    on_ui_thread(|| {
        let ui = LightingTabUnit::new().expect("the unit is built");
        let viewport = ui.global::<ViewportModel>();
        viewport.set_lighting_rigs(ModelRc::new(VecModel::from(vec![LightingRigRow {
            blurb: BLURB.into(),
            ..Default::default()
        }])));
        viewport.set_selected_lighting_index(0);
        let settings = ui.global::<SettingsModel>();

        settings.set_env_map_loaded(true);
        pump(0);
        assert!(exists(&ui, UNLOADS));
        assert!(!exists(&ui, BLURB));

        settings.set_env_map_loaded(false);
        pump(0);
        assert!(exists(&ui, BLURB));
        assert!(!exists(&ui, UNLOADS));
    });
}
