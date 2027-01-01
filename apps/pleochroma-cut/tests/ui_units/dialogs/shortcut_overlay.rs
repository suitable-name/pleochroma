//! The keyboard shortcut list: one named dialog that holds the keyboard and closes on Escape and
//! on a press beside its card.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ElementHandle, ShortcutOverlayUnit, ShortcutsModel, click, click_at,
    find, holds_focus, keys, on_ui_thread, pump,
};
use slint::ComponentHandle;

const NAME: &str = "Keyboard Shortcuts";

fn open_list(ui: &ShortcutOverlayUnit) {
    ui.global::<ShortcutsModel>().set_open(true);
    pump(0);
}

fn is_open(ui: &ShortcutOverlayUnit) -> bool {
    ui.global::<ShortcutsModel>().get_open()
}

#[test]
fn the_shortcut_list_is_announced_as_a_dialog() {
    on_ui_thread(|| {
        let ui = ShortcutOverlayUnit::new().expect("the unit is built");
        let closes = Calls::default();
        let note_close = closes.sink();
        let weak = ui.as_weak();
        ui.global::<ShortcutsModel>().on_close(move || {
            note_close(());
            if let Some(ui) = weak.upgrade() {
                ui.global::<ShortcutsModel>().set_open(false);
            }
        });
        let behind = Calls::default();
        let pressed = behind.sink();
        ui.on_behind_pressed(move || pressed(()));

        open_list(&ui);
        let _ = find(&ui, AccessibleRole::Groupbox, NAME);
        let dialogs = ElementHandle::find_by_accessible_label(&ui, NAME)
            .filter(|element| element.accessible_role() == Some(AccessibleRole::Groupbox))
            .count();
        assert_eq!(dialogs, 1);
        assert!(holds_focus(&ui, "ShortcutOverlayUnit::overlay"));

        keys(&ui, "Escape");
        pump(0);
        assert_eq!(closes.take().len(), 1, "Escape closes the list");
        assert!(!is_open(&ui));

        open_list(&ui);
        pump(600);
        click(&find(&ui, AccessibleRole::Button, "Behind"));
        pump(0);
        assert_eq!(closes.take().len(), 1, "a press beside the card closes the list");
        assert!(!is_open(&ui));

        open_list(&ui);
        pump(600);
        // The heading's place: the card is 480 by 560 px in the middle of the window.
        click_at(&ui, 150.0, 96.0);
        pump(0);
        assert!(closes.take().is_empty(), "a press inside the card leaves the list open");
        assert!(is_open(&ui));
        assert_eq!(behind.take(), [] as [(); 0]);
    });
}
