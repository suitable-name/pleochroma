//! Strict mesh record parsing.

use super::{ply, stl};

const FACET: &str =
    "facet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\n";

/// A header comment that contains the word `end_header` does not end
/// the header; the vertices after the real line are read.
#[test]
fn a_ply_comment_naming_end_header_does_not_end_the_header() {
    let text = "ply\nformat ascii 1.0\ncomment see end_header below\nelement vertex 3\n\
                property float x\nproperty float y\nproperty float z\nelement face 1\n\
                property list uchar int vertex_indices\nend_header\n\
                0 0 0\n1 0 0\n0 1 0\n3 0 1 2\n";
    let (points, triangles, note) = ply::parse_ply(text.as_bytes()).expect("parses");
    assert_eq!(note, None);
    assert_eq!(points.len(), 3);
    assert_eq!(triangles, vec![[0, 1, 2]]);
}

/// A repeated `endloop` is a malformed record, not a second facet.
#[test]
fn an_ascii_stl_with_a_repeated_endloop_is_refused() {
    let text = format!("solid x\n{FACET}endloop\nendsolid x\n");
    let message = stl::parse_stl(text.as_bytes()).unwrap_err();
    assert!(message.contains("endloop"), "{message}");
}

/// A nested `outer loop` does not discard the corners read so far.
#[test]
fn an_ascii_stl_with_a_nested_outer_loop_is_refused() {
    let text = "solid x\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\n\
                outer loop\nvertex 0 1 0\nendloop\nendfacet\nendsolid x\n";
    let message = stl::parse_stl(text.as_bytes()).unwrap_err();
    assert!(message.contains("outer loop"), "{message}");
}

/// Well-formed facets still read, one triangle each.
#[test]
fn well_formed_ascii_stl_facets_still_read() {
    let text = format!("solid x\n{FACET}{FACET}endsolid x\n");
    let (_, triangles, note) = stl::parse_stl(text.as_bytes()).expect("parses");
    assert_eq!(note, None);
    assert_eq!(triangles.len(), 2);
}

/// List lengths and vertex indices are read as whole numbers without
/// a lint exception; a negative index and a fractional length are refused with their message.
#[test]
fn ply_list_lengths_and_indices_must_be_whole_non_negative_numbers() {
    let head = "ply\nformat ascii 1.0\nelement vertex 3\nproperty float x\nproperty float y\n\
                property float z\nelement face 1\nproperty list uchar int vertex_indices\n\
                end_header\n0 0 0\n1 0 0\n0 1 0\n";
    let negative = ply::parse_ply(format!("{head}3 0 1 -1\n").as_bytes()).unwrap_err();
    assert!(negative.contains("negative"), "{negative}");
    let fractional = ply::parse_ply(format!("{head}2.5 0 1\n").as_bytes()).unwrap_err();
    assert!(fractional.contains("whole number"), "{fractional}");
    let (_, triangles, _) = ply::parse_ply(format!("{head}3 0 1 2\n").as_bytes()).expect("reads");
    assert_eq!(triangles, vec![[0, 1, 2]]);
}
