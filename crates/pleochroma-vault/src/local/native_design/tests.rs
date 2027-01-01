//! Tests of the import of a self-contained `.psdd` design file.

use super::*;
use pleochroma_formats::native::{
    MaterialTable, NativeMeetConstraint, NativePreformShape, PreformTable, TierTable,
    design::ScheduleTable,
};
#[cfg(feature = "sqlite")]
use std::collections::BTreeSet;

fn sample_design_file() -> DesignFile {
    design_file_of(vec![sample_tier("P1", -41.0)])
}

/// A tier at `angle_deg` with four indices (0, 24, 48, 72), shared with the surface-finish tests.
pub(in crate::local) fn sample_tier(name: &str, angle_deg: f64) -> TierTable {
    let mut tier = TierTable::new(
        name,
        NativeMeetConstraint::ScaleReference { mast: 0.5 },
        Vec::new(),
    );
    tier.angle_deg = Some(angle_deg);
    tier.indices = Some(vec![0.0, 24.0, 48.0, 72.0]);
    tier
}

/// A one-schedule design file of `tiers` (gear 96, symmetry 4, mirror, index 1.54), shared with
/// the surface-finish tests.
pub(in crate::local) fn design_file_of(tiers: Vec<TierTable>) -> DesignFile {
    let schedule = ScheduleTable {
        gemcad_version: "5.0".to_string(),
        gear_teeth: 96,
        gear_index_offset: 0.0,
        symmetry_order: 4,
        mirror: true,
        refractive_index: 1.54,
        headers: vec!["Stand-alone Brilliant".to_string()],
        footnotes: Vec::new(),
        unknown: std::iter::empty().collect(),
    };
    DesignFile::new(
        PreformTable::new(NativePreformShape::Block, 1.0, 1.0, 2.0),
        MaterialTable::new(None, None, None),
        schedule,
        None,
        tiers,
    )
}

fn sample_file_text() -> String {
    design::to_string(&sample_design_file()).expect("serializes")
}

fn described_file() -> DesignFile {
    let meta = DesignMetadata {
        title: "Capps Brilliant".to_string(),
        designer: "Capps, Jerry".to_string(),
        designer_info: "Capps, Jerry; Lapidary Journal, May 1994".to_string(),
        source_citation: "Lapidary Journal, May 1994".to_string(),
        source_url: "https://example.org/capps".to_string(),
        source_design_id: "cb-17".to_string(),
        shape: "Round".to_string(),
        shape_category: "5".to_string(),
        competition: "Masters".to_string(),
        pdf_file: "capps.pdf".to_string(),
        gem_file: "capps.gem".to_string(),
        notes: "Cut in quartz first".to_string(),
        tags: vec![
            "b-tag".to_string(),
            "a-tag".to_string(),
            "a-tag".to_string(),
        ],
        planner_excluded: true,
        ignored: true,
        ..DesignMetadata::default()
    };
    sample_design_file().with_meta(meta).with_attachments(&[
        AttachmentBlob::new("capps.pdf", AttachmentRole::Pdf, b"%PDF".to_vec()),
        AttachmentBlob::new("capps.png", AttachmentRole::DiagramImage, vec![1, 2, 3]),
        AttachmentBlob::new("capps.asc", AttachmentRole::Asc, b"GemCad".to_vec()),
    ])
}

#[test]
fn names_are_recognised_by_their_last_extension() {
    assert!(is_native_design_name("a.psdd"));
    assert!(is_native_design_name("A.PSDD"));
    assert!(!is_native_design_name("a.asc"));
    assert_eq!(
        native_design_attachment_position(["a.asc", "a.psdd"]),
        Some(1)
    );
    assert_eq!(native_design_attachment_position(["a.asc"]), None);
}

#[test]
fn the_design_file_stem_drops_only_the_design_extension() {
    assert_eq!(design_file_stem("Legacy.Psdd"), "Legacy");
    assert_eq!(design_file_stem("Legacy.asc"), "Legacy.asc");
}

/// A design file without an attachment the row holds is stored byte for byte.
#[test]
fn a_design_file_without_attachments_is_stored_byte_for_byte() {
    let text = sample_file_text();
    let imported = import_native_design("brilliant.psdd", text.as_bytes()).expect("imports");
    assert_eq!(imported.entry.title, "Stand-alone Brilliant");
    assert_eq!(imported.entry.url, "local://brilliant.psdd");
    assert_eq!(imported.detail.angle_settings_table.len(), 1);
    assert_eq!(imported.detail.angle_settings_table[0].facet, "P1");
    assert_eq!(imported.detail.index_gear.as_deref(), Some("96"));
    assert_eq!(imported.detail.attached_files.len(), 1);
    assert_eq!(imported.detail.attached_files[0].name, "brilliant.psdd");
    assert_eq!(imported.detail.attached_files[0].content, text.as_bytes());
}

#[test]
fn the_title_falls_back_to_the_file_stem() {
    let text = sample_file_text().replace("Stand-alone Brilliant", "");
    let imported = import_native_design("Nameless.psdd", text.as_bytes()).expect("ok");
    assert_eq!(imported.entry.title, "Nameless");
}

#[test]
fn something_that_is_not_a_design_file_is_refused() {
    assert!(import_native_design("x.psdd", b"not a design").is_err());
    assert!(import_native_design("x.psdd", &[0xFF, 0xFE]).is_err());
}
#[test]
fn meta_fills_the_row_and_the_derived_columns_still_come_from_the_tiers() {
    let text = design::to_string(&described_file()).expect("serializes");
    let imported = import_native_design("capps.psdd", text.as_bytes()).expect("imports");
    assert_eq!(imported.entry.title, "Capps Brilliant");
    assert_eq!(imported.entry.design_id, "cb-17");
    let detail = &imported.detail;
    assert_eq!(detail.designer.as_deref(), Some("Capps, Jerry"));
    assert_eq!(
        detail.designer_info.as_deref(),
        Some("Capps, Jerry; Lapidary Journal, May 1994")
    );
    assert_eq!(detail.page_url, "https://example.org/capps");
    assert_eq!(detail.shape.as_deref(), Some("Round"));
    assert_eq!(detail.shape_category.as_deref(), Some("5"));
    assert_eq!(detail.competition_diagram.as_deref(), Some("Masters"));
    assert_eq!(detail.pdf_file.as_deref(), Some("capps.pdf"));
    assert_eq!(detail.gem_file.as_deref(), Some("capps.gem"));
    // Derived, not read from `[meta]`.
    assert_eq!(detail.index_gear.as_deref(), Some("96"));
    assert_eq!(detail.symmetry_order.as_deref(), Some("4"));
    assert_eq!(detail.angle_settings_table.len(), 1);
    assert!(detail.lw_ratio.is_none() && detail.volume.is_none());
}

#[test]
fn every_attachment_is_kept_and_the_diagram_image_goes_to_the_image_fields() {
    let text = design::to_string(&described_file()).expect("serializes");
    let imported = import_native_design("capps.psdd", text.as_bytes()).expect("imports");
    let names: Vec<&str> = imported
        .detail
        .attached_files
        .iter()
        .map(|f| f.name.as_str())
        .collect();
    assert_eq!(names, ["capps.psdd", "capps.pdf", "capps.asc"]);
    assert_eq!(imported.detail.attached_files[1].content, b"%PDF");
    assert_eq!(
        imported.detail.diagram_image_name.as_deref(),
        Some("capps.png")
    );
    assert_eq!(
        imported.detail.diagram_image_data.as_deref(),
        Some(&[1u8, 2, 3][..])
    );
}

#[test]
fn verified_blobs_fill_the_row_of_a_plain_import() {
    let text = design::to_string(&described_file()).expect("serializes");
    let mut row =
        import_native_design("capps.psdd", sample_file_text().as_bytes()).expect("imports");
    let (file, blobs) = design::parse_verified(&text).expect("parses");
    apply_verified_design_file_meta(&mut row, "capps.psdd", &file, &blobs);

    assert_eq!(row.entry.title, "Capps Brilliant");
    assert_eq!(row.detail.pdf_file.as_deref(), Some("capps.pdf"));
    assert_eq!(row.detail.gem_file.as_deref(), Some("capps.gem"));
    assert_eq!(row.detail.diagram_image_name.as_deref(), Some("capps.png"));
    assert_eq!(row.extras.tags, ["a-tag", "b-tag"]);
    assert!(
        row.detail
            .attached_files
            .iter()
            .any(|f| f.name == "capps.pdf" && f.content == b"%PDF")
    );
}

#[test]
fn tags_are_sorted_and_deduplicated_in_the_extras() {
    let text = design::to_string(&described_file()).expect("serializes");
    let imported = import_native_design("capps.psdd", text.as_bytes()).expect("imports");
    assert_eq!(imported.extras.tags, ["a-tag", "b-tag"]);
    assert!(imported.extras.ignored && imported.extras.planner_excluded);
}

#[cfg(feature = "sqlite")]
#[test]
fn the_planner_exclusion_tags_and_ignored_mark_are_restored_on_the_saved_row() {
    let text = design::to_string(&described_file()).expect("serializes");
    let imported = import_native_design("capps.psdd", text.as_bytes()).expect("imports");
    let db = Database::new(Some(":memory:")).expect("in-memory db");
    let id = db
        .save_design(
            &imported.entry,
            &imported.detail,
            super::super::LOCAL_SOURCE_ID,
        )
        .expect("saves");
    apply_imported_extras(&db, id, &imported.extras).expect("applies");
    assert_eq!(
        db.planner_excluded_ids().expect("ids"),
        BTreeSet::from([id])
    );
    assert!(db.is_diagram_ignored(id).expect("flag"));
    let tags: Vec<String> = db
        .tags_for_entry(id)
        .expect("tags")
        .into_iter()
        .map(|t| t.name)
        .collect();
    assert_eq!(tags, ["a-tag", "b-tag"]);
}

/// An edge abrasion with a width that is not a number (a `.psdd` can state `nan`) is left
/// out of the stored finish, and the import still applies the tags, the ignored mark and the
/// planner mark that follow the finish.
#[cfg(feature = "sqlite")]
#[test]
fn a_nan_edge_abrasion_does_not_stop_the_rest_of_the_import_extras() {
    use crate::model::surface_finish::StoredEdgeAbrasion;

    let text = design::to_string(&described_file()).expect("serializes");
    let mut imported = import_native_design("capps.psdd", text.as_bytes()).expect("imports");
    assert!(
        imported.extras.stated >= ExtrasStated::Design,
        "the file states its finish, so the finish is written"
    );
    imported.extras.surface_finish.edge = Some(StoredEdgeAbrasion {
        width: f64::NAN,
        alpha: 0.3,
        halo_rq_nm: 4.0,
    });
    let db = Database::new(Some(":memory:")).expect("in-memory db");
    let id = db
        .save_design(
            &imported.entry,
            &imported.detail,
            super::super::LOCAL_SOURCE_ID,
        )
        .expect("saves");
    apply_imported_extras(&db, id, &imported.extras).expect("a nan edge must not fail");
    assert_eq!(db.diagram_surface_finish(id).expect("finish").edge, None);
    assert_eq!(db.tags_for_entry(id).expect("tags").len(), 2, "the tags");
    assert!(db.is_diagram_ignored(id).expect("flag"));
    assert_eq!(
        db.planner_excluded_ids().expect("ids"),
        BTreeSet::from([id])
    );
}

/// Three tiers: the first frosted as a whole, the second at two of its four facets
/// (and at a position the tier does not have), the third polished.
fn frosted_design_file() -> DesignFile {
    design_file_of(vec![
        sample_tier("C1", 35.0).with_frosting(true, Vec::new()),
        sample_tier("C2", 41.0).with_frosting(false, vec![24.0, 72.0, 13.0]),
        sample_tier("C3", 45.0),
    ])
}

#[test]
fn a_design_files_frosted_tiers_and_facets_are_read_by_tier_position_and_slot() {
    let text = design::to_string(&frosted_design_file()).expect("serializes");
    let imported = import_native_design("frosted.psdd", text.as_bytes()).expect("imports");
    assert_eq!(
        imported.extras.frosting,
        vec![
            StoredTierFrosting::whole(0),
            StoredTierFrosting {
                tier: 1,
                facets: vec![1, 3]
            },
        ]
    );
}

/// A frosted facet named by the gear twin of an index (96 on a 96 gear for
/// the zero tooth) keeps its slot.
#[test]
fn a_frosted_facet_at_the_gear_twin_of_an_index_is_stored() {
    let file = design_file_of(vec![
        sample_tier("C1", 35.0).with_frosting(false, vec![96.0]),
    ]);
    assert_eq!(
        frosting_of(&file),
        vec![StoredTierFrosting {
            tier: 0,
            facets: vec![0]
        }]
    );
    // The pre-gear mapping dropped it.
    assert_eq!(
        frosting_of_with(&file, WheelMatch::Exact),
        [] as [StoredTierFrosting; 0]
    );
}

#[test]
fn a_gcs_import_records_its_frosting_through_with_frosting() {
    use pleochroma_formats::gcs::GcsTierFrosting;
    let text = sample_file_text();
    let imported = import_native_design("plain.psdd", text.as_bytes())
        .expect("imports")
        .with_frosting(&[
            (2, GcsTierFrosting::Facets(vec![0, 2])),
            (0, GcsTierFrosting::Whole),
        ]);
    assert_eq!(
        imported.extras.frosting,
        vec![
            StoredTierFrosting::whole(0),
            StoredTierFrosting {
                tier: 2,
                facets: vec![0, 2]
            },
        ]
    );
}

#[cfg(feature = "sqlite")]
#[test]
fn the_frosting_is_stored_with_the_row_and_a_reimport_without_it_clears_it() {
    let text = design::to_string(&frosted_design_file()).expect("serializes");
    let imported = import_native_design("frosted.psdd", text.as_bytes()).expect("imports");
    let db = Database::new(Some(":memory:")).expect("in-memory db");
    let id = db
        .save_design(
            &imported.entry,
            &imported.detail,
            super::super::LOCAL_SOURCE_ID,
        )
        .expect("saves");
    apply_imported_extras(&db, id, &imported.extras).expect("applies");
    assert_eq!(
        db.diagram_frosting(id).expect("reads"),
        imported.extras.frosting
    );
    assert_eq!(
        db.get_diagram_full(id)
            .expect("reads")
            .expect("a row")
            .frosting,
        imported.extras.frosting
    );

    // A source that cannot state frosting (a plain `.asc`) leaves the row's alone.
    apply_imported_extras(&db, id, &ImportedExtras::default()).expect("applies");
    assert_eq!(
        db.diagram_frosting(id).expect("reads"),
        imported.extras.frosting
    );

    // The same design re-imported from a design file that states no frosting: the row's
    // frosting is replaced, not kept.
    let plain =
        import_native_design("frosted.psdd", sample_file_text().as_bytes()).expect("imports");
    assert_eq!(plain.extras.stated, ExtrasStated::Design);
    apply_imported_extras(&db, id, &plain.extras).expect("applies");
    assert_eq!(db.diagram_frosting(id).expect("reads").len(), 0);
}

/// A schedule imported with its design file beside it states what that file states, and a
/// beside file that does not read stays attached and sets nothing.
#[test]
fn a_design_file_beside_a_schedule_fills_the_extras_and_the_meta() {
    use super::super::importer::{ImportKind, import_bytes};
    const SCHEDULE: &str = "GemCad 5.0\ng 96 0.0\ny 4 y\nI 1.54\nH Beside\n\
a -41.000000 0.5 0 24 48 72\n";
    let text = design::to_string(&frosted_design_file().with_meta(DesignMetadata {
        designer: "Capps, Jerry".to_string(),
        tags: vec!["beside".to_string()],
        ..DesignMetadata::default()
    }))
    .expect("serializes");
    let imported = import_bytes(
        "x.asc",
        ImportKind::Asc,
        SCHEDULE.as_bytes(),
        Some(("x.psdd", text.as_bytes())),
        |_| {},
        |_| {},
    )
    .unwrap_or_else(|failure| panic!("{failure}"))
    .parsed;
    assert_eq!(
        imported.extras.frosting,
        vec![
            StoredTierFrosting::whole(0),
            StoredTierFrosting {
                tier: 1,
                facets: vec![1, 3]
            },
        ]
    );
    assert_eq!(imported.extras.stated, ExtrasStated::Design);
    assert_eq!(imported.extras.tags, ["beside"]);
    assert_eq!(imported.detail.designer.as_deref(), Some("Capps, Jerry"));
    let names: Vec<&str> = imported
        .detail
        .attached_files
        .iter()
        .map(|f| f.name.as_str())
        .collect();
    assert_eq!(names, ["x.asc", "x.psdd"]);

    let unreadable = import_bytes(
        "x.asc",
        ImportKind::Asc,
        SCHEDULE.as_bytes(),
        Some(("x.psdd", b"not a design".as_slice())),
        |_| {},
        |_| {},
    )
    .unwrap_or_else(|failure| panic!("{failure}"))
    .parsed;
    assert_eq!(unreadable.extras, ImportedExtras::default());
    assert_eq!(unreadable.detail.attached_files.len(), 2);
}

/// Importing a plain schedule over a row the editor wrote leaves the frosting, the axis, the
/// finish and the inclusion choice of that row as they are.
#[cfg(feature = "sqlite")]
#[test]
fn a_plain_schedule_reimport_keeps_the_render_state_of_the_row() {
    let text = design::to_string(&frosted_design_file()).expect("serializes");
    let from_design = import_native_design("frosted.psdd", text.as_bytes()).expect("imports");
    let db = Database::new(Some(":memory:")).expect("in-memory db");
    let id = db
        .save_design(
            &from_design.entry,
            &from_design.detail,
            super::super::LOCAL_SOURCE_ID,
        )
        .expect("saves");
    apply_imported_extras(&db, id, &from_design.extras).expect("applies");
    let stated = db.diagram_frosting(id).expect("reads");
    assert!(!stated.is_empty(), "the design states its frosting");

    let plain = super::super::import_asc(
        "frosted.asc",
        "GemCad 5.0\ng 96 0.0\ny 4 y\nI 1.54\nH Plain\na 35.000000 0.5 0 24\n",
        None,
    )
    .expect("a schedule");
    assert_eq!(plain.extras.stated, ExtrasStated::Nothing);
    apply_imported_extras(&db, id, &plain.extras).expect("applies");
    assert_eq!(db.diagram_frosting(id).expect("reads"), stated);
}

/// A `.psdd`'s concave tiers reach `concave_tiers` and `concave_facets` in the vault, so
/// the "concave only" filter finds the design on every platform.
#[test]
fn a_design_files_concave_tiers_are_counted_on_the_row() {
    let concave = |facets: usize| pleochroma_formats::native::ConcaveTierTable {
        name: "Dish".to_string(),
        angle_deg: -30.0,
        indices: (0..facets)
            .map(|i| f64::from(u32::try_from(i).unwrap()))
            .collect(),
        instructions: String::new(),
        tool: "SPH".to_string(),
        tool_azimuth_deg: 0.0,
        displacement: [0.0; 3],
        diameter_ratio: 0.2,
        tool_angle_deg: None,
        motion: "plunge".to_string(),
        concave_tier_id: None,
        unknown: std::iter::empty().collect(),
    };
    let file = sample_design_file().with_concave_tiers(vec![concave(2), concave(3)]);
    let text = design::to_string(&file).expect("serializes");
    let imported = import_native_design("dish.psdd", text.as_bytes()).expect("imports");
    assert_eq!(imported.detail.concave_tiers, 2);
    assert_eq!(imported.detail.concave_facets, 5);
}

/// A design file whose render effects set the crystal axis (`enabled` or not).
fn oriented_design_file(enabled: bool) -> DesignFile {
    design_file_of(vec![sample_tier("C1", 35.0)]).with_render_effects(design::RenderEffectsTable {
        inclusion_sigma_s: 0.0,
        c_axis_override_enabled: enabled,
        c_axis_tilt_deg: 30.0,
        c_axis_azimuth_deg: 120.0,
        c_axis_second_azimuth_deg: Some(20.0),
        girdle_frosted: false,
        edge_rounding_radius: 0.0,
        ..design::RenderEffectsTable::default()
    })
}

/// The text of a design file whose render effects set the crystal axis to tilt 30,
/// azimuth 120, second 20 (`enabled` or not), for the vault's migration tests.
pub fn oriented_design_text(enabled: bool) -> String {
    design::to_string(&oriented_design_file(enabled)).expect("serializes")
}

/// The readers of a stored file's own tables never decode its attachments, so a file whose
/// attachment no longer matches its hash still yields its axis and row state; an import, which
/// stores the attachments, still refuses it.
#[test]
fn the_row_state_of_stored_bytes_is_read_without_decoding_the_attachments() {
    let file = oriented_design_file(true).with_attachments(&[AttachmentBlob::new(
        "x.pdf",
        AttachmentRole::Pdf,
        b"%PDF".to_vec(),
    )]);
    let text = design::to_string(&file).expect("serializes");
    // The base64 of "%PDF" is `JVBERg==`; `JVBERQ==` is the same length and decodes to "%PDE".
    assert!(
        text.contains("JVBERg=="),
        "the attachment is written inline"
    );
    let damaged = text.replace("JVBERg==", "JVBERQ==");
    assert!(
        design::parse(&damaged).is_err(),
        "the attachment no longer matches its hash"
    );
    let axis = PreviewAxis {
        tilt_deg: 30.0,
        azimuth_deg: 120.0,
        second_deg: Some(20.0),
    };
    assert_eq!(preview_axis_of_bytes(damaged.as_bytes()), Some(axis));
    assert_eq!(
        extras_of_bytes(damaged.as_bytes()).map(|extras| extras.preview_axis),
        Some(Some(axis))
    );
    assert!(import_native_design("x.psdd", damaged.as_bytes()).is_err());
}

#[cfg(feature = "sqlite")]
#[test]
fn a_design_files_own_crystal_axis_is_stored_with_the_row_and_follows_the_file() {
    let text = design::to_string(&oriented_design_file(true)).expect("serializes");
    let imported = import_native_design("axis.psdd", text.as_bytes()).expect("imports");
    let axis = PreviewAxis {
        tilt_deg: 30.0,
        azimuth_deg: 120.0,
        second_deg: Some(20.0),
    };
    assert_eq!(imported.extras.preview_axis, Some(axis));
    let db = Database::new(Some(":memory:")).expect("in-memory db");
    let id = db
        .save_design(
            &imported.entry,
            &imported.detail,
            super::super::LOCAL_SOURCE_ID,
        )
        .expect("saves");
    apply_imported_extras(&db, id, &imported.extras).expect("applies");
    assert_eq!(db.preview_axis(id).expect("reads"), Some(axis));

    // The same design saved with the override switched off: the stored axis goes.
    let text = design::to_string(&oriented_design_file(false)).expect("serializes");
    let imported = import_native_design("axis.psdd", text.as_bytes()).expect("imports");
    assert_eq!(imported.extras.preview_axis, None);
    apply_imported_extras(&db, id, &imported.extras).expect("applies");
    assert_eq!(db.preview_axis(id).expect("reads"), None);
}

#[test]
fn a_file_without_meta_imports_exactly_as_before() {
    let text = sample_file_text();
    let imported = import_native_design("plain.psdd", text.as_bytes()).expect("imports");
    // The file states all four render-state fields, and states none of them.
    assert_eq!(
        imported.extras,
        ImportedExtras {
            stated: ExtrasStated::Design,
            ..ImportedExtras::default()
        }
    );
    assert!(imported.detail.designer.is_none());
    assert!(imported.detail.diagram_image_data.is_none());
    assert_eq!(imported.detail.attached_files.len(), 1);
}
