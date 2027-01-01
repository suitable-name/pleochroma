//! The magnitude bound in every format: readers and writers refuse a finite number beyond
//! 1e6, not only `NaN` and the infinities.

use crate::{
    asc::{AscParseError, AscSchedule, AscTier, AscWriteError, parse_asc, to_asc_string},
    gcs::{GcsWriteError, parse_gcs, to_gcs_string, to_gcs_string_with_ri_range},
    native::{
        MaterialTable, NativeMeetConstraint, NativePreformShape, PreformTable, TierTable,
        design::{DesignFile, DesignFileError, RiRangeChoice, ScheduleTable, parse, to_string},
    },
};

const TOO_LARGE: [f64; 3] = [1e300, -1e300, 1.000_001e6];

const ASC_BASE: &str = "GemCad 5.0\ng 96 0\ny 1 n\nI 1.54\na 41 0.5 3 n P1\n";

fn asc_field(text: &str) -> Option<&'static str> {
    match parse_asc(text) {
        Err(AscParseError::ValueTooLarge { field, .. }) => Some(field),
        _ => None,
    }
}

fn gcs_text(depth: f64) -> String {
    format!(
        r#"<GemCutStudio version="1000"><index gear="96"/>
        <tier angle="30" depth="{depth}"><facet nx="0" ny="-0.5" nz="0.8" index_angle="0"><vertex x="0.1" y="0.2" z="0.3"/></facet></tier></GemCutStudio>"#
    )
}

fn native_sample() -> DesignFile {
    let schedule = ScheduleTable {
        gemcad_version: "GemCad 5.0".to_string(),
        gear_teeth: 96,
        gear_index_offset: 3.5,
        symmetry_order: 4,
        mirror: true,
        refractive_index: 1.62,
        headers: Vec::new(),
        footnotes: Vec::new(),
        unknown: toml::Table::new(),
    };
    let tier = TierTable::new("A", NativeMeetConstraint::MeetExisting, Vec::new())
        .with_angle_deg(Some(40.0))
        .with_indices(Some(vec![0.0, 24.0]))
        .with_tier_id(Some(0));
    DesignFile::new(
        PreformTable::new(NativePreformShape::Block, 1.0, 1.0, 2.0),
        MaterialTable::new(Some("Diamond".to_string()), None, Some(1.62)),
        schedule,
        Some(6.5),
        vec![tier],
    )
}

/// The field the reader refuses for `file`, as the raw text of the document would meet it.
fn native_refused(file: &DesignFile) -> Option<&'static str> {
    let text = toml::to_string_pretty(file).expect("raw serialization");
    match parse(&text) {
        Err(DesignFileError::InvalidField { field, .. }) => Some(field),
        _ => None,
    }
}

/// The `.asc` reader refuses a finite number beyond 1e6 in every numeric
/// field, with a typed error that names the field.
#[test]
fn a_number_beyond_the_magnitude_bound_is_refused_in_every_format_asc() {
    for v in TOO_LARGE {
        let cases = [
            (
                format!("GemCad 5.0\ng 96 0\ny 1 n\nI 1.54\na {v} 0.5 3\n"),
                "angle",
            ),
            (
                format!("GemCad 5.0\ng 96 0\ny 1 n\nI 1.54\na 41 {v} 3\n"),
                "mast distance",
            ),
            (
                format!("GemCad 5.0\ng 96 0\ny 1 n\nI 1.54\na 41 0.5 {v}\n"),
                "index",
            ),
            (
                format!("GemCad 5.0\ng 96 {v}\ny 1 n\nI 1.54\na 41 0.5 3\n"),
                "gear index offset",
            ),
            (
                format!("GemCad 5.0\ng 96 0\ny 1 n\nI {v}\na 41 0.5 3\n"),
                "refractive index",
            ),
        ];
        for (text, field) in cases {
            assert_eq!(asc_field(&text), Some(field), ".asc {field} {v}");
        }
    }
    for v in ["1000000", "999999.0"] {
        for text in [
            format!("GemCad 5.0\ng 96 0\ny 1 n\nI 1.54\na 41 {v} 3\n"),
            format!("GemCad 5.0\ng 96 0\ny 1 n\nI 1.54\na 41 0.5 {v}\n"),
            format!("GemCad 5.0\ng 96 {v}\ny 1 n\nI 1.54\na 41 0.5 3\n"),
        ] {
            parse_asc(&text).unwrap_or_else(|error| panic!(".asc control {v}: {error}"));
        }
    }
    parse_asc(ASC_BASE).expect("the base text parses");
}

/// The `.gcs` reader refuses a finite number beyond 1e6.
#[test]
fn a_number_beyond_the_magnitude_bound_is_refused_in_every_format_gcs() {
    for v in TOO_LARGE {
        assert!(parse_gcs(&gcs_text(v)).is_err(), ".gcs depth {v}");
    }
    parse_gcs(&gcs_text(1e6)).expect(".gcs control 1e6");
    parse_gcs(&gcs_text(999_999.0)).expect(".gcs control 999999");
}

/// The `.psdd` reader refuses a finite number beyond 1e6 and names the field.
#[test]
fn a_number_beyond_the_magnitude_bound_is_refused_in_every_format_psdd() {
    assert_eq!(
        native_refused(&native_sample()),
        None,
        "the base document reads"
    );
    for v in TOO_LARGE {
        let mut file = native_sample();
        file.schedule.gear_index_offset = v;
        assert_eq!(
            native_refused(&file),
            Some("schedule.gear_reference_angle"),
            "{v}"
        );
        let mut file = native_sample();
        file.preform.half_width = v;
        assert_eq!(native_refused(&file), Some("preform.half_width"), "{v}");
        let mut file = native_sample();
        file.girdle_diameter_mm = Some(v);
        assert_eq!(native_refused(&file), Some("girdle_diameter_mm"), "{v}");
        let mut file = native_sample();
        file.schedule.refractive_index = v;
        assert_eq!(
            native_refused(&file),
            Some("schedule.refractive_index"),
            "{v}"
        );
        let mut file = native_sample();
        file.tiers[0].angle_deg = Some(v);
        assert_eq!(native_refused(&file), Some("tiers.angle_deg"), "{v}");
        let mut file = native_sample();
        file.tiers[0].indices = Some(vec![0.0, v]);
        assert_eq!(native_refused(&file), Some("tiers.indices"), "{v}");
        let mut file = native_sample();
        file.tiers[0].constraint = NativeMeetConstraint::ScaleReference { mast: v };
        assert_eq!(native_refused(&file), Some("tiers.constraint"), "{v}");
    }
    for v in [1e6, 999_999.0] {
        let mut file = native_sample();
        file.tiers[0].indices = Some(vec![0.0, v]);
        file.tiers[0].constraint = NativeMeetConstraint::ScaleReference { mast: v };
        assert_eq!(native_refused(&file), None, "control {v}");
    }
}

/// A box of half width 0.1 and half height `half_height`, which the writer scales by ten.
/// With `table_first` the caps lead the schedule, so their depth is the first number met.
fn tall_box(half_height: f64, table_first: bool) -> AscSchedule {
    let girdle = AscTier::new(-90.0, 0.1, "G", vec![24.0, 48.0, 72.0, 96.0]);
    let mut tiers = vec![
        AscTier::new(0.0, half_height, "T", vec![96.0]),
        AscTier::new(-0.0, half_height, "CU", Vec::new()),
    ];
    tiers.insert(if table_first { 2 } else { 0 }, girdle);
    AscSchedule {
        gemcad_version: "5.0".to_string(),
        gear_teeth: 96,
        symmetry_order: 1,
        refractive_index: 1.54,
        tiers,
        ..AscSchedule::default()
    }
}

/// The `.gcs` writer refuses what its reader would refuse, measured on the
/// numbers it writes: a box within the bound (masts of 2e5) whose scaled depth and vertices
/// are 2e6, and a refractive index of 1e300. Fails when only the raw masts are checked.
#[test]
fn the_gcs_writer_bounds_the_numbers_it_writes() {
    let refused = |field| {
        Err(GcsWriteError::TooLarge {
            tier_index: Some(0),
            field,
        })
    };
    // The girdle leads: its vertices are the first numbers beyond the bound.
    assert_eq!(
        to_gcs_string(&tall_box(200_000.0, false)),
        refused("vertex")
    );
    // The table leads: its depth is.
    assert_eq!(to_gcs_string(&tall_box(200_000.0, true)), refused("depth"));
    assert_eq!(to_gcs_string(&tall_box(100_001.0, true)), refused("depth"));

    let text = to_gcs_string(&tall_box(99_999.0, true)).expect("just below the bound");
    let design = parse_gcs(&text).expect("what the writer writes, its reader reads");
    assert!((design.tiers[0].depth - 999_990.0).abs() < 10.0);
    for vertex in design
        .tiers
        .iter()
        .flat_map(|t| &t.facets)
        .flat_map(|f| &f.vertices)
    {
        assert!((vertex.x.abs() - 1.0).abs() < 1e-3, "{vertex:?}");
        assert!((vertex.y.abs() - 1.0).abs() < 1e-3, "{vertex:?}");
        assert!((vertex.z.abs() - 999_990.0).abs() < 10.0, "{vertex:?}");
    }

    let mut schedule = tall_box(1.0, true);
    for refractive_index in [1e300, f64::INFINITY, 1_000_001.0] {
        schedule.refractive_index = refractive_index;
        assert_eq!(
            to_gcs_string(&schedule),
            Err(GcsWriteError::TooLarge {
                tier_index: None,
                field: "refractive index"
            })
        );
    }
    schedule.refractive_index = 1e6;
    let text = to_gcs_string(&schedule).expect("the bound itself");
    let render = parse_gcs(&text).expect("parses").render.expect("render");
    assert_eq!(render.refractive_index, 1e6);

    for (low, high, field) in [(1e300, None, "ri_min"), (1.6, Some(1e300), "ri_max")] {
        assert_eq!(
            to_gcs_string_with_ri_range(&schedule, &[], RiRangeChoice::Designer { low, high }),
            Err(GcsWriteError::TooLarge {
                tier_index: None,
                field
            })
        );
    }
}

fn asc_sample() -> crate::asc::AscSchedule {
    parse_asc("GemCad 5.0\ng 96 0\ny 1 n\nI 1.54\na 41 0.5 3\n").expect("the sample parses")
}

/// No writer writes a number beyond the bound, and a converted tier is
/// brought back into range.
#[test]
fn no_writer_writes_a_number_beyond_the_bound() {
    type AscEdit = fn(&mut crate::asc::AscSchedule);
    let edits: [(&str, AscEdit); 3] = [
        ("angle", |s| s.tiers[0].angle_deg = 1e300),
        ("mast", |s| s.tiers[0].mast = 1e300),
        ("index", |s| s.tiers[0].indices = vec![1e300]),
    ];
    for (field, edit) in edits {
        let mut schedule = asc_sample();
        edit(&mut schedule);
        assert!(
            matches!(
                to_asc_string(&schedule),
                Err(AscWriteError::ValueTooLarge { tier_index: Some(0), field: f, .. }) if f == field
            ),
            ".asc writer {field}"
        );
        assert_eq!(
            to_gcs_string(&schedule),
            Err(GcsWriteError::TooLarge {
                tier_index: Some(0),
                field
            }),
            ".gcs writer {field}"
        );
    }
    let mut file = native_sample();
    file.tiers[0].constraint = NativeMeetConstraint::ScaleReference { mast: 1e300 };
    assert!(
        matches!(to_string(&file), Err(DesignFileError::InvalidField { .. })),
        ".psdd writer mast"
    );
    let mut tier = asc_sample().tiers.remove(0);
    tier.mast = 1e300;
    assert_eq!(tier.replace_non_finite(96.0), vec!["mast"]);
    assert_eq!(tier.mast, 0.0);
}
