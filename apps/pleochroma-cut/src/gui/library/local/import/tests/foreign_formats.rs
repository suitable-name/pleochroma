//! `.gem` and `.gcs` import through the same path as `.asc`.

use super::super::{
    foreign::test_gem::{SYNTHETIC_GEM_TIERS, encode_gem},
    pipeline::import_path,
};
use crate::gui::library::local::helpers::test_support::{
    VALID_ASC, open_temp_db, temp_db_path_for_test, temp_dir_for_test,
};
use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec, ScheduleMeta};
use pleochroma_formats::gcs::{GcsTierFrosting, to_gcs_string_with_frosting};
use pleochroma_vault::{
    model::{entry::FullDiagramRecord, frosting::StoredTierFrosting},
    test_designs::{self, TestDesign},
};

// --- .gem / .gcs import ---

/// The excerpt of the Octabar-X `.gcs` text `text` (line ends as `\n`): the root, `<index>`,
/// the first `<tier>` with only its first 2 facets (each unchanged), then `<render>` and
/// `<info>` to the end.
fn octabar_x_excerpt_of(text: &str) -> Option<String> {
    let first_tier = text.find("<tier ")?;
    let mut end = first_tier + text[first_tier..].find("<facet")?;
    for _ in 0..2 {
        end += text[end..].find("</facet>")? + "</facet>".len();
    }
    let render = text.find("<render")?;
    Some(format!("{}\n</tier>\n{}", &text[..end], &text[render..]))
}

/// A real `.gcs` excerpt of "FVS-044 Octabar-X PC 21.086F" by Fred W. Van Sant, built from the
/// design library (`pleochroma_vault::test_designs`; `None`, skip the test, without it).
///
/// It has one pavilion tier with two facets, a `<render>` and a multi-line `<info>`; the tier
/// keeps only its first 2 facets, each unchanged.
fn gcs_octabar_x_excerpt() -> Option<String> {
    let text = test_designs::asc(TestDesign::OctabarXGcs)?.replace("\r\n", "\n");
    let excerpt = octabar_x_excerpt_of(&text);
    if excerpt.is_none() {
        pleochroma_cut_test_support::skip::report(
            "gcs_octabar_x_excerpt",
            "the Octabar-X .gcs in the library has an unexpected layout",
        );
    }
    excerpt
}

/// A `.gem` goes through the same `.asc` import path.
///
/// Every tier lands in the angle table, the generated `.asc` and the original `.gem` bytes are
/// both attached, and the row is keyed by the `.gem`'s file name.
#[test]
fn import_path_imports_a_synthetic_gem_through_the_asc_path() {
    let dir = temp_dir_for_test("gem_import");
    let gem_bytes = encode_gem(SYNTHETIC_GEM_TIERS, 96, "Synthetic Gem");
    std::fs::write(dir.join("synthetic.gem"), &gem_bytes).expect("write synthetic.gem");

    let db = open_temp_db(temp_db_path_for_test("gem_import"));
    let outcome = import_path(&db, &dir, false, |_| {});
    assert_eq!(
        outcome.report.imported_ids().len(),
        1,
        "summary: {}",
        outcome.report.summary()
    );
    assert!(!outcome.report.has_failures(), "summary: {}", outcome.report.summary());
    assert!(
        outcome.report.summary().contains("Imported 1 design."),
        "summary: {}",
        outcome.report.summary()
    );

    let conn = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let full = conn
        .get_diagram_full(outcome.report.imported_ids()[0])
        .expect("query must succeed")
        .expect("row must exist");
    assert_eq!(full.url, "local://synthetic.gem");
    assert_eq!(full.title, "Synthetic Gem");
    assert_eq!(full.angle_settings.len(), SYNTHETIC_GEM_TIERS.len());
    let names: Vec<&str> = full
        .attached_files
        .iter()
        .map(|f| f.name.as_str())
        .collect();
    assert_eq!(names, vec!["synthetic.asc", "synthetic.gem"]);
    assert_eq!(full.attached_files[1].content, gem_bytes);
    let generated_text = String::from_utf8(full.attached_files[0].content.clone())
        .expect("the generated .asc is text");
    let generated =
        pleochroma_formats::asc::parse_asc(&generated_text).expect("the generated .asc must parse");
    assert_eq!(generated.tiers.len(), SYNTHETIC_GEM_TIERS.len());
    assert_eq!(generated.gear_teeth, 96);
    drop(conn);

}

/// A `.gcs` imports too, and its converter warnings (here: a hidden tier) are
/// listed in the summary and keep the popup open.
#[test]
fn import_path_imports_a_gcs_and_lists_its_converter_notes() {
    let Some(excerpt) = gcs_octabar_x_excerpt() else {
        return;
    };
    let dir = temp_dir_for_test("gcs_import");
    let hidden = excerpt.replace("visible=\"true\"", "visible=\"false\"");
    std::fs::write(dir.join("octabar.gcs"), hidden).expect("write octabar.gcs");

    let db = open_temp_db(temp_db_path_for_test("gcs_import"));
    let outcome = import_path(&db, &dir, false, |_| {});
    assert_eq!(
        outcome.report.imported_ids().len(),
        1,
        "summary: {}",
        outcome.report.summary()
    );
    assert!(outcome.report.had_notes(), "summary: {}", outcome.report.summary());
    assert!(
        outcome
            .report.summary()
            .contains("Notes: octabar.gcs:")
            && outcome.report.summary().contains("hidden"),
        "summary: {}",
        outcome.report.summary()
    );

    let conn = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let full = conn
        .get_diagram_full(outcome.report.imported_ids()[0])
        .expect("query must succeed")
        .expect("row must exist");
    assert_eq!(full.title, "FVS-044 Octabar-X PC 21.086F");
    assert_eq!(full.angle_settings.len(), 1);
    assert_eq!(full.index_gear.as_deref(), Some("64"));
    assert!(
        full.attached_files.iter().any(|f| f.name == "octabar.gcs"),
        "the original .gcs must be attached"
    );
    drop(conn);

}

/// The standard round brilliant as `.gcs` text, with `frosting` stated (tier positions and
/// facet slots, as `Design::gcs_frosting_spec` gives them).
pub(super) fn round_brilliant_gcs(frosting: &[(usize, GcsTierFrosting)]) -> String {
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let schedule = design.to_asc_schedule().expect("the design exports");
    to_gcs_string_with_frosting(&schedule, frosting).expect("the schedule writes as .gcs")
}

/// The frosting the library stored for the one design saved from `dir`, through
/// `import_path`, for tests.
fn imported_frosting(
    db: &std::sync::Arc<std::sync::Mutex<pleochroma_vault::db::sqlite::Database>>,
    dir: &std::path::Path,
) -> (Vec<StoredTierFrosting>, FullDiagramRecord) {
    let outcome = import_path(db, dir, false, |_| {});
    assert_eq!(
        outcome.report.imported_ids().len(),
        1,
        "summary: {}",
        outcome.report.summary()
    );
    let conn = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let full = conn
        .get_diagram_full(outcome.report.imported_ids()[0])
        .expect("query must succeed")
        .expect("row must exist");
    let stored = conn
        .diagram_frosting(outcome.report.imported_ids()[0])
        .expect("the frosting reads");
    assert_eq!(full.frosting, stored, "the record carries the stored rows");
    drop(conn);
    (stored, full)
}

/// A `.gcs` keeps its frosting through the import.
///
/// The generated `.asc` cannot carry frosting. The row stores it and the library draws the
/// frosted planes. A polished re-import under the same name clears it.
#[test]
fn import_path_stores_the_frosting_a_gcs_states_and_a_reimport_replaces_it() {
    let stated = vec![
        (1, GcsTierFrosting::Whole),
        (3, GcsTierFrosting::Facets(vec![1, 3])),
    ];
    let dir = temp_dir_for_test("gcs_frosting");
    std::fs::write(dir.join("rb.gcs"), round_brilliant_gcs(&stated)).expect("write rb.gcs");
    let db = open_temp_db(temp_db_path_for_test("gcs_frosting"));

    let (stored, full) = imported_frosting(&db, &dir);
    assert_eq!(
        stored,
        vec![
            StoredTierFrosting::whole(1),
            StoredTierFrosting {
                tier: 3,
                facets: vec![1, 3]
            },
        ]
    );
    let (planes, frosted) = crate::gui::editor::resolve_catalogue_planes_with_frosting(&full);
    // Two facets of tier 3 and every facet of tier 1: more than the two single facets.
    assert!(frosted.len() > 2, "frosted planes: {frosted:?}");
    assert!(
        frosted
            .iter()
            .all(|&index| (index as usize) < planes.planes.len()
                && (index as usize) >= planes.preform_plane_count),
        "frosted planes are facet planes of the stone: {frosted:?}"
    );

    // The same file name again, now polished: the row is replaced and so is its frosting.
    std::fs::write(dir.join("rb.gcs"), round_brilliant_gcs(&[])).expect("rewrite rb.gcs");
    let (stored, full) = imported_frosting(&db, &dir);
    assert!(
        stored.is_empty(),
        "a polished re-import clears the frosting"
    );
    let (_, frosted) = crate::gui::editor::resolve_catalogue_planes_with_frosting(&full);
    assert_eq!(frosted, [] as [u32; 0]);

}

/// A polished `.gcs`, an `.asc` and a `.gem` store no frosting: the side table has no rows.
#[test]
fn import_path_stores_no_frosting_for_a_design_without_any() {
    let dir = temp_dir_for_test("no_frosting");
    // Three stems: schedules that share a stem are one design and only one is imported
    // (`FolderListing::designs`).
    std::fs::write(dir.join("plain_gcs.gcs"), round_brilliant_gcs(&[])).expect("write the .gcs");
    std::fs::write(dir.join("plain_asc.asc"), VALID_ASC).expect("write the .asc");
    std::fs::write(
        dir.join("plain_gem.gem"),
        encode_gem(SYNTHETIC_GEM_TIERS, 96, "Plain Gem"),
    )
    .expect("write the .gem");
    let db = open_temp_db(temp_db_path_for_test("no_frosting"));

    let outcome = import_path(&db, &dir, false, |_| {});
    assert_eq!(
        outcome.report.imported_ids().len(),
        3,
        "summary: {}",
        outcome.report.summary()
    );
    let conn = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    for &id in outcome.report.imported_ids() {
        assert_eq!(
            conn.diagram_frosting(id).expect("reads"),
            [] as [pleochroma_vault::model::frosting::StoredTierFrosting; 0]
        );
        assert_eq!(
            conn.get_diagram_full(id)
                .expect("reads")
                .expect("a row")
                .frosting,
            [] as [pleochroma_vault::model::frosting::StoredTierFrosting; 0]
        );
    }
    drop(conn);

}

/// A corrupt `.gem` is one rejected file with the reader's typed message, never a
/// panic, and the rest of the batch still imports and is summarised.
#[test]
fn import_path_rejects_a_corrupt_gem_per_file_and_still_summarises() {
    let dir = temp_dir_for_test("gem_corrupt");
    std::fs::write(dir.join("good.asc"), VALID_ASC).expect("write good.asc");
    std::fs::write(dir.join("corrupt.gem"), [1_u8, 2, 3]).expect("write corrupt.gem");

    let db = open_temp_db(temp_db_path_for_test("gem_corrupt"));
    let outcome = import_path(&db, &dir, false, |_| {});
    assert_eq!(
        outcome.report.imported_ids().len(),
        1,
        "summary: {}",
        outcome.report.summary()
    );
    assert!(outcome.report.has_failures(), "summary: {}", outcome.report.summary());
    assert!(
        outcome.report.summary().contains(
            "Imported 1 design. 1 file was not imported (corrupt.gem (parse error: not a \
             readable .gem file: byte 0"
        ),
        "summary: {}",
        outcome.report.summary()
    );

}

/// A directly picked `.gem` is a candidate like a `.asc`, not a rejection, and an
/// untitled design is titled after the file stem.
#[test]
fn import_path_accepts_a_directly_picked_gem_file() {
    let dir = temp_dir_for_test("gem_single");
    let gem_path = dir.join("single.gem");
    std::fs::write(&gem_path, encode_gem(SYNTHETIC_GEM_TIERS, 96, "")).expect("write single.gem");

    let db = open_temp_db(temp_db_path_for_test("gem_single"));
    let outcome = import_path(&db, &gem_path, false, |_| {});
    assert_eq!(
        outcome.report.imported_ids().len(),
        1,
        "summary: {}",
        outcome.report.summary()
    );
    let conn = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let full = conn
        .get_diagram_full(outcome.report.imported_ids()[0])
        .expect("query must succeed")
        .expect("row must exist");
    assert_eq!(full.title, "single");
    drop(conn);

}
