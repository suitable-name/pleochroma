//! The gear change dialog alone.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, EditorModel, GearRemapDialogUnit, GearRemapRow, PreferencesModel,
    click, exists, find, focus_path, holds_focus, keys, on_ui_thread, pump,
};
use slint::{ComponentHandle, ModelRc, VecModel};

/// The focus stops of the card, in the order Tab takes them.
const STOPS: [&str; 4] = [
    "GearRemapDialog::help",
    "GearRemapDialog::rounding-combo",
    "GearRemapDialog::cancel-button",
    "GearRemapDialog::confirm-button",
];

fn row(name: &str, rounded: bool) -> GearRemapRow {
    GearRemapRow {
        name: name.into(),
        old_indices: "0, 5".into(),
        new_indices: "0, 4".into(),
        non_integral: rounded,
    }
}

/// The dialog open with two rows, `rounded` of them said to be rounded.
fn open(rounded: i32) -> GearRemapDialogUnit {
    let ui = GearRemapDialogUnit::new().expect("the unit is built");
    let editor = ui.global::<EditorModel>();
    editor.set_gear_remap_rows(ModelRc::new(VecModel::from(vec![
        row("P1", rounded > 0),
        row("P2", rounded > 1),
    ])));
    editor.set_gear_remap_rounded_count(rounded);
    editor.set_gear_remap_open(true);
    pump(0);
    ui
}

#[test]
fn the_gear_dialog_answers_enter_and_escape_and_has_no_empty_tab_stop() {
    on_ui_thread(|| {
        let ui = open(1);
        let cancels = Calls::<()>::default();
        let sink = cancels.sink();
        let editor = ui.global::<EditorModel>();
        editor.on_gear_remap_cancel(move || sink(()));
        let confirms = Calls::<()>::default();
        let sink = confirms.sink();
        editor.on_gear_remap_confirm(move || sink(()));
        let behind = Calls::<()>::default();
        let sink = behind.sink();
        ui.on_behind_pressed(move || sink(()));
        assert!(holds_focus(&ui, "GearRemapDialogUnit::dialog"));
        let home = focus_path(&ui);

        let mut rounds = Vec::new();
        for _ in 0..10 {
            keys(&ui, "Tab");
            rounds.push(focus_path(&ui));
        }
        for (path, stop) in rounds.iter().zip(STOPS) {
            assert!(path.iter().any(|name| name == stop), "{stop}: {path:?}");
        }
        assert_eq!(rounds[4], home, "the round ends on the dialog itself");
        assert_eq!(rounds[..5], rounds[5..]);

        keys(&ui, "Escape");
        assert_eq!(cancels.take().len(), 1);
        keys(&ui, "Return");
        assert_eq!(confirms.take().len(), 1);
        click(&find(&ui, AccessibleRole::Button, "Behind"));
        assert_eq!(cancels.take().len(), 1);
        assert!(behind.take().is_empty(), "the dialog covers the button");

        pump(600);
        click(&find(&ui, AccessibleRole::Button, "Cancel"));
        assert_eq!(cancels.take().len(), 1);
        pump(600);
        click(&find(&ui, AccessibleRole::Button, "Confirm Remap"));
        assert_eq!(confirms.take().len(), 1);
        assert_eq!(cancels.take(), [] as [(); 0]);
    });
}

/// The sentence under the rows for `count` rounded tiers, ending in `tooth`.
fn legend(count: i32, tooth: &str) -> String {
    let (tiers, indices) = if count == 1 {
        ("1 tier falls".to_owned(), "its indices are")
    } else {
        (format!("{count} tiers fall"), "their indices are")
    };
    format!("{tiers} between two teeth of the new gear; {indices} rounded to the {tooth}.")
}

#[test]
fn the_rounding_choice_is_offered_only_when_something_is_rounded() {
    for (simple, count, combo, sentence) in [
        (false, 0, false, false),
        (false, 1, true, true),
        (false, 2, true, true),
        (true, 2, false, true),
    ] {
        on_ui_thread(move || {
            let ui = open(count);
            ui.global::<PreferencesModel>().set_simple_mode(simple);
            pump(600);
            assert_eq!(exists(&ui, "Rounding"), combo, "simple {simple}, {count}");
            for shown in [1, 2] {
                assert_eq!(
                    exists(&ui, &legend(shown, "nearest tooth")),
                    sentence && shown == count,
                    "simple {simple}, {count}, sentence for {shown}"
                );
            }
        });
    }
    on_ui_thread(|| {
        let ui = open(1);
        let picks = Calls::<i32>::default();
        ui.global::<EditorModel>()
            .on_gear_remap_set_rounding(picks.sink());
        keys(&ui, "Tab");
        keys(&ui, "Tab");
        assert!(holds_focus(&ui, "GearRemapDialog::rounding-combo"));
        for (index, tooth) in [(1, "tooth below"), (2, "tooth above")] {
            keys(&ui, "Down");
            pump(0);
            assert_eq!(picks.take(), [index]);
            assert!(exists(&ui, &legend(1, tooth)), "{tooth}");
            assert!(exists(&ui, "Rounding"));
        }
    });
}
