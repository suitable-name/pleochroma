//! The material of the Stone tab: a refused pick, and the refractive index field with its draft,
//! its refusal and its Advanced note.

use super::{RI_FIELD, show_design};
use crate::drafts::{Drafts, answer_drafts};
use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, DesignSettingsModel, EditorModel, PreferencesModel, StoneTabUnit,
    TypedDrafts, click, exists, find, focus_path, keys, on_ui_thread, pump, type_text,
};
use slint::ComponentHandle;
use std::{cell::Cell, rc::Rc};

const NOTE: &str = "Some advanced settings are in use. Switch to Advanced to see them.";
const NOT_APPLIED: &str = "Not applied yet: press Enter or leave the field.";

#[test]
fn a_refused_pick_shows_the_designs_material_again() {
    on_ui_thread(|| {
        let ui = StoneTabUnit::new().expect("the unit is built");
        ui.set_mounted(false);
        let picked = Calls::<i32>::default();
        let sink = picked.sink();
        let takes = Rc::new(Cell::new(false));
        let answer = Rc::clone(&takes);
        let weak = ui.as_weak();
        ui.global::<EditorModel>().on_material_picked(move |row| {
            sink(row);
            if answer.get()
                && let Some(ui) = weak.upgrade()
            {
                ui.global::<EditorModel>().set_material_combo_index(row);
            }
        });
        ui.global::<EditorModel>().set_material_combo_index(2);
        show_design(&ui);
        let shown = || find(&ui, AccessibleRole::Combobox, "Material").accessible_value();

        click(&find(&ui, AccessibleRole::Combobox, "Material"));
        keys(&ui, "Up");
        keys(&ui, "Escape");
        assert_eq!(picked.take(), [1]);
        assert_eq!(shown().as_deref(), Some("Sapphire"));

        takes.set(true);
        keys(&ui, "Up");
        assert_eq!(picked.take(), [1]);
        assert_eq!(shown().as_deref(), Some("Quartz"));
    });
}

#[test]
fn a_typed_index_is_staged_and_its_refusal_is_shown_at_the_field() {
    const REFUSAL: &str = "Refractive index 'abc' is not a number.";
    on_ui_thread(|| {
        let ui = StoneTabUnit::new().expect("the unit is built");
        ui.set_mounted(false);
        ui.global::<PreferencesModel>().set_simple_mode(false);
        let drafts: Drafts = answer_drafts(&ui);
        show_design(&ui);
        click(&find(
            &ui,
            AccessibleRole::Button,
            "Effective Refractive Index not known",
        ));
        pump(0);
        let field = || find(&ui, AccessibleRole::TextInput, RI_FIELD);
        let ids = |drafts: &Drafts| {
            drafts
                .take_commits()
                .into_iter()
                .map(|(id, _)| id)
                .collect::<Vec<_>>()
        };

        click(&field());
        type_text(&ui, "1.9");
        assert_eq!(
            drafts.holds("ri-override"),
            Some(("1.9".to_owned(), String::new()))
        );
        assert!(exists(&ui, NOT_APPLIED));

        keys(&ui, "Return");
        assert_eq!(ids(&drafts), ["ri-override"]);
        assert!(!exists(&ui, NOT_APPLIED));

        drafts.refuse("ri-override", REFUSAL);
        keys(&ui, "Ctrl+A");
        type_text(&ui, "abc");
        keys(&ui, "Return");
        assert_eq!(field().accessible_value().as_deref(), Some("abc"));
        assert_eq!(field().accessible_description().as_deref(), Some(REFUSAL));
        assert!(exists(&ui, REFUSAL));

        keys(&ui, "Escape");
        pump(0);
        assert_eq!(field().accessible_value().as_deref(), Some(""));
        assert!(!exists(&ui, REFUSAL));
    });
}

#[test]
fn only_the_designs_own_index_raises_the_advanced_note() {
    on_ui_thread(|| {
        let ui = StoneTabUnit::new().expect("the unit is built");
        ui.set_mounted(false);
        ui.global::<PreferencesModel>().set_simple_mode(true);
        ui.global::<DesignSettingsModel>()
            .on_index_override_in_use(|text| !text.is_empty());
        let drafts = answer_drafts(&ui);
        show_design(&ui);
        let editor = ui.global::<EditorModel>();

        ui.global::<TypedDrafts>()
            .invoke_stage("ri-override".into(), "1".into(), "".into());
        pump(0);
        assert!(drafts.holds("ri-override").is_some());
        assert!(!exists(&ui, NOTE));

        editor.set_design_ri_override_text("1.9000".into());
        pump(0);
        assert!(exists(&ui, NOTE));

        ui.global::<PreferencesModel>().set_simple_mode(false);
        pump(0);
        assert!(!exists(&ui, NOTE));
    });
}

#[test]
fn the_index_field_asks_answers_and_goes() {
    const ASKS: &str = "Type an index above 1 and press Enter. Escape keeps the material.";
    on_ui_thread(|| {
        let ui = StoneTabUnit::new().expect("the unit is built");
        ui.set_mounted(false);
        ui.global::<PreferencesModel>().set_simple_mode(true);
        ui.global::<DesignSettingsModel>()
            .on_index_override_in_use(|text| !text.is_empty());
        let _drafts = answer_drafts(&ui);
        let dismissed = Calls::<()>::default();
        let sink = dismissed.sink();
        let weak = ui.as_weak();
        ui.global::<EditorModel>().on_custom_ri_dismissed(move || {
            sink(());
            if let Some(ui) = weak.upgrade() {
                ui.global::<EditorModel>().set_custom_ri_pending(false);
            }
        });
        show_design(&ui);
        let editor = ui.global::<EditorModel>();
        let holds = |part: &str| focus_path(&ui).iter().any(|name| name.contains(part));

        editor.set_custom_ri_pending(true);
        pump(50);
        assert!(exists(&ui, RI_FIELD));
        assert!(holds("TypedField"), "{:?}", focus_path(&ui));
        assert!(exists(&ui, "Custom RI"));
        assert!(exists(&ui, ASKS));

        keys(&ui, "Escape");
        pump(50);
        assert_eq!(dismissed.take().len(), 1);
        assert!(!exists(&ui, RI_FIELD));
        assert!(holds("FollowCombo"), "{:?}", focus_path(&ui));

        editor.set_custom_ri_pending(false);
        pump(0);
        assert!(!exists(&ui, RI_FIELD));

        editor.set_design_ri_override_text("1.6600".into());
        editor.set_custom_ri_set(true);
        pump(50);
        assert!(exists(&ui, RI_FIELD));
        assert!(!holds("TypedField"), "{:?}", focus_path(&ui));
        assert!(!exists(&ui, NOTE));

        editor.set_custom_ri_set(false);
        editor.set_design_ri_override_text("".into());
        ui.global::<PreferencesModel>().set_simple_mode(false);
        pump(0);
        click(&find(
            &ui,
            AccessibleRole::Button,
            "Effective Refractive Index not known",
        ));
        pump(0);
        assert!(exists(&ui, RI_FIELD));
        assert!(!holds("TypedField"), "{:?}", focus_path(&ui));
        editor.set_custom_ri_pending(true);
        pump(50);
        assert!(holds("TypedField"), "{:?}", focus_path(&ui));

        type_text(&ui, "1.6");
        keys(&ui, "Escape");
        assert_eq!(dismissed.take().len(), 0);
        keys(&ui, "Escape");
        assert_eq!(dismissed.take().len(), 1);
    });
}
