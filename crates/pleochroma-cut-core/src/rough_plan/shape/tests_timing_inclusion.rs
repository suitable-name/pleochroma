//! Timing tool of the inclusion edits of a mesh rough: every edit makes a whole new mesh.
//!
//! Adding an inclusion to an imported mesh checks the new body against the rough's own mesh,
//! builds the combined mesh (vertices, triangles, planes and tree) and registers a recipe for
//! it (the rough's own mesh, shared by every edit, and the bodies), because an undo step may
//! still name the one before it (see the registry notes in `hull.rs`). This tool measures what
//! one edit costs in time and what the registry holds after it in bytes, on a smooth ellipsoid
//! scan of about 20,000 and of about 190,000 triangles (the mesh builder refuses more than
//! 200,000 in all, the inclusions included), for 1, 5 and 20 edits in a row.
//!
//! Run it on a release build:
//!
//! ```text
//! cargo test -p pleochroma-cut-core --lib --release -- --ignored inclusion_edit_timings --nocapture
//! ```
//!
//! Each mesh prints one `MEASURE inclusion` line for the import (`import_ms`, `root_mb` the bytes
//! the imported root holds) and one line per edit count. The columns of an edit line:
//!
//! - `case`, `triangles` (of the mesh before any edit), `inclusion_triangles` (of each edit),
//!   `edits` (how many edits in a row the line sums up).
//! - `total_ms`, `mean_ms`, `first_ms`, `last_ms`: the time of the `add_inclusion_points` calls
//!   (margin 0.3 mm, as the app uses): the sum, the mean, the first and the last of them.
//! - `registry_added_mb`: the bytes of the combined meshes of those edits, counted over the
//!   arrays of the mesh, of its inclusions and of the outline. This is what the edits would hold
//!   if each registered its mesh as a root of its own (the way the registry kept them before
//!   recipes); it is a size of the edits, not of the registry.
//! - `shared_with_previous_mb`: the part of that which is, bit for bit, the arrays of the mesh
//!   before each edit (the rough's own vertices, triangles and triangle planes, and the
//!   outline).
//! - `last_root_mb`: the bytes of the combined mesh of the last edit.
//! - `held_mb`: the bytes the registry really holds more after those edits, counted over the
//!   arrays of its meshes: the rough's own mesh once however many edits share it, the bodies,
//!   and the built combined meshes alive (at most `BUILT_EDITED_CAP`).
//!
//! The line for 5 or 20 edits is a prefix of one run of 20 edits in a row, so it is the same run
//! as the line for 1 edit. Nothing is repeated: the edits of a run stay in the registry, and one
//! run of 20 edits already takes long. The run takes about two minutes on a release build (the
//! larger mesh dominates; its first import builds the hull of about 95,000 vertices).

use std::{
    f64::consts::{PI, TAU},
    hint::black_box,
    mem::size_of,
    time::{Duration, Instant},
};

use glam::DVec3;

use super::{
    RoughBase,
    hull::{self, add_inclusion_points, import_mesh},
    mesh_fixture::icosphere,
};

/// The semi-axes of the ellipsoid in mm.
const SEMI_AXES: [f64; 3] = [12.0, 9.0, 7.0];
/// The margin an inclusion is grown by, in mm.
const MARGIN_MM: f64 = 0.3;
/// The radius of each inclusion in mm.
const INCLUSION_RADIUS_MM: f64 = 0.8;
/// The icosphere levels of an inclusion: 320 triangles.
const INCLUSION_LEVELS: u32 = 2;
/// The triangles of an inclusion at [`INCLUSION_LEVELS`].
const INCLUSION_TRIANGLES: usize = 20 * 4_usize.pow(INCLUSION_LEVELS);
/// The edits in a row the run makes.
const EDITS: usize = 20;
/// The edit counts that get a line.
const ROW_EDITS: [usize; 3] = [1, 5, 20];
/// The two meshes as `(label, segments around, rings between the poles)`. A mesh has
/// `2 * segments * rings` triangles; the ring count is odd and the segment count a multiple of
/// four so that the equator and the axes of the ellipsoid have vertices.
const MESHES: [(&str, usize, usize); 2] = [("mesh_20k", 100, 99), ("mesh_190k", 400, 239)];

/// A closed ellipsoid of the semi-axes [`SEMI_AXES`] as points and triangles: a pole at each end
/// of the z axis and `rings` rings of `segments` points between them, centred at
/// the semi-axes so that the bounding box starts at the origin.
fn ellipsoid(segments: usize, rings: usize) -> (Vec<DVec3>, Vec<[u32; 3]>) {
    let [sx, sy, sz] = SEMI_AXES;
    let centre = DVec3::new(sx, sy, sz);
    let mut points = Vec::with_capacity(rings * segments + 2);
    points.push(centre + DVec3::new(0.0, 0.0, sz));
    for ring in 1..=rings {
        let theta = PI * ring as f64 / (rings + 1) as f64;
        for seg in 0..segments {
            let phi = TAU * seg as f64 / segments as f64;
            points.push(
                centre
                    + DVec3::new(
                        sx * theta.sin() * phi.cos(),
                        sy * theta.sin() * phi.sin(),
                        sz * theta.cos(),
                    ),
            );
        }
    }
    points.push(centre - DVec3::new(0.0, 0.0, sz));

    let index =
        |i: usize| u32::try_from(i).expect("a fixture mesh has far fewer than u32::MAX points");
    let at = |ring: usize, seg: usize| index(1 + (ring - 1) * segments + seg % segments);
    let south = index(1 + rings * segments);
    let mut tris = Vec::with_capacity(2 * segments * rings);
    for seg in 0..segments {
        tris.push([0, at(1, seg), at(1, seg + 1)]);
        tris.push([south, at(rings, seg + 1), at(rings, seg)]);
    }
    for ring in 1..rings {
        for seg in 0..segments {
            let (top, top_next) = (at(ring, seg), at(ring, seg + 1));
            let (bottom, bottom_next) = (at(ring + 1, seg), at(ring + 1, seg + 1));
            tris.push([top, bottom, top_next]);
            tris.push([top_next, bottom, bottom_next]);
        }
    }
    (points, tris)
}

/// The centres of the inclusions, in the order they are added: five along x, two in y and two in
/// z around the middle of the ellipsoid. The nearest are 3 mm apart, so grown by the margin
/// they stay clear of each other, and all of them are far from the surface.
fn inclusion_centres() -> Vec<DVec3> {
    let [sx, sy, sz] = SEMI_AXES;
    let mut centres = Vec::with_capacity(EDITS);
    for dx in [-6.0, -3.0, 0.0, 3.0, 6.0] {
        for dy in [-2.0, 2.0] {
            for dz in [-2.0, 2.0] {
                centres.push(DVec3::new(sx + dx, sy + dy, sz + dz));
            }
        }
    }
    centres
}

/// The points and triangles of an inclusion centred at `centre`.
fn inclusion_at(centre: DVec3) -> (Vec<DVec3>, Vec<[u32; 3]>) {
    let (points, tris) = icosphere(INCLUSION_LEVELS, INCLUSION_RADIUS_MM);
    (points.into_iter().map(|p| p + centre).collect(), tris)
}

/// What one edit took and what its root holds.
#[derive(Debug, Clone, Copy)]
struct Edit {
    /// The time of the `add_inclusion_points` call.
    time: Duration,
    /// The bytes of the arrays of the root the edit registered.
    root_bytes: usize,
    /// The bytes of that root which equal the arrays of the root before the edit.
    shared_bytes: usize,
    /// The bytes of meshes the registry holds more after this edit than before the first.
    held_bytes: usize,
}

/// The bytes of the arrays of root `base` and, of those, the bytes that describe the rough's own
/// surface and its outline only.
fn root_bytes(base: &RoughBase) -> (usize, usize) {
    let RoughBase::Hull { id, .. } = *base else {
        panic!("an imported mesh is a hull base");
    };
    let mesh = hull::mesh(id).expect("the rough keeps its mesh");
    let planes = hull::halfspaces(id).map_or(0, |p| p.len() * size_of::<(DVec3, f64)>());
    let corners = hull::vertices(id).map_or(0, |v| v.len() * size_of::<DVec3>());
    (
        mesh.array_bytes() + planes + corners,
        mesh.outer_surface_bytes() + planes + corners,
    )
}

/// Adds the inclusions one after the other to `base`, timing each.
fn edit_in_a_row(mut base: RoughBase) -> Vec<Edit> {
    let mut edits = Vec::with_capacity(EDITS);
    let held_before = hull::held_bytes();
    for centre in inclusion_centres() {
        let (points, tris) = inclusion_at(centre);
        let start = Instant::now();
        let next = add_inclusion_points(&base, &points, &tris, MARGIN_MM)
            .expect("the inclusion fits inside the ellipsoid");
        let time = start.elapsed();
        black_box(&next);
        let (root, _) = root_bytes(&next);
        // What the edit takes over from the root before it: that root's own surface and outline.
        let (_, shared) = root_bytes(&base);
        edits.push(Edit {
            time,
            root_bytes: root,
            shared_bytes: shared,
            held_bytes: hull::held_bytes().saturating_sub(held_before),
        });
        base = next;
    }
    edits
}

/// Megabytes of `bytes`.
fn mb(bytes: usize) -> f64 {
    bytes as f64 / 1e6
}

/// Milliseconds of `time`.
fn ms(time: Duration) -> f64 {
    time.as_secs_f64() * 1e3
}

/// Prints the line of the first `count` edits of `edits`.
fn print_row(label: &str, triangles: usize, edits: &[Edit], count: usize) {
    let part = &edits[..count];
    let total: Duration = part.iter().map(|e| e.time).sum();
    let added: usize = part.iter().map(|e| e.root_bytes).sum();
    let shared: usize = part.iter().map(|e| e.shared_bytes).sum();
    println!(
        "MEASURE inclusion case={label} triangles={triangles} inclusion_triangles={INCLUSION_TRIANGLES} \
         edits={count} total_ms={:.3} mean_ms={:.3} first_ms={:.3} last_ms={:.3} \
         registry_added_mb={:.3} shared_with_previous_mb={:.3} last_root_mb={:.3} held_mb={:.3}",
        ms(total),
        ms(total) / count as f64,
        ms(part[0].time),
        ms(part[count - 1].time),
        mb(added),
        mb(shared),
        mb(part[count - 1].root_bytes),
        mb(part[count - 1].held_bytes),
    );
}

/// Imports the mesh of `segments` and `rings`, prints its import line and the lines of the
/// edits in a row.
fn measure_mesh(label: &str, segments: usize, rings: usize) {
    let (points, tris) = ellipsoid(segments, rings);
    let start = Instant::now();
    let (base, _) = import_mesh(&points, &tris).expect("the ellipsoid imports");
    let import = start.elapsed();
    let (root, _) = root_bytes(&base);
    println!(
        "MEASURE inclusion case={label} triangles={} vertices={} import_ms={:.3} root_mb={:.3}",
        tris.len(),
        points.len(),
        ms(import),
        mb(root)
    );
    let edits = edit_in_a_row(base);
    for count in ROW_EDITS {
        print_row(label, tris.len(), &edits, count);
    }
}

/// Times 1, 5 and 20 inclusion edits in a row on a mesh of about 20,000 and of about 190,000
/// triangles and prints the bytes each edit adds to the registry.
#[test]
#[ignore = "timing tool: measures the time and the bytes of inclusion edits on a large mesh rough; run with --release -- --ignored --nocapture"]
fn inclusion_edit_timings() {
    println!(
        "MEASURE inclusion columns: per mesh the import time and the bytes of its root, then per edit \
         count the summed, mean, first and last time of add_inclusion_points in ms, the megabytes \
         of the combined meshes of the edits (what registering each as a root would hold), the \
         part of them that equals the previous mesh's arrays, the megabytes of the last combined \
         mesh, and held_mb, the megabytes the registry really holds more afterwards (recipes \
         and the built copies alive)"
    );
    for (label, segments, rings) in MESHES {
        measure_mesh(label, segments, rings);
    }
}
