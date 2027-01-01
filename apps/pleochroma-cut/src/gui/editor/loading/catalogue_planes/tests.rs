use super::*;
use crate::gui::batch::test_records::{
    ASC_TEXT, angle_table_record, concave_rows, design_file_text, gem_record, record_with,
};
use pleochroma_cut_core::native::{DesignExtras, design_to_string};
use pleochroma_vault::model::{angle::AngleSetting, frosting::StoredTierFrosting};

/// A design file hands back its whole material selection (the overrides included),
/// its girdle width and its custom-material snapshot beside the planes.
#[test]
fn a_design_file_hands_back_its_material_its_size_and_its_custom_snapshot() {
    let snapshot = CustomMaterialSnapshot::new(1.74, 0.02, 0.0, None, "Cubic", "Isotropic");
    let selection = MaterialSelection {
        name: Some("My Garnet".to_string()),
        refractive_index_override: Some(1.75),
        ..MaterialSelection::none()
    }
    .with_body_color(Some([0.2, 0.4, 2.8]));
    let text = design_file_text(selection, Some(9.0), Some(&snapshot));
    let resolved = resolve_catalogue_planes(&record_with("garnet.psdd", text.into_bytes()));

    assert_eq!(resolved.source, CataloguePlanesSource::DesignFile);
    let material = resolved
        .material
        .expect("a design file has a material selection");
    assert_eq!(material.name.as_deref(), Some("My Garnet"));
    assert_eq!(material.refractive_index_override, Some(1.75));
    assert!(material.body_color_override.is_some());
    assert_eq!(resolved.girdle_diameter_mm, Some(9.0));
    assert_eq!(
        resolved.custom_material.map(|snapshot| snapshot.mean_ri),
        Some(1.74)
    );
}

/// A native design file of a round brilliant.
fn native_record() -> FullDiagramRecord {
    let text = design_file_text(MaterialSelection::none(), None, None);
    record_with("round.psdd", text.into_bytes())
}

/// The same stone as cutting instructions only.
fn asc_record() -> FullDiagramRecord {
    record_with("round.asc", ASC_TEXT.as_bytes().to_vec())
}

/// The native `.psdd` file is read before the `.asc` beside it.
#[test]
fn the_native_design_file_is_read_before_the_asc_beside_it() {
    let native = resolve_catalogue_planes(&native_record());
    let asc = resolve_catalogue_planes(&asc_record());
    let mut record = asc_record();
    record.attached_files.extend(native_record().attached_files);
    let both = resolve_catalogue_planes(&record);

    assert_eq!(both.planes, native.planes);
    assert_ne!(both.planes, asc.planes);
    assert_eq!(both.source, CataloguePlanesSource::DesignFile);
    assert_eq!(both.recovery_notice, None);
}

/// A design file's own gear and index offset are used; the record's gear column is ignored.
#[test]
fn prefers_the_real_designs_own_planes_and_index_offset_when_resolved() {
    let text = design_file_text(MaterialSelection::none(), None, None);
    let mut design = pleochroma_cut_core::native::design_from_str(&text)
        .expect("the design file reads")
        .design;
    // A quarter turn of a 96-tooth gear, which the block preform allows.
    design.meta.gear_index_offset = 24.0;
    let text = design_to_string(&design, None, &DesignExtras::default()).expect("serializes");
    let mut record = record_with("round.psdd", text.into_bytes());
    let resolved = resolve_catalogue_planes(&record);
    record.index_gear = Some("999".to_owned());
    let other_column = resolve_catalogue_planes(&record);

    assert_eq!(other_column.source, CataloguePlanesSource::DesignFile);
    assert_eq!(other_column.gear_teeth, design.meta.gear_teeth_abs());
    assert_eq!(
        other_column.gear_index_offset.to_bits(),
        24.0_f64.to_bits()
    );
    assert_eq!(other_column.planes, resolved.planes);
}

/// A native file that does not read falls back to the `.asc` beside it and says so.
#[test]
fn a_damaged_native_file_falls_back_to_the_asc_beside_it() {
    let asc = resolve_catalogue_planes(&asc_record());
    let mut record = asc_record();
    record
        .attached_files
        .extend(record_with("round.psdd", b"not a design".to_vec()).attached_files);
    let both = resolve_catalogue_planes(&record);

    assert_eq!(both.planes, asc.planes);
    assert_eq!(both.source, CataloguePlanesSource::DesignFile);
    let notice = both.recovery_notice.as_deref().expect("the recovery is said");
    assert!(notice.contains("design file could not be read"), "{notice}");
    assert!(matches!(both.fidelity(), GeometryFidelity::Approximate(..)));
}

/// A built-in material has no snapshot to restore, and a file with no girdle width
/// is "not set".
#[test]
fn a_built_in_material_and_no_girdle_diameter_leave_those_fields_empty() {
    let selection = MaterialSelection {
        name: Some("Sapphire".to_string()),
        ..MaterialSelection::none()
    };
    let text = design_file_text(selection, None, None);
    let resolved = resolve_catalogue_planes(&record_with("sapphire.psdd", text.into_bytes()));

    assert_eq!(resolved.source, CataloguePlanesSource::DesignFile);
    assert_eq!(
        resolved
            .material
            .and_then(|material| material.name)
            .as_deref(),
        Some("Sapphire")
    );
    assert_eq!(resolved.girdle_diameter_mm, None);
    assert!(resolved.custom_material.is_none());
}

/// A design file with concave tiers resolves its render tools against the whole arrangement.
///
/// That is the editor's and the Compare window's rule; the planner's `tools` stay on the
/// facet stone and are left as they were.
///
/// The reference is what the editor computes: the design the editor's loader reads from
/// the attachment, solved in f64, its tools placed on that exact f64 arrangement
/// (`Design::concave_tools_from_solved`). It is NOT recomputed from
/// `CataloguePlanes::planes`: those are the tracer's f32 `n . x + d <= 0` planes (rounded,
/// re-normalized), so tools placed on their widened copies differ from the editor's in the
/// low f32 bits, and the library does not place tools on them.
#[test]
fn a_design_file_with_concave_tiers_has_render_tools() {
    let design = Design::concave_fixture();
    let text = design_to_string(&design, None, &DesignExtras::default()).expect("serializes");
    let record = record_with("fixture.psdd", text.into_bytes());
    let resolved = resolve_catalogue_planes(&record);

    assert_eq!(resolved.source, CataloguePlanesSource::DesignFile);
    assert!(resolved.concave_error.is_none());
    let editor_design = design_from_attachment(&record, &READERS)
        .expect("the record has a design attachment")
        .unwrap_or_else(|e| panic!("the editor's loader reads it: {}", e.message))
        .loaded
        .design;
    let solved = editor_design.solve().expect("the fixture solves");
    let (tools, placements) = editor_design
        .concave_tools_from_solved(&solved)
        .expect("the fixture resolves");
    assert_eq!(
        resolved.render_tools.len(),
        design.concave_placement_count()
    );
    assert_eq!(resolved.render_tools.len(), tools.len());
    assert_eq!(resolved.render_placements, placements);
    assert_eq!(
        bytemuck::cast_slice::<ToolPrimitive, u8>(&resolved.render_tools),
        bytemuck::cast_slice::<ToolPrimitive, u8>(&tools),
        "the very tools the editor places"
    );
}

/// A planar design has no render tools, so the previews draw and measure it as a flat stone.
#[test]
fn a_planar_design_has_no_render_tools() {
    let text = design_file_text(MaterialSelection::none(), None, None);
    let resolved = resolve_catalogue_planes(&record_with("flat.psdd", text.into_bytes()));
    assert!(resolved.render_tools.is_empty() && resolved.render_placements.is_empty());
    assert_eq!(
        resolve_catalogue_planes(&angle_table_record()).render_tools,
        [] as [pleochroma::geometry::ToolPrimitive; 0]
    );
}

/// A record with no design file but concave rows in its angle table draws and measures
/// its tools; `tools` (the planner's) stays empty and `concave_error` unset.
#[test]
fn concave_rows_of_an_angle_table_become_render_tools() {
    let mut full = angle_table_record();
    full.angle_settings
        .extend(concave_rows(&Design::concave_fixture()));
    let resolved = resolve_catalogue_planes(&full);

    assert_eq!(resolved.source, CataloguePlanesSource::AngleTable);
    assert!(resolved.tools.is_empty() && resolved.concave_error.is_none());
    assert!(
        !resolved.render_tools.is_empty(),
        "the table's concave rows are tools of the stone"
    );
    assert_eq!(
        resolved.render_tools.len(),
        resolved.render_placements.len()
    );
}

/// A row that cannot be read leaves no tools: the flat stone, never a half-resolved set.
#[test]
fn an_unreadable_concave_row_draws_the_flat_stone() {
    let mut full = angle_table_record();
    let mut rows = concave_rows(&Design::concave_fixture());
    rows[0].tool_line = Some("not a tool line".to_owned());
    full.angle_settings.extend(rows);
    assert_eq!(
        resolve_catalogue_planes(&full).render_tools,
        [] as [pleochroma::geometry::ToolPrimitive; 0]
    );
}

/// The frosted planes of a catalogue design are the planes of its frosted tiers.
///
/// The record's stored rows apply to the design read from its design file. A design without
/// rows names none, and neither does the angle-table path (it has no notation for frosting).
#[test]
fn the_stored_frosting_names_the_frosted_planes_of_the_stone() {
    let mut full = gem_record();
    let (polished, none) = resolve_catalogue_planes_with_frosting(&full);
    assert_eq!(polished.source, CataloguePlanesSource::DesignFile);
    assert!(none.is_empty(), "no rows: nothing is frosted");

    // The synthetic gem's tier 2 is its crown, eight facets.
    full.frosting = vec![StoredTierFrosting::whole(2)];
    let (frosted_stone, frosted) = resolve_catalogue_planes_with_frosting(&full);
    assert_eq!(
        frosted_stone.planes.len(),
        polished.planes.len(),
        "frosting changes no geometry"
    );
    assert_eq!(frosted.len(), 8, "{frosted:?}");
    assert!(
        frosted.windows(2).all(|pair| pair[0] < pair[1]),
        "ascending"
    );
    assert!(
        frosted.iter().all(|&index| {
            let index = index as usize;
            index >= frosted_stone.preform_plane_count && index < frosted_stone.planes.len()
        }),
        "facet planes of the stone: {frosted:?}"
    );
    assert_eq!(
        resolve_catalogue_planes(&full).planes.len(),
        frosted_stone.planes.len(),
        "the plain resolver is the same stone"
    );

    // The angle table states no frosting of its own, but the record's stored rows name the
    // planes of their tiers there too (`table_frosted_planes`).
    let mut table = angle_table_record();
    table.frosting = vec![StoredTierFrosting::whole(0)];
    let (resolved, frosted) = resolve_catalogue_planes_with_frosting(&table);
    assert_eq!(resolved.source, CataloguePlanesSource::AngleTable);
    assert_eq!(frosted, (0..8).collect::<Vec<u32>>());
    table.frosting.clear();
    assert!(
        resolve_catalogue_planes_with_frosting(&table).1.is_empty(),
        "no rows, no frosting"
    );
}

/// A rectangular label with a real facet schedule is the schedule's
/// own geometry, with no diagnostic. Only a genuinely missing schedule falls back to the stock
/// stone, and that placeholder carries the diagnostic that every consumer (the detail label,
/// the batches, the planner) turns into "approximate, not measured".
#[test]
fn a_rectangle_with_a_schedule_is_its_own_geometry_and_a_missing_schedule_is_flagged_approximate() {
    use pleochroma::geometry::cuts::StandardGemCuts;
    let mut scheduled = angle_table_record();
    scheduled.shape = Some("Rectangular".to_owned());
    let resolved = resolve_catalogue_planes(&scheduled);
    assert_eq!(resolved.source, CataloguePlanesSource::AngleTable);
    assert_eq!(
        resolved.fidelity(),
        GeometryFidelity::Schedule,
        "the supplied schedule is the geometry"
    );
    assert_ne!(
        resolved.planes,
        StandardGemCuts::emerald_cut(),
        "not the stock rectangle"
    );
    let counted = std::sync::Mutex::new(std::collections::BTreeSet::new());
    assert!(
        crate::gui::batch::record_planes_with_frosting_for_batch(&scheduled, &counted).is_ok()
    );

    let mut missing = angle_table_record();
    missing.shape = Some("Rectangular".to_owned());
    missing.angle_settings.clear();
    let placeholder = resolve_catalogue_planes(&missing);
    assert_eq!(placeholder.planes, StandardGemCuts::emerald_cut());
    assert_eq!(
        placeholder.fidelity(),
        GeometryFidelity::Approximate("The design has no usable cutting instructions.")
    );
    let text = design_file_text(MaterialSelection::none(), None, None);
    let measured = resolve_catalogue_planes(&record_with("flat.psdd", text.into_bytes()));
    assert_eq!(
        measured.fidelity(),
        GeometryFidelity::Measured,
        "a solved design file is measured"
    );
    assert!(
        crate::gui::batch::record_planes_with_frosting_for_batch(&missing, &counted).is_err(),
        "the placeholder is never measured by a batch"
    );
    missing.shape = Some("Round".to_owned());
    assert!(
        crate::gui::batch::record_planes_with_frosting_for_batch(&missing, &counted).is_err(),
        "nor is the round one"
    );
}

/// Stored frosting that names no tier of the angle table is said, not dropped, for a record
/// without a design file and for one whose design file does not read.
#[test]
fn frosting_that_does_not_fit_is_said() {
    let with = |mut full: FullDiagramRecord, tier: Option<u32>| {
        full.frosting = tier.into_iter().map(StoredTierFrosting::whole).collect();
        resolve_catalogue_planes_with_frosting(&full)
    };
    let broken = || record_with("broken.psdd", b"not a design".to_vec());
    let all: Vec<u32> = (0..8).collect();

    let (resolved, frosted) = with(angle_table_record(), Some(99));
    assert!(resolved.finishes_unavailable && frosted.is_empty());
    let (resolved, frosted) = with(angle_table_record(), Some(0));
    assert!(!resolved.finishes_unavailable);
    assert_eq!(frosted, all);
    let (resolved, frosted) = with(angle_table_record(), None);
    assert!(!resolved.finishes_unavailable && frosted.is_empty());
    let (resolved, frosted) = with(gem_record(), Some(2));
    assert!(!resolved.finishes_unavailable);
    assert_eq!(frosted.len(), 8);
    let (resolved, frosted) = with(broken(), Some(0));
    assert!(!resolved.finishes_unavailable && resolved.recovery_notice.is_some());
    assert_eq!(frosted, all);
    let (resolved, frosted) = with(broken(), Some(99));
    assert!(resolved.finishes_unavailable && resolved.recovery_notice.is_some());
    assert_eq!(frosted, [] as [u32; 0]);
}

/// The table's own gear, signed angles and frosted slots, on a gear of 64.
#[test]
fn rectangular_schedule_uses_real_gear_signed_angles_and_frosting_slots() {
    use pleochroma::geometry::cuts::StandardGemCuts;
    let mut full = angle_table_record();
    full.shape = Some("Rectangular".to_owned());
    full.index_gear = Some("64".to_owned());
    // The negative angle must remain pavilion despite the ambiguous row label.
    full.angle_settings = [
        ("Table", "0", "table"),
        ("G1", "90", "0, 16, 32, 48"),
        ("TierX", "-37.25", "2, 17, 34, 49"),
        ("TierY", "43.5", "6, 22, 38, 54"),
    ]
    .into_iter()
    .zip(0..)
    .map(|((facet, angle, index), order_index)| AngleSetting {
        order_index,
        facet: facet.to_owned(),
        angle: angle.to_owned(),
        index: index.to_owned(),
        ..Default::default()
    })
    .collect();
    full.frosting = vec![StoredTierFrosting {
        tier: 2,
        facets: vec![1, 3],
    }];

    let (resolved, frosted) = resolve_catalogue_planes_with_frosting(&full);
    assert_eq!(resolved.gear_teeth, 64);
    assert_eq!(resolved.planes.len(), 13);
    assert!(resolved.planes[5].normal[1] < 0.0);
    assert_eq!(frosted, [6, 8]);

    full.frosting = vec![StoredTierFrosting {
        tier: 3,
        facets: vec![5],
    }];
    assert!(resolve_catalogue_planes(&full).finishes_unavailable);

    full.angle_settings.clear();
    assert_eq!(
        resolve_catalogue_planes(&full).planes,
        StandardGemCuts::emerald_cut()
    );
}

/// The detail view's text after "Approximate preview." leads with the recovery sentence.
#[test]
fn a_file_that_fails_to_solve_leads_with_the_recovery() {
    use pleochroma_cut_core::PreformSpec;
    use pleochroma_formats::asc::{ANGLE_TABLE_NOTE, RECONSTRUCTED_MARKER};

    let plain = Design::fresh(PreformSpec::block(1.0, 1.0, 2.0), 96, 4, 1.54);
    let mut rebuilt = plain.clone();
    rebuilt.meta.headers = vec![format!("{RECONSTRUCTED_MARKER}{ANGLE_TABLE_NOTE}")];

    let error = attachment_error(&rebuilt, "it does not solve");
    assert_eq!(
        error.message,
        "This design was rebuilt from its angle table, which has no mast distances. Its facet \
         depths are approximate. it does not solve"
    );
    assert!(!error.concave);
    let error = attachment_error(&plain, "it does not solve");
    assert_eq!(error.message, "it does not solve");
    assert!(!error.concave);
    let error = attachment_error(&Design::concave_fixture(), "it does not solve");
    assert!(error.concave);
}

/// Resolving a record costs one solve.
#[test]
fn a_library_design_file_is_solved_once() {
    let planar = design_file_text(MaterialSelection::none(), None, None);
    let concave = design_to_string(&Design::concave_fixture(), None, &DesignExtras::default())
        .expect("serializes");
    for text in [planar, concave] {
        let record = record_with("round.psdd", text.into_bytes());
        let before = Design::solve_call_count();
        let resolved = resolve_catalogue_planes(&record);
        assert_eq!(Design::solve_call_count(), before + 1);
        assert_eq!(resolved.source, CataloguePlanesSource::DesignFile);
    }
}

/// A design file that does not solve shows the angle table and says why.
#[test]
fn a_design_file_that_does_not_solve_shows_the_angle_table_with_the_reason() {
    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_core::{ConstraintTier, PreformSpec};

    let mut design = Design::fresh(PreformSpec::block(1.0, 1.0, 2.0), 96, 4, 1.62);
    design.tiers.push(ConstraintTier {
        angle_deg: 30.0,
        name: "C1".to_owned(),
        indices: vec![0.0, 24.0, 48.0, 72.0],
        constraint: MeetConstraint::MeetExisting,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    });
    let text = design_to_string(&design, None, &DesignExtras::default()).expect("serializes");
    let record = record_with("open.psdd", text.into_bytes());
    let before = Design::solve_call_count();
    let resolved = resolve_catalogue_planes(&record);

    assert_eq!(Design::solve_call_count(), before + 1);
    assert_eq!(resolved.source, CataloguePlanesSource::AngleTable);
    let notice = resolved.recovery_notice.expect("the reason is said");
    assert!(
        notice.contains("its cutting instructions do not solve"),
        "{notice}"
    );
}

/// The angle table carries no material, size or snapshot.
#[test]
fn the_angle_table_path_has_no_material_size_or_snapshot() {
    let resolved = resolve_catalogue_planes(&angle_table_record());
    assert_eq!(resolved.source, CataloguePlanesSource::AngleTable);
    assert!(resolved.material.is_none());
    assert_eq!(resolved.girdle_diameter_mm, None);
    assert!(resolved.custom_material.is_none());
}
