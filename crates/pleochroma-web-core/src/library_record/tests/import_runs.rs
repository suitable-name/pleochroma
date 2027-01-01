//! Imports into the browser library by name family: a design file beside a schedule, and the
//! entries one run protects.

use super::*;

#[test]
fn a_browser_import_of_the_design_file_updates_the_entry_of_its_schedule() {
    let first = stored(plan_import(
        imported("round.asc", &asc_text("Round", "1.54")),
        None,
        None,
        &LocalNames::default(),
        1.0,
        true,
    ));
    let names = names_of(&[&first.entry]);
    assert_eq!(names.family("round.psdd"), [first.entry.design_id.as_str()]);
    assert_eq!(names.family("round.pdf"), [] as [&str; 0]);

    let gem = |title: &str| {
        let mut converted = imported("round.asc", &asc_text(title, "1.76"));
        converted.entry.url = local_url("round.gem");
        converted.detail.gem_file = Some("round.gem".to_owned());
        converted
            .detail
            .attached_files
            .push(file("round.gem", &[1]));
        converted
    };
    let family = [(&first.entry, first.attachments.as_slice())];
    let same = stored(plan_import_among(
        gem("Round"),
        None,
        &family,
        &names,
        2.0,
        true,
    ));
    assert!(same.replaced);
    assert_eq!(same.entry.item.url, "local://round.asc");
    assert_eq!(same.renamed_to, None);
    assert_eq!(same.entry.design_id, first.entry.design_id);

    let oval = stored(plan_import_among(
        gem("Oval"),
        None,
        &family,
        &names,
        3.0,
        true,
    ));
    assert!(!oval.replaced);
    assert_eq!(oval.entry.item.url, "local://round.gem");
    assert_eq!(oval.renamed_to, None);
}

/// A run protects what it stored or found unchanged, and nothing else.
#[test]
fn the_browser_keeps_two_designs_of_one_name_and_title_in_one_run() {
    let text = asc_text("Round", "1.54");
    let warm = text.replace("-41.000000", "-42.000000");
    let first = stored(plan_import(
        imported("round.asc", &text),
        None,
        None,
        &LocalNames::default(),
        1.0,
        true,
    ));
    let family = [(&first.entry, first.attachments.as_slice())];
    let planned = |names: &LocalNames| {
        stored(plan_import_among(
            imported("round.asc", &warm),
            None,
            &family,
            names,
            2.0,
            true,
        ))
    };

    let mut written = LocalNames::default();
    written.record(&first.entry);
    let beside = planned(&written);
    assert!(!beside.replaced);
    assert_eq!(beside.renamed_to.as_deref(), Some("round (2).asc"));

    let mut before_the_run = names_of(&[&first.entry]);
    assert!(planned(&before_the_run).replaced);

    before_the_run.note_unchanged(&first.entry.design_id);
    let beside = planned(&before_the_run);
    assert!(!beside.replaced);
    assert_eq!(beside.renamed_to.as_deref(), Some("round (2).asc"));
}
