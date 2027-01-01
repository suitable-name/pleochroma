//! Tests of the OBJ reader (index forms, polygons, the triangle limit), of what its meshes
//! import as, and of the size check.

use super::{
    MeshUnit,
    fixtures::{C_SHAPE_OBJ, CUBE_OBJ},
    parse_obj_mesh, parse_obj_noted, size_refusal,
};
use crate::rough_plan::{MAX_MESH_TRIANGLES, RoughBase, RoughModel, import_mesh};
use glam::DVec3;

#[test]
fn vertices_are_read_and_everything_else_is_skipped() {
    let text = "# cube
v 0 0 0
v 1.5 0 0 1
vn 0 0 1
v -1e1 2 3 0.5 0.5 0.5
f 1 2 3
";
    let (points, triangles) = parse_obj_mesh(text).expect("parses");
    assert_eq!(points.len(), 3);
    assert_eq!(points[2], DVec3::new(-10.0, 2.0, 3.0));
    assert_eq!(triangles, vec![[0, 1, 2]]);
}

#[test]
fn a_short_vertex_line_or_an_empty_file_is_refused() {
    assert!(parse_obj_mesh("v 1 2\n").unwrap_err().contains("line 1"));
    assert!(parse_obj_mesh("f 1 2 3\n").is_err());
}

#[test]
fn all_four_index_forms_name_the_same_triangle() {
    let head = "v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvn 0 0 1\n";
    for face in [
        "f 1 2 3",
        "f 1/1 2/1 3/1",
        "f 1//1 2//1 3//1",
        "f 1/1/1 2/1/1 3/1/1",
    ] {
        let (_, triangles) = parse_obj_mesh(&format!("{head}{face}\n")).expect(face);
        assert_eq!(triangles, vec![[0, 1, 2]], "{face}");
    }
}

#[test]
fn negative_indices_count_back_from_the_vertices_read_so_far() {
    let text = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf -3 -2 -1\nv 0 0 1\nf -1 -4 -2\n";
    let (_, triangles) = parse_obj_mesh(text).expect("parses");
    assert_eq!(triangles, vec![[0, 1, 2], [3, 0, 2]]);
}

#[test]
fn polygons_are_fanned_from_their_first_vertex() {
    let text = "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0.5 1.5 0\nv 0 1 0\nf 1 2 3 4 5\n";
    let (_, triangles) = parse_obj_mesh(text).expect("parses");
    assert_eq!(triangles, vec![[0, 1, 2], [0, 2, 3], [0, 3, 4]]);
}

#[test]
fn a_convex_quad_is_split_from_its_first_vertex() {
    let text = "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf 1 2 3 4\n";
    let (_, triangles) = parse_obj_mesh(text).expect("parses");
    assert_eq!(triangles, vec![[0, 1, 2], [0, 2, 3]]);
}

#[test]
fn a_concave_face_is_ear_clipped_instead_of_fanned() {
    // The dart `(0,0) (4,0) (0,4) (1,1)`: its fan would flip a triangle.
    let text = "v 0 0 0\nv 4 0 0\nv 0 4 0\nv 1 1 0\nf 1 2 3 4\n";
    let (points, triangles) = parse_obj_mesh(text).expect("parses");
    assert_eq!(triangles.len(), 2);
    let area: f64 = triangles
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|k| points[k as usize]);
            (b - a).cross(c - a).z * 0.5
        })
        .sum();
    assert!((area - 6.0).abs() < 1e-12, "{triangles:?}");
    assert!(triangles.iter().all(|t| {
        let [a, b, c] = t.map(|k| points[k as usize]);
        (b - a).cross(c - a).z > 0.0
    }));
}

#[test]
fn a_prism_with_concave_caps_has_its_exact_volume() {
    let text = "v 0 0 0\nv 4 0 0\nv 0 4 0\nv 1 1 0\nv 0 0 2\nv 4 0 2\nv 0 4 2\nv 1 1 2\n\
                f 4 3 2 1\nf 5 6 7 8\nf 1 2 6 5\nf 2 3 7 6\nf 3 4 8 7\nf 4 1 5 8\n";
    let (points, triangles, note) = parse_obj_noted(text).expect("parses");
    assert_eq!(note, None);
    let (base, note) = import_mesh(&points, &triangles).expect("imports");
    assert_eq!(note, None, "the split mesh is closed");
    let model = RoughModel::new(base, Vec::new());
    let mesh = model.mesh().expect("the dart is not convex");
    assert!((mesh.volume() - 12.0).abs() < 1e-9, "{}", mesh.volume());
}

#[test]
fn a_face_that_cannot_be_split_gives_a_note_and_no_triangles() {
    let text = "v 0 0 0\nv 3 3 0\nv 3 0 0\nv 0 1 0\nf 1 2 3 4\n";
    let (points, triangles, note) = parse_obj_noted(text).expect("parses");
    assert_eq!(points.len(), 4);
    assert_eq!(triangles.len(), 0, "the face gives no triangles");
    assert!(note.expect("a note").contains("Line 5"));
}

#[test]
fn faces_with_bad_indices_are_refused() {
    let head = "v 0 0 0\nv 1 0 0\nv 0 1 0\n";
    for face in ["f 1 2 4", "f 1 2 0", "f -4 1 2", "f 1 2", "f 1 2 x"] {
        assert!(
            parse_obj_mesh(&format!("{head}{face}\n")).is_err(),
            "{face} must be refused"
        );
    }
}

#[test]
fn a_cube_imports_as_the_same_convex_hull_as_its_vertices() {
    let (points, triangles) = parse_obj_mesh(CUBE_OBJ).expect("parses");
    assert_eq!(triangles.len(), 12);
    let (base, note) = import_mesh(&points, &triangles).expect("imports");
    assert_eq!(note, None);
    assert!(RoughModel::new(base, Vec::new()).mesh().is_none());
    assert_eq!(
        base,
        import_mesh(&points, &[]).expect("hull").0,
        "a convex mesh is registered exactly like its hull"
    );
}

#[test]
fn the_c_shape_keeps_its_mesh_and_its_volume() {
    let (points, triangles) = parse_obj_mesh(C_SHAPE_OBJ).expect("parses");
    let (base, note) = import_mesh(&points, &triangles).expect("imports");
    assert_eq!(note, None);
    let measure = RoughModel::new(base, Vec::new())
        .measure()
        .expect("measures");
    assert!((measure.volume_mm3 - 6000.0).abs() < 1e-6, "{measure:?}");
}

#[test]
fn an_open_mesh_falls_back_to_the_hull_with_a_note() {
    let (points, mut triangles) = parse_obj_mesh(CUBE_OBJ).expect("parses");
    triangles.pop();
    let (_, note) = import_mesh(&points, &triangles).expect("imports");
    assert!(note.is_some());
}

/// A file with four vertices and `copies` lines of `face`.
fn many_faces(face: &str, copies: usize) -> String {
    let mut text = String::from("v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n");
    for _ in 0..copies {
        text.push_str(face);
        text.push('\n');
    }
    text
}

#[test]
fn a_file_over_the_triangle_limit_is_counted_out_while_it_is_read() {
    let over = MAX_MESH_TRIANGLES + 1;
    let (points, triangles, note) =
        parse_obj_noted(&many_faces("f 1 2 3", over)).expect("parses");
    assert_eq!(points.len(), 4, "the vertices are kept for the hull");
    assert!(triangles.is_empty(), "no triangle is kept");
    let note = note.expect("a note says why the mesh is not used");
    assert!(note.contains(&format!("{over} triangles")), "{note}");
    assert!(note.contains("convex outline"), "{note}");
    assert!(
        note.contains(&MAX_MESH_TRIANGLES.to_string()),
        "the limit is named: {note}"
    );
    // A polygon counts as its triangles: one quad past half the limit is two over it.
    let quads = MAX_MESH_TRIANGLES / 2 + 1;
    let (_, triangles, note) =
        parse_obj_noted(&many_faces("f 1 2 3 4", quads)).expect("parses");
    assert!(
        triangles.is_empty(),
        "quads past the limit keep no triangle"
    );
    assert!(
        note.expect("a note")
            .contains(&format!("{} triangles", 2 * quads))
    );
}

#[test]
fn a_file_at_the_triangle_limit_is_read_in_full() {
    let (_, triangles, note) =
        parse_obj_noted(&many_faces("f 1 2 3", MAX_MESH_TRIANGLES)).expect("parses");
    assert_eq!(triangles.len(), MAX_MESH_TRIANGLES);
    assert_eq!(note, None);
}

#[test]
fn faces_past_the_triangle_limit_are_not_checked_but_vertices_still_are() {
    // The mesh is not used past the limit, so a bad index in the rest of the file does
    // not stop the import (its hull is used) ...
    let mut text = many_faces("f 1 2 3", MAX_MESH_TRIANGLES + 10);
    text.push_str("f 1 2 99\nf 1\n");
    let (_, triangles, note) = parse_obj_noted(&text).expect("the hull import goes on");
    assert!(triangles.is_empty() && note.is_some());
    // ... but a broken vertex line still does.
    text.push_str("v 1 2\n");
    assert!(
        parse_obj_noted(&text)
            .unwrap_err()
            .contains("is not a vertex")
    );
}

#[test]
fn a_file_in_other_units_is_refused_with_a_units_hint() {
    let (points, _) = parse_obj_mesh(CUBE_OBJ).expect("parses");
    let scaled = |factor: f64| -> Vec<DVec3> { points.iter().map(|&p| p * factor).collect() };
    let hull = |factor: f64| import_mesh(&scaled(factor), &[]).expect("a hull").0;

    let mm = MeshUnit::Millimetre;
    assert_eq!(
        size_refusal(&hull(1.0), mm),
        None,
        "20 mm is a believable rough"
    );

    // In metres the cube is 0.02 units: far too small.
    let message = size_refusal(&hull(0.001), mm).expect("0.02 mm is not a rough");
    assert!(message.contains("only 0.02 mm across"), "{message}");
    assert!(
        message.contains("largest side is 0.02 units; read as meters that is 20 mm"),
        "{message}"
    );
    assert!(
        message.contains("Choose m in File units on the scan card"),
        "{message}"
    );

    // In micrometres it is 20,000: over the planner's 2000 mm.
    let message = size_refusal(&hull(1000.0), mm).expect("20000 mm is too large");
    assert!(message.contains("must not exceed 2000 mm"), "{message}");
    assert!(message.contains("20000 mm across"), "{message}");
    assert!(
        message.contains("read as micrometers that is 20 mm"),
        "{message}"
    );

    // No unit fixes a file that is far off in every one: the hint only explains.
    let message = size_refusal(&hull(1e7), mm).expect("far too large");
    assert!(
        message.contains("read the numbers in the file as millimeters"),
        "{message}"
    );
    assert!(message.ends_with("read it again."), "{message}");
}

#[test]
fn a_rough_under_a_millimetre_across_is_refused_and_one_millimetre_is_not() {
    let block = |x_mm| RoughBase::Block {
        x_mm,
        y_mm: 0.5,
        z_mm: 0.5,
    };
    assert_eq!(size_refusal(&block(1.0), MeshUnit::Millimetre), None);
    assert!(size_refusal(&block(0.99), MeshUnit::Millimetre).is_some());
    assert_eq!(size_refusal(&block(2000.0), MeshUnit::Millimetre), None);
    assert!(size_refusal(&block(2000.5), MeshUnit::Millimetre).is_some());
}
