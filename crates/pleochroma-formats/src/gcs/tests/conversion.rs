//! What a `.gcs` design becomes: the sides of the polar zero and of facets next to the
//! girdle, the header values that are replaced, and solids far below unit size.

use crate::{
    asc::{AscSchedule, AscTier, parse_asc, to_asc_string},
    gcs::{
        GcsDesign, GcsRender, GcsTier, GcsWriteError, gcs_ri_range_choice, gcs_to_asc_schedule,
        parse_gcs, to_gcs_string,
    },
    native::design::RiRangeChoice,
};

/// A gear-96 file of one tier at `angle` with one facet of the given attributes.
fn one_facet(angle: &str, facet: &str) -> GcsDesign {
    let text = format!(
        r#"<GemCutStudio version="1000"><index gear="96"/>
        <tier angle="{angle}" depth="0.5" name="T"><facet {facet}/></tier>
        <render refractive_index="1.54"/></GemCutStudio>"#
    );
    parse_gcs(&text).expect("the fixture parses")
}

fn reparse(schedule: &AscSchedule) -> AscSchedule {
    let text = to_asc_string(schedule).expect("a converted schedule is writable");
    parse_asc(&text).unwrap_or_else(|e| panic!("the converted text must parse: {e}\n{text}"))
}

/// Pins the warning of a file that leaves a design which cannot be read back.
#[test]
fn a_file_without_tiers_leaves_a_design_that_cannot_be_read_back() {
    let said = "the .gcs file has no tiers, so the design cannot be read back";
    let warns = |design: &GcsDesign| {
        gcs_to_asc_schedule(design)
            .warnings
            .iter()
            .any(|warning| warning.contains(said))
    };
    let mut design = one_facet("40", r#"index_angle="0""#);
    assert!(!warns(&design));
    design.tiers.clear();
    assert!(warns(&design));
}

/// Every spelling of the polar zero is the table, with a positive zero
/// angle through `.asc`; 180 degrees stays the culet. Fails with a plain clamp (`-0` stays
/// negative and reads back as a culet) and when every zero sign is removed.
#[test]
fn a_polar_zero_of_either_sign_is_the_table_and_180_is_the_culet() {
    for angle in ["-0", "0", "-0.0005", "-0.00000000000001"] {
        let design = one_facet(angle, r#"index_angle="0""#);
        assert!(design.tiers[0].angle_deg.is_sign_positive(), "{angle}");
        assert!((design.tiers[0].facets[0].normal[2] - 1.0).abs() < 1e-12);
        let schedule = gcs_to_asc_schedule(&design);
        assert!(schedule.tiers[0].angle_deg.is_sign_positive(), "{angle}");
        let read = reparse(&schedule);
        assert!(!read.tiers[0].is_culet(), "{angle}");
        assert!(read.tiers[0].angle_deg.is_sign_positive(), "{angle}");
    }
    let by_hand = GcsTier {
        angle_deg: -0.0,
        ..GcsTier::default()
    };
    assert!(by_hand.to_signed_asc_angle().is_sign_positive());

    let design = one_facet("180", r#"index_angle="0""#);
    assert!((design.tiers[0].facets[0].normal[2] + 1.0).abs() < 1e-12);
    let read = reparse(&gcs_to_asc_schedule(&design));
    assert!(read.tiers[0].is_culet());
    assert!(read.tiers[0].angle_deg.is_sign_negative());
    assert_eq!(read.tiers[0].mast, 0.5);
}

/// Facets just below, at and just above 90 degrees keep their tooth.
/// Fails when the normal-to-angle direction calls `nz = 1.7e-10` the pavilion while the
/// angle-to-normal direction called 89.99999999 the crown: tooth 72 for 24.
#[test]
fn facets_next_to_the_girdle_keep_their_tooth_and_side() {
    for (angle, crown) in [("89.99999999", true), ("90", false), ("90.00000001", false)] {
        for (index_angle, tooth) in [("90", 24.0), ("37.5", 10.0)] {
            let design = one_facet(angle, &format!(r#"index_angle="{index_angle}""#));
            let tier = &gcs_to_asc_schedule(&design).tiers[0];
            assert_eq!(tier.indices, [tooth], "{angle} at {index_angle}");
            assert_eq!(tier.angle_deg > 0.0, crown, "{angle}");
        }
    }
    // Normals as a file states them, at index angle 37.5: the crown azimuth is -52.5
    // degrees, the girdle and pavilion azimuth 232.5 degrees.
    for (angle, crown, normal) in [
        (
            "89.99999999",
            true,
            r#"nx="0.6087614290087207" ny="-0.7933533402912352" nz="1.7453292519943295e-10""#,
        ),
        (
            "90",
            false,
            r#"nx="-0.6087614290087207" ny="-0.7933533402912352" nz="0""#,
        ),
        (
            "90.00000001",
            false,
            r#"nx="-0.6087614290087207" ny="-0.7933533402912352" nz="-1.7453292519943295e-10""#,
        ),
    ] {
        let design = one_facet(angle, normal);
        let tier = &gcs_to_asc_schedule(&design).tiers[0];
        assert_eq!(tier.indices, [10.0], "{angle}");
        assert_eq!(tier.angle_deg > 0.0, crown, "{angle}");
    }
    let flat = gcs_to_asc_schedule(&one_facet("0", r#"index_angle="90""#));
    assert_eq!(flat.tiers[0].indices, [24.0]);
}

/// A hand-built refractive index beyond the bound is replaced by 1.54 with
/// a warning that says so, and the `.asc` text reads back. Fails with an `is_finite` check.
#[test]
fn a_refractive_index_beyond_the_bound_is_replaced_by_the_default() {
    let mut design = one_facet("30", r#"index_angle="90""#);
    for (stated, expected) in [(1e300, 1.54), (1e6, 1e6), (1.76, 1.76)] {
        design.render = Some(GcsRender {
            refractive_index: stated,
            ..GcsRender::default()
        });
        let schedule = gcs_to_asc_schedule(&design);
        assert_eq!(schedule.refractive_index, expected);
        let warned = schedule.warnings.iter().any(|w| w.contains("beyond 1e6"));
        assert_eq!(
            warned,
            stated != expected,
            "{stated}: {:?}",
            schedule.warnings
        );
        assert_eq!(reparse(&schedule).refractive_index, expected);
    }
}

/// An `<info>` range end beyond the bound is not taken over, and the
/// conversion says so. Fails when the range is read with an `is_finite` check.
#[test]
fn a_stated_index_range_beyond_the_bound_is_not_taken_over() {
    let with_info = |attributes: &str| {
        let text = format!(
            r#"<GemCutStudio version="1000"><index gear="96"/>
            <tier angle="30" depth="0.5"><facet index_angle="90"/></tier>
            <render refractive_index="1.54"/><info {attributes}/></GemCutStudio>"#
        );
        parse_gcs(&text).expect("the fixture parses")
    };
    let beyond = with_info(r#"ri_min="1e300""#);
    assert_eq!(gcs_ri_range_choice(&beyond), RiRangeChoice::Off);
    let warnings = gcs_to_asc_schedule(&beyond).warnings;
    assert!(
        warnings.iter().any(|w| w.contains("ri_min")),
        "{warnings:?}"
    );
    let within = with_info(r#"ri_min="1.6" ri_max="1.7""#);
    assert_eq!(
        gcs_ri_range_choice(&within),
        RiRangeChoice::Designer {
            low: 1.6,
            high: Some(1.7)
        }
    );
    assert_eq!(gcs_to_asc_schedule(&within).warnings, [] as [String; 0]);
}

/// A girdle square of half width `side`, a table and a culet at `cap`.
fn box_schedule(side: f64, cap: Option<f64>) -> AscSchedule {
    let mut tiers = vec![AscTier::new(-90.0, side, "G", vec![24.0, 48.0, 72.0, 96.0])];
    if let Some(cap) = cap {
        tiers.push(AscTier::new(0.0, cap, "T", vec![96.0]));
        tiers.push(AscTier::new(-0.0, cap, "CU", Vec::new()));
    }
    AscSchedule {
        gemcad_version: "5.0".to_string(),
        gear_teeth: 96,
        symmetry_order: 1,
        refractive_index: 1.54,
        tiers,
        ..AscSchedule::default()
    }
}

/// A box of half extent `1e-10` exports as the normalised cube. Fails
/// when the clipping size is floored at 1 or the merge tolerance is absolute.
#[test]
fn a_tiny_box_is_written_as_the_normalised_cube() {
    for half in [1.0, 1e-10, 1e5] {
        let text = to_gcs_string(&box_schedule(half, Some(half))).expect("a closed box");
        let design = parse_gcs(&text).expect("the writer's output parses");
        assert_eq!(design.facet_plane_count(), 6, "{half}");
        for tier in &design.tiers {
            assert!((tier.depth - 1.0).abs() < 1e-9, "{half}: {}", tier.depth);
            for facet in &tier.facets {
                assert_eq!(facet.vertices.len(), 4, "{half}: {}", tier.name);
                for v in &facet.vertices {
                    for c in [v.x, v.y, v.z] {
                        assert!((c.abs() - 1.0).abs() < 1e-9, "{half}: {c}");
                    }
                }
            }
        }
    }
    assert_eq!(
        to_gcs_string(&box_schedule(1e-10, Some(0.0))),
        Err(GcsWriteError::EmptySolid),
        "a flat box"
    );
    assert_eq!(
        to_gcs_string(&box_schedule(1e-10, None)),
        Err(GcsWriteError::Unbounded),
        "an open box"
    );
    let mut redundant = box_schedule(1e-10, Some(1e-10));
    redundant
        .tiers
        .push(AscTier::new(45.0, 1e-9, "R", vec![96.0]));
    let text = to_gcs_string(&redundant).expect("a redundant plane changes nothing");
    let design = parse_gcs(&text).expect("parses");
    assert_eq!(design.tiers[3].facets[0].vertices.len(), 0);
    assert!(
        design.tiers[..3]
            .iter()
            .all(|tier| { tier.facets.iter().all(|facet| facet.vertices.len() == 4) })
    );
}
