//! A parser that panics on a damaged record, and the reasons a load that fails gives.

use super::*;

/// Readers whose `.psdd` parser panics.
const NATIVE_PANICS: Readers = Readers {
    native: |_| panic!("damaged"),
    ..READERS
};

/// Readers whose `.asc` parser panics.
const SCHEDULE_PANICS: Readers = Readers {
    schedule: |_, _, _| panic!("damaged"),
    ..READERS
};

/// Readers whose angle-table rebuild panics.
const REBUILD_PANICS: Readers = Readers {
    rebuild: |_| panic!("damaged"),
    ..READERS
};

/// Attaches `content` to `full` as `name`.
fn attach(full: &mut FullDiagramRecord, name: &str, content: &[u8]) {
    full.attached_files.push(AttachedFile {
        name: name.to_owned(),
        url: String::new(),
        content: content.to_vec(),
    });
}

/// Gives `full` one angle row for the facet "T" with the angle text `angle`.
fn add_row(full: &mut FullDiagramRecord, angle: &str) {
    full.angle_settings
        .push(pleochroma_vault::model::angle::AngleSetting {
            order_index: 0,
            facet: "T".to_owned(),
            angle: angle.to_owned(),
            ..Default::default()
        });
}

/// The sentence `full` is refused with.
fn refusal(full: &FullDiagramRecord, readers: &Readers) -> String {
    load_with(full, readers)
        .err()
        .expect("nothing of the record opens")
}

#[test]
fn a_design_file_that_panics_is_a_damaged_file_and_the_asc_opens() {
    let mut full = empty_full_record();
    attach(&mut full, "design.asc", ASC_TEXT.as_bytes());
    attach(&mut full, "design.psdd", b"any");
    let loaded = load_with(&full, &NATIVE_PANICS)
        .expect("the .asc opens")
        .loaded;
    assert_eq!(loaded.design.tiers.len(), 1);
    let header = &loaded.design.meta.headers[0];
    assert!(header.contains("'design.psdd'"), "{header}");
    assert!(header.contains("internal error: damaged"), "{header}");
    assert!(!loaded.used_placeholder);
}

#[test]
fn a_design_file_that_panics_alone_is_a_refusal() {
    let mut full = empty_full_record();
    attach(&mut full, "design.psdd", b"any");
    let message = refusal(&full, &NATIVE_PANICS);
    assert!(
        message.contains("'design.psdd': internal error: damaged"),
        "{message}"
    );
}

#[test]
fn a_schedule_that_panics_falls_back_to_the_angle_table_or_says_so() {
    let mut full = empty_full_record();
    attach(&mut full, "design.asc", ASC_TEXT.as_bytes());

    let mut with_row = full.clone();
    add_row(&mut with_row, "0");
    let rebuilt = load_with(&with_row, &SCHEDULE_PANICS).expect("the angle table opens");
    assert!(rebuilt.loaded.used_placeholder);

    let message = refusal(&full, &SCHEDULE_PANICS);
    assert!(
        message.contains("'design.asc': internal error: damaged"),
        "{message}"
    );

    attach(&mut full, "design.psdd", b"not a design");
    let message = refusal(&full, &SCHEDULE_PANICS);
    assert!(message.contains("could not be opened"), "{message}");
    assert!(
        message.contains(
            "The cutting instructions beside it could not be read either ('design.asc': \
             internal error: damaged)"
        ),
        "{message}"
    );
}

#[test]
fn an_angle_table_that_panics_is_a_refusal() {
    let mut full = empty_full_record();
    add_row(&mut full, "0");
    assert_eq!(
        refusal(&full, &REBUILD_PANICS),
        "This design's angle table could not be read: internal error: damaged"
    );
}

#[test]
fn the_guard_hands_a_result_through_and_names_the_file_of_a_panic() {
    assert!(matches!(guarded("a.gcs", || Ok(5)), Ok(5)));

    let refused = guarded("a.gcs", || {
        Err::<i32, _>(AttachmentError {
            message: "no".into(),
            concave: true,
        })
    })
    .expect_err("the error goes through");
    assert_eq!(refused.message, "no");
    assert!(refused.concave);

    let panicked = guarded::<i32>("a.gcs", || panic!("boom")).expect_err("the panic is an error");
    assert_eq!(panicked.message, "'a.gcs': internal error: boom");
    assert!(!panicked.concave);
}

#[test]
fn a_load_that_fails_twice_names_the_file_and_the_table() {
    let record = |file: bool, bad_row: bool| {
        let mut full = empty_full_record();
        if file {
            attach(&mut full, "design.psdd", b"not a design");
        }
        if bad_row {
            add_row(&mut full, "abc");
        }
        full
    };
    let message = |file, bad_row| {
        let message = refusal(&record(file, bad_row), &READERS);
        assert!(!message.contains(".."), "{message}");
        assert!(!message.contains("diagram"), "{message}");
        message
    };
    let opened = "'design.psdd' could not be opened";

    let both = message(true, true);
    assert!(both.starts_with(opened), "{both}");
    assert!(
        both.contains(". This design's angle table could not be read either: "),
        "{both}"
    );
    assert!(both.contains("tier 'T'"), "{both}");

    let table = message(false, true);
    assert!(
        table.starts_with("This design's angle table could not be read: "),
        "{table}"
    );

    let file = message(true, false);
    assert!(file.starts_with(opened), "{file}");
    assert!(
        file.ends_with(". This design has no other cutting instructions."),
        "{file}"
    );

    assert_eq!(
        message(false, false),
        "This design has no cutting-instructions data to load."
    );
}

#[test]
fn the_error_of_the_file_leads_and_its_full_stop_is_not_doubled() {
    let joined = |file_error| no_design(file_error, "A.".to_owned(), "B.");
    assert_eq!(joined(None), "A.");
    assert_eq!(joined(Some("The file is broken")), "The file is broken. B.");
    assert_eq!(joined(Some("The file is broken.")), "The file is broken. B.");
}

#[test]
fn a_rebuild_that_panics_after_a_damaged_file_names_both() {
    let mut full = empty_full_record();
    attach(&mut full, "design.psdd", b"not a design");
    add_row(&mut full, "41");
    let message = refusal(&full, &REBUILD_PANICS);
    assert!(
        message.starts_with("'design.psdd' could not be opened"),
        "{message}"
    );
    assert!(
        message.ends_with("This design's angle table could not be read either: internal error: damaged"),
        "{message}"
    );
}
