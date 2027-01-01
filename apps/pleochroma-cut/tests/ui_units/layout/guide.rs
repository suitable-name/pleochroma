//! The overlay layer of the guide, which tells Rust when what the window shows has changed.

use pleochroma_cut_ui_units::{
    Calls, EditorModel, GuideModel, GuideOverlayUnit, LibraryModel, ParametersModel, ViewportModel,
    on_ui_thread, pump,
};
use slint::ComponentHandle as _;

#[test]
fn the_overlay_tells_the_guide_when_what_it_shows_changes() {
    on_ui_thread(|| {
        let ui = GuideOverlayUnit::new().expect("the unit is built");
        let guide = ui.global::<GuideModel>();
        let calls = Calls::<()>::default();
        let sink = calls.sink();
        guide.on_shown_changed(move || sink(()));
        guide.set_open(true);
        pump(0);
        assert_eq!(calls.take().len(), 0, "opening changes nothing the window shows");

        let viewport = ui.global::<ViewportModel>();
        let editor = ui.global::<EditorModel>();
        let library = ui.global::<LibraryModel>();
        let parameters = ui.global::<ParametersModel>();
        let changed = |what: &str| {
            pump(0);
            assert_eq!(calls.take().len(), 1, "{what}");
        };
        ui.set_place(1);
        changed("place");
        viewport.set_view_owner(2);
        changed("picture");
        editor.set_has_design(true);
        changed("design");
        library.set_panel_collapsed(!library.get_panel_collapsed());
        changed("library");
        editor.set_inspector_tab(4);
        changed("inspector tab");
        editor.set_inspector_collapsed(true);
        changed("inspector fold");
        editor.set_tier_table_collapsed(true);
        changed("tier table");
        parameters.set_open(false);
        changed("side panel fold");
        parameters.invoke_show_panel(2);
        changed("side panel tab");
        editor.set_pane_shown(1);
        changed("pane of the one-pane layout");

        editor.set_inspector_tab(4);
        pump(0);
        assert_eq!(calls.take().len(), 0, "the same value");

        guide.set_open(false);
        ui.set_place(2);
        pump(0);
        assert_eq!(calls.take().len(), 0, "no guide is open");
    });
}
