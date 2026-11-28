//! A design file's values this build cannot read whole (written back by the next save) and its
//! numbers that are not usable (refused when the file is read).

use super::fixtures::{design_text, simple_design};
use crate::{
    design::{ConcaveTier, ConcaveTool, ConstraintTier, Design, TierId, ToolMotion},
    native::{
        DesignExtras, DesignLoadError, RiRangeChoice, check_custom_snapshot, convert,
        custom_snapshot_notes, design_from_file, design_from_str, design_to_file, design_to_string,
        try_gem_material_from_custom_snapshot,
    },
    preform::PreformSpec,
};
use pleochroma::geometry::meet_solver::MeetConstraint;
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

// --- CD-1: what this build cannot read is written back ------------------------------------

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

// --- CD-3: numbers that are not usable ----------------------------------------------------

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

#[test]
fn a_refractive_index_override_must_be_a_finite_number_above_one() {
    for ri in [0.5, 1.0, 1e300] {
        let mut file = file_of(&simple_design());
        file.material.refractive_index_override = Some(ri);
        is_invalid_field(design_from_file(file), "material.refractive_index_override");
    }
}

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
    let mut colored = usable;
    colored.absorption_rgb = Some([0.1, f64::NAN, 0.2]);
    bad.push(colored);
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

// --- CD-4: the preform ----------------------------------------------------------------------

fn planes_file(planes: Vec<[f64; 4]>) -> DesignFile {
    let mut file = file_of(&simple_design());
    file.preform.shape = NativePreformShape::Planes {
        planes,
        source: String::new(),
    };
    file
}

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

// --- CD-6 and CD-15: tier ids ---------------------------------------------------------------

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

// --- CD-7: the refractive-index range ---------------------------------------------------------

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

// --- CD-8: what the checked writer checks -----------------------------------------------------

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

#[test]
fn a_concave_tier_that_clashes_with_a_flat_tier_is_not_written() {
    let mut design = crown_design();
    design.concave_tiers = vec![groove("Groove")];
    design.ensure_concave_tier_ids();
    assert!(design_to_string(&design, None, &DesignExtras::default()).is_ok());
    design.concave_tiers[0].name = "C1".to_owned();
    assert!(design_to_string(&design, None, &DesignExtras::default()).is_err());
}

// --- CD-9: what is brought into range --------------------------------------------------------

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

// --- CD-11: the shortest decimal ---------------------------------------------------------------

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
