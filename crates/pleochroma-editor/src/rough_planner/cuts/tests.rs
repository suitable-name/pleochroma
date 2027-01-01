use super::*;
use std::collections::BTreeSet;
use pleochroma_cut_core::rough_plan::BoxFace;

fn model() -> RoughModel {
    RoughModel::new(
        RoughBase::Block {
            x_mm: 10.0,
            y_mm: 8.0,
            z_mm: 6.0,
        },
        vec![
            RoughCut::Edge {
                faces: [BoxFace::Front, BoxFace::Top],
                setbacks_mm: [1.5, 2.0],
            },
            RoughCut::Corner {
                faces: [BoxFace::Top, BoxFace::Front, BoxFace::Right],
                setbacks_mm: [0.9, 1.0, 1.25],
            },
            RoughCut::Face {
                normal: [0.0, 1.0, 0.0],
                depth_mm: 0.8,
            },
        ],
    )
}

#[test]
fn numbers_drop_trailing_zeros() {
    assert_eq!(fmt_num(3.5, 2), "3.5");
    assert_eq!(fmt_num(12.0, 2), "12");
    assert_eq!(fmt_num(0.126, 2), "0.13");
    assert_eq!(fmt_num(-0.001, 1), "0");
    assert_eq!(fmt_num(90.0, 1), "90");
    assert_eq!(fmt_num(-30.04, 1), "-30");
}

#[test]
fn rows_show_the_titles_values_and_drop_down_indices() {
    let model = model();
    let edge = cut_row(&model.cuts[0], None);
    assert_eq!(edge.kind, 0);
    assert_eq!(edge.title.as_str(), "Edge Front-Top");
    assert_eq!((edge.a.as_str(), edge.b.as_str()), ("1.5", "2"));
    // Front-Top is the Top-Front edge whichever way round it is named.
    assert_eq!(edge.face_index, 0);

    let corner = cut_row(&model.cuts[1], None);
    assert_eq!(corner.kind, 1);
    assert_eq!(corner.title.as_str(), "Corner Top-Front-Right");
    assert_eq!(corner.c.as_str(), "1.25");
    assert_eq!(corner.face_index, 1);

    // The model's face cut points straight up, so its row carries the hint while the
    // title stays the plain cut name.
    let face = cut_row(&model.cuts[2], None);
    assert_eq!(face.kind, 2);
    assert_eq!(face.title.as_str(), "Face");
    assert_eq!(
        face.hint.as_str(),
        "azimuth has no effect at elevation \u{b1}90"
    );
    assert_eq!((edge.hint.as_str(), corner.hint.as_str()), ("", ""));
    assert_eq!(face.face_index, -1);
    assert_eq!(face.azimuth.as_str(), "0");
    assert_eq!(face.elevation.as_str(), "90");
    assert_eq!(face.depth.as_str(), "0.8");
}

/// The azimuth help of the cut list says azimuth turns a vertical face (elevation 0) and
/// is immaterial for a flat top (elevation 90): at 0 degrees of elevation two azimuths give
/// two different normals and no pole hint, at 90 degrees they give the same normal and the
/// hint.
#[test]
fn azimuth_turns_a_vertical_face_and_is_immaterial_for_a_flat_top() {
    let face = |azimuth: f64, elevation: f64| RoughCut::Face {
        normal: normal_from_angles(azimuth, elevation),
        depth_mm: 1.0,
    };
    let (base_wall, turned_wall) = (normal_from_angles(0.0, 0.0), normal_from_angles(90.0, 0.0));
    let separation: f64 = base_wall
        .iter()
        .zip(turned_wall)
        .map(|(a, b)| (a - b).abs())
        .sum();
    assert!(separation > 1.0, "azimuth turns the wall: {separation}");
    assert_eq!(cut_row(&face(0.0, 0.0), None).hint.as_str(), "");
    assert_eq!(cut_row(&face(90.0, 0.0), None).hint.as_str(), "");
    let (base_top, turned_top) = (
        normal_from_angles(0.0, 90.0),
        normal_from_angles(90.0, 90.0),
    );
    for (a, b) in base_top.iter().zip(turned_top) {
        assert!((a - b).abs() < 1e-9, "a flat top ignores its azimuth");
    }
    assert_eq!(cut_row(&face(0.0, 90.0), None).hint.as_str(), POLE_HINT);
}

#[test]
fn an_edited_field_lands_in_the_right_place_and_only_there() {
    let mut model = model();
    apply_field(&mut model.cuts[0], CutField::B, 3.0, None).expect("edges have a second setback");
    assert_eq!(
        model.cuts[0],
        RoughCut::Edge {
            faces: [BoxFace::Front, BoxFace::Top],
            setbacks_mm: [1.5, 3.0],
        }
    );
    apply_field(&mut model.cuts[1], CutField::C, 2.5, None).expect("corners have a third setback");
    let RoughCut::Corner { setbacks_mm, .. } = &model.cuts[1] else {
        panic!("still a corner");
    };
    assert_eq!(*setbacks_mm, [0.9, 1.0, 2.5]);
    assert!(apply_field(&mut model.cuts[0], CutField::C, 1.0, None).is_err());
    assert!(apply_field(&mut model.cuts[2], CutField::A, 1.0, None).is_err());
    assert!(apply_field(&mut model.cuts[0], CutField::Depth, 1.0, None).is_err());
    assert!(apply_field(&mut model.cuts[0], CutField::Azimuth, 10.0, None).is_err());
}

fn slanted_face() -> RoughCut {
    RoughCut::Face {
        normal: normal_from_angles(30.0, 45.0),
        depth_mm: 1.0,
    }
}

fn face_normal(cut: &RoughCut) -> [f64; 3] {
    let RoughCut::Face { normal, .. } = cut else {
        panic!("a face cut");
    };
    *normal
}

/// One set of bad fields and the row that stops the action for `leaving` none, row 0, row 1.
struct BadRows {
    fields: &'static [(usize, i32)],
    stops: [Option<usize>; 3],
}

#[test]
fn the_first_other_row_with_a_bad_text_stops_the_action() {
    let rows = [
        BadRows {
            fields: &[],
            stops: [None, None, None],
        },
        BadRows {
            fields: &[(1, 0)],
            stops: [Some(1), Some(1), None],
        },
        BadRows {
            fields: &[(1, 0), (1, 5)],
            stops: [Some(1), Some(1), None],
        },
        BadRows {
            fields: &[(2, 0), (0, 3)],
            stops: [Some(0), Some(2), Some(0)],
        },
    ];
    for row in rows {
        let bad: BTreeSet<_> = row.fields.iter().copied().collect();
        let reasons: BTreeMap<_, _> = row.fields.iter().map(|&field| (field, "invalid field")).collect();
        for (leaving, stops) in [None, Some(0), Some(1)].into_iter().zip(row.stops) {
            assert_eq!(bad_cut_row(&bad, leaving), stops, "{bad:?} {leaving:?}");
            assert_eq!(bad_cut_row(reasons.keys(), leaving), stops, "{reasons:?} {leaving:?}");
        }
    }
}

#[test]
fn the_refusal_names_the_cut_as_the_list_counts_it() {
    assert_eq!(
        cut_refusal(0, "Setback A must be a number in mm."),
        "Cut 1: Setback A must be a number in mm."
    );
    assert_eq!(cut_refusal(11, "x"), "Cut 12: x");
}

#[test]
fn editing_one_angle_keeps_the_other() {
    let mut cut = slanted_face();
    let used =
        apply_field(&mut cut, CutField::Azimuth, 100.0, None).expect("faces have an azimuth");
    assert_eq!(used, Some(100.0), "an azimuth edit defines the azimuth");
    let (azimuth, elevation) = angles_from_normal(face_normal(&cut));
    assert!((azimuth - 100.0).abs() < 1e-9);
    assert!((elevation - 45.0).abs() < 1e-9);
}

#[test]
fn angles_outside_their_range_are_refused_and_change_nothing() {
    // Azimuth takes -180..=180 and elevation -90..=90; the limits themselves are fine.
    for (field, value) in [
        (CutField::Azimuth, 180.5),
        (CutField::Azimuth, -181.0),
        (CutField::Azimuth, 1e300),
        (CutField::Elevation, 90.5),
        (CutField::Elevation, -91.0),
        (CutField::Elevation, 1e300),
    ] {
        let mut cut = slanted_face();
        let error = apply_field(&mut cut, field, value, None).unwrap_err();
        assert!(error.contains(field.label()), "{error}");
        assert_eq!(cut, slanted_face(), "{field:?} {value}");
    }
    let mut cut = slanted_face();
    assert!(apply_field(&mut cut, CutField::Azimuth, -180.0, None).is_ok());
    assert!(apply_field(&mut cut, CutField::Azimuth, 180.0, None).is_ok());
    assert!(apply_field(&mut cut, CutField::Elevation, -90.0, None).is_ok());
    assert!(apply_field(&mut cut, CutField::Elevation, 90.0, None).is_ok());
    assert_eq!(
        apply_field(&mut slanted_face(), CutField::Elevation, 90.5, None).unwrap_err(),
        "Elevation must be between -90 and 90 degrees."
    );
}

#[test]
fn the_azimuth_survives_a_visit_to_the_pole() {
    let mut cut = slanted_face();
    // Up to the pole: the azimuth in force is the face's own, about 30 degrees.
    let at_pole = apply_field(&mut cut, CutField::Elevation, 90.0, None)
        .expect("faces have an elevation")
        .expect("an elevation edit names the azimuth");
    assert!((at_pole - 30.0).abs() < 1e-9);
    assert_eq!(face_normal(&cut), [0.0, 1.0, 0.0]);
    // Typing an azimuth there changes nothing in the normal ...
    let typed = apply_field(&mut cut, CutField::Azimuth, 45.0, Some(at_pole))
        .expect("faces have an azimuth");
    assert_eq!(typed, Some(45.0));
    assert_eq!(face_normal(&cut), [0.0, 1.0, 0.0]);
    // ... but it is what the face turns to when it leaves the pole again.
    apply_field(&mut cut, CutField::Elevation, 45.0, typed).expect("faces have an elevation");
    let (azimuth, elevation) = angles_from_normal(face_normal(&cut));
    assert!((azimuth - 45.0).abs() < 1e-9, "azimuth {azimuth}");
    assert!((elevation - 45.0).abs() < 1e-9, "elevation {elevation}");
}

#[test]
fn a_vertical_face_row_shows_the_typed_azimuth_and_the_hint() {
    let up = RoughCut::Face {
        normal: [0.0, 1.0, 0.0],
        depth_mm: 1.0,
    };
    let row = cut_row(&up, Some(45.0));
    assert_eq!(row.azimuth.as_str(), "45");
    assert_eq!(row.elevation.as_str(), "90");
    assert_eq!(row.hint.as_str(), POLE_HINT);
    assert_eq!(row.title.as_str(), "Face");
    // Off the pole the normal decides and there is no hint.
    let row = cut_row(&slanted_face(), Some(99.0));
    assert_eq!(row.azimuth.as_str(), "30");
    assert_eq!(row.title.as_str(), "Face");
    assert_eq!(row.hint.as_str(), "");
    // The rows of a whole model look the remembered azimuth up by cut index.
    let typed = BTreeMap::from([(2, 45.0)]);
    let rows = cut_rows(&model(), &typed);
    let face = rows.get(2).expect("the model has three cuts");
    assert_eq!(face.azimuth.as_str(), "45");
    let edge = rows.first().expect("the model has three cuts");
    assert_eq!(edge.title.as_str(), "Edge Front-Top");
}

#[test]
fn a_row_field_is_read_and_written_by_its_field() {
    let mut row = cut_row(&model().cuts[1], None);
    assert_eq!(field_text(&row, CutField::C).as_str(), "1.25");
    set_field_text(&mut row, CutField::C, "x");
    assert_eq!(row.c.as_str(), "x");
    assert_eq!(row.a.as_str(), "0.9", "the other fields stay");
    let mut face = cut_row(&model().cuts[2], None);
    set_field_text(&mut face, CutField::Depth, "2");
    assert_eq!(field_text(&face, CutField::Depth).as_str(), "2");
}

#[test]
fn a_field_that_is_not_a_number_names_its_own_unit() {
    use super::super::inputs::parse_with_unit;
    let message = |field: CutField| {
        parse_with_unit("abc", field.label(), field.unit()).expect_err("not a number")
    };
    assert_eq!(
        message(CutField::Azimuth),
        "Azimuth must be a number in degrees."
    );
    assert_eq!(
        message(CutField::Elevation),
        "Elevation must be a number in degrees."
    );
    for (field, text) in [
        (CutField::A, "Setback A must be a number in mm."),
        (CutField::B, "Setback B must be a number in mm."),
        (CutField::C, "Setback C must be a number in mm."),
        (CutField::Depth, "Depth must be a number in mm."),
    ] {
        assert_eq!(message(field), text);
    }
    // The decimal comma and the finite check do not depend on the unit.
    assert_eq!(parse_with_unit("-12,5", "Azimuth", "degrees"), Ok(-12.5));
    assert_eq!(
        parse_with_unit("inf", "Elevation", "degrees"),
        Err("Elevation must be a finite number.".to_string())
    );
}

#[test]
fn the_window_field_numbers_map_to_fields() {
    assert_eq!(CutField::from_index(0), Some(CutField::A));
    assert_eq!(CutField::from_index(5), Some(CutField::Depth));
    assert_eq!(CutField::from_index(6), None);
    assert_eq!(CutField::from_index(-1), None);
    for number in 0..=5 {
        let field = CutField::from_index(number).expect("0 to 5 are fields");
        assert_eq!(field.number(), number);
    }
}

fn block() -> RoughBase {
    RoughBase::Block {
        x_mm: 10.0,
        y_mm: 8.0,
        z_mm: 6.0,
    }
}

#[test]
fn each_add_button_makes_its_default_cut() {
    assert_eq!(
        new_cut(&block(), 0),
        Ok(default_edge(
            [BoxFace::Top, BoxFace::Front],
            [10.0, 8.0, 6.0]
        ))
    );
    assert_eq!(
        new_cut(&block(), 1),
        Ok(default_corner(
            [BoxFace::Top, BoxFace::Front, BoxFace::Right],
            [10.0, 8.0, 6.0]
        ))
    );
    let RoughCut::Face { normal, depth_mm } =
        new_cut(&block(), 2).expect("a face cut fits every base")
    else {
        panic!("kind 2 is a face cut");
    };
    assert_eq!(normal, [0.0, 1.0, 0.0]);
    assert!((depth_mm - 0.8).abs() < 1e-12);
}

#[test]
fn edges_and_corners_are_refused_on_other_bases() {
    let pebble = RoughBase::Pebble {
        x_mm: 10.0,
        y_mm: 8.0,
        z_mm: 6.0,
    };
    assert_eq!(new_cut(&pebble, 0), Err(BLOCK_ONLY.to_string()));
    assert_eq!(new_cut(&pebble, 1), Err(BLOCK_ONLY.to_string()));
    assert!(new_cut(&pebble, 2).is_ok());
}

#[test]
fn deleting_a_row_moves_the_selection_with_its_row() {
    assert_eq!(selection_after_removal(2, 2), -1);
    assert_eq!(selection_after_removal(3, 1), 2);
    assert_eq!(selection_after_removal(0, 1), 0);
    assert_eq!(selection_after_removal(-1, 0), -1);
}

#[test]
fn a_face_change_keeps_the_setbacks_but_clamps_them() {
    // Top-Front (index 0) on a 10 x 8 x 6 block, setbacks 5 and 7.
    let mut cut = RoughCut::Edge {
        faces: [BoxFace::Top, BoxFace::Front],
        setbacks_mm: [5.0, 7.0],
    };
    let extents = [10.0, 8.0, 6.0];
    // Front-Left (index 8): setbacks[0] runs along Front, bounded by the X extent
    // (10); setbacks[1] runs along Left, bounded by the Z extent (6).
    assert!(change_faces(&mut cut, 8, extents));
    assert_eq!(
        cut,
        RoughCut::Edge {
            faces: [BoxFace::Front, BoxFace::Left],
            setbacks_mm: [5.0, 6.0],
        }
    );
    // The same entry again changes nothing; an index past the table changes nothing.
    assert!(!change_faces(&mut cut, 8, extents));
    assert!(!change_faces(&mut cut, 40, extents));

    let mut face = RoughCut::Face {
        normal: [0.0, 1.0, 0.0],
        depth_mm: 1.0,
    };
    assert!(!change_faces(&mut face, 0, extents));
}

#[test]
fn a_corner_face_change_clamps_each_setback_to_its_own_axis() {
    let mut cut = RoughCut::Corner {
        faces: [BoxFace::Top, BoxFace::Front, BoxFace::Left],
        setbacks_mm: [7.5, 5.5, 9.5],
    };
    // Bottom-Back-Right (index 7): Bottom is Y (8), Back is Z (6), Right is X (10).
    assert!(change_faces(&mut cut, 7, [10.0, 8.0, 6.0]));
    assert_eq!(
        cut,
        RoughCut::Corner {
            faces: [BoxFace::Bottom, BoxFace::Back, BoxFace::Right],
            setbacks_mm: [7.5, 5.5, 9.5],
        }
    );
    // A narrower rough clamps them.
    assert!(change_faces(&mut cut, 6, [10.0, 4.0, 3.0]));
    let RoughCut::Corner { setbacks_mm, .. } = cut else {
        panic!("still a corner");
    };
    assert_eq!(setbacks_mm, [4.0, 3.0, 9.5]);
}
