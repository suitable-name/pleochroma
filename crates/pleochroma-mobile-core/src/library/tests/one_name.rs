//! Imports of files that share a stem: names of another kind and several files of one name.

use super::*;

/// A design file that keeps its name beside a schedule of the same stem is not called renamed.
#[test]
fn a_design_that_keeps_its_name_beside_another_kind_is_not_called_renamed() {
    let fx = Fixture::new();
    let (_, asc) = template_files(2);
    let (native, _) = template_files(1);
    let first = fx.h().import(vec![picked("ring.asc", &asc.bytes)]);
    assert_eq!(first.added, 1, "{first:?}");

    let report = fx.h().import(vec![picked("ring.psdd", &native.bytes)]);
    assert_eq!((report.added, report.renamed), (1, 0), "{report:?}");
    assert_eq!(fx.all().len(), 2);
}

/// The `.asc` of `asc` with its first pavilion angle one degree flatter.
fn flatter(asc: &PickedFile) -> PickedFile {
    let text = String::from_utf8(asc.bytes.clone()).expect("text");
    let start = text.find("\na -").expect("a pavilion tier") + "\na -".len();
    let end = start + text[start..].find(' ').expect("a mast follows");
    let angle: f64 = text[start..end].parse().expect("an angle");
    let changed = format!("{}{}{}", &text[..start], angle - 1.0, &text[end..]);
    picked(&asc.display_name, changed.as_bytes())
}

/// No file of one import replaces the entry another file of it stands for, unless both are
/// design files of one design.
#[test]
fn the_phone_keeps_two_designs_of_one_name_and_title_in_one_import() {
    let (_, asc) = template_files(1);
    let warm = flatter(&asc);

    let fx = Fixture::new();
    let report = fx.h().import(vec![asc.clone(), warm.clone()]);
    assert_eq!((report.added, report.renamed), (2, 1), "{report:?}");
    assert_eq!(fx.all().len(), 2);

    let fx = Fixture::new();
    assert_eq!(fx.h().import(vec![asc.clone()]).added, 1);
    let first = fx.all()[0].id;
    let report = fx.h().import(vec![asc.clone(), warm]);
    assert_eq!(
        (report.added, report.renamed, report.duplicates),
        (1, 1, 1),
        "{report:?}"
    );
    assert_eq!(fx.all().len(), 2);
    assert_eq!(fx.h().load(first).expect("loads").bytes, asc.bytes);

    let fx = Fixture::new();
    let (native, replacing) = super::edited_pair(1);
    let report = fx.h().import(vec![native, replacing.clone()]);
    assert_eq!((report.added, report.renamed), (2, 0), "{report:?}");
    assert_eq!(fx.all().len(), 1);
    let id = fx.all()[0].id;
    assert_eq!(fx.h().load(id).expect("loads").bytes, replacing.bytes);
}
