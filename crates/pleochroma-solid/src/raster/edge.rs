//! The edge stroke of the rasterizer: one segment, clipped to the image, with the stroke
//! brush of [`crate::stroke`], depth-tested against the plane of the facet it belongs to.

use super::{EDGE_SLACK_PIXELS, EDGE_SLACK_RELATIVE, SolidRasterizer};
use crate::stroke::{EdgeSink, narrow, pixel_index, stroke_edge};

/// One visible facet's ring in `SolidRasterizer::edge_points`, with the facet's depth plane.
#[derive(Debug, Clone, Copy)]
pub(super) struct EdgeRange {
    /// The facet the ring belongs to.
    pub facet_id: u32,
    /// Index of the ring's first point in `edge_points`.
    pub start: usize,
    /// Number of points of the ring.
    pub count: usize,
    /// The affine `1 / a` plane `(grad_x, grad_y, plane_c)` the facet's fill used.
    pub plane: (f32, f32, f32),
}

/// How an edge pixel is tested against the fill pass's depth buffer.
#[derive(Debug, Clone, Copy)]
pub(super) enum EdgeDepth {
    /// Against the plane of the facet the edge belongs to, see [`edge_depth_passes`].
    Plane((f32, f32, f32)),
    /// Not tested: an overlay line, such as the orientation marker's tick.
    Always,
}

/// Whether an edge pixel at `(x, y)` on the facet plane `plane` (`1 / a` affine in screen
/// position) passes against `buffered`, the depth the fill pass left there.
///
/// The edge pixel lies on its own facet's surface, up to a pixel away from the facet's filled
/// pixels, so the test allows [`EDGE_SLACK_PIXELS`] of the facet's depth change per pixel plus
/// [`EDGE_SLACK_RELATIVE`] of the depth. The slack therefore follows the facet and the raster:
/// a steep facet of a large stone in a small picture keeps unbroken edges, and a small stone's
/// back edges stay hidden behind its front.
#[cfg(test)]
#[must_use]
pub(super) fn edge_depth_passes(plane: (f32, f32, f32), x: i32, y: i32, buffered: f32) -> bool {
    let (grad_x, grad_y, plane_c) = plane;
    let inv_depth = grad_x.mul_add(x as f32, grad_y.mul_add(y as f32, plane_c));
    inverse_depth_passes(inv_depth, (grad_x, grad_y), buffered)
}

/// The decision of [`edge_depth_passes`] for a pixel whose inverse depth `inv_depth` is
/// already known (by evaluation or by stepping), with the plane's gradient `grad`.
pub(super) fn inverse_depth_passes(inv_depth: f32, grad: (f32, f32), buffered: f32) -> bool {
    if inv_depth <= 0.0 {
        return false; // Behind the camera at this pixel.
    }
    let depth = 1.0 / inv_depth;
    let step = (grad.0.abs() + grad.1.abs()) * depth * depth;
    let slack = depth.mul_add(EDGE_SLACK_RELATIVE, EDGE_SLACK_PIXELS * step);
    depth <= buffered + slack
}

/// The inverse depth of a facet plane along an edge walk: evaluated once at the first pixel,
/// then moved by the gradient per step (in `f64`, so a 4096 px edge drifts by far less than
/// the relative slack), instead of two fused multiply-adds per pixel and brush pixel.
pub(super) struct DepthStepper {
    grad_x: f64,
    grad_y: f64,
    plane_c: f64,
    /// The pixel `inv` belongs to, `None` before the first.
    at: Option<(i32, i32)>,
    inv: f64,
}

impl DepthStepper {
    pub(super) fn new(plane: (f32, f32, f32)) -> Self {
        Self {
            grad_x: f64::from(plane.0),
            grad_y: f64::from(plane.1),
            plane_c: f64::from(plane.2),
            at: None,
            inv: 0.0,
        }
    }

    /// The inverse depth at `(x, y)`: a step from the last pixel when it is near (a stroke
    /// moves by at most a brush width), a direct evaluation otherwise.
    pub(super) fn at(&mut self, x: i32, y: i32) -> f32 {
        match self.at {
            Some((last_x, last_y)) if (x - last_x).abs() <= 2 && (y - last_y).abs() <= 2 => {
                self.inv += self
                    .grad_y
                    .mul_add(f64::from(y - last_y), self.grad_x * f64::from(x - last_x));
            }
            _ => {
                self.inv = self
                    .grad_y
                    .mul_add(f64::from(y), self.grad_x * f64::from(x))
                    + self.plane_c;
            }
        }
        self.at = Some((x, y));
        narrow(self.inv)
    }
}

/// The rasterizer as the target of [`stroke_edge`]: depth-tested per `depth`.
struct RasterEdge<'a> {
    raster: &'a mut SolidRasterizer,
    color: [u8; 3],
    depth: EdgeDepth,
    /// The stepper of the facet plane, for [`EdgeDepth::Plane`].
    stepper: DepthStepper,
}

impl EdgeSink for RasterEdge<'_> {
    /// The raster tests depth by position, not by the parameter of the segment.
    const READS_T: bool = false;

    fn paint(&mut self, x: i32, y: i32, _t: f32) {
        self.raster
            .paint_edge_pixel(x, y, self.color, self.depth, &mut self.stepper);
    }
}

impl SolidRasterizer {
    /// Draws one edge segment from `from` to `to` (screen positions), `width` pixels wide: `1`
    /// for an ordinary facet boundary, wider for the highlight passes (see
    /// [`crate::stroke::brush`]).
    ///
    /// The segment is clipped to the image on its float endpoints before it is walked, so an
    /// endpoint far off screen costs nothing. Each pixel is depth-tested per `depth`.
    pub(super) fn draw_edge(
        &mut self,
        from: (f32, f32),
        to: (f32, f32),
        color: [u8; 3],
        width: i32,
        depth: EdgeDepth,
    ) {
        let Some(rect) = self.pixel_rect() else {
            return;
        };
        let plane = match depth {
            EdgeDepth::Plane(plane) => plane,
            EdgeDepth::Always => (0.0, 0.0, 0.0),
        };
        let mut sink = RasterEdge {
            raster: self,
            color,
            depth,
            stepper: DepthStepper::new(plane),
        };
        stroke_edge(&mut sink, from, to, rect, width);
    }

    /// The inclusive pixel rectangle `(0, 0, width - 1, height - 1)`, `None` for an empty frame.
    pub(super) fn pixel_rect(&self) -> Option<(i32, i32, i32, i32)> {
        let max_x = i32::try_from(self.width.checked_sub(1)?).ok()?;
        let max_y = i32::try_from(self.height.checked_sub(1)?).ok()?;
        Some((0, 0, max_x, max_y))
    }

    /// Paints one edge pixel at `(x, y)` with `color` when in bounds and `depth` allows it --
    /// the single-pixel primitive [`Self::draw_edge`]'s walk and brush go through.
    fn paint_edge_pixel(
        &mut self,
        x: i32,
        y: i32,
        color: [u8; 3],
        depth: EdgeDepth,
        stepper: &mut DepthStepper,
    ) {
        let (Ok(px), Ok(py)) = (u32::try_from(x), u32::try_from(y)) else {
            return;
        };
        let Some(idx) = pixel_index(self.width, self.height, px, py) else {
            return;
        };
        if let EdgeDepth::Plane((grad_x, grad_y, _)) = depth {
            // The stepper moves with the stroke; a pixel it did not see (outside the image)
            // is at most a brush width from the next, or evaluated directly.
            let inv_depth = stepper.at(x, y);
            if !inverse_depth_passes(inv_depth, (grad_x, grad_y), self.depth[idx]) {
                return;
            }
        }
        let offset = idx * 4;
        self.color[offset] = color[0];
        self.color[offset + 1] = color[1];
        self.color[offset + 2] = color[2];
        self.color[offset + 3] = 255;
    }
}
