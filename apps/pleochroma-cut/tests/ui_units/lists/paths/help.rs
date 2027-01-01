//! The "?" of the gallery's header, in the main window's form and in the window's.

use super::tab_to;
use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ElementHandle, HelpModel, PathsGalleryUnit, PathsModel, click, exists,
    find, keys, on_ui_thread, pump,
};
use slint::{ComponentHandle, SharedString, platform::WindowEvent};

const BUTTON: &str = "Help: Open the manual page on Design Paths";

fn right_edge(element: &ElementHandle) -> f32 {
    element.absolute_position().x + element.size().width
}

#[test]
fn the_gallery_asks_for_its_chapter_inline_and_popped_out() {
    on_ui_thread(|| {
        let ui = PathsGalleryUnit::new().expect("the unit is built");
        ui.global::<PathsModel>().set_gallery_open(true);
        let asked = Calls::<SharedString>::default();
        ui.global::<HelpModel>().on_open_topic(asked.sink());

        for window_mode in [true, false] {
            ui.set_window_mode(window_mode);
            pump(0);
            click(&find(&ui, AccessibleRole::Button, BUTTON));
            pump(600);
            // The pointer leaves, which closes the tooltip: Tab would start in it while nothing
            // holds the keyboard.
            ui.window().dispatch_event(WindowEvent::PointerExited);
            pump(0);
            tab_to(&ui, BUTTON);
            keys(&ui, "Space");
            pump(600);
            assert_eq!(
                asked.take(),
                ["31-design-paths", "31-design-paths"],
                "window {window_mode}"
            );
            assert_eq!(exists(&ui, "Dock"), window_mode);
            assert_eq!(exists(&ui, "Pop Out"), !window_mode);
        }

        ui.set_window_mode(true);
        ui.global::<PathsModel>()
            .set_breadcrumb("Culet facets".into());
        pleochroma_cut_ui_units::resize!(ui, 372.0, 480.0);
        pump(0);
        for label in [BUTTON, "Dock"] {
            let element = find(&ui, AccessibleRole::Button, label);
            assert!(element.size().width > 0.0, "{label}");
            assert!(right_edge(&element) <= 372.0, "{label}: {}", right_edge(&element));
        }
    });
}
