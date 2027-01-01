//! The desktop's own frame path produces the frames the crate pins.
//!
//! The pins and the pin design live in `pleochroma_solid::preview::test_pins` (those of x86_64
//! Linux with glibc), where the crate's test checks its two construction paths against them. This one test sends the same job through THIS app's path: its
//! `build_planned_frame` (the plan worker's entry) and its `render_request` (the render
//! worker's, which hands the sink Slint pixel buffers), hashing the exact bytes the sink
//! receives. The untouched Diagram solid slots are checked and expanded at viewport size
//! by `FramePin::solid_hashes`. It fails when the wrapper changes a byte the crate's path does not, for
//! example a different pixel format, a dropped buffer or a reordered step; a failure prints
//! the values it computed.

use super::super::{
    MeshCache, SolidRasterizer, plan_worker::build_planned_frame, render::render_request,
    request::RedrawRequest, state::WorkerMemory,
};
use pleochroma_solid::{
    mesh_cache::fnv1a_64,
    preview::{
        ViewMode,
        test_pins::{FRAME_PINS, FramePin, assert_frame_pins, pin_overlay, pin_plan_job},
    },
    text::{TextError, Typesetter},
};

/// FNV-1a over `bytes`.
fn fnv(bytes: &[u8]) -> u64 {
    fnv1a_64(bytes.iter().copied())
}

/// FNV-1a over a `u32` buffer's little-endian bytes.
fn fnv_u32(values: &[u32]) -> u64 {
    let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
    fnv(&bytes)
}

/// `[solid image, solid pick, edges image, diagram image, diagram pick, diagram tooth]`
/// hashes (`0` where the frame has none) for one planned request followed by the pins'
/// overlay update, through the desktop's plan and render entry points.
fn desktop_frame_hashes(pin: &FramePin) -> [u64; 6] {
    let mut mesh_cache = MeshCache::default();
    let mut rasterizer = SolidRasterizer::one_pixel();
    let mut edges_rasterizer = SolidRasterizer::one_pixel();
    let mut memory = WorkerMemory::default();
    let planned = build_planned_frame(pin.job());
    let _first = render_request(
        &mut mesh_cache,
        &mut rasterizer,
        &mut edges_rasterizer,
        &mut memory,
        RedrawRequest::Planned(Box::new(planned)),
    )
    .expect("a Planned request always resolves");
    let frame = render_request(
        &mut mesh_cache,
        &mut rasterizer,
        &mut edges_rasterizer,
        &mut memory,
        RedrawRequest::UpdateFacetOverlay(pin_overlay()),
    )
    .expect("an overlay after a frame always resolves");
    // A Diagram frame carries no Solid picture: the pin then looks at the raster, which the
    // Diagram leaves untouched.
    let drawn = frame
        .image
        .as_ref()
        .map_or_else(|| rasterizer.color(), |image| image.as_bytes());
    let [solid, picks] = pin.solid_hashes(drawn, &frame.pick);
    [
        solid,
        picks,
        frame.edges_image.as_ref().map_or(0, |i| fnv(i.as_bytes())),
        frame
            .diagram_image
            .as_ref()
            .map_or(0, |i| fnv(i.as_bytes())),
        frame.diagram.as_ref().map_or(0, |d| fnv_u32(d.pick())),
        frame.diagram.as_ref().map_or(0, |d| fnv_u32(d.tooth())),
    ]
}

/// A font source whose fonts never open (a damaged font file).
fn damaged_fonts() -> Result<Typesetter, TextError> {
    Err(TextError::Font("the font file is damaged".to_string()))
}

/// The status of the Diagram frame the desktop's path draws for the pin design with `memory`.
fn desktop_diagram_status(memory: &mut WorkerMemory) -> String {
    let planned = build_planned_frame(pin_plan_job(ViewMode::Diagram, (400, 300), None));
    render_request(
        &mut MeshCache::default(),
        &mut SolidRasterizer::one_pixel(),
        &mut SolidRasterizer::one_pixel(),
        memory,
        RedrawRequest::Planned(Box::new(planned)),
    )
    .expect("a Planned request always resolves")
    .status
}

/// A desktop Diagram frame whose fonts do not
/// open carries the text sentence, with the reason, in the status the Solid preview shows; the
/// built-in fonts leave it out.
///
/// Fails when the worker memory's font source is not the one the frame's texts are opened
/// with, or the desktop's frame drops the status.
#[test]
fn a_font_that_does_not_open_shows_its_sentence_in_the_desktop_status() {
    let mut memory = WorkerMemory::default().with_font_source(damaged_fonts);
    let status = desktop_diagram_status(&mut memory);
    assert!(
        status.contains("The labels cannot be drawn")
            && status.contains("the font file is damaged"),
        "{status:?}"
    );
    let healthy = desktop_diagram_status(&mut WorkerMemory::default());
    assert!(!healthy.contains("labels cannot be drawn"), "{healthy:?}");
}

/// The desktop's frame path produces the pinned frame of every view of the pin design. A
/// failure names every frame that differs, with the values it computed.
#[test]
#[cfg_attr(
    not(all(target_os = "linux", target_env = "gnu", target_arch = "x86_64")),
    ignore = "pinned on x86_64 Linux with glibc: scripts/run_pins.sh"
)]
fn the_desktop_frame_path_produces_the_pinned_frames_of_the_crate() {
    let computed = FRAME_PINS.each_ref().map(desktop_frame_hashes);
    assert_frame_pins("desktop frame path", &computed);
}
