//! The report of the completed run when a follow-up cannot finish.

use super::*;
use crate::gui::library::status::{self, StatusOwner};

fn assert_failed_follow_up(bench: &Bench, starts_with: &str) {
    let said = bench.result();
    assert!(said.starts_with(starts_with), "{said}");
    assert!(said.contains("Imported 1 design."), "{said}");
    assert!(said.contains("bad.asc"), "{said}");
    assert!(!said.contains("waits for your answer"), "{said}");
    assert_eq!(bench.message(), (said.clone(), "error".to_owned()));
    assert_eq!(status::get(&bench.ui, StatusOwner::Transfer).as_str(), said);
    assert!(bench.ui.global::<LibraryModel>().get_import_open());
}

#[test]
fn a_follow_up_that_dies_keeps_the_first_report() {
    on_ui_thread(|| {
        let bench = Bench::new();
        let model = bench.ui.global::<LibraryModel>();
        let batch = bench.ui.global::<BatchModel>();
        batch.set_preview_import_choice(0);
        let selected = Calls::<i32>::default();
        model.on_select_diagram(selected.sink());
        to_the_second_question(&bench);
        assert!(bench.result().contains("bad.asc"));
        let [id] = ids_in(&bench.db, &["b.asc"])[..] else {
            panic!("the first run wrote one fresh design");
        };
        assert!(!batch.get_preview_confirming());
        assert_eq!(selected.take(), [] as [i32; 0]);
        let before_offer = batch.get_preview_scope_generation();

        bench.ui.global::<EditorModel>().invoke_write_confirm_accept();
        assert_eq!(bench.stage(), ImportStage::Importing);
        PANIC_NEXT_LOOK.set(true);
        bench.importer.look();
        assert_failed_follow_up(
            &bench,
            "The import stopped because of an internal error: deliberate",
        );
        assert_eq!(selected.take(), [i32::try_from(id).expect("a small row id")]);
        assert!(batch.get_preview_confirming());
        assert!(batch.get_preview_offer_from_import());
        assert_eq!(batch.get_preview_offer_count(), 1);
        let offered: Vec<String> = batch
            .get_preview_offer_exact_ids()
            .iter()
            .map(String::from)
            .collect();
        assert_eq!(offered, [id.to_string()]);
        assert_eq!(batch.get_preview_scope_generation(), before_offer + 1);

        bench.importer.look();
        assert_eq!(selected.take(), [] as [i32; 0]);
        assert_eq!(batch.get_preview_scope_generation(), before_offer + 1);
        bench.ended("the second worker died");
    });
}

#[test]
fn a_follow_up_that_cannot_start_keeps_the_first_report() {
    on_ui_thread(|| {
        let bench = Bench::new();
        let editor = bench.ui.global::<EditorModel>();
        to_the_second_question(&bench);
        let fault = refuse_next_thread("library-import");
        editor.invoke_write_confirm_accept();
        assert!(fault.reached());
        assert_failed_follow_up(&bench, "The import could not start");
        bench.ended("the second worker was refused");
        drop(fault);

        to_the_second_question_with(&bench, &[("a.asc", edited())], "only-conflict");
        assert!(!bench.result().contains("bad.asc"));
        let fault = refuse_next_thread("library-import");
        editor.invoke_write_confirm_accept();
        assert!(fault.reached());
        let said = bench.result();
        assert!(said.starts_with("The import could not start"), "{said}");
        assert!(!said.contains('\n'), "{said}");
        assert_eq!(bench.message(), (said, "error".to_owned()));
        bench.ended("the earlier run had nothing to report");
    });
}
