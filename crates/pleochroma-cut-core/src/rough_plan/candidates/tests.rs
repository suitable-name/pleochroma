//! Which designs are candidates, which are excluded, and how their hulls are prepared.

use super::*;

/// A box `[w, h, l]` rotated by `degrees` about y, then moved by `offset`, stored as
/// the `f32` hull the vault keeps.
fn box_hull(size: [f64; 3], degrees: f64, offset: [f64; 3]) -> SolidHull {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let mut vertices = Vec::new();
    for sx in [-0.5, 0.5] {
        for sy in [-0.5, 0.5] {
            for sz in [-0.5, 0.5] {
                let (x, y, z) = (sx * size[0], sy * size[1], sz * size[2]);
                let rotated = [
                    x.mul_add(cos, z * sin) + offset[0],
                    y + offset[1],
                    (-x).mul_add(sin, z * cos) + offset[2],
                ];
                // f32 is the hull storage precision; test boxes are in the normal float range.
                let vertex = rotated.map(pleochroma::cast::f64_to_f32);
                vertices.push(vertex);
            }
        }
    }
    SolidHull { vertices }
}

fn extents_of_box(size: [f64; 3]) -> SolidExtents {
    SolidExtents {
        width_caliper: size[0],
        length_caliper: size[2],
        width_axis: size[0],
        length_axis: size[2],
        height: size[1],
        volume: size[0] * size[1] * size[2],
    }
}

/// Extents of the given width, length, height and volume.
fn figures(width: f64, length: f64, height: f64, volume: f64) -> SolidExtents {
    SolidExtents {
        width_caliper: width,
        length_caliper: length,
        width_axis: width,
        length_axis: length,
        height,
        volume,
    }
}

fn stored(extents: Option<SolidExtents>, source: SolidExtentsSource) -> StoredSolidExtents {
    StoredSolidExtents { extents, source }
}

fn one(
    extents: SolidExtents,
    hull: SolidHull,
) -> (BTreeMap<i64, StoredSolidExtents>, BTreeMap<i64, SolidHull>) {
    (
        BTreeMap::from([(7, stored(Some(extents), SolidExtentsSource::DesignFile))]),
        BTreeMap::from([(7, hull)]),
    )
}

#[test]
fn candidates_are_the_usable_design_file_rows_in_entry_id_order_with_width_below_length() {
    let rows = BTreeMap::from([
        (
            9,
            stored(
                Some(figures(3.0, 1.0, 0.7, 1.4)),
                SolidExtentsSource::DesignFile,
            ),
        ),
        (
            2,
            stored(
                Some(figures(1.0, 2.0, 0.5, 0.8)),
                SolidExtentsSource::DesignFile,
            ),
        ),
        (
            3,
            stored(
                Some(figures(1.0, 2.0, 0.5, 0.8)),
                SolidExtentsSource::AngleTable,
            ),
        ),
        (4, stored(None, SolidExtentsSource::DesignFile)),
        (5, stored(None, SolidExtentsSource::Unbounded)),
    ]);
    assert_eq!(
        candidates_from(&rows),
        vec![
            CandidateDesign {
                entry_id: 2,
                width: 1.0,
                length: 2.0,
                height: 0.5,
                volume: 0.8,
                orientation: None,
            },
            CandidateDesign {
                entry_id: 9,
                width: 1.0,
                length: 3.0,
                height: 0.7,
                volume: 1.4,
                orientation: None,
            },
        ]
    );
}

#[test]
fn candidates_with_a_non_finite_or_non_positive_figure_are_left_out() {
    let bad = [
        figures(f64::NAN, 2.0, 0.5, 0.8),
        figures(1.0, f64::INFINITY, 0.5, 0.8),
        figures(1.0, 2.0, 0.0, 0.8),
        figures(1.0, 2.0, 0.5, -0.8),
    ];
    let mut rows: BTreeMap<i64, StoredSolidExtents> = bad
        .into_iter()
        .zip(1..)
        .map(|(e, id)| (id, stored(Some(e), SolidExtentsSource::DesignFile)))
        .collect();
    rows.insert(
        10,
        stored(
            Some(figures(1.0, 2.0, 0.5, 0.8)),
            SolidExtentsSource::DesignFile,
        ),
    );
    let ids: Vec<i64> = candidates_from(&rows).iter().map(|c| c.entry_id).collect();
    assert_eq!(ids, vec![10]);
}

#[test]
fn removing_the_excluded_ids_keeps_the_order_and_counts_what_went() {
    let excluded: BTreeSet<i64> = BTreeSet::from([3, 7, 40]);
    assert_eq!(
        without_excluded(vec![1, 3, 5, 7, 9], &excluded),
        (vec![1, 5, 9], 2)
    );
    assert_eq!(without_excluded(vec![1, 5], &excluded), (vec![1, 5], 0));
    assert_eq!(without_excluded(vec![3, 7], &excluded), (Vec::new(), 2));
    assert_eq!(
        without_excluded(vec![1, 2], &BTreeSet::new()),
        (vec![1, 2], 0)
    );
    assert_eq!(without_excluded(Vec::new(), &excluded), (Vec::new(), 0));
}

#[test]
fn a_rotated_box_comes_back_axis_aligned_with_width_on_x_and_centred() {
    let size = [1.0, 0.5, 3.0];
    let (extents, hulls) = one(extents_of_box(size), box_hull(size, 30.0, [0.0; 3]));
    let prepared = prepare_design_hulls(&extents, &hulls);
    assert_eq!(prepared.stale, 0);
    let [hull] = &prepared.hulls[..] else {
        panic!("expected one hull, got {}", prepared.hulls.len());
    };
    assert_eq!(hull.entry_id, 7);
    assert_eq!(hull.vertices.len(), 8);
    assert!((hull.width - 1.0).abs() < 1e-12);
    assert!((hull.volume - 1.5).abs() < 1e-12);

    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for &v in &hull.vertices {
        widen_bounds(&mut lo, &mut hi, v);
    }
    for (axis, want) in size.iter().enumerate() {
        assert!(
            (hi[axis] - lo[axis] - want).abs() < 1e-6,
            "axis {axis}: {} vs {want}",
            hi[axis] - lo[axis]
        );
        assert!(
            (hi[axis] + lo[axis]).abs() < 1e-9,
            "axis {axis} is centered"
        );
    }
    assert!(
        hi[0] - lo[0] <= hi[2] - lo[2],
        "width is the smaller of x and z"
    );
}

#[test]
fn a_designs_placement_is_its_caliper_turn_and_the_centre_of_the_turned_box() {
    let size = [1.0, 0.5, 3.0];
    let offset = [2.0, 1.0, -4.0];
    let (extents, hulls) = one(extents_of_box(size), box_hull(size, 30.0, offset));
    let placements = design_placements(&extents, &hulls);
    let placement = placements[&7];
    assert!(placement.is_valid());
    // Turned by the placement's width direction the box is axis aligned with the stored size,
    // and `centre_units` is the centre of that turned box.
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for vertex in &hulls[&7].vertices {
        let turned = to_caliper_frame(vertex.map(f64::from), placement.width_dir);
        widen_bounds(&mut lo, &mut hi, turned);
    }
    for (axis, want) in size.iter().enumerate() {
        assert!((hi[axis] - lo[axis] - want).abs() < 1e-5, "axis {axis}");
        let centre = lo[axis].midpoint(hi[axis]);
        assert!(
            (centre - placement.centre_units[axis]).abs() < 1e-9,
            "axis {axis}"
        );
    }
    // A row that is not a design file has no placement.
    let angle_table = BTreeMap::from([(
        7,
        stored(Some(extents_of_box(size)), SolidExtentsSource::AngleTable),
    )]);
    assert!(design_placements(&angle_table, &hulls).is_empty());
}

#[test]
fn a_stale_extents_row_drops_the_design_and_is_counted() {
    let size = [1.0, 0.5, 3.0];
    let mut wrong = extents_of_box(size);
    wrong.width_caliper *= 1.001;
    let (extents, hulls) = one(wrong, box_hull(size, 30.0, [0.0; 3]));
    let prepared = prepare_design_hulls(&extents, &hulls);
    assert_eq!(prepared.hulls, Vec::<DesignHull>::new());
    assert_eq!(prepared.stale, 1);

    let mut wrong_height = extents_of_box(size);
    wrong_height.height *= 0.99;
    let (extents, hulls) = one(wrong_height, box_hull(size, 30.0, [0.0; 3]));
    assert_eq!(prepare_design_hulls(&extents, &hulls).stale, 1);
}

#[test]
fn designs_without_a_usable_row_or_hull_are_skipped_and_not_counted_as_stale() {
    let size = [1.0, 0.5, 3.0];
    let hull = box_hull(size, 0.0, [0.0; 3]);
    let extents = BTreeMap::from([
        (
            1,
            stored(Some(extents_of_box(size)), SolidExtentsSource::DesignFile),
        ),
        (
            2,
            stored(Some(extents_of_box(size)), SolidExtentsSource::AngleTable),
        ),
        (3, stored(None, SolidExtentsSource::DesignFile)),
        (4, stored(None, SolidExtentsSource::Unbounded)),
    ]);
    // Id 1 has no hull at all; 2, 3 and 4 have one but are not fittable rows.
    let hulls = BTreeMap::from([(2, hull.clone()), (3, hull.clone()), (4, hull)]);
    let prepared = prepare_design_hulls(&extents, &hulls);
    assert_eq!(prepared.hulls, Vec::<DesignHull>::new());
    assert_eq!(prepared.stale, 0);
}

#[test]
fn f32_rounding_of_an_off_centre_design_does_not_drop_it() {
    let size = [1.0, 0.5, 3.0];
    for offset in [[40.0, 3.0, -25.0], [300.0, -120.0, 250.0]] {
        let (extents, hulls) = one(extents_of_box(size), box_hull(size, 30.0, offset));
        let prepared = prepare_design_hulls(&extents, &hulls);
        assert_eq!(prepared.hulls.len(), 1, "offset {offset:?}");
        assert_eq!(prepared.stale, 0, "offset {offset:?}");
    }
}

#[test]
fn non_finite_hull_or_extents_data_is_rejected_not_passed_on() {
    let size = [1.0, 0.5, 3.0];
    for corrupt in [f32::NAN, f32::INFINITY] {
        let mut hull = box_hull(size, 30.0, [0.0; 3]);
        hull.vertices[3][1] = corrupt;
        let (extents, hulls) = one(extents_of_box(size), hull);
        let prepared = prepare_design_hulls(&extents, &hulls);
        assert_eq!(prepared.hulls, Vec::<DesignHull>::new());
        assert_eq!(prepared.stale, 1);
    }
    let mut nan_height = extents_of_box(size);
    nan_height.height = f64::NAN;
    let (extents, hulls) = one(nan_height, box_hull(size, 30.0, [0.0; 3]));
    let prepared = prepare_design_hulls(&extents, &hulls);
    // A NaN extent must not compare as close.
    assert_eq!(prepared.hulls, Vec::<DesignHull>::new());
    assert_eq!(prepared.stale, 1);

    // Neither must an infinite one, although its tolerance is infinite as well.
    for infinite in [f64::INFINITY, f64::NEG_INFINITY] {
        let mut wide = extents_of_box(size);
        wide.height = infinite;
        let (extents, hulls) = one(wide, box_hull(size, 30.0, [0.0; 3]));
        let prepared = prepare_design_hulls(&extents, &hulls);
        assert_eq!(prepared.hulls, Vec::<DesignHull>::new(), "{infinite}");
        assert_eq!(prepared.stale, 1, "{infinite}");
    }
}

#[test]
fn a_degenerate_outline_is_skipped() {
    let size = [1.0, 0.5, 3.0];
    let two_points = SolidHull {
        vertices: vec![[0.0, 0.0, 0.0], [1.0, 0.5, 3.0]],
    };
    let (extents, hulls) = one(extents_of_box(size), two_points);
    assert_eq!(
        prepare_design_hulls(&extents, &hulls).hulls,
        Vec::<DesignHull>::new()
    );

    let collinear = SolidHull {
        vertices: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 1.0], [2.0, 0.5, 2.0]],
    };
    let (extents, hulls) = one(extents_of_box(size), collinear);
    let prepared = prepare_design_hulls(&extents, &hulls);
    assert_eq!(prepared.hulls, Vec::<DesignHull>::new());
    assert_eq!(prepared.stale, 0);
    assert_eq!(prepared.skipped, 1, "a skipped design is counted as such");
}

#[test]
fn a_hull_equal_to_an_earlier_one_bit_for_bit_is_dropped_as_a_duplicate() {
    let size = [1.0, 0.5, 3.0];
    let longer = [1.0, 0.5, 3.5];
    let twin = box_hull(size, 30.0, [0.0; 3]);
    let design_file = |size| stored(Some(extents_of_box(size)), SolidExtentsSource::DesignFile);
    let extents = BTreeMap::from([
        (4, design_file(size)),
        (7, design_file(size)),
        (9, design_file(longer)),
    ]);
    let hulls = BTreeMap::from([
        (4, twin.clone()),
        (7, twin),
        (9, box_hull(longer, 30.0, [0.0; 3])),
    ]);
    let prepared = prepare_design_hulls(&extents, &hulls);
    let ids: Vec<i64> = prepared.hulls.iter().map(|h| h.entry_id).collect();
    assert_eq!(ids, vec![4, 9], "the lower id of the twins stays");
    assert_eq!(prepared.duplicates, 1);
    assert_eq!(prepared.stale, 0);
}

/// Two designs of one outline are twins only under the same resolved rule; a Required and
/// an unruled design of one shape each keep their hull.
#[test]
fn equal_shape_designs_under_different_rules_are_not_deduplicated() {
    use crate::crystal_axis::{
        CrystalOrientation, OrientationRule, OrientationRuleKind, RuleStrength,
    };
    use pleochroma::optics::materials::GemMaterial;
    let size = [1.0, 0.5, 3.0];
    let twin = box_hull(size, 30.0, [0.0; 3]);
    let design_file = || stored(Some(extents_of_box(size)), SolidExtentsSource::DesignFile);
    let extents = BTreeMap::from([(4, design_file()), (7, design_file()), (9, design_file())]);
    let hulls = BTreeMap::from([(4, twin.clone()), (7, twin.clone()), (9, twin)]);
    let material = GemMaterial::by_name("Sapphire").expect("a built-in material");
    let required = ResolvedRule::from_rule(
        &OrientationRule {
            kind: OrientationRuleKind::TableAcross,
            tolerance_deg: 10.0,
            strength: RuleStrength::Required,
        },
        CrystalOrientation::from_angles(0.0, 0.0, None),
        &material,
    );
    let rule_of = |id: i64| if id == 7 { required } else { None };
    let prepared = prepare_design_hulls_ruled(&extents, &hulls, &rule_of);
    let ids: Vec<i64> = prepared.hulls.iter().map(|h| h.entry_id).collect();
    assert_eq!(ids, vec![4, 7], "7 is Required, 4 and 9 are unruled twins");
    assert_eq!(prepared.duplicates, 1);
}

#[test]
fn the_hull_volume_follows_the_carved_volume_while_the_outline_stays_the_outer_hull() {
    // A concave design's cached volume is below its hull's box volume. The cached hull
    // is the convex hull of the carved mesh (`crate::rough_plan::measure`); a dimple
    // inside the outline leaves it the flat box, and the fit places that hull.
    let size = [1.0, 0.5, 3.0];
    let carved = extents_of_box(size).volume - 0.0168;
    let mut extents = extents_of_box(size);
    extents.volume = carved;
    let (extents, hulls) = one(extents, box_hull(size, 30.0, [0.0; 3]));
    let prepared = prepare_design_hulls(&extents, &hulls);
    assert_eq!(
        prepared.stale, 0,
        "a carved volume is not a stale extents row"
    );
    let [hull] = &prepared.hulls[..] else {
        panic!("expected one hull, got {}", prepared.hulls.len());
    };
    assert_eq!(hull.volume.to_bits(), carved.to_bits());
    assert!(hull.volume < size[0] * size[1] * size[2]);
    assert_eq!(hull.vertices.len(), 8, "the outline is still the flat box");
}
