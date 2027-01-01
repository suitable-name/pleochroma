//! Tests for crown/pavilion classification and angle parsing in
//! `StandardGemCuts::from_database_angles`.
//!
//! Classification trusts explicit evidence (facet-name prefixes and `index_val` markers)
//! over the positional guess. The parser accepts a trailing UTF-8 degree sign, the
//! "N girdle facets" form, and skips individually unparseable rows.

use glam::Vec3;
use pleochroma::{FacetSpec, geometry::cuts::StandardGemCuts};

// ---------------------------------------------------------------------------
// Crown/pavilion classification in from_database_angles trusts explicit evidence
// (facet-name prefixes and `index_val` markers) over the positional guess.
// ---------------------------------------------------------------------------
#[test]
fn from_database_angles_classifies_by_facet_name_prefix_not_position() {
    // With 4 rows, a purely positional split (`tier_idx > total / 2`) calls indices 0-2
    // pavilion and only index 3 crown.
    // A C-prefixed (crown) facet sits at index 0 and a P-prefixed (pavilion) facet at index 3,
    // so the test shows the facet name decides. Indices 1-2 are neutral filler with no C, P
    // or G marker and use the positional guess (not tested here).
    let filler = || FacetSpec {
        facet: "5".into(),
        angle: "45.0".into(),
        index: "10".into(),
        notes: String::new(),
    };

    let angles = vec![
        FacetSpec {
            facet: "C1".into(),
            angle: "40.0".into(),
            index: "0".into(),
            notes: String::new(),
        },
        filler(),
        filler(),
        FacetSpec {
            facet: "P1".into(),
            angle: "40.0".into(),
            index: "48".into(),
            notes: String::new(),
        },
    ];

    let planes = StandardGemCuts::from_database_angles(&angles, 96);
    assert_eq!(planes.len(), 4);

    // C1 (index 0, which the positional guess calls pavilion) must be crown: positive Y.
    let n0 = Vec3::from(planes[0].normal);
    assert!(
        n0.y > 0.0,
        "C1 facet should be classified as crown (normal.y > 0) despite its early position, got {n0:?}"
    );

    // P1 (index 3, which the positional guess calls crown) must be pavilion: negative Y.
    let n3 = Vec3::from(planes[3].normal);
    assert!(
        n3.y < 0.0,
        "P1 facet should be classified as pavilion (normal.y < 0) despite its late position, got {n3:?}"
    );
}

#[test]
fn from_database_angles_classifies_table_and_culet_via_index_val() {
    // from_database_angles() falls back to the built-in standard_round_brilliant()
    // table whenever it reconstructs fewer than 4 planes total, so pad this out
    // with a couple of multi-index filler tiers to stay above that floor while
    // keeping the Table/Culet rows as the ones actually under test.
    //
    // The angles use the stored format, with a trailing degree sign, since that is what the
    // parser must accept. A plain "0.0" would not exercise it.
    let angles = vec![
        FacetSpec {
            facet: "U".into(),
            angle: "0.00\u{b0}".into(),
            index: "Table".into(),
            notes: String::new(),
        },
        FacetSpec {
            facet: "5".into(),
            angle: "35.00\u{b0}".into(),
            index: "10-20".into(),
            notes: String::new(),
        },
        FacetSpec {
            facet: "6".into(),
            angle: "35.00\u{b0}".into(),
            index: "30-40".into(),
            notes: String::new(),
        },
        FacetSpec {
            facet: "41".into(),
            angle: "0.00\u{b0}".into(),
            index: "Culet".into(),
            notes: String::new(),
        },
    ];

    let planes = StandardGemCuts::from_database_angles(&angles, 96);
    assert_eq!(planes.len(), 6);

    let table_n = Vec3::from(planes[0].normal);
    assert!(
        (table_n - Vec3::new(0.0, 1.0, 0.0)).length() < 1e-5,
        "index_val=Table must map to crown table (0,1,0), got {table_n:?}"
    );

    let culet_n = Vec3::from(planes[5].normal);
    assert!(
        (culet_n - Vec3::new(0.0, -1.0, 0.0)).length() < 1e-5,
        "index_val=Culet must map to pavilion culet (0,-1,0), got {culet_n:?}"
    );
}

// ---------------------------------------------------------------------------
// Every `angle_settings.angle` value carries a trailing UTF-8 degree sign (e.g. "44.86°"),
// which `f32::from_str` rejects. The lenient parser must accept it, or each angle would be
// read wrongly. These tests cover the parser, the "N girdle facets" expansion and the
// bail-out to the standard cut.
// ---------------------------------------------------------------------------
#[test]
fn from_database_angles_parses_real_degree_sign_format() {
    let angles = vec![
        FacetSpec {
            facet: "C1".into(),
            angle: "10.00\u{b0}".into(), // literal "10.00°", exactly as stored in the DB
            index: String::new(),
            notes: String::new(),
        },
        FacetSpec {
            facet: "5".into(),
            angle: "45.00\u{b0}".into(),
            index: "10-20".into(),
            notes: String::new(),
        },
        FacetSpec {
            facet: "6".into(),
            angle: "45.00\u{b0}".into(),
            index: "30-40".into(),
            notes: String::new(),
        },
    ];

    let planes = StandardGemCuts::from_database_angles(&angles, 96);
    // item 0 (empty index_val) -> 1 plane via the single-default-orientation branch;
    // items 1 and 2 each carry 2 indices -> 2 planes each. Total 5.
    assert_eq!(planes.len(), 5);

    let n0 = Vec3::from(planes[0].normal);
    let expected_y = 10.0f32.to_radians().cos();
    assert!(
        (n0.y - expected_y).abs() < 1e-4,
        "\"10.00°\" should parse as 10 degrees (cos ~= {expected_y}), got normal {n0:?}"
    );

    // Must not have fallen back to a 45 degree default.
    let old_buggy_y = 45.0f32.to_radians().cos();
    assert!(
        (n0.y - old_buggy_y).abs() > 0.05,
        "angle parse appears to have silently fallen back to the old 45 degree default: {n0:?}"
    );
}

#[test]
fn from_database_angles_expands_n_girdle_facets_form() {
    let angles = vec![FacetSpec {
        facet: "G1".into(),
        angle: "90.00\u{b0}".into(),
        index: "48 girdle facets".into(),
        notes: String::new(),
    }];

    let planes = StandardGemCuts::from_database_angles(&angles, 96);
    assert_eq!(
        planes.len(),
        48,
        "\"48 girdle facets\" must expand into 48 separate, evenly spaced facets"
    );

    // At 90 degrees the crown/pavilion formulas coincide (cos(90) == 0), so every
    // facet normal must be perfectly horizontal regardless of classification.
    for p in &planes {
        let n = Vec3::from(p.normal);
        assert!(
            n.y.abs() < 1e-4,
            "girdle facet normal must be horizontal (y == 0), got {n:?}"
        );
    }

    // Every adjacent pair, and the wrap from the last facet back to the first, should be
    // 360/48 = 7.5 degrees apart (indices generated as i * gear_teeth / N for i in 0..N).
    let phi = |p: &pleochroma::geometry::GpuFacetPlane| {
        p.normal[2]
            .atan2(p.normal[0])
            .to_degrees()
            .rem_euclid(360.0)
    };
    let mut azimuths: Vec<f32> = planes.iter().map(phi).collect();
    azimuths.sort_by(f32::total_cmp);
    assert_eq!(azimuths.len(), 48);
    for pair in azimuths.windows(2) {
        let delta = pair[1] - pair[0];
        assert!(
            (delta - 7.5).abs() < 0.5,
            "expected ~7.5 deg spacing between adjacent expanded girdle facets, got {delta}"
        );
    }
    let wrap = azimuths[0] + 360.0 - azimuths[47];
    assert!(
        (wrap - 7.5).abs() < 0.5,
        "expected ~7.5 deg across the wrap from the last facet to the first, got {wrap}"
    );
}

/// The fallback comes from the unparseable-fraction rule alone (the good rows give 10
/// planes) and equals `standard_round_brilliant()`; raising `MAX_UNPARSEABLE_FRACTION` to 1.0
/// fails this test.
#[test]
fn from_database_angles_bails_out_to_srb_when_mostly_unparseable() {
    // 3 of 8 angle strings are garbage (37.5% unparseable, over the 10% bail-out
    // threshold) -- the function must refuse to build a solid out of fabricated
    // angles and fall back to the built-in standard_round_brilliant() table instead.
    // The 5 good rows carry 2 indices each, so they alone would yield 10 planes, above the
    // 4-plane floor: only the unparseable-fraction rule can produce the fallback here.
    let mut angles = vec![
        FacetSpec {
            facet: "1".into(),
            angle: "not-a-number".into(),
            index: "10".into(),
            notes: String::new(),
        },
        FacetSpec {
            facet: "2".into(),
            angle: "???".into(),
            index: "20".into(),
            notes: String::new(),
        },
        FacetSpec {
            facet: "3".into(),
            angle: String::new(),
            index: "30".into(),
            notes: String::new(),
        },
    ];
    angles.extend((4..9).map(|i| FacetSpec {
        facet: format!("{i}"),
        angle: "40.00\u{b0}".into(),
        index: "10-20".into(),
        notes: String::new(),
    }));

    let planes = StandardGemCuts::from_database_angles(&angles, 96);
    let srb = StandardGemCuts::standard_round_brilliant();
    assert_eq!(
        planes, srb,
        "should bail out to standard_round_brilliant() when most angle values are unparseable"
    );
}

#[test]
fn from_database_angles_skips_single_bad_row_without_bailing_out() {
    // A single unparseable row among many (below the bail-out threshold) should be
    // skipped individually rather than either fabricating an angle for it or
    // discarding the whole, otherwise-good reconstruction.
    let mut angles: Vec<FacetSpec> = (0..10)
        .map(|i| FacetSpec {
            facet: format!("{}", i + 1),
            angle: "30.00\u{b0}".into(),
            index: String::new(),
            notes: String::new(),
        })
        .collect();
    angles.push(FacetSpec {
        facet: "bad".into(),
        angle: "garbage".into(),
        index: String::new(),
        notes: String::new(),
    });

    let planes = StandardGemCuts::from_database_angles(&angles, 96);
    // 10 good rows -> 10 planes (single-default-orientation branch, one each); the
    // one bad row contributes nothing and must not trigger the SRB bail-out (11
    // planes != standard_round_brilliant()'s facet count).
    assert_eq!(
        planes.len(),
        10,
        "the single unparseable row should be skipped, not fabricated or bailed out on"
    );
}

// ---------------------------------------------------------------------------
// Signed angles. GemCad writes the pavilion angle with a minus sign: a negative angle votes
// "pavilion" (after the explicit facet-name and index markers), then its magnitude is used for
// the normal and the offset.
// ---------------------------------------------------------------------------

/// Builds one schedule row.
fn spec(facet: &str, angle: &str, index: &str, notes: &str) -> FacetSpec {
    FacetSpec {
        facet: facet.into(),
        angle: angle.into(),
        index: index.into(),
        notes: notes.into(),
    }
}

/// Appends three filler rows of three indices each, so the schedule stays above the
/// 4-plane floor and the rows under test (placed first) survive unchanged.
fn with_filler(mut rows: Vec<FacetSpec>) -> Vec<FacetSpec> {
    rows.extend((0..3).map(|i| spec(&format!("filler{i}"), "45.00\u{b0}", "1,2,3", "")));
    rows
}

fn normal_of(plane: &pleochroma::geometry::GpuFacetPlane) -> Vec3 {
    Vec3::from(plane.normal)
}

/// A negative angle is a pavilion row read by its magnitude, whatever the
/// facet name or notes say.
#[test]
fn from_database_angles_reads_a_negative_angle_as_pavilion_using_its_magnitude() {
    let theta = 41.0f32.to_radians();
    // Pavilion taper: the plane passes through (r = 1, y = -0.02) of the girdle.
    let want_offset = -0.02f32.mul_add(theta.cos(), theta.sin());
    // Index 24 of 96 teeth is a quarter turn: azimuth +Z, so the horizontal part of the
    // normal is (0, sin(theta)) and a reversed sign would put it at -Z.
    let want_normal = Vec3::new(0.0, -theta.cos(), theta.sin());

    // A P-named row, an unnamed row (the sign decides) and an unnamed row whose notes say
    // "crown" (the sign still decides: it is checked before the notes).
    for (facet, notes) in [("P1", ""), ("7", ""), ("7", "crown facets")] {
        let rows = with_filler(vec![spec(facet, "-41.00\u{b0}", "24", notes)]);
        let planes = StandardGemCuts::from_database_angles(&rows, 96);
        assert_eq!(planes.len(), 10, "facet {facet:?}, notes {notes:?}");
        let n = normal_of(&planes[0]);
        assert!(
            (n - want_normal).length() < 1e-4,
            "facet {facet:?}, notes {notes:?}: normal {n:?}, want {want_normal:?}"
        );
        assert!(
            (planes[0].d - want_offset).abs() < 1e-5,
            "facet {facet:?}, notes {notes:?}: offset {}, want {want_offset} (not the culet \
             flat -0.88)",
            planes[0].d
        );
    }

    // The signed row is the same plane as its P-named positive twin.
    let signed = StandardGemCuts::from_database_angles(
        &with_filler(vec![spec("7", "-41.00\u{b0}", "24", "")]),
        96,
    );
    let named = StandardGemCuts::from_database_angles(
        &with_filler(vec![spec("P1", "41.00\u{b0}", "24", "")]),
        96,
    );
    assert_eq!(signed[0], named[0]);
}

/// A girdle row at -90 or +90 degrees lands on the girdle (offset -1,
/// horizontal normal), eight facets a 45 degree turn apart.
#[test]
fn from_database_angles_puts_a_signed_girdle_row_on_the_girdle() {
    // "-90.00" and "90.00" are both girdle rows: offset -1 (the girdle at radius 1) and a
    // horizontal normal, eight facets a 45 degree turn apart.
    for angle in ["-90.00\u{b0}", "90.00\u{b0}"] {
        let rows = with_filler(vec![spec("G1", angle, "8 girdle facets", "")]);
        let planes = StandardGemCuts::from_database_angles(&rows, 96);
        assert_eq!(planes.len(), 8 + 9, "angle {angle}");
        for (i, p) in planes[..8].iter().enumerate() {
            let n = normal_of(p);
            let phi = std::f32::consts::FRAC_PI_4 * i as f32;
            assert!(
                n.y.abs() < 1e-5,
                "angle {angle}, facet {i}: normal must be horizontal, got {n:?}"
            );
            assert!(
                (n.x - phi.cos()).abs() < 1e-4 && (n.z - phi.sin()).abs() < 1e-4,
                "angle {angle}, facet {i}: azimuth should be {i} x 45 degrees, got {n:?}"
            );
            assert!(
                (p.d + 1.0).abs() < 1e-6,
                "angle {angle}, facet {i}: girdle offset must be -1, got {}",
                p.d
            );
        }
    }
}

/// An `"N girdle facets"` text is bounded by a gear's tooth count; a huge count
/// (scraped text) is skipped instead of allocating N indices and planes, and the largest
/// real count (96) still expands.
#[test]
fn from_database_angles_bounds_the_girdle_facet_count() {
    for index in ["4000000000 girdle facets", "401 girdle facets"] {
        let rows = with_filler(vec![spec("G1", "90.00\u{b0}", index, "")]);
        let planes = StandardGemCuts::from_database_angles(&rows, 96);
        assert_eq!(planes.len(), 9, "{index}: the row must be skipped");
    }
    let rows = with_filler(vec![spec("G1", "90.00\u{b0}", "96 girdle facets", "")]);
    assert_eq!(
        StandardGemCuts::from_database_angles(&rows, 96).len(),
        96 + 9
    );
}

/// An angle above 90 degrees is clamped to a vertical facet for crown and
/// pavilion rows alike.
#[test]
fn from_database_angles_handles_an_angle_above_90_degrees() {
    // Above 90 degrees the row is clamped to a vertical facet: the girdle offset (-1) and a
    // horizontal normal (0, 0, 1) at a quarter turn, for the crown and the pavilion row
    // alike (the tilt of the unclamped angle would point the normal at the wrong side).
    for facet in ["C1", "P1"] {
        let rows = with_filler(vec![spec(facet, "120.00\u{b0}", "24", "")]);
        let planes = StandardGemCuts::from_database_angles(&rows, 96);
        assert_eq!(planes.len(), 10, "facet {facet}");
        let n = normal_of(&planes[0]);
        let want = Vec3::new(0.0, 0.0, 1.0);
        assert!(
            (n - want).length() < 1e-4,
            "facet {facet}: normal {n:?}, want {want:?}"
        );
        assert!(
            (planes[0].d + 1.0).abs() < 1e-6,
            "facet {facet}: offset {}, want -1",
            planes[0].d
        );
    }
}

#[test]
fn from_database_angles_reads_table_and_culet_from_the_facet_label() {
    // The culet is the last of five rows, which the positional guess would call crown, and
    // the table is the first, which it would call pavilion: only the labels decide.
    let mut rows = vec![spec("table", "0.00\u{b0}", "", "")];
    rows.extend((0..3).map(|i| spec(&format!("filler{i}"), "45.00\u{b0}", "1,2,3", "")));
    rows.push(spec("culet", "0.00\u{b0}", "", ""));
    let planes = StandardGemCuts::from_database_angles(&rows, 96);
    assert_eq!(planes.len(), 11);

    let table = &planes[0];
    assert!(normal_of(table).y > 0.0, "table normal {table:?}");
    assert!((table.d + 0.32).abs() < 1e-6, "table offset {}", table.d);

    let culet = &planes[10];
    assert!(normal_of(culet).y < 0.0, "culet normal {culet:?}");
    assert!((culet.d + 0.88).abs() < 1e-6, "culet offset {}", culet.d);
}

/// Below 5 degrees a row is a flat at the side's offset (crown -0.32,
/// pavilion -0.88), the pavilion side coming from the name or from the sign.
#[test]
fn from_database_angles_uses_flat_offsets_below_5_degrees_by_side() {
    // Crown table flat -0.32; pavilion culet flat -0.88, whether the pavilion side comes
    // from the facet name or from the sign.
    let cases = [
        ("C1", "4.00\u{b0}", -0.32),
        ("P1", "4.00\u{b0}", -0.88),
        ("7", "-4.00\u{b0}", -0.88),
    ];
    for (facet, angle, want) in cases {
        let rows = with_filler(vec![spec(facet, angle, "", "")]);
        let planes = StandardGemCuts::from_database_angles(&rows, 96);
        assert!(
            (planes[0].d - want).abs() < 1e-6,
            "facet {facet}, angle {angle}: offset {}, want {want}",
            planes[0].d
        );
    }
}

#[test]
fn from_database_angles_reads_the_remaining_markers_and_separators() {
    // Rows: "T" at angle 0 (table), bare "C", lower-case "c2", lower-case "p2" at the last
    // position (the positional guess would call it crown). Positions 0 to 2 are pavilion by
    // position, so a crown result there comes from the marker.
    let rows = vec![
        spec("T", "0.00\u{b0}", "", ""),
        spec("C", "30.00\u{b0}", "0", ""),
        spec("c2", "30.00\u{b0}", "0", ""),
        spec("p2", "30.00\u{b0}", "0", ""),
    ];
    let planes = StandardGemCuts::from_database_angles(&rows, 96);
    assert_eq!(planes.len(), 4);
    for (i, want_crown) in [true, true, true, false].into_iter().enumerate() {
        let y = normal_of(&planes[i]).y;
        assert_eq!(y > 0.0, want_crown, "row {i}: normal y = {y}");
    }

    // Positional fallback and the notes rule: four unnamed positive rows. Only the last is
    // crown by position; the first says "crown" in its notes.
    let rows = vec![
        spec("5", "45.00\u{b0}", "0", "Crown main"),
        spec("5", "45.00\u{b0}", "0", ""),
        spec("5", "45.00\u{b0}", "0", ""),
        spec("5", "45.00\u{b0}", "0", ""),
    ];
    let planes = StandardGemCuts::from_database_angles(&rows, 96);
    assert_eq!(planes.len(), 4);
    for (i, want_crown) in [true, false, false, true].into_iter().enumerate() {
        let y = normal_of(&planes[i]).y;
        assert_eq!(y > 0.0, want_crown, "positional row {i}: normal y = {y}");
    }

    // The index text splits on commas, dashes, spaces and semicolons.
    let rows = with_filler(vec![spec("C1", "40.00\u{b0}", "10;20-30 40,50", "")]);
    assert_eq!(
        StandardGemCuts::from_database_angles(&rows, 96).len(),
        5 + 9
    );

    // A gear of 0 teeth is read as 96.
    let rows = with_filler(vec![spec("C1", "40.00\u{b0}", "12 girdle facets", "")]);
    assert_eq!(
        StandardGemCuts::from_database_angles(&rows, 0),
        StandardGemCuts::from_database_angles(&rows, 96)
    );
}

/// 8 good rows stay above the 4-plane floor, so only the unparseable-fraction rule
/// can produce the round-brilliant fallback in the 2-of-10 case.
#[test]
fn from_database_angles_bails_out_above_ten_percent_unparseable_not_at_ten_percent() {
    let good = |i: usize| spec(&format!("{i}"), "30.00\u{b0}", "", "");
    let bad = || spec("bad", "garbage", "", "");

    // 1 of 10 rows is exactly 10 percent: kept, 9 planes.
    let mut rows: Vec<FacetSpec> = (0..9).map(good).collect();
    rows.push(bad());
    assert_eq!(StandardGemCuts::from_database_angles(&rows, 96).len(), 9);

    // 2 of 10 is above the threshold: the standard round brilliant.
    let mut rows: Vec<FacetSpec> = (0..8).map(good).collect();
    rows.push(bad());
    rows.push(bad());
    assert_eq!(
        StandardGemCuts::from_database_angles(&rows, 96),
        StandardGemCuts::standard_round_brilliant()
    );
}
