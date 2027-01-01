//! The angle box of the Tune view, and the offset and note fields of the Tier tab.

use pleochroma_web_ui_units::{
    AccessibleRole, Calls, ElementHandle, InspectorModel, PreferencesModel, WebTierFormUnit,
    WebTuneAngleUnit, click, find, keys, on_ui_thread, pump, type_text,
};
use slint::{
    ComponentHandle, LogicalPosition,
    platform::{PointerEventButton, WindowEvent},
};

/// A click on the area below the box, which takes the keyboard.
fn click_elsewhere(ui: &WebTuneAngleUnit) {
    let position = LogicalPosition::new(100.0, 65.0);
    let button = PointerEventButton::Left;
    ui.window()
        .dispatch_event(WindowEvent::PointerPressed { position, button });
    ui.window()
        .dispatch_event(WindowEvent::PointerReleased { position, button });
    pump(0);
}

#[test]
fn the_offset_and_the_note_report_each_keystroke_and_the_way_out() {
    on_ui_thread(|| {
        let ui = WebTierFormUnit::new().expect("the unit is built");
        ui.global::<PreferencesModel>().set_simple_mode(false);
        let model = ui.global::<InspectorModel>();
        model.set_loaded_tier_index(0);
        let cheater = Calls::<String>::default();
        let note = Calls::<String>::default();
        let left = Calls::<()>::default();
        let applied_note = Calls::<()>::default();
        let applied_cheater = Calls::<()>::default();
        let sink = cheater.sink();
        model.on_cheater_typed(move |text| sink(text.to_string()));
        let sink = note.sink();
        model.on_note_typed(move |text| sink(text.to_string()));
        let sink = left.sink();
        model.on_annotation_left(move || sink(()));
        let sink = applied_note.sink();
        model.on_apply_note(move || sink(()));
        let sink = applied_cheater.sink();
        model.on_apply_cheater(move || sink(()));
        pump(0);

        let field = |id: &str| {
            ElementHandle::find_by_element_id(&ui, id)
                .next()
                .unwrap_or_else(|| panic!("no field {id}"))
        };
        click(&field("TierFormTab::cheater-edit"));
        type_text(&ui, "1.5");
        assert_eq!(cheater.take(), ["1", "1.", "1.5"]);
        assert_eq!(left.take().len(), 0);
        click(&field("TierFormTab::note-edit"));
        pump(0);
        assert_eq!(left.take().len(), 1);
        type_text(&ui, "ab");
        keys(&ui, "Return");
        keys(&ui, "Tab");
        pump(0);
        assert_eq!(note.take(), ["a", "ab"]);
        assert_eq!(left.take().len(), 1);
        assert_eq!(applied_note.take().len(), 1);
        assert_eq!(applied_cheater.take().len(), 0);

        model.set_note_text("from Rust".into());
        pump(0);
        assert_eq!(
            field("TierFormTab::note-edit").accessible_value().as_deref(),
            Some("from Rust")
        );
    });
}

#[test]
fn the_angle_box_reports_every_keystroke_and_each_way_out() {
    on_ui_thread(|| {
        let ui = WebTuneAngleUnit::new().expect("the unit is built");
        let typed = Calls::<String>::default();
        let entered = Calls::<String>::default();
        let sink = typed.sink();
        ui.on_typed(move |text| sink(text.to_string()));
        let sink = entered.sink();
        ui.on_entered(move || sink("entered".to_owned()));
        ui.set_shown("41.00".into());
        pump(0);

        let box_of = |ui: &WebTuneAngleUnit| find(ui, AccessibleRole::TextInput, "Tune Angle");
        assert_eq!(
            box_of(&ui).accessible_description().as_deref(),
            Some(
                "Type an angle in degrees, or a relation such as =P1 + 2. \
                 Enter applies it as one undo step."
            )
        );
        click(&box_of(&ui));
        keys(&ui, "Ctrl+A");
        type_text(&ui, "43");
        assert_eq!(typed.take(), ["4", "43"]);
        assert_eq!(entered.take(), [] as [String; 0]);
        keys(&ui, "Return");
        pump(0);
        assert_eq!(entered.take(), ["entered"]);
        assert_eq!(ui.get_shown(), "43");

        type_text(&ui, "5");
        assert_eq!(typed.take(), ["435"]);
        click_elsewhere(&ui);
        pump(0);
        assert_eq!(entered.take(), ["entered"]);
        assert_eq!(ui.get_shown(), "435");

        // The two-way binding still follows Rust.
        ui.set_shown("40.90".into());
        pump(0);
        assert_eq!(box_of(&ui).accessible_value().as_deref(), Some("40.90"));
    });
}
