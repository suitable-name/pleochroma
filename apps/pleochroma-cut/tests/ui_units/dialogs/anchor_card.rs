//! The anchor card: how it closes, where Tab goes and what it says.

use crate::holder::answer_holder;
use pleochroma_cut_ui_units::{
    AccessibleRole, AnchorCardUnit, Calls, EditorModel, ElementHandle, KeyboardHolder,
    KeyboardModel, PreferencesModel, click, click_at, find, focus_path, keyboard_is_held, keys,
    on_ui_thread, pump,
};
use slint::ComponentHandle;

/// The card over its window, with every dismissal recorded.
fn card() -> (AnchorCardUnit, Calls<bool>) {
    let ui = AnchorCardUnit::new().expect("the unit is built");
    answer_holder!(ui);
    let dismissals = Calls::<bool>::default();
    ui.global::<EditorModel>()
        .on_anchor_explainer_dismiss(dismissals.sink());
    pump(0);
    (ui, dismissals)
}

/// Whether an entry of the focus path starts with `name`.
fn on(ui: &AnchorCardUnit, name: &str) -> bool {
    focus_path(ui).iter().any(|entry| entry.starts_with(name))
}

#[test]
fn the_anchor_card_closes_only_by_its_own_ways() {
    on_ui_thread(|| {
        for (way, expected) in [
            ("Escape", &[false][..]),
            ("Return", &[false][..]),
            ("Got It", &[false][..]),
            ("beside", &[][..]),
            ("Ctrl+S", &[][..]),
            ("ticked", &[true][..]),
        ] {
            let (ui, dismissals) = card();
            match way {
                "Got It" => click(&find(&ui, AccessibleRole::Button, "Got It")),
                "beside" => click_at(&ui, 5.0, 5.0),
                "ticked" => {
                    click(&find(&ui, AccessibleRole::Checkbox, "Don't Show Again"));
                    keys(&ui, "Escape");
                }
                key => keys(&ui, key),
            }
            assert_eq!(dismissals.take(), expected, "{way}");
        }
    });
}

#[test]
fn shift_tab_goes_back_in_the_anchor_card() {
    on_ui_thread(|| {
        let (ui, _dismissals) = card();
        for _ in 0..10 {
            if on(&ui, "TipButton") {
                break;
            }
            keys(&ui, "Tab");
        }
        assert!(on(&ui, "TipButton"), "{:?}", focus_path(&ui));

        keys(&ui, "Shift+Tab");
        assert!(on(&ui, "CheckBox"), "{:?}", focus_path(&ui));
        assert!(!on(&ui, "TipButton"), "{:?}", focus_path(&ui));

        for key in ["Tab", "Shift+Tab"] {
            for _ in 0..10 {
                keys(&ui, key);
                assert!(on(&ui, "AnchorExplainer"), "{key}: {:?}", focus_path(&ui));
            }
        }
    });
}

/// The texts the card shows.
fn texts(ui: &AnchorCardUnit) -> Vec<String> {
    ElementHandle::find_by_element_type_name(ui, "Text")
        .filter_map(|element| element.accessible_label())
        .map(|label| label.to_string())
        .collect()
}

#[test]
fn the_anchor_card_speaks_to_both_interfaces() {
    on_ui_thread(|| {
        let (ui, _dismissals) = card();
        let preferences = ui.global::<PreferencesModel>();
        for (simple, ending) in [
            (false, "or set any tier's Meets to \"Scale\" yourself."),
            (
                true,
                "switch to the Advanced interface: Meets then offers \"Scale\".",
            ),
        ] {
            preferences.set_simple_mode(simple);
            pump(0);
            let shown = texts(&ui);
            assert!(
                shown.iter().any(|text| text.ends_with(ending)),
                "{simple}: {shown:?}"
            );
            for old in ["Center Point", "Exact Scale Value", "scale reference"] {
                assert!(!shown.iter().any(|text| text.contains(old)), "{old}");
            }
        }
    });
}
