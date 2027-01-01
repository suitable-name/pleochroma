//! The badge that says which design the list shows, at each layout of the header.

use super::super::table;
use pleochroma_cut_ui_units::{
    AngleItem, CuttingTableUnit, EditorModel, LibraryModel, exists, on_ui_thread, pump,
};
use slint::{ComponentHandle, ModelRc, VecModel};

/// The wordings of the badge that are on screen.
fn shown(ui: &CuttingTableUnit) -> Vec<&'static str> {
    [
        "As edited in Design",
        "As edited in Design, not saved",
        "Edited",
        "Edited, unsaved",
        "Saved library design",
        "Library",
    ]
    .into_iter()
    .filter(|text| exists(ui, text))
    .collect()
}

#[test]
fn the_badge_says_which_design_the_list_shows() {
    on_ui_thread(|| {
        let rows = || {
            vec![AngleItem {
                code: "P1".into(),
                ..AngleItem::default()
            }]
        };
        let ui = table(rows(), 1400);
        ui.global::<LibraryModel>()
            .set_current_angles(ModelRc::new(VecModel::from(rows())));
        let editor = ui.global::<EditorModel>();

        let long = ["As edited in Design", "As edited in Design, not saved", "Saved library design"];
        let short = ["Edited", "Edited, unsaved", "Library"];
        for (width, [clean, changed, library]) in [
            (1400.0, long),
            (1000.0, long),
            (700.0, long),
            (500.0, short),
        ] {
            pleochroma_cut_ui_units::resize!(ui, width, 600.0);
            for (has_design, is_dirty, expected) in [
                (true, false, clean),
                (true, true, changed),
                (false, false, library),
            ] {
                editor.set_has_design(has_design);
                editor.set_is_dirty(is_dirty);
                pump(0);
                assert_eq!(shown(&ui), [expected], "{width} {has_design} {is_dirty}");
            }
        }
    });
}
