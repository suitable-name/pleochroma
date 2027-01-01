//! Tests of a file settled against a name family: rows of another kind, the three answers of
//! the comparison, protected rows and a name of another kind.

use super::*;

/// The cut of [`design_text`] as a cutting schedule headed `title`, with index `ri`.
fn schedule(title: &str, ri: &str) -> String {
    format!(
        "GemCad 5.0\ng 96 0.0\ny 4 y\nI {ri}\nH {title}\na -41.000000 0.5 0 n P1 24 48 72\n"
    )
}

fn design_import(name: &str, id: &str, title: &str) -> ImportedAsc {
    import_native_design(name, design_text(id, title).as_bytes()).expect("imports")
}

fn attached(name: &str, content: &[u8]) -> AttachedFile {
    AttachedFile {
        name: name.to_owned(),
        url: String::new(),
        content: content.to_vec(),
    }
}

/// A stored row as entry `entry_id` with the url of `name` and exactly the files `files`.
fn row_with(name: &str, entry_id: i64, files: Vec<AttachedFile>) -> FullDiagramRecord {
    let mut row = record_of(&import("base.asc", &schedule("Base", "1.54")), entry_id);
    row.url = format!("local://{name}");
    row.attached_files = files;
    row
}

/// The `ring.gem` import of the schedule `text`, with its converted `.asc` beside it.
fn gem_import(text: &str) -> ImportedAsc {
    let mut converted = import("ring.asc", text);
    converted.entry.url = "local://ring.gem".to_owned();
    converted.detail.gem_file = Some("ring.gem".to_owned());
    converted
        .detail
        .attached_files
        .push(attached("ring.gem", &[1]));
    converted
}

/// Settles `fresh` against `family` and checks the target and the row found. A file that is
/// another design leaves `fresh` as it was.
fn check_among(
    label: &str,
    mut fresh: ImportedAsc,
    family: &[FullDiagramRecord],
    rules: &SettleRules<'_>,
    target: ImportTarget,
    entry_id: Option<i64>,
) {
    let title = fresh.entry.title.clone();
    let detail = format!("{:?}", fresh.detail);
    let (found, row) =
        reconcile_import_among(&mut fresh.entry, &mut fresh.detail, family, rules);
    assert_eq!(found, target, "{label}");
    assert_eq!(row.map(|row| row.entry_id), entry_id, "{label}");
    if target == ImportTarget::OtherDesign {
        assert_eq!(fresh.entry.title, title, "{label}");
        assert_eq!(format!("{:?}", fresh.detail), detail, "{label}");
    }
}

const SKIP: SettleRules<'static> = SettleRules {
    skip_identical: true,
    by_id_only: &[],
};

#[test]
fn a_row_of_another_kind_needs_proof_and_a_bare_schedule_never_takes_a_design_file_away() {
    use ImportTarget::{Identical, OtherDesign, Replaced};

    let ring = design_text(ID_ONE, "Ring").into_bytes();
    let asc_bytes = schedule("Ring", "1.54").into_bytes();
    let pair = || {
        row_with(
            "ring.asc",
            1,
            vec![attached("ring.asc", &asc_bytes), attached("ring.psdd", &ring)],
        )
    };
    let bare = || row_with("ring.asc", 1, vec![attached("ring.asc", &asc_bytes)]);
    let broken = || row_with("ring.asc", 1, vec![attached("ring.asc", b"not an asc file")]);
    let psdd_row = |name: &str, id: i64| row_with(name, id, vec![attached(name, &ring)]);
    let new_title = || design_import("ring.psdd", ID_ONE, "Ring, new");
    let same = || design_import("ring.psdd", ID_ONE, "Ring");

    check_among("same bytes", same(), &[pair()], &SKIP, Identical, Some(1));
    let all = SettleRules::default();
    check_among("not skipped", same(), &[pair()], &all, Replaced, Some(1));
    check_among("same id", new_title(), &[pair()], &SKIP, Replaced, Some(1));
    let other_id = design_import("ring.psdd", ID_TWO, "Ring");
    check_among("other id", other_id, &[pair()], &SKIP, OtherDesign, None);
    check_among("title and cut", same(), &[bare()], &SKIP, Replaced, Some(1));
    let plain = import("ring.asc", &schedule("Ring", "1.60"));
    let row = psdd_row("ring.psdd", 1);
    check_among("bare schedule", plain, &[row], &SKIP, OtherDesign, None);
    let gem = gem_import(&schedule("Ring", "1.60"));
    check_among("a gem", gem, &[bare()], &SKIP, Replaced, Some(1));
    check_among("unknown", same(), &[broken()], &SKIP, OtherDesign, None);
    let quite = import("ring.asc", &schedule("Quite different", "1.54"));
    check_among("own unknown", quite, &[broken()], &SKIP, Replaced, Some(1));
    let family = [bare(), psdd_row("ring (2).psdd", 2)];
    check_among("same files", same(), &family, &SKIP, Identical, Some(2));
    let titled = row_with(
        "ring.asc",
        1,
        vec![attached(
            "ring.asc",
            schedule("Ring, new", "1.54").as_bytes(),
        )],
    );
    let family = [titled, psdd_row("ring.psdd", 2)];
    check_among("own kind first", new_title(), &family, &SKIP, Replaced, Some(2));
    let outside = row_with(
        "other.psdd",
        1,
        vec![attached("other.psdd", b"not a design file")],
    );
    check_among("by id", same(), &[outside], &SKIP, Replaced, Some(1));
    let outside = row_with("other.asc", 1, vec![attached("other.asc", b"not an asc file")]);
    check_among("another kind", same(), &[outside], &SKIP, OtherDesign, None);
}

#[test]
fn the_three_answers_of_the_comparison_are_told_apart() {
    use crate::local::same_design::{Proof, Sameness, sameness};

    let psdd = |id: &str| design_import("a.psdd", id, "A");
    let stored = record_of(&psdd(ID_ONE), 2);
    let files = |imported: &ImportedAsc| imported.detail.attached_files.clone();
    assert_eq!(
        sameness(&files(&psdd(ID_ONE)), &stored),
        Sameness::Same(Proof::DesignId)
    );
    assert_eq!(sameness(&files(&psdd(ID_TWO)), &stored), Sameness::Different);

    let stored = record_of(&import("round.asc", &asc_text("Round", "1.72", None)), 4);
    let against = |text: String| sameness(&files(&import("round.asc", &text)), &stored);
    let note = format_source_entry_footnote(4);
    assert_eq!(
        against(asc_text("Other", "1.72", Some(note.as_str()))),
        Sameness::Same(Proof::SourceEntry)
    );
    assert_eq!(
        against(asc_text("Round", "1.80", None)),
        Sameness::Same(Proof::TitleAndCut)
    );
    assert_eq!(
        against(asc_text("Round", "1.72", None).replace("84 76 68 60", "84 76 68 12")),
        Sameness::Different
    );
    assert_eq!(against(asc_text("Oval", "1.72", None)), Sameness::Different);
    assert_eq!(sameness(&[], &stored), Sameness::Unknown);

    let fresh = files(&import("round.asc", &asc_text("Round", "1.72", None)));
    let mut empty = stored.clone();
    empty.attached_files.clear();
    assert_eq!(sameness(&fresh, &empty), Sameness::Unknown);
    let mut broken = stored.clone();
    broken.attached_files[0].content = b"not an asc file".to_vec();
    assert_eq!(sameness(&fresh, &broken), Sameness::Unknown);
}

#[test]
fn a_file_that_moves_under_a_name_of_another_kind_keeps_its_own_extension() {
    let names = |imported: &ImportedAsc| -> Vec<String> {
        imported
            .detail
            .attached_files
            .iter()
            .map(|file| file.name.clone())
            .collect()
    };
    let psdd = design_import("ring.psdd", ID_ONE, "Ring").renamed("ring (2).asc");
    assert_eq!(psdd.entry.url, "local://ring (2).asc");
    assert_eq!(names(&psdd), ["ring (2).psdd"]);

    let converted = || {
        let mut converted = import("round.asc", &asc_text("Round", "1.72", None));
        converted.entry.url = "local://round.gem".to_owned();
        converted.detail.gem_file = Some("round.gem".to_owned());
        converted
            .detail
            .attached_files
            .push(attached("round.gem", &[1]));
        converted
    };
    let moved = converted().renamed("round (3).asc");
    assert_eq!(moved.entry.url, "local://round (3).asc");
    assert_eq!(names(&moved), ["round (3).asc", "round (3).gem"]);
    assert_eq!(moved.detail.gem_file.as_deref(), Some("round (3).gem"));

    let same = converted().renamed("round.gem");
    assert_eq!(names(&same), ["round.asc", "round.gem"]);
    assert_eq!(same.detail.gem_file.as_deref(), Some("round.gem"));
}

/// The rules of a run that holds the rows `by_id_only`.
fn protecting(by_id_only: &[i64]) -> SettleRules<'_> {
    SettleRules {
        skip_identical: true,
        by_id_only,
    }
}

#[test]
fn a_protected_row_is_replaced_only_by_its_own_id() {
    use ImportTarget::{Identical, OtherDesign, Replaced};

    let text = asc_text("Round A", "1.72", None);
    let steeper = text.replace("-41.000000", "-42.000000");
    let row = record_of(&import("round.asc", &text), 4);
    let family = std::slice::from_ref(&row);
    let other_angle = import("round.asc", &steeper);
    check_among(
        "other angle",
        other_angle,
        family,
        &protecting(&[4]),
        OtherDesign,
        None,
    );
    let same = import("round.asc", &text);
    check_among("same bytes", same, family, &protecting(&[4]), Identical, Some(4));
    let note = format_source_entry_footnote(4);
    let footnoted = import("round.asc", &asc_text("Round A", "1.80", Some(note.as_str())));
    check_among(
        "a footnote",
        footnoted,
        family,
        &protecting(&[4]),
        OtherDesign,
        None,
    );

    let design = record_of(&design_import("a.psdd", ID_ONE, "A"), 5);
    let retitled = design_import("a.psdd", ID_ONE, "Another");
    check_among(
        "by its id",
        retitled,
        std::slice::from_ref(&design),
        &protecting(&[5]),
        Replaced,
        Some(5),
    );

    let unprotected = import("round.asc", &steeper);
    check_among("another row", unprotected, family, &protecting(&[99]), Replaced, Some(4));
    let second = record_of(&import("round (2).asc", &text), 6);
    let two = [row, second];
    let fresh = import("round.asc", &steeper);
    check_among("the second", fresh, &two, &protecting(&[4]), Replaced, Some(6));
}
