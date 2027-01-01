//! A design file's values this build cannot read whole (written back by the next save) and its
//! numbers that are not usable (refused when the file is read).

use super::fixtures::{design_text, simple_design};
use crate::{
    design::{
        ConcaveTier, ConcaveTool, ConstraintTier, Design, SurfaceFinish, SurfaceGrade, TierId,
        TierSurface, TierTarget, ToolMotion,
    },
    native::{
        DesignExtras, DesignLoadError, RiRangeChoice, check_custom_snapshot, convert,
        custom_snapshot_notes, design_from_file, design_from_str, design_to_file, design_to_string,
        try_gem_material_from_custom_snapshot,
        try_gem_material_from_custom_snapshot_keeping_recipe,
    },
    preform::PreformSpec,
};
use pleochroma::{geometry::meet_solver::MeetConstraint, optics::materials::MaterialProblem};
use pleochroma_formats::native::{
    CustomMaterialSnapshot, DispersionModelDto, NativePreformShape, SurfaceColumns,
    design::{
        self, AttachmentBlob, AttachmentRole, CrystalAxisPlanTable, DesignFile, DesignFileError,
        InclusionEffectsTable, RenderEffectsTable, StructureEffectsTable,
    },
};

fn file_of(design: &Design) -> DesignFile {
    design_to_file(design, None, &DesignExtras::default())
}

fn text_of(file: &DesignFile) -> String {
    design::to_string(file).expect("the file serializes")
}

fn crown_tier(name: &str, angle_deg: f64) -> ConstraintTier {
    ConstraintTier {
        angle_deg,
        name: name.to_string(),
        indices: vec![0.0, 24.0],
        constraint: MeetConstraint::MeetExisting,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

fn groove(name: &str) -> ConcaveTier {
    ConcaveTier {
        name: name.to_string(),
        angle_deg: -62.0,
        indices: vec![3.0, 11.5, 19.0],
        instructions: "cut to depth".to_string(),
        tool: ConcaveTool::Cone,
        tool_azimuth_deg: -15.0,
        displacement: [-0.25, 0.12, 0.05],
        diameter_ratio: 0.25,
        tool_angle_deg: Some(60.0),
        motion: ToolMotion::Plunge,
    }
}

/// C1, C2 and C3 on a 96-tooth gear, with ids.
fn crown_design() -> Design {
    let mut design = Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 96, 4, 1.62);
    design.tiers = vec![
        crown_tier("C1", 40.0),
        crown_tier("C2", 38.0),
        crown_tier("C3", 30.0),
    ];
    design.ensure_tier_ids();
    design
}

fn is_invalid_field(result: Result<crate::native::LoadedDesign, DesignLoadError>, name: &str) {
    match result {
        Err(DesignLoadError::File(DesignFileError::InvalidField { field, .. })) => {
            assert_eq!(field, name);
        }
        other => panic!("expected an invalid {name}, got {other:?}"),
    }
}

// --- What this build cannot read is written back ------------------------------------

/// An inclusion preset this build does not know survives Open then Save.
#[test]
fn an_inclusion_preset_this_build_does_not_know_is_written_back() {
    let mut file = file_of(&simple_design());
    file.render_effects = Some(RenderEffectsTable {
        inclusions: Some(InclusionEffectsTable {
            preset: "Future Silk".to_owned(),
            density: 0.5,
            turn_deg: None,
            sheen: Some("Glassy".to_owned()),
            color: None,
            unknown: toml::Table::new(),
        }),
        ..RenderEffectsTable::default()
    });
    let loaded = design_from_file(file.clone()).expect("opens");
    assert_eq!(loaded.design.render_effects.inclusions, None);
    assert_eq!(loaded.load_notes.len(), 1, "{:?}", loaded.load_notes);
    let again = file_of(&loaded.design);
    assert_eq!(again.render_effects, file.render_effects);
}

/// An unknown structure pattern and unknown effects keys survive Open then Save.
#[test]
fn an_unknown_pattern_and_unknown_keys_of_the_effects_tables_are_written_back() {
    let mut structure = StructureEffectsTable {
        pattern: "Holographic".to_owned(),
        seed: 7,
        size: None,
        color_low_nm: 440.0,
        color_high_nm: 680.0,
        purity: 0.05,
        coverage: 0.8,
        unknown: toml::Table::new(),
    };
    structure
        .unknown
        .insert("future_key".to_owned(), toml::Value::Integer(1));
    let mut effects = RenderEffectsTable {
        structure: Some(structure),
        ..RenderEffectsTable::default()
    };
    effects
        .unknown
        .insert("future_effect".to_owned(), toml::Value::Boolean(true));
    let mut file = file_of(&simple_design());
    file.render_effects = Some(effects);
    let loaded = design_from_str(&text_of(&file)).expect("opens");
    assert_eq!(loaded.design.render_effects.structure, None);
    assert_eq!(loaded.load_notes.len(), 1, "{:?}", loaded.load_notes);
    let again = file_of(&loaded.design);
    assert_eq!(again.render_effects, file.render_effects);
}

/// A surface grade label this build does not know survives Open then Save.
#[test]
fn a_surface_grade_this_build_does_not_know_is_written_back() {
    let mut file = file_of(&simple_design());
    file.tiers[1] = file.tiers[1].clone().with_surface(SurfaceColumns {
        surface: Some("Mirror-X".to_owned()),
        ..SurfaceColumns::default()
    });
    let loaded = design_from_file(file.clone()).expect("opens");
    assert_eq!(loaded.load_notes.len(), 1, "{:?}", loaded.load_notes);
    let again = file_of(&loaded.design);
    assert_eq!(
        again.tiers[1].surface_columns(),
        file.tiers[1].surface_columns()
    );
}

/// A crystal axis plan with words this build does not know survives Open then Save.
#[test]
fn a_plan_record_with_words_this_build_does_not_know_is_written_back() {
    let mut plan = CrystalAxisPlanTable {
        rule: "future_rule".to_owned(),
        tilt_deg: None,
        azimuth_deg: None,
        preset: None,
        tolerance_deg: 12.0,
        strength: "stiff".to_owned(),
        weight_per_deg: None,
        source: "elsewhere".to_owned(),
        reason: String::new(),
        unknown: toml::Table::new(),
    };
    plan.unknown
        .insert("future_key".to_owned(), toml::Value::Integer(2));
    let mut file = file_of(&simple_design());
    file.crystal_axis_plan = Some(plan);
    let loaded = design_from_str(&text_of(&file)).expect("opens");
    assert_eq!(loaded.design.crystal_axis_plan, None);
    // One sentence each for the rule, the strength and the source.
    assert_eq!(loaded.load_notes.len(), 3, "{:?}", loaded.load_notes);
    let again = file_of(&loaded.design);
    assert_eq!(again.crystal_axis_plan, file.crystal_axis_plan);
}

/// An attachment role and keys this build does not know survive Open then Save.
#[test]
fn an_attachment_role_and_keys_this_build_does_not_know_are_written_back() {
    let blobs = [AttachmentBlob::new(
        "note.bin",
        AttachmentRole::Other,
        vec![1, 2, 3],
    )];
    let extras = DesignExtras {
        attachments: &blobs,
        ..DesignExtras::default()
    };
    let mut file = design_to_file(&simple_design(), None, &extras);
    file.attachments[0].unknown.insert(
        "role".to_owned(),
        toml::Value::String("hologram".to_owned()),
    );
    file.attachments[0]
        .unknown
        .insert("future_key".to_owned(), toml::Value::Integer(5));
    let loaded = design_from_str(&text_of(&file)).expect("opens");
    assert_eq!(loaded.load_notes.len(), 1, "{:?}", loaded.load_notes);
    let again = design_to_file(
        &loaded.design,
        None,
        &DesignExtras {
            attachments: &loaded.attachments,
            ..DesignExtras::default()
        },
    );
    assert_eq!(again.attachments, file.attachments);
}

/// One attachment of the rename fixtures: the name in the file, the bytes, the role this build
/// does not know, the marker under an unknown key, and the portable name it must open under.
type Renamed = (&'static str, &'static [u8], &'static str, i64, &'static str);

/// Fails when the unknown role and keys of an attachment
/// are looked up by its name in the file, so a renamed payload loses them or takes those of the
/// payload that holds that name. Two Saves and Opens, in both orders.
#[test]
fn renamed_and_colliding_attachments_keep_their_own_unknown_role_and_keys() {
    let fixtures: [Renamed; 4] = [
        ("a:b", b"first", "hologram", 1, "a_b (2)"),
        ("a_b", b"second", "lidar", 2, "a_b"),
        ("notes:v2.txt", b"third", "sonar", 3, "notes_v2.txt"),
        ("keep.txt", b"fourth", "radar", 4, "keep.txt"),
    ];
    let mut reversed = fixtures;
    reversed.reverse();
    for order in [fixtures, reversed] {
        let blobs: Vec<AttachmentBlob> = order
            .iter()
            .enumerate()
            .map(|(at, (_, data, ..))| {
                AttachmentBlob::new(format!("p{at}.bin"), AttachmentRole::Other, data.to_vec())
            })
            .collect();
        let extras = DesignExtras {
            attachments: &blobs,
            ..DesignExtras::default()
        };
        let mut file = design_to_file(&simple_design(), None, &extras);
        for (table, (_, _, role, marker, _)) in file.attachments.iter_mut().zip(order) {
            table
                .unknown
                .insert("role".to_owned(), toml::Value::String(role.to_owned()));
            table
                .unknown
                .insert("future_key".to_owned(), toml::Value::Integer(marker));
        }
        let mut text = text_of(&file);
        for (at, (name, ..)) in order.iter().enumerate() {
            let placeholder = format!("name = \"p{at}.bin\"");
            assert!(text.contains(&placeholder), "{text}");
            text = text.replacen(&placeholder, &format!("name = \"{name}\""), 1);
        }

        for round in 0..2 {
            let loaded = design_from_str(&text).expect("opens");
            assert_eq!(loaded.load_notes.len(), order.len(), "round {round}");
            let mut meta = loaded.metadata.clone();
            meta.notes = format!("edited {round}");
            let again = design_to_file(
                &loaded.design,
                None,
                &DesignExtras {
                    metadata: Some(&meta),
                    attachments: &loaded.attachments,
                    ..DesignExtras::default()
                },
            );
            text = text_of(&again);
        }

        assert_each_payload_kept_its_entry(&text, &order);
    }
}

/// Fails unless every fixture's bytes stand under its portable name with its own role and
/// marker.
fn assert_each_payload_kept_its_entry(text: &str, fixtures: &[Renamed; 4]) {
    let (saved, blobs) = design::parse_verified(text).expect("reads");
    assert_eq!(blobs.len(), fixtures.len());
    for &(_, data, role, marker, name) in fixtures {
        let table = saved
            .attachments
            .iter()
            .find(|table| table.name == name)
            .unwrap_or_else(|| panic!("no attachment {name}"));
        let role_read = table.unknown.get("role").and_then(toml::Value::as_str);
        assert_eq!(role_read, Some(role), "{name}");
        let marker_read = table
            .unknown
            .get("future_key")
            .and_then(toml::Value::as_integer);
        assert_eq!(marker_read, Some(marker), "{name}");
        let blob = blobs.iter().find(|blob| blob.name == name).expect("blob");
        assert_eq!(blob.data, data, "{name}");
    }
}

// --- Numbers that are not usable ----------------------------------------------------

/// A legacy color triple that is not finite or is negative is refused on open.
#[test]
fn a_legacy_color_that_is_not_finite_or_is_negative_is_refused() {
    for triple in [
        [f64::NAN, 0.5, 0.5],
        [0.5, -3.0, 0.5],
        [f64::INFINITY, 0.1, 0.1],
    ] {
        let mut file = file_of(&simple_design());
        file.material.body_color_override = Some(triple);
        is_invalid_field(design_from_file(file), "material.body_color_override");
    }
    let mut file = file_of(&simple_design());
    file.material.body_color_bands_override = Some(vec![[1.0, f64::NAN, 0.0]]);
    is_invalid_field(design_from_file(file), "material.body_color_bands_override");
}

/// The refractive index override must be finite and above one.
#[test]
fn a_refractive_index_override_must_be_a_finite_number_above_one() {
    for ri in [0.5, 1.0, 1e300] {
        let mut file = file_of(&simple_design());
        file.material.refractive_index_override = Some(ri);
        is_invalid_field(design_from_file(file), "material.refractive_index_override");
    }
}

/// A custom material snapshot with unusable numbers is refused by the loader and writers.
#[test]
fn a_snapshot_with_numbers_that_are_not_usable_is_refused() {
    let usable = CustomMaterialSnapshot::new(1.62, 0.017, 0.0, None, "Cubic", "Isotropic");
    assert!(check_custom_snapshot(&usable).is_ok());

    let mut bad = Vec::new();
    for mean_ri in [f64::NAN, 0.5, 1e300] {
        bad.push(CustomMaterialSnapshot::new(
            mean_ri,
            0.017,
            0.0,
            None,
            "Cubic",
            "Isotropic",
        ));
    }
    for rgb in [
        [0.1, f64::NAN, 0.2],
        [0.1, -0.5, 0.2],
        [f64::INFINITY, 0.1, 0.2],
    ] {
        let mut colored = usable.clone();
        colored.absorption_rgb = Some(rgb);
        bad.push(colored);
    }
    for delta in [f64::NAN, -0.002] {
        let mut biaxial =
            CustomMaterialSnapshot::new(1.7, 0.02, -0.01, None, "Orthorhombic", "BiaxialNegative");
        biaxial.biaxial_delta_beta_alpha = Some(delta);
        bad.push(biaxial);
    }
    for snapshot in &bad {
        assert!(check_custom_snapshot(snapshot).is_err(), "{snapshot:?}");
        assert!(try_gem_material_from_custom_snapshot("Bad Gem", snapshot).is_err());
        let mut design = simple_design();
        design.material.name = Some("Bad Gem".to_owned());
        let extras = DesignExtras {
            custom_material: Some(snapshot),
            ..DesignExtras::default()
        };
        assert!(design_to_string(&design, None, &extras).is_err());
        is_invalid_field(
            design_from_file(design_to_file(&design, None, &extras)),
            "material.custom",
        );
    }
}

/// A snapshot whose numbers are all finite but whose built material fails
/// `GemMaterial::validate` (an extraordinary index of 0.7) is refused by both file readers with
/// the text of the problem; a thin but valid offset (extraordinary index 1.1) is read.
#[test]
fn a_design_file_material_that_fails_validate_is_refused() {
    let thin = CustomMaterialSnapshot::new(1.2, 0.017, -0.5, None, "Hexagonal", "UniaxialPositive");
    assert!(
        check_custom_snapshot(&thin).is_ok(),
        "the numbers alone pass the number check"
    );
    match try_gem_material_from_custom_snapshot("Thin", &thin) {
        Err(DesignFileError::InvalidField { field, reason }) => {
            assert_eq!(field, "material.custom");
            assert_eq!(reason, MaterialProblem::Birefringence.to_string());
        }
        other => panic!("expected InvalidField for material.custom, got {other:?}"),
    }
    assert!(try_gem_material_from_custom_snapshot_keeping_recipe("Thin", &thin).is_err());

    let control =
        CustomMaterialSnapshot::new(1.2, 0.017, -0.1, None, "Hexagonal", "UniaxialPositive");
    let material = try_gem_material_from_custom_snapshot("Thin", &control)
        .expect("an extraordinary index of 1.1 is a material");
    assert!(material.validate().is_ok());
}

/// The unusable parts of a snapshot are named in load notes.
#[test]
fn the_unusable_parts_of_a_snapshot_are_named() {
    let mut snapshot = CustomMaterialSnapshot::new(1.62, 0.017, 0.0, None, "Cubic", "Isotropic");
    assert!(
        custom_snapshot_notes(&snapshot).is_empty(),
        "a usable snapshot raises no note"
    );
    snapshot.dispersion_model = Some(DispersionModelDto::Cauchy {
        a: 0.5,
        b: 0.0,
        c: 0.0,
    });
    assert_eq!(custom_snapshot_notes(&snapshot).len(), 1);
}

// --- The preform ----------------------------------------------------------------------

fn planes_file(planes: Vec<[f64; 4]>) -> DesignFile {
    let mut file = file_of(&simple_design());
    file.preform.shape = NativePreformShape::Planes {
        planes,
        source: String::new(),
    };
    file
}

/// A plane set that is too small, has a zero normal or does not close is refused.
#[test]
fn a_plane_set_that_does_not_close_is_refused() {
    let closed: Vec<[f64; 4]> = PreformSpec::block(1.0, 1.0, 1.0)
        .planes()
        .iter()
        .map(|&(normal, offset)| [normal.x, normal.y, normal.z, offset])
        .collect();
    assert!(design_from_file(planes_file(closed.clone())).is_ok());

    // Three rows, none, a plane without a normal, and walls without a top and a bottom.
    is_invalid_field(
        design_from_file(planes_file(closed[..3].to_vec())),
        "preform.shape",
    );
    is_invalid_field(design_from_file(planes_file(Vec::new())), "preform.shape");
    let mut no_normal = closed.clone();
    no_normal[0] = [0.0, 0.0, 0.0, 1.0];
    is_invalid_field(design_from_file(planes_file(no_normal)), "preform.shape");
    is_invalid_field(
        design_from_file(planes_file(closed[..4].to_vec())),
        "preform.shape",
    );
}

/// Block and cylinder sizes must be positive.
#[test]
fn a_block_or_cylinder_size_must_be_positive() {
    for edit in [
        (|file: &mut DesignFile| file.preform.half_width = 0.0) as fn(&mut DesignFile),
        |file| file.preform.depth = -2.0,
        |file| file.preform.length_over_width = 0.0,
    ] {
        let mut file = file_of(&simple_design());
        edit(&mut file);
        is_invalid_field(design_from_file(file), "preform.shape");
    }
}

// --- Tier ids ---------------------------------------------------------------

/// A flat tier id at the top of the integer range is renumbered and the design saves.
#[test]
fn a_tier_id_at_the_top_of_the_integer_range_does_not_make_the_design_unsavable() {
    let mut file = file_of(&simple_design());
    file.tiers[0].tier_id = Some(9_223_372_036_854_775_807);
    file.tiers[1].tier_id = None;
    let loaded = design_from_file(file).expect("opens");
    assert!(
        loaded
            .design
            .tier_ids
            .iter()
            .all(|id| u32::try_from(id.value()).is_ok())
    );
    assert!(design_to_string(&loaded.design, None, &DesignExtras::default()).is_ok());
}

/// A flat tier without an id does not take the id a concave tier recorded, so the concave
/// tier keeps its id (and the cutting marks that hang on it).
#[test]
fn a_flat_tier_without_an_id_does_not_take_the_id_a_concave_tier_recorded() {
    let mut design = crown_design();
    design.concave_tiers = vec![groove("Groove")];
    design.ensure_concave_tier_ids();
    let recorded = design.concave_tier_ids[0];
    let mut file = file_of(&design);
    file.tiers[2].tier_id = None;
    let loaded = design_from_file(file).expect("opens");
    assert_eq!(loaded.design.concave_tier_ids[0], recorded);
    assert_ne!(loaded.design.tier_ids[2], recorded);
    assert_ne!(loaded.design.tier_ids[2], TierId(0));
}

/// A concave tier id at the top of the integer range opens (no overflow of the next id)
/// and the flat tiers still get ids the design can save.
#[test]
fn a_concave_tier_id_at_the_top_of_the_integer_range_opens_without_overflow() {
    let mut design = crown_design();
    design.concave_tiers = vec![groove("Groove")];
    design.ensure_concave_tier_ids();
    let mut file = file_of(&design);
    file.concave_tiers[0].concave_tier_id = Some(u64::MAX);
    file.tiers[2].tier_id = None;
    let loaded = design_from_file(file).expect("opens");
    assert!(design_to_string(&loaded.design, None, &DesignExtras::default()).is_ok());
}

/// With the tier ids out of step with the tiers, relations, targets and surfaces are all
/// left out together (none is written by position while the ids are not).
#[test]
fn ids_out_of_step_leave_out_relations_targets_and_surfaces_together() {
    let mut design = crown_design();
    let relation = design.parse_relation("C1 - 2").expect("reads");
    let driven = design.tier_ids[1];
    design.tier_relations.insert(driven, relation);
    design
        .tier_targets
        .insert(design.tier_ids[0], TierTarget::GirdleThicknessMm(0.3));
    design.tier_surfaces.insert(
        design.tier_ids[0],
        TierSurface::of_tier(SurfaceFinish::of_grade(SurfaceGrade::Mirror)),
    );
    design
        .tier_frosting
        .insert(design.tier_ids[0], crate::design::TierFrosting::Tier);
    let picked = |index: usize| crate::design::PickedFacet {
        tier: design.tier_ids[index],
        index: 0.0,
    };
    let pick = crate::design::TierMeetPick {
        facets: [picked(0), picked(1), picked(2)],
    };
    design.tier_meet_picks.insert(design.tier_ids[2], pick);
    let whole = design_from_file(file_of(&design)).expect("opens").design;
    assert!(!whole.tier_frosting.is_empty());
    assert!(!whole.tier_meet_picks.is_empty());
    assert!(!whole.tier_relations.is_empty());
    assert!(!whole.tier_targets.is_empty());
    assert!(!whole.tier_surfaces.is_empty());

    design.tier_ids.pop();
    let loaded = design_from_file(file_of(&design)).expect("opens").design;
    assert!(loaded.tier_relations.is_empty());
    assert!(
        loaded.tier_frosting.is_empty(),
        "the frosting is not written"
    );
    assert!(loaded.tier_meet_picks.is_empty(), "the pick is not written");
    assert!(loaded.tier_targets.is_empty(), "the target is not written");
    assert!(
        loaded.tier_surfaces.is_empty(),
        "the surface is not written"
    );
}

/// `design_from_file` runs the structure check, so a hand-built file with a symmetry of
/// 0 or a NaN angle is refused, as `design::parse` refuses it.
#[test]
fn a_hand_built_file_is_checked_like_a_parsed_one() {
    let mut file = file_of(&simple_design());
    file.schedule.symmetry_order = 0;
    assert!(matches!(
        design_from_file(file),
        Err(DesignLoadError::File(_))
    ));
    let mut file = file_of(&simple_design());
    file.tiers[0].angle_deg = Some(f64::NAN);
    assert!(design_from_file(file).is_err());
}

// --- The refractive-index range ---------------------------------------------------------

/// The range choice survives a save and an open.
#[test]
fn the_refractive_index_range_choice_survives_a_save_and_open() {
    for choice in [
        RiRangeChoice::Designer {
            low: 1.5,
            high: Some(1.7),
        },
        RiRangeChoice::Estimate,
    ] {
        let mut design = simple_design();
        design.ri_range_choice = choice;
        let loaded = design_from_str(&design_text(&design)).expect("opens");
        assert_eq!(loaded.design.ri_range_choice, choice);
        assert_eq!(loaded.design, design);
    }
}

/// Extra point of lane LA1: fails when an end of a stated range beyond the limit opens without
/// a note, or a save drops it.
#[test]
fn an_unusable_end_of_a_stated_range_is_noted_and_kept_by_a_save() {
    let mut file = file_of(&simple_design());
    for (key, value) in [("ri_min", 1.5), ("ri_max", 1_000_001.0)] {
        file.meta
            .unknown
            .insert(key.to_owned(), toml::Value::Float(value));
    }
    let loaded = design_from_str(&text_of(&file)).expect("opens");
    assert_eq!(
        loaded.design.ri_range_choice,
        RiRangeChoice::Designer {
            low: 1.5,
            high: None
        }
    );
    assert_eq!(loaded.load_notes.len(), 1, "{:?}", loaded.load_notes);
    assert!(loaded.load_notes[0].contains("ri_max"));
    let again = design_to_file(
        &loaded.design,
        None,
        &DesignExtras {
            metadata: Some(&loaded.metadata),
            ..DesignExtras::default()
        },
    );
    assert_eq!(again.meta.unknown, file.meta.unknown);
}

// --- What the checked writer checks -----------------------------------------------------

/// A relation that reads a removed tier is not written.
#[test]
fn a_relation_that_reads_a_removed_tier_is_not_written() {
    let mut design = crown_design();
    let relation = design.parse_relation("C1 - 2").expect("reads");
    let driven = design.tier_ids[1];
    design.tier_relations.insert(driven, relation);
    assert!(design_to_string(&design, None, &DesignExtras::default()).is_ok());
    // Removed without clearing the relation that reads it.
    design.tiers.remove(0);
    design.tier_ids.remove(0);
    assert!(design_to_string(&design, None, &DesignExtras::default()).is_err());
}

/// A concave tier that clashes with a flat tier is not written.
#[test]
fn a_concave_tier_that_clashes_with_a_flat_tier_is_not_written() {
    let mut design = crown_design();
    design.concave_tiers = vec![groove("Groove")];
    design.ensure_concave_tier_ids();
    assert!(design_to_string(&design, None, &DesignExtras::default()).is_ok());
    design.concave_tiers[0].name = "C1".to_owned();
    assert!(design_to_string(&design, None, &DesignExtras::default()).is_err());
}

// --- What is brought into range --------------------------------------------------------

/// A render effect brought into range (a tilt past a quarter turn) is reported.
#[test]
fn a_render_effect_brought_into_range_is_reported() {
    let mut file = file_of(&simple_design());
    file.render_effects = Some(RenderEffectsTable {
        c_axis_override_enabled: true,
        c_axis_tilt_deg: 135.0,
        ..RenderEffectsTable::default()
    });
    let loaded = design_from_file(file).expect("opens");
    assert_eq!(loaded.load_notes.len(), 1, "{:?}", loaded.load_notes);
}

// --- The shortest decimal ---------------------------------------------------------------

/// The stored decimal of an `f32` narrows back to the same bits; cut-core uses the
/// guarded `stored_f64` of the formats crate (the guard itself is pinned in that crate by
/// `choose_stored` tests). The real writer is covered by the dispersion DTO test
/// `the_file_form_round_trips_every_kind_bit_for_bit`.
#[test]
fn the_stored_decimal_of_an_f32_narrows_back_to_the_same_bits() {
    assert_eq!(convert::stored_f64(0.2).to_bits(), 0.2_f64.to_bits());
    for value in [0.2_f32, 1.039_612_2, 1e-7, 3.4e38, f32::MIN_POSITIVE, 0.0] {
        assert_eq!(
            convert::narrow(convert::stored_f64(value)).to_bits(),
            value.to_bits()
        );
    }
}
