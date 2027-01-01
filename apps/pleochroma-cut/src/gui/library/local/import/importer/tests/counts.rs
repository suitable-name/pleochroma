//! The file counts of the dialog before the first file and after the last one.

use super::{Bench, edited, other, text};
use crate::{LibraryModel, gui::library::local::helpers::test_support::VALID_ASC};
use pleochroma_cut_ui_units::on_ui_thread;
use slint::ComponentHandle as _;
use std::sync::atomic::AtomicBool;

#[test]
fn the_dialog_starts_at_zero_and_ends_at_all() {
    on_ui_thread(|| {
        let bench = Bench::new();
        let model = bench.ui.global::<LibraryModel>();
        let folder = bench.folder(
            "three",
            &[
                ("a.asc", text(VALID_ASC)),
                ("b.asc", other()),
                ("c.asc", edited()),
            ],
        );
        let stop = AtomicBool::new(false);
        let plan = super::plan_import(&bench.db, &folder, false, &stop).expect("planned");
        assert!(bench.importer.begin());
        let gate = bench.db.lock().expect("the library");
        bench.importer.import(plan);
        bench.importer.look();
        let counts = || {
            (
                model.get_import_done(),
                model.get_import_total(),
                model.get_import_progress().to_bits(),
            )
        };
        assert_eq!(counts(), (0, 3, 0.0_f32.to_bits()));
        drop(gate);
        bench.settle();
        assert_eq!(counts(), (3, 3, 1.0_f32.to_bits()));
    });
}
