//! Two pictures for a human look at the real-text labels: one Solid frame and one diagram
//! frame of the standard round brilliant, whose facets carry a label with an umlaut and a label
//! with Cyrillic letters. The test also checks, without a human, that the labels change the
//! pictures.

use glam::DVec3;
use pleochroma::{
    geometry::{
        cuts::StandardGemCuts,
        plane::GpuFacetPlane,
        stone_metrics::{SolidMesh, SolidStatus, build_solid_mesh},
    },
    optics::raytracer::Camera,
};
use pleochroma_solid::{
    diagram2d::{DiagramConfig, DiagramStyle, try_render_diagram},
    raster::{SolidRasterizer, SolidStyle},
    text::{TextRole, Typesetter, has_ink},
};
use std::path::Path;

/// The width of both pictures in pixels.
const WIDTH: u32 = 800;
/// The height of both pictures in pixels.
const HEIGHT: u32 = 600;

/// The standard round brilliant as a closed mesh, with the number of its planes.
fn round_brilliant() -> (SolidMesh, usize) {
    let planes: Vec<(DVec3, f64)> = StandardGemCuts::standard_round_brilliant()
        .into_iter()
        .map(GpuFacetPlane::to_halfspace_f64)
        .collect();
    match build_solid_mesh(&planes) {
        SolidStatus::Closed(mesh) => (mesh, planes.len()),
        other => panic!("the standard round brilliant must close: {other:?}"),
    }
}

/// One label per facet id, alternating the umlaut label and the Cyrillic label.
fn labels(count: usize) -> Vec<String> {
    (0..count)
        .map(|i| if i % 2 == 0 { "Ä1" } else { "Грань" }.to_owned())
        .collect()
}

/// The RGBA8 bytes of the Solid frame of `mesh` with the given facet labels.
fn solid_frame(mesh: &SolidMesh, facet_labels: Vec<String>) -> Vec<u8> {
    let camera = Camera::new(0.6, 0.35, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let style = SolidStyle {
        facet_labels,
        display_scale: 1.5,
        ..SolidStyle::default()
    };
    let mut rasterizer = SolidRasterizer::try_new(WIDTH, HEIGHT).expect("an allowed frame size");
    rasterizer
        .try_render(mesh, &camera, &style)
        .expect("a mesh whose facets an id can number");
    rasterizer.color().to_vec()
}

/// The RGBA8 bytes of the diagram frame of `mesh` with the given facet labels.
fn diagram_frame(mesh: &SolidMesh, facet_labels: Vec<String>) -> Vec<u8> {
    let config = DiagramConfig {
        width: WIDTH,
        height: HEIGHT,
        gear_teeth: 96,
        gear_index_offset: 0.0,
        symmetry_order: 1,
        mirror: false,
    };
    let style = DiagramStyle {
        facet_labels,
        display_scale: 1.5,
        ..DiagramStyle::default()
    };
    try_render_diagram(mesh, &config, &style)
        .expect("a drawable mesh at an allowed size")
        .into_color()
}

/// Writes `color` (RGBA8, `WIDTH x HEIGHT`) as a PNG named `name` under the target temp dir.
fn write_png(name: &str, color: Vec<u8>) {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("text_frame_pictures");
    std::fs::create_dir_all(&dir).expect("the picture folder must be creatable");
    let image = image::RgbaImage::from_raw(WIDTH, HEIGHT, color)
        .expect("the color buffer length must match the frame size");
    let path = dir.join(name);
    image.save(&path).expect("the PNG must be writable");
    println!("wrote {}", path.display());
}

/// Draws a Solid frame and a diagram frame of the standard round brilliant with the facet labels
/// `Ä1` and `Грань`. Each text must shape to ink with the real fonts, and each frame must differ
/// from the same frame without labels. The two pictures are written as `solid_frame.png` and
/// `diagram_frame.png` under the target temp dir, for a human look at the real-text labels.
#[test]
fn a_solid_frame_and_a_diagram_frame_draw_cyrillic_and_umlaut_labels() {
    let mut text = Typesetter::new().expect("the fonts open");
    for label in ["Ä1", "Грань"] {
        let run = text.shape(label, TextRole::PanelCaption, 1.5);
        assert!(has_ink(&run), "{label} is laid out with ink");
    }

    let (mesh, plane_count) = round_brilliant();
    let solid_plain = solid_frame(&mesh, Vec::new());
    let solid_named = solid_frame(&mesh, labels(plane_count));
    assert_ne!(
        solid_plain, solid_named,
        "the Solid frame carries the labels"
    );

    let diagram_plain = diagram_frame(&mesh, Vec::new());
    let diagram_named = diagram_frame(&mesh, labels(plane_count));
    assert_ne!(
        diagram_plain, diagram_named,
        "the diagram frame carries the labels"
    );

    write_png("solid_frame.png", solid_named);
    write_png("diagram_frame.png", diagram_named);
}
