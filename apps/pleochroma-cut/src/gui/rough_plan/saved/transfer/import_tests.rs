//! What storing and reading back an imported plan file give, and what the import says.

use super::*;
use crate::gui::rough_plan::saved::{
    dto::MAX_PAYLOAD_BYTES,
    fixtures::{plain_block, sample_layout, write},
    store,
    tests_db::{TestVault, library},
};

/// The plan file `name` in a folder of its own, holding `text`.
fn plan_file(dir: &Path, name: &str, text: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, text).expect("written");
    path
}

/// A file of `length` zero bytes.
fn zero_file(dir: &Path, name: &str, length: usize) -> PathBuf {
    let path = dir.join(name);
    std::fs::File::create(&path)
        .expect("created")
        .set_len(u64::try_from(length).expect("a small length"))
        .expect("sized");
    path
}

fn stored_plans(db: &TestVault) -> usize {
    store::list_saved(db).expect("listed").len()
}

fn refusal(db: &TestVault, path: &Path) -> String {
    prepare_import(db, path).err().expect("refused")
}

#[test]
fn the_import_message_says_whether_the_plan_was_opened() {
    assert_eq!(
        imported_message("Aqua", None),
        "Imported the plan as \"Aqua\"."
    );
    assert_eq!(
        imported_message("Aqua", Some(NotShown::PlanRuns)),
        "Imported the plan as \"Aqua\". Open it from Saved Plans when the running plan has finished."
    );
    assert_eq!(
        imported_message("Aqua", Some(NotShown::Edited)),
        "Imported the plan as \"Aqua\". It was not opened, because the rough or a layout was changed meanwhile. Open it from Saved Plans."
    );
    let rows = [
        (true, true, Some(NotShown::PlanRuns)),
        (true, false, Some(NotShown::PlanRuns)),
        (false, false, Some(NotShown::Edited)),
        (false, true, None),
    ];
    for (running, still_wanted, expected) in rows {
        assert_eq!(
            NotShown::of(running, still_wanted),
            expected,
            "running {running}, wanted {still_wanted}"
        );
    }
}

#[test]
fn an_import_that_cannot_be_read_back_is_still_an_import() {
    let dir = tempfile::tempdir().expect("import directory");
    let db = library();
    let text = write(&plain_block(), &[sample_layout()]);
    let path = plan_file(dir.path(), "plan.psrd", &text);

    let unread = prepare_import_with(&db, &path, |_, _| Err("gone".into())).expect("stored");
    assert_eq!(unread.name, "Test plan");
    assert_eq!(unread.opened.err().as_deref(), Some("gone"));
    assert_eq!(stored_plans(&db), 1);

    let again = prepare_import(&db, &path).expect("stored");
    assert!(again.opened.is_ok());
    assert_eq!(again.name, "Test plan (2)");

    let message = refusal(&db, &plan_file(dir.path(), "plan.psrd", "junk"));
    assert!(
        message.starts_with("plan.psrd is not a usable rough plan: "),
        "{message}"
    );
    let message = refusal(&db, &dir.path().join("missing.psrd"));
    assert!(
        message.starts_with("Could not read missing.psrd: "),
        "{message}"
    );
    let malformed = dir.path().join("malformed.psrd");
    std::fs::write(&malformed, [0xff]).expect("write non-UTF-8 input");
    assert_eq!(
        refusal(&db, &malformed),
        "Could not read malformed.psrd: stream did not contain valid UTF-8"
    );
    let big = zero_file(dir.path(), "big.psrd", MAX_PAYLOAD_BYTES + 1);
    assert_eq!(
        refusal(&db, &big),
        "big.psrd is too large to be a rough plan."
    );
    let limit = zero_file(dir.path(), "limit.psrd", MAX_PAYLOAD_BYTES);
    let message = refusal(&db, &limit);
    assert!(
        message.starts_with("limit.psrd is not a usable rough plan: "),
        "{message}"
    );
    assert_eq!(stored_plans(&db), 2, "the failures store nothing");
}

#[test]
fn an_import_whose_name_is_taken_reports_the_numbered_name() {
    let dir = tempfile::tempdir().expect("import directory");
    let db = library();
    let text = write(&plain_block(), &[sample_layout()]);
    let path = plan_file(dir.path(), "plan.psrd", &text);
    prepare_import(&db, &path).expect("the first import");
    let second = prepare_import(&db, &path).expect("the second import");
    assert_eq!(
        imported_message(&second.name, None),
        "Imported the plan as \"Test plan (2)\"."
    );
}
