use super::*;
use crate::native::{
    ConcaveTierTable, MaterialTable, MeetPickFacetTable, NativeMeetConstraint, NativePreformShape,
    NativeTierTarget, PreformTable, TierTable,
};
use std::path::Path;

fn schedule() -> ScheduleTable {
    ScheduleTable {
        gemcad_version: "GemCad 5.0".to_string(),
        gear_teeth: 96,
        gear_reference_angle: 3.5,
        symmetry_order: 4,
        mirror: true,
        refractive_index: 1.62,
        headers: vec!["Round brilliant".to_string()],
        footnotes: vec!["Cut with care".to_string()],
        unknown: toml::Table::new(),
    }
}

fn tier(name: &str, id: u64) -> TierTable {
    TierTable::new(name, NativeMeetConstraint::MeetExisting, Vec::new())
        .with_angle_deg(Some(40.0))
        .with_indices(Some(vec![0.0, 24.0]))
        .with_tier_id(Some(id))
}

pub(super) fn sample() -> DesignFile {
    DesignFile::new(
        PreformTable::new(NativePreformShape::Block, 1.0, 1.0, 2.0),
        MaterialTable::new(Some("Diamond".to_string()), None, Some(1.62)),
        schedule(),
        Some(6.5),
        vec![tier("A", 0), tier("B", 1)],
    )
}

#[test]
fn round_trips_through_text() {
    let file = sample();
    let text = to_string(&file).expect("serializes");
    assert_eq!(parse(&text).expect("parses own output"), file);
}

#[test]
fn output_is_deterministic_and_header_first() {
    let a = to_string(&sample()).expect("serializes");
    let b = to_string(&sample()).expect("serializes");
    assert_eq!(a, b);
    assert!(a.starts_with("format = \"pleochroma-design\"\nversion = 1\n"));
    assert!(!a.contains('\r'));
}

#[test]
fn reserializing_a_parsed_file_is_byte_identical() {
    let text = to_string(&sample()).expect("serializes");
    let again = to_string(&parse(&text).expect("parses")).expect("serializes");
    assert_eq!(text, again);
}

#[test]
fn a_too_new_version_is_refused_before_the_body_is_read() {
    // The body is garbage a v1 reader could not parse; the version error wins.
    let text = format!(
        "format = \"pleochroma-design\"\nversion = {}\n[preform]\nshape = 7\n",
        DESIGN_VERSION_TARGET_KINDS + 1
    );
    match parse(&text) {
        Err(DesignFileError::UnsupportedVersion { found, supported })
            if found == i64::from(DESIGN_VERSION_TARGET_KINDS + 1) =>
        {
            assert_eq!(supported, DESIGN_VERSION_TARGET_KINDS);
            assert_eq!(supported, 6);
        }
        other => panic!("expected UnsupportedVersion, got {other:?}"),
    }
}

#[test]
fn a_wrong_or_missing_format_is_refused() {
    assert!(matches!(
        parse("format = \"something-else\"\nversion = 1\n"),
        Err(DesignFileError::NotADesignFile { found: Some(_) })
    ));
    assert!(matches!(
        parse("version = 1\n"),
        Err(DesignFileError::NotADesignFile { found: None })
    ));
    assert!(matches!(
        parse("format = \"pleochroma-design\"\n"),
        Err(DesignFileError::MissingVersion)
    ));
    assert!(matches!(
        parse("format = \"pleochroma-design\"\nversion = 0\n"),
        Err(DesignFileError::InvalidVersion(0))
    ));
}

#[test]
fn unknown_keys_survive_at_every_level() {
    let mut file = sample();
    file.unknown
        .insert("future_top".to_string(), toml::Value::String("kept".into()));
    file.preform
        .unknown
        .insert("future_preform".to_string(), toml::Value::Integer(42));
    file.material
        .unknown
        .insert("future_material".to_string(), toml::Value::Boolean(true));
    file.schedule
        .unknown
        .insert("future_schedule".to_string(), toml::Value::Float(0.5));
    file.tiers[1]
        .unknown
        .insert("future_tier".to_string(), toml::Value::String("too".into()));
    let text = to_string(&file).expect("serializes");
    let parsed = parse(&text).expect("parses");
    assert_eq!(parsed, file);
    assert_eq!(to_string(&parsed).expect("serializes"), text);
}

/// The text of a document the writer refuses, as the reader would meet it.
fn raw_text(file: &DesignFile) -> String {
    toml::to_string_pretty(file).expect("raw serialization")
}

#[test]
fn a_tier_without_geometry_or_with_a_repeated_id_is_refused() {
    let mut file = sample();
    file.tiers[0].indices = None;
    assert!(matches!(
        to_string(&file),
        Err(DesignFileError::TierMissingGeometry { index: 0 })
    ));
    assert!(matches!(
        parse(&raw_text(&file)),
        Err(DesignFileError::TierMissingGeometry { index: 0 })
    ));

    let mut file = sample();
    file.tiers[1].tier_id = Some(0);
    assert!(matches!(
        to_string(&file),
        Err(DesignFileError::DuplicateTierId(0))
    ));
    assert!(matches!(
        parse(&raw_text(&file)),
        Err(DesignFileError::DuplicateTierId(0))
    ));
}

#[test]
fn an_absurd_gear_is_refused() {
    let mut file = sample();
    file.schedule.gear_teeth = 100_000;
    assert!(matches!(
        to_string(&file),
        Err(DesignFileError::InvalidField {
            field: "schedule.gear_teeth",
            ..
        })
    ));
    assert!(matches!(
        parse(&raw_text(&file)),
        Err(DesignFileError::InvalidField {
            field: "schedule.gear_teeth",
            ..
        })
    ));
}

/// The field the writer and the reader both name for `file`, or `None` when either accepts.
fn refused_field(file: &DesignFile) -> Option<&'static str> {
    let written = match to_string(file) {
        Err(DesignFileError::InvalidField { field, .. }) => Some(field),
        _ => None,
    };
    let read = match parse(&raw_text(file)) {
        Err(DesignFileError::InvalidField { field, .. }) => Some(field),
        _ => None,
    };
    assert_eq!(written, read, "the writer and the reader disagree");
    written
}

#[test]
fn numbers_that_are_not_finite_or_out_of_range_are_refused_by_writer_and_reader() {
    type Mutation = fn(&mut DesignFile);
    let cases: &[(&str, Mutation)] = &[
        ("schedule.refractive_index", |f| {
            f.schedule.refractive_index = f64::NAN;
        }),
        ("schedule.refractive_index", |f| {
            f.schedule.refractive_index = 1.0;
        }),
        ("schedule.refractive_index", |f| {
            f.schedule.refractive_index = f64::INFINITY;
        }),
        ("schedule.gear_reference_angle", |f| {
            f.schedule.gear_reference_angle = f64::INFINITY;
        }),
        ("schedule.symmetry_order", |f| f.schedule.symmetry_order = 0),
        ("schedule.symmetry_order", |f| {
            f.schedule.symmetry_order = 721;
        }),
        ("schedule.symmetry_order", |f| {
            f.schedule.symmetry_order = 4_000_000_000;
        }),
        ("girdle_diameter_mm", |f| {
            f.girdle_diameter_mm = Some(f64::NAN);
        }),
        ("preform.depth", |f| f.preform.depth = f64::NAN),
        ("preform.half_width", |f| {
            f.preform.half_width = f64::INFINITY;
        }),
        ("preform.y_offset", |f| f.preform.y_offset = f64::NAN),
        ("tiers.angle_deg", |f| {
            f.tiers[1].angle_deg = Some(f64::NAN);
        }),
        ("tiers.indices", |f| {
            f.tiers[0].indices = Some(vec![0.0, f64::INFINITY]);
        }),
        ("tiers.detached", |f| f.tiers[0].detached = vec![f64::NAN]),
        ("tiers.frosted_facets", |f| {
            f.tiers[0].frosted_facets = vec![f64::NAN];
        }),
        ("tiers.cheater_offset_deg", |f| {
            f.tiers[0].cheater_offset_deg = Some(f64::INFINITY);
        }),
        ("tiers.constraint", |f| {
            f.tiers[0].constraint = NativeMeetConstraint::ScaleReference { mast: f64::NAN };
        }),
        ("tiers.target", |f| {
            f.tiers[0].target = Some(NativeTierTarget::DepthMm { mm: f64::INFINITY });
        }),
        ("preform.shape", |f| {
            f.preform.shape = NativePreformShape::Cylinder { sides: 100_000 };
        }),
        ("preform.shape", |f| {
            f.preform.shape = NativePreformShape::Planes {
                planes: vec![[1.0, 0.0, 0.0, f64::NAN]],
                source: String::new(),
            };
            f.version = f.needed_version();
        }),
    ];
    for (index, (field, damage)) in cases.iter().enumerate() {
        let mut file = sample();
        damage(&mut file);
        assert_eq!(refused_field(&file), Some(*field), "case {index}");
    }
    // The values at the edge of the ranges are fine.
    let mut file = sample();
    file.schedule.symmetry_order = 720;
    file.schedule.refractive_index = 1.000_001;
    file.preform.shape = NativePreformShape::Cylinder { sides: 720 };
    assert_eq!(refused_field(&file), None);
    let text = to_string(&file).expect("serializes");
    assert_eq!(parse(&text).expect("parses own output"), file);
}

#[test]
fn a_non_finite_concave_number_is_refused() {
    let mut tier = concave_tier("P8");
    tier.tool_azimuth_deg = f64::NAN;
    let file = sample().with_concave_tiers(vec![tier]);
    assert_eq!(refused_field(&file), Some("concave_tiers.tool_azimuth_deg"));
}

#[test]
fn the_writer_refuses_a_version_below_what_the_content_needs() {
    // A meet pick added after construction: the version stayed 1, and an older build would
    // open the file and show a different stone.
    let mut file = sample();
    file.tiers[1] = file.tiers[1].clone().with_meet_pick(vec![
        MeetPickFacetTable::new(0, 0.0),
        MeetPickFacetTable::new(0, 24.0),
        MeetPickFacetTable::new(1, 12.0),
    ]);
    assert_eq!(file.version, DESIGN_VERSION);
    assert!(matches!(
        to_string(&file),
        Err(DesignFileError::InvalidField {
            field: "version",
            ..
        })
    ));
    file.version = file.needed_version();
    assert!(to_string(&file).is_ok());

    // A version no reader of this build accepts.
    file.version = DESIGN_VERSION_TARGET_KINDS + 1;
    assert!(matches!(
        to_string(&file),
        Err(DesignFileError::InvalidField {
            field: "version",
            ..
        })
    ));
    // A version above what the content needs is allowed, as a reader accepts it.
    let mut high = sample();
    high.version = DESIGN_VERSION_TARGET_KINDS;
    let text = to_string(&high).expect("serializes");
    assert_eq!(
        parse(&text).expect("parses").version,
        DESIGN_VERSION_TARGET_KINDS
    );
}

#[test]
fn a_cylinder_preform_round_trips_with_its_side_count() {
    let mut file = sample();
    file.preform.shape = NativePreformShape::Cylinder { sides: 96 };
    let text = to_string(&file).expect("serializes");
    assert_eq!(parse(&text).expect("parses own output"), file);
}

#[test]
fn detects_a_design_file_and_refuses_other_text() {
    let design_text = to_string(&sample()).expect("serializes");
    assert_eq!(detect_kind(design_text.as_bytes()), FileKind::Design);

    assert_eq!(detect_kind(b"hello = 1\n"), FileKind::Unknown);
    assert_eq!(detect_kind(&[0xff, 0xfe, 0x00]), FileKind::Unknown);
}

#[test]
fn path_helpers_tell_the_formats_apart() {
    assert_eq!(DESIGN_EXTENSION, "psdd");
    assert_eq!(DESIGN_EXTENSION_DOTTED, ".psdd");
    assert_eq!(DESIGN_READ_EXTENSIONS, ["psdd"]);
    assert_eq!(
        DESIGN_ACCEPT,
        ".psdd,application/vnd.pleochroma.design+toml"
    );
    assert!(DESIGN_ACCEPT.contains(DESIGN_MIME_TYPE));
    // The design extension is a design file, in any case.
    assert!(is_design_path(Path::new("a/b.psdd")));
    assert!(is_design_path(Path::new("B.PSDD")));
    // Other files, including the removed .pleochroma extension, are not.
    assert!(!is_design_path(Path::new("a/b.pleochroma")));
    assert!(!is_design_path(Path::new("b.asc")));
    assert!(!is_design_path(Path::new("psdd")));
    // Every name a save proposes ends `.psdd`.
    assert_eq!(design_path_for("stone"), Path::new("stone.psdd"));
    assert_eq!(
        design_path_for_sibling(Path::new("d/foo.asc")),
        Some(Path::new("d/foo.psdd").to_path_buf())
    );
    assert_eq!(
        detect_kind_of_path(Path::new("x.pleochroma")),
        FileKind::Unknown
    );
    assert_eq!(detect_kind_of_path(Path::new("x.psdd")), FileKind::Design);
    assert_eq!(detect_kind_of_path(Path::new("x.asc")), FileKind::Unknown);
}

fn concave_tier(name: &str) -> ConcaveTierTable {
    ConcaveTierTable {
        name: name.to_string(),
        angle_deg: -62.0,
        indices: vec![3.0, 11.5, 19.0],
        instructions: "cut to depth".to_string(),
        tool: "CON".to_string(),
        tool_azimuth_deg: -15.0,
        displacement: [0.0, 0.12, 0.05],
        diameter_ratio: 0.25,
        tool_angle_deg: Some(60.0),
        motion: "plunge".to_string(),
        concave_tier_id: None,
        unknown: toml::Table::new(),
    }
}

#[test]
fn a_concave_tier_id_round_trips_and_an_absent_one_never_writes_the_key() {
    let plain = sample().with_concave_tiers(vec![concave_tier("P8")]);
    let plain_text = to_string(&plain).expect("serializes");
    assert!(
        !plain_text.contains("concave_tier_id"),
        "a record without an id must not grow the key"
    );

    let mut with_ids = concave_tier("P8");
    with_ids.concave_tier_id = Some(7);
    let mut second = concave_tier("C9");
    second.concave_tier_id = Some(12);
    let file = sample().with_concave_tiers(vec![with_ids, second]);
    let text = to_string(&file).expect("serializes");
    assert!(text.starts_with("format = \"pleochroma-design\"\nversion = 2\n"));
    assert_eq!(text.matches("concave_tier_id").count(), 2);
    let parsed = parse(&text).expect("parses own output");
    assert_eq!(parsed, file);
    assert_eq!(parsed.concave_tiers[0].concave_tier_id, Some(7));
    assert_eq!(parsed.concave_tiers[1].concave_tier_id, Some(12));
    assert!(
        parsed.concave_tiers[0].unknown.is_empty(),
        "the id is a typed field, not a parked unknown key"
    );
    assert_eq!(to_string(&parsed).expect("serializes"), text);
}

#[test]
fn design_file_without_concave_tiers_serialises_as_version_1_byte_identical() {
    let text = to_string(&sample()).expect("serializes");
    assert!(text.starts_with("format = \"pleochroma-design\"\nversion = 1\n"));
    assert!(!text.contains("concave"));
    // An explicitly empty list is the planar file, not a version-2 one.
    let emptied = sample().with_concave_tiers(Vec::new());
    assert_eq!(to_string(&emptied).expect("serializes"), text);
}

#[test]
fn design_file_with_concave_tiers_serialises_as_version_2_and_round_trips() {
    let file = sample().with_concave_tiers(vec![concave_tier("P8"), concave_tier("C9")]);
    let text = to_string(&file).expect("serializes");
    assert!(text.starts_with("format = \"pleochroma-design\"\nversion = 2\n"));
    assert!(text.contains("concave_frame = \"v1\""));
    let parsed = parse(&text).expect("parses own output");
    assert_eq!(parsed, file);
    assert_eq!(parsed.version, DESIGN_VERSION_CONCAVE);
    assert_eq!(parsed.concave_frame, CONCAVE_FRAME_V1);
    assert_eq!(to_string(&parsed).expect("serializes"), text);
}

#[test]
fn a_v0_frame_is_read_and_written_back_as_v0() {
    let file = sample().with_concave_tiers_in(CONCAVE_FRAME_V0, vec![concave_tier("P8")]);
    assert_eq!(file.concave_frame, CONCAVE_FRAME_V0);
    let text = to_string(&file).expect("serializes");
    assert!(text.contains("concave_frame = \"v0\""));
    let parsed = parse(&text).expect("a v0 file is read");
    assert_eq!(parsed, file);
    assert_eq!(parsed.concave_frame, CONCAVE_FRAME_V0);
    assert_eq!(to_string(&parsed).expect("serializes"), text);
    assert_eq!(
        sample()
            .with_concave_tiers_in(CONCAVE_FRAME_V1, vec![concave_tier("P8")])
            .concave_frame,
        CONCAVE_FRAME_V1
    );
    let planar = file.with_concave_tiers_in(CONCAVE_FRAME_V0, Vec::new());
    assert_eq!(planar.concave_frame, "");
}

#[test]
fn design_file_with_unknown_concave_frame_is_refused() {
    let file = sample().with_concave_tiers(vec![concave_tier("P8")]);
    let text = to_string(&file).expect("serializes");
    let other = text.replacen("concave_frame = \"v1\"", "concave_frame = \"v9\"", 1);
    assert!(matches!(
        parse(&other),
        Err(DesignFileError::UnsupportedConcaveFrame { frame }) if frame == "v9"
    ));
    let missing = text.replacen("concave_frame = \"v1\"\n", "", 1);
    assert!(matches!(
        parse(&missing),
        Err(DesignFileError::UnsupportedConcaveFrame { frame }) if frame.is_empty()
    ));
    let refused = parse(&other).expect_err("v9 is refused").to_string();
    assert!(refused.contains("'v0'") && refused.contains("'v1'"));
    let mut bad = sample().with_concave_tiers(vec![concave_tier("P8")]);
    bad.concave_frame = "v2".to_string();
    assert!(matches!(
        to_string(&bad),
        Err(DesignFileError::UnsupportedConcaveFrame { .. })
    ));
}

/// `sample()` whose second tier follows a relation.
fn related_sample() -> DesignFile {
    let mut file = sample();
    file.tiers[1] = file.tiers[1]
        .clone()
        .with_angle_relation(Some("@0 - 2".to_string()));
    file.version = file.needed_version();
    file
}

#[test]
fn a_tier_relation_makes_the_file_version_3_and_round_trips() {
    let file = related_sample();
    assert_eq!(file.version, DESIGN_VERSION_RELATIONS);
    let text = to_string(&file).expect("serializes");
    assert!(text.starts_with("format = \"pleochroma-design\"\nversion = 3\n"));
    assert_eq!(text.matches("angle_relation = \"@0 - 2\"").count(), 1);
    let parsed = parse(&text).expect("parses own output");
    assert_eq!(parsed, file);
    assert_eq!(parsed.tiers[1].angle_relation.as_deref(), Some("@0 - 2"));
    assert_eq!(parsed.tiers[0].angle_relation, None);
    assert_eq!(to_string(&parsed).expect("serializes"), text);
}

#[test]
fn a_file_without_relations_never_writes_the_key() {
    let text = to_string(&sample()).expect("serializes");
    assert!(!text.contains("angle_relation"));
    assert_eq!(sample().needed_version(), DESIGN_VERSION);
}

#[test]
fn relations_and_concave_tiers_share_version_3() {
    let file = related_sample().with_concave_tiers(vec![concave_tier("P8")]);
    assert_eq!(file.version, DESIGN_VERSION_RELATIONS);
    let text = to_string(&file).expect("serializes");
    assert!(text.starts_with("format = \"pleochroma-design\"\nversion = 3\n"));
    assert!(text.contains("concave_frame = \"v1\""));
    assert_eq!(parse(&text).expect("parses own output"), file);

    // Dropping the concave tiers keeps the relations' version; dropping the relations
    // as well returns to the plain one.
    let planar = file.with_concave_tiers(Vec::new());
    assert_eq!(planar.version, DESIGN_VERSION_RELATIONS);
    assert_eq!(planar.concave_frame, "");
    let mut bare = planar;
    bare.tiers[1].angle_relation = None;
    assert_eq!(bare.needed_version(), DESIGN_VERSION);
}

#[test]
fn versions_1_to_6_are_all_accepted_and_7_is_not() {
    for version in 1..=DESIGN_VERSION_TARGET_KINDS {
        let text = to_string(&sample()).expect("serializes");
        let other = text.replacen("version = 1", &format!("version = {version}"), 1);
        assert!(parse(&other).is_ok(), "version {version}");
    }
    let text = to_string(&sample()).expect("serializes");
    let newer = text.replacen("version = 1", "version = 7", 1);
    assert!(matches!(
        parse(&newer),
        Err(DesignFileError::UnsupportedVersion {
            found: 7,
            supported: 6
        })
    ));
}

/// `sample()` whose rough is a six-plane box given as a plane set.
fn planes_sample() -> DesignFile {
    let rows = vec![
        [1.0, 0.0, 0.0, 1.2],
        [-1.0, 0.0, 0.0, 1.2],
        [0.0, 1.0, 0.0, 0.9],
        [0.0, -1.0, 0.0, 0.9],
        [0.0, 0.0, 1.0, 1.5],
        [0.0, 0.0, -1.0, 1.5],
    ];
    let mut file = sample();
    file.preform = PreformTable::new(
        NativePreformShape::Planes {
            planes: rows,
            source: "plan 'Aqua'".to_string(),
        },
        1.2,
        1.25,
        1.8,
    );
    file.version = file.needed_version();
    file
}

#[test]
fn a_plane_set_preform_makes_the_file_version_4_and_round_trips() {
    let file = planes_sample();
    assert_eq!(file.version, DESIGN_VERSION_PLANES);
    let text = to_string(&file).expect("serializes");
    assert!(text.starts_with("format = \"pleochroma-design\"\nversion = 4\n"));
    assert!(text.contains("kind = \"planes\""));
    assert!(text.contains("source = \"plan 'Aqua'\""));
    let parsed = parse(&text).expect("parses own output");
    assert_eq!(parsed, file);
    assert_eq!(to_string(&parsed).expect("serializes"), text);
}

#[test]
fn a_plane_set_preform_keeps_the_highest_version_with_concave_tiers_and_relations() {
    let file = planes_sample().with_concave_tiers(vec![concave_tier("P8")]);
    assert_eq!(file.version, DESIGN_VERSION_PLANES);
    let mut related = planes_sample();
    related.tiers[1] = related.tiers[1]
        .clone()
        .with_angle_relation(Some("@0 - 2".to_string()));
    assert_eq!(related.needed_version(), DESIGN_VERSION_PLANES);
    // Without the plane set the same document drops back to the relations' version.
    related.preform = sample().preform;
    assert_eq!(related.needed_version(), DESIGN_VERSION_RELATIONS);
}

/// `sample()` whose second tier carries a meet pick.
fn picked_sample() -> DesignFile {
    let mut file = sample();
    file.tiers[1] = file.tiers[1].clone().with_meet_pick(vec![
        MeetPickFacetTable::new(0, 0.0),
        MeetPickFacetTable::new(0, 24.0),
        MeetPickFacetTable::new(1, 12.0),
    ]);
    file.version = file.needed_version();
    file
}

#[test]
fn a_meet_pick_makes_the_file_version_5_and_round_trips() {
    let file = picked_sample();
    assert_eq!(file.version, DESIGN_VERSION_MEET_PICKS);
    let text = to_string(&file).expect("serializes");
    assert!(text.starts_with("format = \"pleochroma-design\"\nversion = 5\n"));
    assert_eq!(text.matches("[[tiers.meet_pick]]").count(), 3, "{text}");
    let parsed = parse(&text).expect("parses own output");
    assert_eq!(parsed, file);
    assert_eq!(parsed.tiers[0].meet_pick, [] as [MeetPickFacetTable; 0]);
    assert_eq!(parsed.tiers[1].meet_pick.len(), 3);
    assert_eq!(to_string(&parsed).expect("serializes"), text);
}

#[test]
fn needed_version_is_5_exactly_when_a_pick_exists_and_combines_with_the_rest() {
    assert_eq!(sample().needed_version(), DESIGN_VERSION);
    assert_eq!(picked_sample().needed_version(), DESIGN_VERSION_MEET_PICKS);

    // An empty pick list is no pick.
    let mut empty = picked_sample();
    empty.tiers[1].meet_pick.clear();
    assert_eq!(empty.needed_version(), DESIGN_VERSION);

    // Concave tiers keep the pick's version.
    let concave = picked_sample().with_concave_tiers(vec![concave_tier("P8")]);
    assert_eq!(concave.version, DESIGN_VERSION_MEET_PICKS);
    let text = to_string(&concave).expect("serializes");
    assert_eq!(parse(&text).expect("parses own output"), concave);

    // Relations keep the pick's version; without the pick they drop to version 3.
    let mut related = picked_sample();
    related.tiers[0] = related.tiers[0]
        .clone()
        .with_angle_relation(Some("@1 - 2".to_string()));
    assert_eq!(related.needed_version(), DESIGN_VERSION_MEET_PICKS);
    related.tiers[1].meet_pick.clear();
    assert_eq!(related.needed_version(), DESIGN_VERSION_RELATIONS);

    // A plane-set preform keeps the pick's version; without the pick it is version 4.
    let mut planes = planes_sample();
    planes.tiers[1] = picked_sample().tiers[1].clone();
    assert_eq!(planes.needed_version(), DESIGN_VERSION_MEET_PICKS);
    planes.tiers[1].meet_pick.clear();
    assert_eq!(planes.needed_version(), DESIGN_VERSION_PLANES);
}

#[test]
fn a_version_7_header_is_refused_with_supported_6() {
    let text = to_string(&picked_sample()).expect("serializes");
    let newer = text.replacen("version = 5", "version = 7", 1);
    assert!(matches!(
        parse(&newer),
        Err(DesignFileError::UnsupportedVersion {
            found: 7,
            supported: 6
        })
    ));
    assert!(matches!(
        check_header(&newer),
        Err(DesignFileError::UnsupportedVersion {
            found: 7,
            supported: 6
        })
    ));
}

/// `sample()` whose second tier carries `target`.
fn targeted_sample(target: NativeTierTarget) -> DesignFile {
    let mut file = sample();
    file.tiers[1] = file.tiers[1].clone().with_target(Some(target));
    file.version = file.needed_version();
    file
}

#[test]
fn a_share_or_a_center_point_makes_the_file_version_6_and_round_trips() {
    for (target, table) in [
        (
            NativeTierTarget::GirdleThicknessRatio { ratio: 0.02 },
            "[tiers.target]\nkind = \"girdle_thickness_ratio\"\nratio = 0.02\n",
        ),
        (
            NativeTierTarget::TableWidthRatio { ratio: 0.55 },
            "[tiers.target]\nkind = \"table_width_ratio\"\nratio = 0.55\n",
        ),
        (
            NativeTierTarget::CenterPoint,
            "[tiers.target]\nkind = \"center_point\"\n",
        ),
    ] {
        let file = targeted_sample(target);
        assert_eq!(file.version, DESIGN_VERSION_TARGET_KINDS, "{target:?}");
        let text = to_string(&file).expect("serializes");
        assert!(
            text.starts_with("format = \"pleochroma-design\"\nversion = 6\n"),
            "{text}"
        );
        assert!(text.contains(table), "{text}");
        let parsed = parse(&text).expect("parses own output");
        assert_eq!(parsed, file);
        assert_eq!(parsed.tiers[1].target, Some(target));
        assert_eq!(to_string(&parsed).expect("serializes"), text);
    }
}

#[test]
fn a_millimeter_target_keeps_the_version_it_had() {
    for target in [
        NativeTierTarget::DepthMm { mm: 3.2 },
        NativeTierTarget::GirdleThicknessMm { mm: 0.25 },
        NativeTierTarget::TableWidthMm { mm: 4.1 },
    ] {
        let file = targeted_sample(target);
        assert_eq!(file.needed_version(), DESIGN_VERSION, "{target:?}");
        let text = to_string(&file).expect("serializes");
        assert!(text.starts_with("format = \"pleochroma-design\"\nversion = 1\n"));
    }
}

#[test]
fn a_new_target_kind_keeps_the_highest_version_with_a_pick_and_is_the_highest_itself() {
    // A pick alone is version 5; a share beside it makes the file version 6.
    let mut file = picked_sample();
    file.tiers[0] = file.tiers[0]
        .clone()
        .with_target(Some(NativeTierTarget::CenterPoint));
    assert_eq!(file.needed_version(), DESIGN_VERSION_TARGET_KINDS);
    // Without the share it drops back to the pick's version.
    file.tiers[0].target = None;
    assert_eq!(file.needed_version(), DESIGN_VERSION_MEET_PICKS);
}

#[test]
fn a_non_finite_ratio_is_refused() {
    for target in [
        NativeTierTarget::GirdleThicknessRatio { ratio: f64::NAN },
        NativeTierTarget::TableWidthRatio {
            ratio: f64::INFINITY,
        },
    ] {
        assert_eq!(
            refused_field(&targeted_sample(target)),
            Some("tiers.target"),
            "{target:?}"
        );
    }
}

#[test]
fn a_file_without_a_pick_never_writes_the_key_and_keeps_its_bytes() {
    let text = to_string(&sample()).expect("serializes");
    assert!(!text.contains("meet_pick"));
    assert!(text.starts_with("format = \"pleochroma-design\"\nversion = 1\n"));
    assert_eq!(
        to_string(&parse(&text).expect("parses")).expect("serializes"),
        text
    );
}

/// The writer refuses a legacy `format` and a frame without concave tiers; the reader accepts
/// both texts.
#[test]
fn the_writer_refuses_a_legacy_format_and_a_frame_without_concave_tiers() {
    let mut legacy = sample();
    legacy.format = LEGACY_DESIGN_FORMAT.to_string();
    assert!(matches!(
        to_string(&legacy),
        Err(DesignFileError::InvalidField {
            field: "format",
            ..
        })
    ));
    assert!(parse(&raw_text(&legacy)).is_ok());

    let mut framed = sample();
    framed.concave_frame = CONCAVE_FRAME_V1.to_string();
    assert!(matches!(
        to_string(&framed),
        Err(DesignFileError::InvalidField {
            field: "concave_frame",
            ..
        })
    ));
    assert!(parse(&raw_text(&framed)).is_ok());
}

/// The writer refuses a refractive-index override that is not above 1 and a concave tool that
/// is not positive; the reader opens both.
#[test]
fn the_writer_refuses_numbers_the_reader_accepts() {
    let mut low = sample();
    low.material.refractive_index_override = Some(0.9);
    assert!(matches!(
        to_string(&low),
        Err(DesignFileError::InvalidField {
            field: "material.refractive_index_override",
            ..
        })
    ));
    assert!(parse(&raw_text(&low)).is_ok());

    let mut tool = concave_tier("P8");
    tool.diameter_ratio = 0.0;
    let thin = sample().with_concave_tiers(vec![tool]);
    assert!(matches!(
        to_string(&thin),
        Err(DesignFileError::ConcaveTierMissingGeometry { index: 0 })
    ));
    assert!(parse(&raw_text(&thin)).is_ok());
}

/// A truncated body keeps a readable header, and the version of a newer file is judged first.
#[test]
fn a_truncated_body_keeps_its_header_and_a_newer_version_wins() {
    let text = to_string(&sample()).expect("serializes");
    let cut = text.find("[[tiers]]").expect("the sample has tiers");
    let broken = format!("{}[[tiers]]\nname = ", &text[..cut]);
    assert!(matches!(check_header(&broken), Ok(1)));
    assert!(matches!(parse(&broken), Err(DesignFileError::Parse(_))));
    let newer = broken.replacen("version = 1", "version = 7", 1);
    assert!(matches!(
        check_header(&newer),
        Err(DesignFileError::UnsupportedVersion {
            found: 7,
            supported: DESIGN_VERSION_TARGET_KINDS
        })
    ));
    assert!(matches!(
        parse(&newer),
        Err(DesignFileError::UnsupportedVersion { found: 7, .. })
    ));
}

/// A byte-order mark does not change what a file reads as, and `[source]` is not number-checked.
#[test]
fn a_bom_is_skipped_and_a_non_finite_source_figure_opens() {
    let text = to_string(&sample()).expect("serializes");
    let with_bom = format!("\u{feff}{text}");
    assert_eq!(
        parse(&with_bom).expect("a BOM is skipped"),
        parse(&text).expect("parses")
    );
    assert_eq!(detect_kind(with_bom.as_bytes()), FileKind::Design);
    let nan = format!("{text}\n[source]\nvol_w3 = nan\n");
    assert!(parse(&nan).is_ok());
}

#[test]
fn concave_tier_without_a_tool_code_is_refused_not_defaulted() {
    let mut tier = concave_tier("P8");
    tier.tool = String::new();
    let file = sample().with_concave_tiers(vec![tier]);
    assert!(matches!(
        to_string(&file),
        Err(DesignFileError::ConcaveTierMissingGeometry { index: 0 })
    ));
    assert!(matches!(
        parse(&raw_text(&file)),
        Err(DesignFileError::ConcaveTierMissingGeometry { index: 0 })
    ));
}
