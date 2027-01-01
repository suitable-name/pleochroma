//! The image rows are written into the buffer that was allocated for them.

use crate::support::Doc;

/// The structure the image buffer's one allocation rests on: the buffer is created once at its
/// final size, `trace_row` writes into the row slice it is handed, and both the serial and the
/// parallel loop hand out disjoint `chunks_mut` rows (no per-row `Vec` is built and appended).
#[test]
fn the_image_rows_are_written_into_the_preallocated_buffer() {
    let source = Doc::open("src/color/metrics/image.rs");
    source.require("vec![OpticalPixel::default(); count]");
    source.require("out: &mut [OpticalPixel],");
    source.require("pixels.chunks_mut(request.width as usize)");
    source.require("pixels.chunks_mut(tracer.width as usize)");
    let row = source.after("fn trace_row(");
    let row = row.split("fn ").next().unwrap_or(row);
    assert!(
        !row.contains("Vec<OpticalPixel>") && !row.contains("Vec::new()"),
        "{row}"
    );
}
