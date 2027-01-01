//! The Cutting Instructions list asks `CuttingTableModel` alone.

use pleochroma_cut_test_support::app_source::{production_sources, source};

/// The library model declares no question or copy of the cutting table, and no code answers one.
#[test]
fn the_cutting_table_callbacks_have_one_model() {
    let model = source("ui/models/library.slint").code();
    for name in [
        "filtered_row_count",
        "copy_cutting_table",
        "copy_cutting_row",
    ] {
        assert!(!model.contains(name), "ui/models/library.slint: {name}");
    }
    let gone = [
        "on_filtered_row_count",
        "on_copy_cutting_table",
        "on_copy_cutting_row",
        "setup_filtered_row_count_callback",
    ];
    for file in production_sources() {
        let code = file.code();
        for name in gone {
            assert!(!code.contains(name), "{}: {name}", file.path());
        }
    }
}
