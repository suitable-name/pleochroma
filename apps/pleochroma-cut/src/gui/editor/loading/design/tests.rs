//! Tests of resolving a design from a catalogue record: the attached design file, the attached
//! schedule with its frosting, and the angle-table reconstruction.

use super::super::RecoveryNotice;
use super::*;
use crate::gui::batch::test_records::ASC_TEXT;
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_formats::native::design::DESIGN_EXTENSION_DOTTED;
use pleochroma_vault::model::{entry::FullDiagramRecord, file::AttachedFile};

fn empty_full_record() -> FullDiagramRecord {
    FullDiagramRecord {
        entry_id: 1,
        title: "Test Design".to_string(),
        url: "local://test.asc".to_string(),
        design_id: None,
        page_url: String::new(),
        diagram_image_name: None,
        diagram_image_data: None,
        competition_diagram: None,
        lw_ratio: None,
        refractive_index: None,
        index_gear: None,
        volume: None,
        facets_count: None,
        shape: None,
        designer_info: None,
        hw_ratio: None,
        tw_ratio: None,
        uw_ratio: None,
        pw_ratio: None,
        cw_ratio: None,
        symmetry_order: None,
        mirror_symmetry: None,
        designer: None,
        source_citation: None,
        pdf_file: None,
        gem_file: None,
        shape_category: None,
        angle_settings: Vec::new(),
        attached_files: Vec::new(),
        frosting: Vec::new(),
        hand_edits: pleochroma_vault::model::FieldSet::EMPTY,
        file_fields: pleochroma_vault::model::FieldSet::EMPTY,
    }
}

#[test]
fn a_panic_of_the_gcs_reader_states_no_ri_range() {
    let schedule = Design::new(
        pleochroma_cut_core::PreformSpec::block(2.0, 1.0, 2.0),
        pleochroma_cut_core::ScheduleMeta::standard_round_brilliant(),
        pleochroma_cut_core::ConstraintTier::standard_round_brilliant(),
    )
    .to_asc_schedule()
    .expect("the design exports");
    let range = RiRangeChoice::Designer {
        low: 1.54,
        high: Some(1.76),
    };
    let gcs = pleochroma_formats::gcs::to_gcs_string_with_ri_range(&schedule, &[], range)
        .expect("the schedule writes as .gcs")
        .into_bytes();
    let unarmed = gcs_bytes_ri_range(&gcs);
    assert_eq!(unarmed, range);
    crate::gui::background::panic_in_next_guard("reading the RI range of a .gcs file");
    assert_eq!(gcs_bytes_ri_range(&gcs), RiRangeChoice::Off);
    assert_eq!(gcs_bytes_ri_range(&gcs), unarmed);
}

#[test]
fn a_panic_of_the_schedule_conversion_names_the_attachment() {
    let mut full = empty_full_record();
    full.attached_files.push(AttachedFile {
        name: "x.gem".to_string(),
        url: String::new(),
        content: b"not a gem".to_vec(),
    });
    crate::gui::background::panic_in_next_guard("converting an attached design file");
    let Some(Err(error)) = design_from_schedule_attachment(&full, &READERS) else {
        panic!("the panic is an error");
    };
    assert_eq!(error.message, "'x.gem': internal error: deliberate");
    assert!(!error.concave);

    let Some(Err(error)) = design_from_schedule_attachment(&full, &READERS) else {
        panic!("the file does not read");
    };
    assert!(error.message.starts_with("'x.gem': "), "{}", error.message);
    assert!(!error.message.contains("internal error"), "{}", error.message);
}

#[test]
fn a_panic_while_a_design_file_is_resolved_falls_back_to_the_angle_table() {
    use crate::gui::{
        batch::test_records::{design_file_text, record_with},
        editor::{CataloguePlanesSource, resolve_catalogue_planes_with_frosting},
    };
    use pleochroma_cut_core::material::MaterialSelection;

    let text = design_file_text(MaterialSelection::none(), None, None);
    let full = record_with("a.psdd", text.into_bytes());
    crate::gui::background::panic_in_next_guard("resolving a library design file");
    let (planes, _) = resolve_catalogue_planes_with_frosting(&full);
    assert_eq!(planes.source, CataloguePlanesSource::AngleTable);
    assert_eq!(
        planes.recovery_notice.as_deref(),
        Some("internal error: deliberate")
    );

    let (planes, _) = resolve_catalogue_planes_with_frosting(&full);
    assert_eq!(planes.source, CataloguePlanesSource::DesignFile);
}

/// A frosted standard round brilliant as `.gcs` bytes: tier 1 whole, tier 3 at its facet
/// slots 1 and 3.
fn frosted_gcs() -> (
    Vec<u8>,
    Vec<(usize, pleochroma_formats::gcs::GcsTierFrosting)>,
) {
    use pleochroma_cut_core::{ConstraintTier, PreformSpec, ScheduleMeta};
    use pleochroma_formats::gcs::GcsTierFrosting;
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let schedule = design.to_asc_schedule().expect("the design exports");
    let frosting = vec![
        (1, GcsTierFrosting::Whole),
        (3, GcsTierFrosting::Facets(vec![1, 3])),
    ];
    let text = pleochroma_formats::gcs::to_gcs_string_with_frosting(&schedule, &frosting)
        .expect("the schedule writes as .gcs");
    (text.into_bytes(), frosting)
}

/// The frosting the editor's design must carry for [`frosted_gcs`].
fn assert_frosted_like_the_gcs(design: &Design) {
    use pleochroma_cut_core::TierFrosting;
    assert_eq!(design.tier_frosting(1), Some(&TierFrosting::Tier));
    let slots: Vec<f64> = [1_usize, 3]
        .iter()
        .map(|&slot| design.tiers[3].indices[slot])
        .collect();
    assert_eq!(design.tier_frosting(3), Some(&TierFrosting::Facets(slots)));
    assert_eq!(design.tier_frosting.len(), 2, "no other tier is frosted");
}

/// The library import of a `.gcs` opens in the editor with its tier and facets frosted; the
/// polished twin opens polished.
///
/// The converted `.asc` comes first, the original `.gcs` beside it, and the frosting is in
/// the side table.
#[test]
fn a_library_design_imported_from_a_frosted_gcs_opens_with_its_frosting() {
    use crate::gui::library::local::{ForeignFormat, convert_foreign_design};
    use pleochroma_vault::{
        db::sqlite::Database,
        local::{LOCAL_SOURCE_ID, apply_imported_extras, import_asc},
    };
    let (gcs, stated) = frosted_gcs();
    let converted = convert_foreign_design(ForeignFormat::Gcs, &gcs).expect("converts");
    assert_eq!(converted.frosting, stated);

    // What `gui::library::local::import::pipeline` does with it.
    let mut parsed = import_asc("rb.gcs", &converted.asc_text, None)
        .expect("the converted text parses")
        .with_frosting(&converted.frosting);
    parsed.detail.attached_files[0].name = "rb.asc".to_string();
    parsed.detail.attached_files.push(AttachedFile {
        name: "rb.gcs".to_string(),
        url: String::new(),
        content: gcs,
    });
    let db = Database::new(Some(":memory:")).expect("an in-memory database");
    let id = db
        .save_design(&parsed.entry, &parsed.detail, LOCAL_SOURCE_ID)
        .expect("saves");
    apply_imported_extras(&db, id, &parsed.extras).expect("applies the frosting");

    let full = db.get_diagram_full(id).expect("reads").expect("a row");
    assert!(!full.frosting.is_empty(), "the row carries the frosting");
    // The first `.asc` is what opens (and cannot state frosting): the stored rows apply.
    let names: Vec<&str> = full
        .attached_files
        .iter()
        .map(|f| f.name.as_str())
        .collect();
    assert_eq!(names, ["rb.asc", "rb.gcs"]);
    let loaded = design_from_full_record(&full).expect("opens");
    assert_frosted_like_the_gcs(&loaded.design);

    // The same record with no stored rows (a library from before the side table) opens
    // polished from the `.asc`.
    let mut old = full.clone();
    old.frosting.clear();
    let loaded = design_from_full_record(&old).expect("opens");
    assert!(loaded.design.tier_frosting.is_empty());
}

/// A record whose only design file is a `.gcs` states its frosting itself: it applies when
/// no stored rows exist, and the stored rows win when they do.
#[test]
fn a_gcs_only_record_applies_its_own_frosting_unless_rows_are_stored() {
    use pleochroma_vault::model::frosting::StoredTierFrosting;
    let (gcs, _) = frosted_gcs();
    let mut full = empty_full_record();
    full.attached_files.push(AttachedFile {
        name: "rb.gcs".to_string(),
        url: String::new(),
        content: gcs,
    });
    let loaded = design_from_full_record(&full).expect("opens");
    assert_frosted_like_the_gcs(&loaded.design);

    full.frosting = vec![StoredTierFrosting::whole(0)];
    let loaded = design_from_full_record(&full).expect("opens");
    assert_eq!(
        loaded.design.tier_frosting.len(),
        1,
        "the stored rows replace it"
    );
    assert!(loaded.design.tier_is_frosted(0));
}

/// Entry 7 as a remote library with a one-tier `.asc` and `native` as its `.psdd` gives it.
fn read_remote_with_native(native: Vec<u8>) -> FullDiagramRecord {
    use crate::gui::library::remote::{fake_remote, read_remote_entry};
    let files = [
        ("cut.asc", ASC_TEXT.as_bytes().to_vec()),
        ("cut.psdd", native),
    ];
    read_remote_entry(&fake_remote(&files), 7, None).expect("read")
}

#[test]
fn a_remote_concave_design_opens_with_its_concave_tiers() {
    let native = pleochroma_cut_core::native::design_to_string(
        &Design::concave_fixture(),
        None,
        &pleochroma_cut_core::native::DesignExtras::default(),
    )
    .expect("serializes")
    .into_bytes();
    let loaded = design_from_full_record(&read_remote_with_native(native)).expect("opens");
    assert_eq!(loaded.design.concave_tiers.len(), 2);
    assert!(!loaded.used_placeholder);
    assert_eq!(loaded.asc_filename.as_deref(), Some("cut.asc"));
    assert!(super::super::recovery_notice(&loaded.design).is_none());
}

#[test]
fn a_damaged_remote_native_file_falls_back_to_the_instructions() {
    let full = read_remote_with_native(b"not a design".to_vec());
    let loaded = design_from_full_record(&full).expect("opens");
    assert_eq!(loaded.design.tiers.len(), 1);
    let notice = super::super::recovery_notice(&loaded.design);
    assert!(
        matches!(
            &notice,
            Some(RecoveryNotice::DamagedFile { cause, rebuilt: false })
                if cause.contains("cut.psdd")
        ),
        "{notice:?}"
    );
}

#[test]
fn a_remote_design_without_a_file_opens_as_the_local_one_does() {
    use crate::gui::library::remote::read_remote_entry;
    use pleochroma_library_mirror::testing::{FakeTransport, design_record};
    use pleochroma_net::library::AngleSettingWire;

    let mut local = crate::gui::batch::test_records::angle_table_record();
    let mut record = design_record(7, "Synthetic", "https://example.test/7", "1.0");
    record.index_gear.clone_from(&local.index_gear);
    record.refractive_index.clone_from(&local.refractive_index);
    record.lw_ratio.clone_from(&local.lw_ratio);
    record.angle_settings = local
        .angle_settings
        .iter()
        .map(|row| AngleSettingWire {
            order_index: row.order_index,
            facet: row.facet.clone(),
            angle: row.angle.clone(),
            index: row.index.clone(),
            notes: row.notes.clone(),
            tool_line: row.tool_line.clone(),
            tool: row.tool.clone(),
        })
        .collect();
    let transport = FakeTransport::new(Vec::new(), vec![record]).for_browse();
    let mut remote = read_remote_entry(&transport, 7, None).expect("read");

    let opened = |full: &FullDiagramRecord| {
        let loaded = load_catalogue_design(full).map(|attached| attached.loaded)?;
        assert!(loaded.used_placeholder);
        assert_eq!(
            super::super::recovery_notice(&loaded.design),
            Some(RecoveryNotice::AngleTable)
        );
        Ok::<_, String>(
            loaded
                .design
                .tiers
                .iter()
                .map(|tier| (tier.name.clone(), tier.angle_deg, tier.indices.clone()))
                .collect::<Vec<_>>(),
        )
    };
    let tiers = opened(&local).expect("the local design opens");
    assert_eq!(opened(&remote).expect("the remote design opens"), tiers);

    local.angle_settings.clear();
    remote.angle_settings.clear();
    let refused = opened(&local).expect_err("nothing to load");
    assert_eq!(opened(&remote).expect_err("nothing to load"), refused);
}

#[test]
fn design_from_full_record_prefers_a_real_attached_asc_file() {
    let mut full = empty_full_record();
    full.attached_files
        .push(pleochroma_vault::model::file::AttachedFile {
            name: "design.asc".to_string(),
            url: String::new(),
            content: ASC_TEXT.as_bytes().to_vec(),
        });
    let loaded = design_from_full_record(&full).unwrap();
    assert!(!loaded.used_placeholder);
    assert_eq!(loaded.asc_filename.as_deref(), Some("design.asc"));
    assert!(loaded.original_asc_text.is_some());
    assert_eq!(loaded.design.tiers.len(), 1);
    // A lone tier with no explicit anchor gets its own real recorded mast
    // borrowed as a `ScaleReference` anchor by `Design::from_asc_schedule`
    // (see that function's doc comment) -- not a placeholder zero.
    match loaded.design.tiers[0].constraint {
        MeetConstraint::ScaleReference(v) => assert!((v - 0.649_912_34).abs() < 1e-9),
        ref other => panic!("expected a borrowed ScaleReference anchor, got {other:?}"),
    }
}

/// An attached `.psdd` file with unusable concave tiers is an error: the
/// `.asc` beside it has none, so using it would lose them on the next Save.
#[test]
fn an_attached_design_file_with_unusable_concave_tiers_is_not_skipped() {
    let text = pleochroma_cut_core::native::design_to_string(
        &Design::concave_fixture(),
        None,
        &pleochroma_cut_core::native::DesignExtras::default(),
    )
    .expect("serializes");
    assert!(text.contains("tool = \"CYL\""));
    let forged = text.replace("tool = \"CYL\"", "tool = \"XYZ\"");
    let mut full = empty_full_record();
    full.attached_files.push(AttachedFile {
        name: "design.asc".to_string(),
        url: String::new(),
        content: ASC_TEXT.as_bytes().to_vec(),
    });
    full.attached_files.push(AttachedFile {
        name: format!("design{DESIGN_EXTENSION_DOTTED}"),
        url: String::new(),
        content: forged.into_bytes(),
    });
    let message = design_from_full_record(&full)
        .err()
        .expect("a load failure");
    assert!(message.contains("concave"), "{message}");
    let mut approximate = crate::gui::batch::test_records::angle_table_record();
    approximate.attached_files.clone_from(&full.attached_files);
    let planes = crate::gui::editor::resolve_catalogue_planes(&approximate);
    assert!(
        planes
            .concave_error
            .as_deref()
            .is_some_and(|reason| reason.contains("concave"))
    );
    let counted = std::sync::Mutex::new(std::collections::BTreeSet::new());
    assert!(
        crate::gui::batch::record_planes_with_frosting_for_batch(&approximate, &counted).is_err()
    );
    // The intact file opens with its tiers.
    full.attached_files[1].content = text.into_bytes();
    let loaded = design_from_full_record(&full).expect("opens");
    assert_eq!(loaded.design.concave_tiers.len(), 2);
}

/// A record whose attachments hold a `.asc` AND a self-contained design file opens
/// from the design file (every tier of it), under the `.asc`'s name.
#[test]
fn design_from_full_record_prefers_an_attached_design_file() {
    attached_design_file_is_preferred_over_the_asc(&format!("round{DESIGN_EXTENSION_DOTTED}"));
}

fn attached_design_file_is_preferred_over_the_asc(design_name: &str) {
    use pleochroma_cut_core::{ConstraintTier, PreformSpec, ScheduleMeta, native::DesignExtras};
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let text =
        pleochroma_cut_core::native::design_to_string(&design, None, &DesignExtras::default())
            .expect("serializes");
    let asc = ASC_TEXT.as_bytes();
    let mut full = empty_full_record();
    full.attached_files.push(AttachedFile {
        name: "round.asc".to_string(),
        url: String::new(),
        content: asc.to_vec(),
    });
    full.attached_files.push(AttachedFile {
        name: design_name.to_string(),
        url: String::new(),
        content: text.into_bytes(),
    });
    let loaded = design_from_full_record(&full).unwrap();
    assert!(!loaded.used_placeholder);
    assert_eq!(loaded.design.tiers.len(), design.tiers.len());
    assert_eq!(loaded.asc_filename.as_deref(), Some("round.asc"));
    assert!(loaded.original_asc_text.is_some());

    // Alone, the design file names the design after itself and has no `.asc` text.
    full.attached_files.remove(0);
    let lone = design_from_full_record(&full).unwrap();
    assert_eq!(lone.asc_filename.as_deref(), Some("round.asc"));
    assert_eq!(lone.original_asc_text, None);
    assert_eq!(lone.design.tiers.len(), design.tiers.len());
}

/// An attached design file that does not parse leaves the `.asc` beside it
/// to load, and is not used on its own.
#[test]
fn an_unreadable_design_attachment_is_not_used() {
    let mut full = empty_full_record();
    full.attached_files.push(AttachedFile {
        name: "design.asc".to_string(),
        url: String::new(),
        content: ASC_TEXT.as_bytes().to_vec(),
    });
    full.attached_files.push(AttachedFile {
        name: format!("design{DESIGN_EXTENSION_DOTTED}"),
        url: String::new(),
        content: b"not a design".to_vec(),
    });
    let loaded = design_from_full_record(&full).unwrap();
    assert_eq!(loaded.design.tiers.len(), 1, "the .asc still loads");
    let notice =
        super::super::recovery_notice(&loaded.design).expect("the native error is retained");
    assert!(
        matches!(
            notice,
            RecoveryNotice::DamagedFile { cause, rebuilt: false } if cause.contains("design.psdd")
        ),
        "{notice:?}"
    );
    let native = pleochroma_cut_core::native::design_to_string(
        &loaded.design,
        None,
        &pleochroma_cut_core::native::DesignExtras::default(),
    )
    .expect("save recovered design");
    let reopened = design_from_str(&native).expect("reopen the recovery");
    assert_eq!(
        super::super::recovery_notice(&reopened.design),
        Some(notice)
    );

    let unsupported = native
        .lines()
        .map(|line| {
            if line.starts_with("version =") {
                "version = 99999"
            } else {
                line
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert_ne!(
        unsupported,
        native.trim_end(),
        "the test changes the format version"
    );
    full.attached_files[1].content = unsupported.into_bytes();
    let recovered = load_catalogue_design(&full).expect("the legacy schedule remains readable");
    let notice = super::super::recovery_notice(&recovered.loaded.design)
        .expect("the version error is retained");
    assert!(
        matches!(
            notice,
            RecoveryNotice::DamagedFile { cause, rebuilt: false }
                if cause.to_ascii_lowercase().contains("version")
        ),
        "{notice:?}"
    );

    full.attached_files.remove(0);
    full.attached_files[0].content = Vec::new();
    assert!(
        matches!(
            design_from_design_attachment(&full, &READERS),
            Some(Err(error)) if !error.concave
        ),
        "an unreadable lone design file retains its typed error"
    );
}

/// A record with no refractive index and no design
/// file reconstructs under the placeholder 1.54 (never 0.0), so every assertion here holds
/// under that value.
#[test]
fn design_from_full_record_falls_back_to_the_angle_table_when_no_asc_is_attached() {
    let mut full = empty_full_record();
    full.angle_settings
        .push(pleochroma_vault::model::angle::AngleSetting {
            order_index: 0,
            facet: "T".to_string(),
            angle: "0".to_string(),
            index: String::new(),
            notes: String::new(),
            ..Default::default()
        });
    let loaded = design_from_full_record(&full).unwrap();
    assert!(loaded.used_placeholder);
    assert_eq!(loaded.asc_filename, None);
    assert_eq!(loaded.original_asc_text, None);
    assert_eq!(loaded.design.tiers.len(), 1);
    // The reconstruction's own documented placeholder mast (0.0) is what gets
    // borrowed as this lone tier's `ScaleReference` anchor.
    assert_eq!(
        loaded.design.tiers[0].constraint,
        MeetConstraint::ScaleReference(0.0)
    );
    assert!(
        (loaded.design.meta.refractive_index - STAND_IN_REFRACTIVE_INDEX).abs() < 1e-12,
        "the reconstruction carries the 1.54 placeholder, not 0.0"
    );
    assert!((STAND_IN_REFRACTIVE_INDEX - 1.54).abs() < 1e-12);
}

/// A record whose only design file is a `.gem` opens with the `.gem`'s real masts, not the
/// zero-mast angle-table placeholder.
#[test]
fn design_from_full_record_opens_a_gem_only_record_with_real_masts() {
    use crate::gui::library::local::test_gem::{SYNTHETIC_GEM_TIERS, encode_gem};
    let mut full = empty_full_record();
    full.attached_files.push(AttachedFile {
        name: "Synthetic.GEM".to_string(),
        url: String::new(),
        content: encode_gem(SYNTHETIC_GEM_TIERS, 96, "Synthetic Gem"),
    });
    // An angle-table row too, as a scraped catalogue detail has: the `.gem`
    // must win over it.
    full.angle_settings
        .push(pleochroma_vault::model::angle::AngleSetting {
            order_index: 0,
            facet: "T".to_string(),
            angle: "0".to_string(),
            index: String::new(),
            notes: String::new(),
            ..Default::default()
        });
    let loaded = design_from_full_record(&full).expect("a .gem-only record loads");
    assert!(!loaded.used_placeholder);
    assert_eq!(loaded.asc_filename.as_deref(), Some("Synthetic.asc"));
    assert_eq!(loaded.design.tiers.len(), SYNTHETIC_GEM_TIERS.len());
    let schedule = loaded
        .design
        .to_asc_schedule()
        .expect("the .gem's masts anchor every tier");
    assert_eq!(schedule.tiers.len(), SYNTHETIC_GEM_TIERS.len());
    for (tier, spec) in schedule.tiers.iter().zip(SYNTHETIC_GEM_TIERS) {
        assert!(
            (tier.mast.abs() - spec.2).abs() < 1e-6,
            "tier {} must keep the .gem's real mast {}, got {}",
            spec.0,
            spec.2,
            tier.mast
        );
    }
}

/// A corrupt `.gem` falls back to the angle table, exactly like an `.asc`
/// that fails to parse.
#[test]
fn design_from_full_record_falls_back_when_the_gem_does_not_parse() {
    let mut full = empty_full_record();
    full.attached_files.push(AttachedFile {
        name: "broken.gem".to_string(),
        url: String::new(),
        content: vec![1, 2, 3],
    });
    full.angle_settings
        .push(pleochroma_vault::model::angle::AngleSetting {
            order_index: 0,
            facet: "T".to_string(),
            angle: "0".to_string(),
            index: String::new(),
            notes: String::new(),
            ..Default::default()
        });
    let loaded = design_from_full_record(&full).expect("the angle table still loads");
    assert!(loaded.used_placeholder);
}

/// A record with only a one-row angle table, titled "Test Design".
fn one_row_record() -> FullDiagramRecord {
    let mut full = empty_full_record();
    full.angle_settings
        .push(pleochroma_vault::model::angle::AngleSetting {
            order_index: 0,
            facet: "T".to_string(),
            angle: "0".to_string(),
            ..Default::default()
        });
    full
}

/// The record that falls back to its angle table says so, with one marker header.
#[test]
fn an_angle_table_design_is_announced_without_an_attachment() {
    let loaded = design_from_full_record(&one_row_record()).expect("the table loads");
    assert_eq!(
        super::super::recovery_notice(&loaded.design),
        Some(RecoveryNotice::AngleTable)
    );
    let markers = loaded
        .design
        .meta
        .headers
        .iter()
        .filter(|header| pleochroma_formats::asc::is_reconstruction_marker(header))
        .count();
    assert_eq!(markers, 1);
}

/// The sheet, the file name and the settings take the design's title, not the marker.
#[test]
fn a_rebuilt_design_keeps_its_own_name_everywhere() {
    use pleochroma_editor::{
        cut_sheet::SheetDetails,
        files::{split_title, suggested_asc_file_name},
    };
    let loaded = design_from_full_record(&one_row_record()).expect("the table loads");
    let headers = &loaded.design.meta.headers;
    assert_eq!(SheetDetails::from_design(&loaded.design).title, "Test Design");
    assert_eq!(suggested_asc_file_name(None, headers), "Test Design.asc");
    assert_eq!(split_title(headers).0, "Test Design");
}

#[test]
fn design_from_full_record_errors_with_no_schedule_data_at_all() {
    let full = empty_full_record();
    assert!(design_from_full_record(&full).is_err());
}

#[test]
fn an_asc_that_does_not_parse_is_named_and_is_no_concave_failure() {
    let mut full = empty_full_record();
    full.attached_files.push(AttachedFile {
        name: "design.asc".to_owned(),
        url: String::new(),
        content: b"not a schedule".to_vec(),
    });
    let Some(Err(error)) = design_from_schedule_attachment(&full, &READERS) else {
        panic!("the text does not parse");
    };
    assert!(!error.concave);
    assert!(
        error.message.starts_with("'design.asc': "),
        "{}",
        error.message
    );
    assert_eq!(error.message.matches("'design.asc'").count(), 1);
}

mod guards;
mod load_notes;
mod ri_range;
