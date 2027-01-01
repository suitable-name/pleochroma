//! What the documents say an import into the library does with a file it already holds.

use pleochroma_cut_test_support::markdown::Page;
use pleochroma_formats::native::design::MAX_DESIGN_TEXT_BYTES;
use pleochroma_vault::local::MAX_SCHEDULE_FILE_BYTES;

#[test]
fn the_import_text_states_the_size_limits() {
    let mib = 1024 * 1024;
    let said = format!(
        "A `.asc`, `.gem` or `.gcs` file over {} MiB and a `.psdd` over {} MiB are not read; \
         the summary names them.",
        MAX_SCHEDULE_FILE_BYTES / mib,
        MAX_DESIGN_TEXT_BYTES / mib
    );
    assert!(Page::open("docs/export.md").flat().contains(&said), "{said}");
}

#[test]
fn the_manual_says_what_a_remote_export_can_do() {
    let export = Page::open("docs/export.md");
    for said in ["design of a remote library", "grayed out"] {
        assert!(export.flat().contains(said), "{said}");
    }
}

#[test]
fn the_import_text_names_the_pairing_of_stems() {
    let export = Page::open("docs/export.md");
    let text = export.flat();
    assert!(text.contains("`Ring.asc` and `ring.psdd` belong together as well"));
    assert!(text.contains("(any letter case, `Gem.Asc` and `Gem.PSDD`)"));
}

#[test]
fn the_import_text_says_that_one_import_runs_at_a_time() {
    let export = Page::open("docs/export.md");
    let text = export.flat();
    assert!(text.contains("while one import is under way, no other can be started"));
    assert!(!text.contains("only the newest choice goes on"));
}

#[test]
fn the_import_text_says_that_an_unchanged_file_changes_nothing() {
    let export = Page::open("docs/export.md");
    assert!(export.flat().contains(
        "A file the library already holds changes nothing: its design keeps its pictures and \
         curves."
    ));
    assert!(
        Page::topic("11-saving-and-file-formats")
            .contains("importing an unchanged file changes nothing.")
    );
}
