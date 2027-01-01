//! Tests of [`reconcile_import`]: the three rules of a re-import, the question whether a file is
//! the design of the stored row, and the name an import falls back to.

use super::*;

mod family;

use crate::model::{
    detail::FacetingDiagramDetail,
    entry::{FacetingDiagramEntry, FullDiagramRecord},
    field_set::FieldSet,
    file::AttachedFile,
};
use pleochroma_formats::native::{
    MaterialTable, NativeMeetConstraint, NativePreformShape, PreformTable, TierTable,
    design::{self, DesignFile, DesignMetadata, ScheduleTable},
};

/// An `.asc` file with the header `title`, the index `ri` and `footnote` lines after the tiers.
fn asc_text(title: &str, ri: &str, footnote: Option<&str>) -> String {
    use std::fmt::Write as _;

    let mut text = format!(
        "GemCad 5.0\ng 96 0.0\ny 6 y\nI {ri}\nH {title}\n\
         a -41.000000 0.64991234 92 n 1 84 76 68 60\na 41.000000 0.5 92 n T\n"
    );
    if let Some(footnote) = footnote {
        // Writing to a String cannot fail.
        let _ = writeln!(text, "F {footnote}");
    }
    text
}

fn import(file_name: &str, text: &str) -> ImportedAsc {
    import_asc(file_name, text, None).expect("a valid .asc")
}

/// The record a library would hold after `imported` was saved as entry `entry_id`.
fn record_of(imported: &ImportedAsc, entry_id: i64) -> FullDiagramRecord {
    let detail = &imported.detail;
    FullDiagramRecord {
        entry_id,
        title: imported.entry.title.clone(),
        url: imported.entry.url.clone(),
        design_id: None,
        page_url: detail.page_url.clone(),
        diagram_image_name: detail.diagram_image_name.clone(),
        diagram_image_data: detail.diagram_image_data.clone(),
        competition_diagram: detail.competition_diagram.clone(),
        lw_ratio: detail.lw_ratio.clone(),
        refractive_index: detail.refractive_index.clone(),
        index_gear: detail.index_gear.clone(),
        volume: detail.volume.clone(),
        facets_count: detail.facets_count.clone(),
        shape: detail.shape.clone(),
        designer_info: detail.designer_info.clone(),
        hw_ratio: detail.hw_ratio.clone(),
        tw_ratio: detail.tw_ratio.clone(),
        uw_ratio: detail.uw_ratio.clone(),
        pw_ratio: detail.pw_ratio.clone(),
        cw_ratio: detail.cw_ratio.clone(),
        symmetry_order: detail.symmetry_order.clone(),
        mirror_symmetry: detail.mirror_symmetry,
        designer: detail.designer.clone(),
        source_citation: detail.source_citation.clone(),
        pdf_file: detail.pdf_file.clone(),
        gem_file: detail.gem_file.clone(),
        shape_category: detail.shape_category.clone(),
        angle_settings: detail.angle_settings_table.clone(),
        attached_files: detail.attached_files.clone(),
        frosting: Vec::new(),
        hand_edits: FieldSet::EMPTY,
        file_fields: FieldSet::EMPTY,
    }
}

/// A marker line in front of the title does not make the file another design.
#[test]
fn a_rebuilt_schedule_is_known_again_behind_its_marker() {
    let text = asc_text("River Stone", "1.72", None);
    let stored = record_of(&import("river.asc", &text), 4);
    let marked = text.replace("H River Stone", "H RECONSTRUCTED -- x\nH River Stone");
    let mut fresh = import("river.asc", &marked);
    let target = reconcile_import(&mut fresh.entry, &mut fresh.detail, Some(&stored), true);
    assert_eq!(target, ImportTarget::Replaced);
}

/// A detail with a value in every field `reconcile_import` settles.
fn full_detail() -> FacetingDiagramDetail {
    let text = |value: &str| Some(value.to_owned());
    FacetingDiagramDetail {
        page_url: "https://example.org/x".to_owned(),
        diagram_image_name: text("x.png"),
        diagram_image_data: Some(vec![1, 2, 3]),
        competition_diagram: text("Cup"),
        lw_ratio: text("1.1"),
        refractive_index: text("1.5"),
        index_gear: text("96"),
        volume: text("0.5"),
        facets_count: text("57+8"),
        shape: text("Oval"),
        designer_info: text("Ada; Journal"),
        hw_ratio: text("0.6"),
        tw_ratio: text("0.5"),
        uw_ratio: text("0.4"),
        pw_ratio: text("0.3"),
        cw_ratio: text("0.2"),
        symmetry_order: text("4"),
        mirror_symmetry: Some(true),
        designer: text("Ada"),
        source_citation: text("Journal"),
        pdf_file: text("x.pdf"),
        gem_file: text("x.gem"),
        shape_category: text("5"),
        ..FacetingDiagramDetail::default()
    }
}

fn entry_titled(title: &str) -> FacetingDiagramEntry {
    FacetingDiagramEntry {
        title: title.to_owned(),
        url: "local://x.asc".to_owned(),
        design_id: String::new(),
    }
}

/// The owner renames the design and sets the index by hand, then the
/// file is imported again with other values for both.
#[test]
fn a_hand_edited_title_and_index_survive_a_changed_file_and_the_gear_follows_it() {
    let first = import("round.asc", &asc_text("Round from file", "1.72", None));
    let mut stored = record_of(&first, 7);
    stored.title = "My round".to_owned();
    stored.refractive_index = Some("1.54".to_owned());
    stored.hand_edits = FieldSet::TITLE.with(FieldSet::REFRACTIVE_INDEX);

    // A changed gear changes the cut key. Only the source footnote establishes
    // that the new file belongs to this row.
    let revised = |note| asc_text("Round from file", "1.80", note).replace("g 96 0.0", "g 120 0.0");
    let mut other = import("round.asc", &revised(None));
    assert_eq!(
        reconcile_import(&mut other.entry, &mut other.detail, Some(&stored), true),
        ImportTarget::OtherDesign
    );
    let note = format_source_entry_footnote(stored.entry_id);
    let mut fresh = import("round.asc", &revised(Some(&note)));
    let target = reconcile_import(&mut fresh.entry, &mut fresh.detail, Some(&stored), true);
    assert_eq!(target, ImportTarget::Replaced);
    assert_eq!(fresh.entry.title, "My round");
    assert_eq!(fresh.detail.refractive_index.as_deref(), Some("1.54"));
    assert_eq!(
        fresh.detail.index_gear.as_deref(),
        Some("120"),
        "a field nobody edited follows the file"
    );
}

#[test]
fn a_title_nobody_edited_follows_the_file() {
    let first = import("round.asc", &asc_text("Round", "1.72", None));
    let stored = record_of(&first, 7);
    let mut fresh = import("round.asc", &asc_text("Round", "1.80", None));
    fresh.entry.title = "Round, second edition".to_owned();
    let target = reconcile_import(&mut fresh.entry, &mut fresh.detail, Some(&stored), true);
    assert_eq!(target, ImportTarget::Replaced);
    assert_eq!(fresh.entry.title, "Round, second edition");
}

#[test]
fn a_hand_edit_beats_a_value_the_file_supplies() {
    let mut stored = record_of(&import("a.asc", &asc_text("A", "1.72", None)), 1);
    stored.shape = Some("Pear".to_owned());
    stored.hand_edits = FieldSet::SHAPE;
    let mut detail = FacetingDiagramDetail {
        shape: Some("Round".to_owned()),
        refractive_index: Some("1.60".to_owned()),
        ..FacetingDiagramDetail::default()
    };
    let mut entry = entry_titled("A");
    assert_eq!(
        reconcile_import(&mut entry, &mut detail, Some(&stored), false),
        ImportTarget::Replaced
    );
    assert_eq!(detail.shape.as_deref(), Some("Pear"));
    assert_eq!(detail.refractive_index.as_deref(), Some("1.60"));
}

#[test]
fn a_value_the_last_file_supplied_and_this_one_does_not_is_cleared() {
    let mut stored = record_of(&import("a.asc", &asc_text("A", "1.72", None)), 1);
    stored.designer = Some("Ada".to_owned());
    stored.competition_diagram = Some("Cup".to_owned());
    stored.diagram_image_name = Some("a.png".to_owned());
    stored.diagram_image_data = Some(vec![9]);
    stored.file_fields = FieldSet::DESIGNER
        .with(FieldSet::DIAGRAM_IMAGE)
        .with(FieldSet::COMPETITION_DIAGRAM);
    let mut entry = entry_titled("A");
    let mut detail = FacetingDiagramDetail {
        competition_diagram: Some("Masters".to_owned()),
        ..FacetingDiagramDetail::default()
    };
    reconcile_import(&mut entry, &mut detail, Some(&stored), false);
    assert_eq!(detail.designer, None);
    assert_eq!(detail.diagram_image_name, None);
    assert_eq!(detail.diagram_image_data, None);
    assert_eq!(
        detail.competition_diagram.as_deref(),
        Some("Masters"),
        "a value the file still supplies is the file's"
    );
}

/// A row stored before the sets existed loses nothing.
#[test]
fn a_row_with_empty_sets_keeps_a_stored_value_the_file_leaves_blank() {
    let mut stored = record_of(&import("a.asc", &asc_text("A", "1.72", None)), 1);
    stored.designer = Some("Ada".to_owned());
    stored.page_url = "https://example.org/a".to_owned();
    stored.diagram_image_name = Some("a.png".to_owned());
    stored.diagram_image_data = Some(vec![9]);
    let mut entry = entry_titled("A");
    let mut detail = FacetingDiagramDetail {
        designer: Some("  ".to_owned()),
        ..FacetingDiagramDetail::default()
    };
    reconcile_import(&mut entry, &mut detail, Some(&stored), false);
    assert_eq!(detail.designer.as_deref(), Some("Ada"), "blank is no value");
    assert_eq!(detail.page_url, "https://example.org/a");
    assert_eq!(detail.diagram_image_name.as_deref(), Some("a.png"));
    assert_eq!(detail.diagram_image_data.as_deref(), Some(&[9_u8][..]));
}

/// Guards the two field lists of the module against a field that one of them misses.
#[test]
fn every_field_is_supplied_settled_and_kept_by_a_hand_edit() {
    let entry = entry_titled("Full");
    let detail = full_detail();
    assert_eq!(supplied_fields(&entry, &detail), FieldSet::ALL);
    assert_eq!(
        supplied_fields(&entry_titled(" "), &FacetingDiagramDetail::default()),
        FieldSet::EMPTY
    );

    let mut stored = record_of(&import("full.asc", &asc_text("Full", "1.72", None)), 3);
    let stored_detail = full_detail();
    stored.page_url.clone_from(&stored_detail.page_url);
    stored.diagram_image_name = stored_detail.diagram_image_name;
    stored.diagram_image_data = stored_detail.diagram_image_data;
    stored.competition_diagram = stored_detail.competition_diagram;
    stored.lw_ratio = stored_detail.lw_ratio;
    stored.refractive_index = stored_detail.refractive_index;
    stored.index_gear = stored_detail.index_gear;
    stored.volume = stored_detail.volume;
    stored.facets_count = stored_detail.facets_count;
    stored.shape = stored_detail.shape;
    stored.designer_info = stored_detail.designer_info;
    stored.hw_ratio = stored_detail.hw_ratio;
    stored.tw_ratio = stored_detail.tw_ratio;
    stored.uw_ratio = stored_detail.uw_ratio;
    stored.pw_ratio = stored_detail.pw_ratio;
    stored.cw_ratio = stored_detail.cw_ratio;
    stored.symmetry_order = stored_detail.symmetry_order;
    stored.mirror_symmetry = stored_detail.mirror_symmetry;
    stored.designer = stored_detail.designer;
    stored.source_citation = stored_detail.source_citation;
    stored.pdf_file = stored_detail.pdf_file;
    stored.gem_file = stored_detail.gem_file;
    stored.shape_category = stored_detail.shape_category;
    stored.title = "Mine".to_owned();

    // Every field hand-edited: an empty fresh detail comes out as the stored one.
    stored.hand_edits = FieldSet::ALL;
    let mut fresh_entry = entry_titled("From the file");
    let mut fresh = FacetingDiagramDetail::default();
    reconcile_import(&mut fresh_entry, &mut fresh, Some(&stored), false);
    assert_eq!(fresh_entry.title, "Mine");
    assert_eq!(supplied_fields(&fresh_entry, &fresh), FieldSet::ALL);
    assert_eq!(fresh.page_url, full_detail().page_url);

    // Every field supplied by the last file, none by this one: all of them are cleared.
    stored.hand_edits = FieldSet::EMPTY;
    stored.file_fields = FieldSet::ALL;
    let mut fresh_entry = entry_titled("From the file");
    let mut fresh = FacetingDiagramDetail::default();
    reconcile_import(&mut fresh_entry, &mut fresh, Some(&stored), false);
    assert_eq!(fresh_entry.title, "From the file");
    assert_eq!(
        supplied_fields(&fresh_entry, &fresh),
        FieldSet::TITLE,
        "only the title is left"
    );
}

#[test]
fn a_new_name_and_an_identical_file_are_absent_and_identical() {
    let imported = import("a.asc", &asc_text("A", "1.72", None));
    let stored = record_of(&imported, 4);
    let mut again = import("a.asc", &asc_text("A", "1.72", None));
    assert_eq!(
        reconcile_import(&mut again.entry, &mut again.detail, None, true),
        ImportTarget::Absent
    );
    assert_eq!(
        reconcile_import(&mut again.entry, &mut again.detail, Some(&stored), true),
        ImportTarget::Identical
    );
    assert_eq!(
        reconcile_import(&mut again.entry, &mut again.detail, Some(&stored), false),
        ImportTarget::Replaced,
        "the caller asked for the replacement"
    );
}

/// Two schedules with different titles under one name are two designs.
#[test]
fn two_schedules_with_different_titles_under_one_name_are_two_designs() {
    let stored = record_of(&import("round.asc", &asc_text("Round A", "1.72", None)), 4);
    let mut other = import("round.asc", &asc_text("Brilliant B", "1.72", None));
    other.detail.designer = Some("Someone else".to_owned());
    let before = other.detail.clone();
    let target = reconcile_import(&mut other.entry, &mut other.detail, Some(&stored), true);
    assert_eq!(target, ImportTarget::OtherDesign);
    assert_eq!(other.entry.title, "Brilliant B");
    assert_eq!(other.detail.designer, before.designer);
    assert_eq!(other.detail.shape, before.shape);
}

/// Two schedules with one title and different cuts are two designs, also when neither has
/// a header and the file stem is the title.
#[test]
fn two_schedules_with_one_title_and_different_cuts_are_two_designs() {
    let other_cut = |text: String| text.replace("84 76 68 60", "84 76 68 12");
    let stored = record_of(&import("round.asc", &asc_text("Round", "1.72", None)), 4);
    let mut other = import("round.asc", &other_cut(asc_text("Round", "1.72", None)));
    assert_eq!(
        reconcile_import(&mut other.entry, &mut other.detail, Some(&stored), true),
        ImportTarget::OtherDesign,
        "one title, another cut"
    );

    let headerless = |text: String| text.replace("H Round\n", "");
    let stored = record_of(
        &import("round.asc", &headerless(asc_text("Round", "1.72", None))),
        5,
    );
    let mut other = import(
        "round.asc",
        &other_cut(headerless(asc_text("Round", "1.72", None))),
    );
    assert_eq!(
        reconcile_import(&mut other.entry, &mut other.detail, Some(&stored), true),
        ImportTarget::OtherDesign,
        "no headers: the file stem is the title on both sides"
    );
}

/// The structure key ignores tier and index order and keeps side and gear.
#[test]
fn the_structure_key_ignores_tier_and_index_order_and_keeps_side_and_gear() {
    use pleochroma_formats::asc::parse_asc;

    let base = parse_asc(&asc_text("Round", "1.72", None)).expect("a valid .asc");
    let key = same_design::StructureKey::of(&base);

    let mut reordered = base.clone();
    reordered.tiers.reverse();
    for tier in &mut reordered.tiers {
        tier.indices.reverse();
    }
    assert_eq!(same_design::StructureKey::of(&reordered), key);

    let mut flipped = base.clone();
    flipped.tiers[0].angle_deg = -flipped.tiers[0].angle_deg;
    assert_ne!(same_design::StructureKey::of(&flipped), key, "other side");

    let mut regeared = base.clone();
    regeared.gear_teeth = 64;
    assert_ne!(same_design::StructureKey::of(&regeared), key, "other gear");

    let mut culet = base.clone();
    culet.tiers[1].angle_deg = -0.0;
    let mut table = base;
    table.tiers[1].angle_deg = 0.0;
    assert_ne!(
        same_design::StructureKey::of(&culet),
        same_design::StructureKey::of(&table),
        "-0.0 is the culet, +0.0 the table"
    );
}

/// A schedule with the same title and cut structure whose angle alone changed is a newer
/// version of the design, not another design.
#[test]
fn an_angle_changed_only_with_the_same_title_and_cut_is_replaced() {
    let stored = record_of(&import("round.asc", &asc_text("Round", "1.72", None)), 4);
    let mut edited = import(
        "round.asc",
        &asc_text("Round", "1.72", None).replace("-41.000000", "-40.000000"),
    );
    assert_eq!(
        reconcile_import(&mut edited.entry, &mut edited.detail, Some(&stored), true),
        ImportTarget::Replaced
    );
}

#[test]
fn an_edited_schedule_with_the_same_title_is_a_newer_version_of_the_design() {
    let stored = record_of(&import("round.asc", &asc_text("Round A", "1.72", None)), 4);
    // The title differs by case and white space only.
    let mut newer = import("round.asc", &asc_text("  ROUND a ", "1.80", None));
    let target = reconcile_import(&mut newer.entry, &mut newer.detail, Some(&stored), true);
    assert_eq!(target, ImportTarget::Replaced);
}

#[test]
fn the_source_entry_footnote_of_the_row_makes_a_retitled_file_the_same_design() {
    let stored = record_of(&import("round.asc", &asc_text("Round A", "1.72", None)), 4);
    let note = format_source_entry_footnote(4);
    let mut retitled = import(
        "round.asc",
        &asc_text("Quite another title", "1.72", Some(note.as_str())),
    );
    assert_eq!(
        reconcile_import(
            &mut retitled.entry,
            &mut retitled.detail,
            Some(&stored),
            true
        ),
        ImportTarget::Replaced
    );
    // The footnote of some other row decides nothing: the titles do.
    let other_note = format_source_entry_footnote(99);
    let mut elsewhere = import(
        "round.asc",
        &asc_text("Quite another title", "1.72", Some(other_note.as_str())),
    );
    assert_eq!(
        reconcile_import(
            &mut elsewhere.entry,
            &mut elsewhere.detail,
            Some(&stored),
            true
        ),
        ImportTarget::OtherDesign
    );
}

/// Two design ids; the writer refuses an id that is not a UUID.
pub const ID_ONE: &str = "0b5f0a8e-5a43-4d52-9c1f-7c8f3a1e2d90";
pub const ID_TWO: &str = "7c3d2f19-8a64-4e0b-b1d5-9f2a6c4e8d73";

/// The text of a small design file stating `id` and `title`.
pub fn design_text(id: &str, title: &str) -> String {
    let mut tier = TierTable::new(
        "P1",
        NativeMeetConstraint::ScaleReference { mast: 0.5 },
        Vec::new(),
    );
    tier.angle_deg = Some(-41.0);
    tier.indices = Some(vec![0.0, 24.0, 48.0, 72.0]);
    let schedule = ScheduleTable {
        gemcad_version: "5.0".to_owned(),
        gear_teeth: 96,
        gear_index_offset: 0.0,
        symmetry_order: 4,
        mirror: true,
        refractive_index: 1.54,
        headers: vec!["Header title".to_owned()],
        footnotes: Vec::new(),
        unknown: std::iter::empty().collect(),
    };
    let file = DesignFile::new(
        PreformTable::new(NativePreformShape::Block, 1.0, 1.0, 2.0),
        MaterialTable::new(None, None, None),
        schedule,
        None,
        vec![tier],
    )
    .with_meta(DesignMetadata {
        id: id.to_owned(),
        title: title.to_owned(),
        ..DesignMetadata::default()
    });
    design::to_string(&file).expect("serializes")
}

/// Two `.psdd` files are told apart by their `[meta].id`.
#[test]
fn two_design_files_are_told_apart_by_their_ids_not_by_their_titles() {
    let first = import_native_design("a.psdd", design_text(ID_ONE, "Same title").as_bytes())
        .expect("imports");
    let stored = record_of(&first, 2);

    let mut other = import_native_design("a.psdd", design_text(ID_TWO, "Same title").as_bytes())
        .expect("imports");
    assert_eq!(
        reconcile_import(&mut other.entry, &mut other.detail, Some(&stored), true),
        ImportTarget::OtherDesign,
        "another id is another design, whatever the title"
    );

    let mut retitled = import_native_design(
        "a.psdd",
        design_text(&ID_ONE.to_uppercase(), "A new title").as_bytes(),
    )
    .expect("imports");
    assert_eq!(
        reconcile_import(
            &mut retitled.entry,
            &mut retitled.detail,
            Some(&stored),
            true
        ),
        ImportTarget::Replaced,
        "the same id is the same design, whatever the title"
    );
}

#[test]
fn a_stored_file_that_cannot_be_read_counts_as_the_same_design() {
    let mut broken = record_of(&import("a.asc", &asc_text("A", "1.72", None)), 2);
    broken.attached_files[0].content = b"not an asc file".to_vec();
    let mut fresh = import("a.asc", &asc_text("Quite different", "1.72", None));
    assert_eq!(
        reconcile_import(&mut fresh.entry, &mut fresh.detail, Some(&broken), true),
        ImportTarget::Replaced
    );
}

/// A stored design file whose attachment no longer matches its hash is
/// still read (its own tables are, `parse_structure`), so it is compared by its id and does not
/// fall into the "cannot be read counts as the same design" branch.
#[test]
fn a_stored_design_file_with_a_damaged_attachment_is_still_told_apart_by_its_id() {
    let damaged_text = format!(
        "{}\n[[attachments]]\nname = \"round.pdf\"\nrole = \"pdf\"\nmime_type = \"application/pdf\"\n\
         size = 4\nsha256 = \"{}\"\ndata = \"JVBERg==\"\n",
        design_text(ID_ONE, "Same title"),
        "0".repeat(64)
    );
    assert!(
        design::parse(&damaged_text).is_err(),
        "the attachment no longer matches its hash"
    );
    assert!(
        design::parse_structure(&damaged_text).is_ok(),
        "the tables of the file stay readable"
    );
    let first = import_native_design("a.psdd", design_text(ID_ONE, "Same title").as_bytes())
        .expect("imports");
    let mut stored = record_of(&first, 2);
    stored.attached_files[0].content = damaged_text.into_bytes();

    let mut other = import_native_design("a.psdd", design_text(ID_TWO, "Same title").as_bytes())
        .expect("imports");
    assert_eq!(
        reconcile_import(&mut other.entry, &mut other.detail, Some(&stored), true),
        ImportTarget::OtherDesign,
        "another id is another design even when the stored attachment is damaged"
    );
    let mut same = import_native_design("a.psdd", design_text(ID_ONE, "Retitled").as_bytes())
        .expect("imports");
    assert_eq!(
        reconcile_import(&mut same.entry, &mut same.detail, Some(&stored), true),
        ImportTarget::Replaced,
        "the same id is the same design"
    );
}

/// A side that cannot be read at all still counts as the same design (the
/// documented rule of `reconcile_import`): an unreadable stored `.psdd` is replaced.
#[test]
fn an_unreadable_stored_design_file_counts_as_the_same_design() {
    let first = import_native_design("a.psdd", design_text(ID_ONE, "Same title").as_bytes())
        .expect("imports");
    let mut stored = record_of(&first, 2);
    stored.attached_files[0].content = b"not a design file".to_vec();
    let mut other = import_native_design("a.psdd", design_text(ID_TWO, "Same title").as_bytes())
        .expect("imports");
    assert_eq!(
        reconcile_import(&mut other.entry, &mut other.detail, Some(&stored), true),
        ImportTarget::Replaced
    );
}

/// An `.asc` imported beside a stored `.psdd` is compared with the stored `.asc`.
#[test]
fn an_asc_alone_is_compared_with_the_stored_asc_not_the_stored_design_file() {
    let mut stored = record_of(&import("round.asc", &asc_text("Round A", "1.72", None)), 4);
    // The design file beside the `.asc` states another title and comes first as the primary file.
    stored.attached_files.push(AttachedFile {
        name: "round.psdd".to_owned(),
        url: String::new(),
        content: design_text(ID_ONE, "Another title").into_bytes(),
    });
    let mut edited = import("round.asc", &asc_text("Round A", "1.80", None));
    assert_eq!(
        reconcile_import(&mut edited.entry, &mut edited.detail, Some(&stored), true),
        ImportTarget::Replaced,
        "the edited .asc is the design of the row, whatever its .psdd says"
    );

    let mut other = import("round.asc", &asc_text("Brilliant B", "1.72", None));
    assert_eq!(
        reconcile_import(&mut other.entry, &mut other.detail, Some(&stored), true),
        ImportTarget::OtherDesign,
        "an .asc with another title is another design"
    );

    // A record with no .asc falls back to its primary file.
    stored.attached_files.remove(0);
    let mut fresh = import("round.asc", &asc_text("Round A", "1.80", None));
    assert_eq!(
        reconcile_import(&mut fresh.entry, &mut fresh.detail, Some(&stored), true),
        ImportTarget::OtherDesign,
        "the stored design file states another title"
    );
}

/// A design file stored without the payloads its rows hold is stored the same way
/// every time, so importing the same file with attachments again is the identical file.
#[test]
fn reimporting_the_same_design_file_with_attachments_is_identical() {
    use crate::local::{ImportKind, import_bytes};
    use pleochroma_formats::native::design::{AttachmentBlob, AttachmentRole};

    let blobs = [
        AttachmentBlob::new("big.pdf", AttachmentRole::Pdf, vec![b'%'; 2048]),
        AttachmentBlob::new("pic.png", AttachmentRole::DiagramImage, vec![1, 2, 3]),
    ];
    let file = design::parse(&design_text(ID_ONE, "With files"))
        .expect("parses")
        .with_attachments(&blobs);
    let text = design::to_string(&file).expect("serializes");
    let import_it = || {
        import_bytes(
            "big.psdd",
            ImportKind::Design,
            text.as_bytes(),
            None,
            |_| {},
            |_| {},
        )
        .expect("imports")
        .parsed
    };
    let first = import_it();
    let stored = record_of(&first, 6);
    let mut again = import_it();
    let (target, row) = reconcile_import_among(
        &mut again.entry,
        &mut again.detail,
        std::slice::from_ref(&stored),
        &SettleRules {
            skip_identical: true,
            by_id_only: &[],
        },
    );
    assert_eq!(target, ImportTarget::Identical);
    assert_eq!(row.map(|row| row.entry_id), Some(6));
}

#[test]
fn a_renamed_import_has_the_new_url_and_attachment_names() {
    let asc = import("round.asc", &asc_text("Round", "1.72", None)).renamed("round (2).asc");
    assert_eq!(asc.entry.url, "local://round (2).asc");
    assert_eq!(asc.detail.attached_files[0].name, "round (2).asc");
    assert_eq!(asc.entry.title, "Round");

    let mut converted = import("round.asc", &asc_text("Round", "1.72", None));
    converted.entry.url = "local://round.gem".to_owned();
    converted.detail.gem_file = Some("round.gem".to_owned());
    converted.detail.attached_files[0].name = "round.asc".to_owned();
    converted
        .detail
        .attached_files
        .push(crate::model::file::AttachedFile {
            name: "round.gem".to_owned(),
            url: String::new(),
            content: vec![1],
        });
    let converted = converted.renamed("round (3).gem");
    assert_eq!(converted.entry.url, "local://round (3).gem");
    let names: Vec<&str> = converted
        .detail
        .attached_files
        .iter()
        .map(|file| file.name.as_str())
        .collect();
    assert_eq!(names, ["round (3).asc", "round (3).gem"]);
    assert_eq!(converted.detail.gem_file.as_deref(), Some("round (3).gem"));
}

#[test]
fn the_vault_reads_the_id_a_design_file_states() {
    let file = |name: &str, content: Vec<u8>| AttachedFile {
        name: name.to_owned(),
        url: String::new(),
        content,
    };
    let psdd = |id: &str| file("ring.psdd", design_text(id, "T").into_bytes());
    let asc = || file("ring.asc", asc_text("A", "1.72", None).into_bytes());
    let upper = ID_ONE.to_uppercase();
    let rows = [
        (vec![psdd(ID_ONE)], Some(ID_ONE)),
        (vec![psdd(&upper)], Some(upper.as_str())),
        (vec![psdd("")], None),
        (vec![asc()], None),
        (vec![file("ring.psdd", b"x".to_vec())], None),
        (Vec::new(), None),
        (
            vec![file("notes.txt", b"n".to_vec()), asc(), psdd(ID_ONE)],
            Some(ID_ONE),
        ),
    ];
    for (files, expected) in rows {
        assert_eq!(stated_design_id(&files).as_deref(), expected);
    }
}
