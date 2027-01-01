//! Where Slice and Pick Meet are offered: what the hint line draws and what `ShowState` says.

use crate::viewport::picture;
use pleochroma_cut_ui_units::{
    ElementHandle, ManipulateModel, ShowState, SolidPreviewModel, SolidViewportUnit,
    ViewportModel, exists, on_ui_thread, pump,
};
use slint::{ComponentHandle as _, Model as _};

/// The buttons of the hint line.
const BUTTONS: [&str; 5] = ["Keep P5", "Discard", "Flip", "Symmetric", "Cancel"];

/// Whether `ui` draws a hint line, and which of `BUTTONS` it shows.
fn shown(ui: &SolidViewportUnit) -> (bool, Vec<&'static str>) {
    let bar = ElementHandle::find_by_element_type_name(ui, "ManipulateHintBar").count() > 0;
    let buttons = BUTTONS
        .into_iter()
        .filter(|label| exists(ui, label))
        .collect();
    (bar, buttons)
}

/// Sets the state of a row: (a) a facet that is not kept, (b) Slice mode, (c) Pick Meet, (d)
/// nothing. Slice mode carries its hint, as the app writes it.
fn set_state(ui: &SolidViewportUnit, state: char) {
    let model = ui.global::<ManipulateModel>();
    match state {
        'a' => {
            model.set_slice_mode(true);
            model.set_provisional_active(true);
            model.set_provisional_keep_enabled(true);
            model.set_provisional_label("P5".into());
            model.set_hint_text("Drag its handles to adjust".into());
        }
        'b' => {
            model.set_slice_mode(true);
            model.set_hint_text("Slice: drag a line across the stone".into());
        }
        'c' => model.set_pick_mode(true),
        _ => {}
    }
    pump(0);
}

#[test]
fn a_tool_is_drawn_only_where_the_picture_offers_it() {
    on_ui_thread(|| {
        let pictures = [(0, 1), (1, 1), (2, 1), (3, 1), (4, 1), (5, 1), (0, 2)];
        for (mode, owner) in pictures {
            for state in ['a', 'b', 'c', 'd'] {
                let ui = picture(mode);
                ui.global::<ViewportModel>().set_view_owner(owner);
                set_state(&ui, state);
                let offered = owner == 1 && matches!(mode, 0 | 2 | 5);
                let buttons: &[&str] = match state {
                    'a' => &["Keep P5", "Discard", "Flip", "Symmetric"],
                    'b' => &["Symmetric"],
                    'c' => &["Cancel"],
                    _ => &[],
                };
                // A picture without the tools still draws a text that stands on the line.
                let bar = owner == 1 && (matches!(state, 'a' | 'b') || offered && state == 'c');
                let wanted = if offered {
                    buttons.to_vec()
                } else {
                    Vec::new()
                };
                let row = format!("mode {mode}, owner {owner}, state {state}");
                assert_eq!(shown(&ui), (bar, wanted), "{row}");
            }
        }
    });
}

#[test]
fn the_show_toggles_and_the_tools_share_one_rule() {
    on_ui_thread(|| {
        let pictures = [
            (0, 1),
            (1, 1),
            (2, 1),
            (3, 1),
            (4, 1),
            (5, 1),
            (0, 0),
            (0, 2),
            (0, 3),
        ];
        for (mode, owner) in pictures {
            let ui = picture(mode);
            ui.global::<ViewportModel>().set_view_owner(owner);
            ui.global::<SolidPreviewModel>().set_view_mode(mode);
            pump(0);
            let show = ui.global::<ShowState>();
            let tools = owner == 1 && matches!(mode, 0 | 2 | 5);
            let row = format!("mode {mode}, owner {owner}");
            assert_eq!(show.get_tools(), tools, "{row}");
            let listed = show.get_shown();
            assert_eq!(listed.row_data(4), Some(tools), "{row}: Slice");
            assert_eq!(listed.row_data(5), Some(tools), "{row}: Pick Meet");
        }
    });
}
