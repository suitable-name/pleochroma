//! The "Both" view mode's solid-edges overlay: a layer whose non-edge pixels are fully
//! transparent, composited as an `Image` layer over the path-traced render.
//!
//! The layer contract: a pixel is opaque (alpha `255`, straight alpha) exactly where the
//! Solid view draws an edge or a flagged facet's hatch stripe, and `[0, 0, 0, 0]` everywhere
//! else, whatever the style's background is.
//!
//! The layer is drawn from the Solid render of the same frame ([`render_edges_layer`]): that
//! render's depth buffer decides which edge pixels are visible and its pick buffer where the
//! hatch stripes lie, so the layer repeats no fill pass.
//!
//! No fill pass runs for the layer: it is built from the opaque render's depth and pick
//! buffers, its edge lists and the style's `flagged` table alone. So a facet that is not
//! flagged gets no hatch, and the selected facet's tint, a fill color that would recolor the
//! traced picture under the layer, is never applied. The selected facet's outline is an edge
//! and so is in it.

use super::raster::{FrameSizeError, SolidRasterizer, SolidStyle};

/// Draws the "Both" view's solid-edges layer into `edges` from `opaque`, the rasterizer that
/// has just rendered the same mesh, camera and `style` as the Solid view.
///
/// `edges` is resized to `opaque`'s size. The orientation marker and the facet labels are
/// not drawn: the layer is composited over the path-traced image, and they would paint
/// opaque non-edge pixels there. `opaque` must still hold its pick buffer
/// ([`SolidRasterizer::take_pick`] empties it), or the layer carries no hatch.
///
/// # Errors
///
/// [`FrameSizeError`] when `opaque`'s size is one `edges` refuses; the layer is then empty.
pub fn render_edges_layer(
    edges: &mut SolidRasterizer,
    opaque: &SolidRasterizer,
    style: &SolidStyle,
) -> Result<(), FrameSizeError> {
    edges.draw_edge_layer(opaque, style)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh_cache::{CachedMesh, MeshCache};
    use glam::Vec3;
    use pleochroma::optics::raytracer::Camera;

    /// The canonical standard round brilliant plane set. `MeshCache` (the only
    /// PUBLIC way to build a [`CachedMesh`]) works in the same `f32` `(Vec3,
    /// offset)` convention `GpuFacetPlane` carries, so this skips widening to `f64`.
    fn rbc_planes_f32() -> Vec<(Vec3, f32)> {
        use pleochroma::geometry::cuts::StandardGemCuts;
        StandardGemCuts::standard_round_brilliant()
            .into_iter()
            .map(|plane| (Vec3::from(plane.normal), -plane.d))
            .collect()
    }

    fn rbc_mesh(cache: &mut MeshCache) -> &CachedMesh {
        cache
            .get_or_build(&rbc_planes_f32())
            .expect("RBC-445 must close")
    }

    /// The layer of `style` over the standard round brilliant, with the opaque Solid render
    /// it was drawn from.
    fn layer_and_opaque(style: &SolidStyle) -> (SolidRasterizer, SolidRasterizer) {
        let mut mesh_cache = MeshCache::default();
        let prepared = rbc_mesh(&mut mesh_cache);
        let camera = Camera::new(0.6, 0.35, 3.0, 42.0).expect("a fixed pose is a valid camera");
        let mut opaque = SolidRasterizer::new(200, 150);
        opaque.render_prepared(prepared, &camera, style);
        let mut edges = SolidRasterizer::new(200, 150);
        render_edges_layer(&mut edges, &opaque, style).expect("a small frame");
        (edges, opaque)
    }

    /// The pixels the rasterizer draws as edge in the opaque render of `style`, row-major.
    ///
    /// They are the pixels that change when only the edge color changes: decided from the
    /// rasterizer's own drawing, never by comparing a pixel with the edge color, so a fill that
    /// equals the edge color cannot confuse it. Only the ordinary edge pass is told apart, so
    /// `style` sets no highlight.
    fn opaque_edge_pixels(style: &SolidStyle) -> Vec<bool> {
        pixels_that_follow(style, |style, color| style.edge_color = color)
    }

    /// An opaque edge takes both probe colors exactly. A selected facet's interior
    /// also changes with its outline color, but the rasterizer blends that tint into the fill.
    fn pixels_that_follow(style: &SolidStyle, recolor: fn(&mut SolidStyle, [u8; 3])) -> Vec<bool> {
        let render = |color: [u8; 3]| {
            let mut style = style.clone();
            recolor(&mut style, color);
            layer_and_opaque(&style).1
        };
        let dark = [1, 2, 3];
        let light = [250, 251, 252];
        let (first, second) = (render(dark), render(light));
        let (first, _) = first.color().as_chunks::<4>();
        let (second, _) = second.color().as_chunks::<4>();
        first
            .iter()
            .zip(second)
            .map(|(a, b)| a[..3] == dark && b[..3] == light)
            .collect()
    }

    /// The layer is opaque in the edge color exactly where the opaque render draws an edge.
    ///
    /// Both directions: every layer pixel with alpha 255 is an edge pixel of the opaque render,
    /// and every edge pixel of the opaque render is opaque in the layer (comparing the opaque
    /// render's color with the edge color would check only the first). Fails when
    /// the layer drops a visible edge pixel, adds a hidden one, or paints one in another color.
    #[test]
    fn edges_layer_is_transparent_except_at_the_opaque_renders_edge_pixels() {
        // The orientation marker is drawn over the opaque render's own edges (and
        // is not drawn in the layer), so leaving it on would make a marker pixel
        // differ for a reason this test is not about.
        let style = SolidStyle {
            show_orientation_marker: false,
            ..SolidStyle::default()
        };
        let (edges, _) = layer_and_opaque(&style);
        let is_edge = opaque_edge_pixels(&style);

        let (layer_pixels, _) = edges.color().as_chunks::<4>();
        assert_eq!(layer_pixels.len(), is_edge.len());
        let mut transparent = 0usize;
        for (i, (pixel, &edge)) in layer_pixels.iter().zip(&is_edge).enumerate() {
            match pixel[3] {
                0 => {
                    transparent += 1;
                    assert!(
                        !edge,
                        "pixel {i} is an edge pixel but transparent in the layer"
                    );
                }
                255 => {
                    assert!(edge, "pixel {i} is opaque in the layer but no edge pixel");
                    assert_eq!(pixel[..3], style.edge_color, "pixel {i}");
                }
                alpha => panic!("edges_layer alpha must be 0 or 255, pixel {i} has {alpha}"),
            }
        }
        let edge_count = is_edge.iter().filter(|&&edge| edge).count();
        assert!(edge_count > 0, "the stone has edge pixels");
        assert_eq!(transparent, is_edge.len() - edge_count);
        assert!(
            transparent > is_edge.len() * 9 / 10,
            "expected the large majority of pixels to be fully transparent, got \
             {transparent}/{}",
            is_edge.len()
        );
    }

    /// An edge pixel whose opaque fill equals the edge color is still opaque in the layer.
    ///
    /// With full ambient light and no diffuse or rim term every fill is the base color, set to
    /// the edge color, so no color comparison can tell an edge pixel from the fill; the edge
    /// pixels come from the rasterizer's own edge drawing. Fails when the layer's edge set is
    /// derived from colors, or loses any edge pixel.
    #[test]
    fn an_edge_pixel_that_has_the_fill_color_is_still_opaque_in_the_layer() {
        let edge_color = SolidStyle::default().edge_color;
        let style = SolidStyle {
            base_color: edge_color,
            ambient: 1.0,
            diffuse: 0.0,
            rim_strength: 0.0,
            show_orientation_marker: false,
            ..SolidStyle::default()
        };
        let (edges, opaque) = layer_and_opaque(&style);
        let (opaque_pixels, _) = opaque.color().as_chunks::<4>();
        for (i, (&tag, pixel)) in opaque.pick().iter().zip(opaque_pixels).enumerate() {
            assert!(
                tag == 0 || pixel[..3] == edge_color,
                "pixel {i}: the fixture fills the stone with the edge color"
            );
        }
        let is_edge = opaque_edge_pixels(&style);
        let (layer_pixels, _) = edges.color().as_chunks::<4>();
        assert!(
            is_edge.iter().any(|&edge| edge),
            "the stone has edge pixels"
        );
        for (i, (pixel, &edge)) in layer_pixels.iter().zip(&is_edge).enumerate() {
            assert_eq!(pixel[3] == 255, edge, "pixel {i}: the layer's edge set");
        }
    }

    /// Every pixel that is neither an edge nor a hatch stripe pixel is `[0, 0, 0, 0]`
    /// (RGB too, not only alpha), also when the style has an opaque background, and the
    /// silhouette of the stone is opaque.
    #[test]
    fn the_layer_is_zero_off_the_lines_also_over_an_opaque_background() {
        let style = SolidStyle {
            background: [10, 20, 30, 255],
            show_orientation_marker: true,
            facet_labels: vec!["12".to_string(); 80],
            ..SolidStyle::default()
        };
        let (edges, opaque) = layer_and_opaque(&style);
        let mut opaque_pixels = 0usize;
        let (layer_pixels, _) = edges.color().as_chunks::<4>();
        for (i, pixel) in layer_pixels.iter().enumerate() {
            match pixel[3] {
                0 => assert_eq!(*pixel, [0, 0, 0, 0], "pixel {i}"),
                255 => {
                    opaque_pixels += 1;
                    assert_eq!(pixel[..3], style.edge_color, "pixel {i}");
                }
                alpha => panic!("pixel {i} has alpha {alpha}"),
            }
        }
        assert!(opaque_pixels > 0);
        // The silhouette: on the widest row of the stone, both outermost painted pixels have
        // an opaque edge pixel of the layer within one pixel.
        let (width, pick) = (200usize, opaque.pick());
        let span_of = |row: &[u32]| {
            let first = row.iter().position(|&tag| tag != 0)?;
            let last = row.iter().rposition(|&tag| tag != 0)?;
            Some((first, last))
        };
        let (widest_y, (first, last)) = pick
            .chunks_exact(width)
            .enumerate()
            .filter_map(|(y, row)| span_of(row).map(|span| (y, span)))
            .max_by_key(|&(_, (first, last))| last - first)
            .expect("the stone is in the picture");
        assert!(last - first > 40, "the stone spans {first}..{last}");
        let opaque_near = |x: usize| {
            (x.saturating_sub(1)..=(x + 1).min(width - 1))
                .any(|near| edges.color()[(widest_y * width + near) * 4 + 3] == 255)
        };
        assert!(opaque_near(first), "no edge pixel at the left silhouette");
        assert!(opaque_near(last), "no edge pixel at the right silhouette");
    }

    /// With one flagged and one selected facet on the brilliant, every pixel of the layer is
    /// decided by the rule alone: an outline pixel of the selected facet is opaque in the
    /// selected color, any other edge pixel opaque in the edge color, otherwise a pixel of the
    /// flagged facet on a stripe `(x + y) % 12 < 6` is the hatch color, and every other pixel,
    /// the stripe pixels of an unflagged facet and the selected facet's whole interior
    /// included, is `[0, 0, 0, 0]`.
    ///
    /// The edge pixels come from the opaque render's own drawing (re-rendered with another edge
    /// or selected color), the facet at a pixel from its pick buffer. Fails when the layer
    /// hatches an unflagged facet, tints or fills the selected facet, hatches over an edge, or
    /// shifts the stripe period or phase.
    #[test]
    fn the_layer_follows_the_rule_per_pixel_with_a_flagged_and_a_selected_facet() {
        let mut cache = MeshCache::default();
        let facet_count = rbc_mesh(&mut cache).facet_centroids.len();
        let base = SolidStyle {
            show_orientation_marker: false,
            ..SolidStyle::default()
        };
        // The two facets that cover most pixels, so both are visible and large.
        let mut covered = vec![0_usize; facet_count];
        for &tag in layer_and_opaque(&base).1.pick() {
            if let Some(facet) = tag.checked_sub(1) {
                covered[facet as usize] += 1;
            }
        }
        let mut order: Vec<usize> = (0..facet_count).collect();
        order.sort_by_key(|&facet| std::cmp::Reverse(covered[facet]));
        let (flagged_id, selected_id) = (order[0], order[1]);
        let mut flagged = vec![false; facet_count];
        flagged[flagged_id] = true;
        let mut selected = vec![false; facet_count];
        selected[selected_id] = true;
        let style = SolidStyle {
            flagged,
            selected,
            ..base
        };
        assert_ne!(style.selected_color, style.hatch_color);
        assert_ne!(style.edge_color, style.hatch_color);
        let (edges, opaque) = layer_and_opaque(&style);
        let ordinary = opaque_edge_pixels(&style);
        let outline = pixels_that_follow(&style, |style, color| style.selected_color = color);

        let (layer_pixels, _) = edges.color().as_chunks::<4>();
        let [hatch_r, hatch_g, hatch_b] = style.hatch_color;
        let [edge_r, edge_g, edge_b] = style.edge_color;
        let [sel_r, sel_g, sel_b] = style.selected_color;
        let (mut hatched, mut plain_stripes, mut selected_interior) = (0_usize, 0_usize, 0_usize);
        let (mut ordinary_count, mut outline_count) = (0_usize, 0_usize);
        for (index, pixel) in layer_pixels.iter().enumerate() {
            let (x, y) = (index % 200, index / 200);
            let facet = opaque.pick()[index].checked_sub(1).map(|id| id as usize);
            let stripe = (x + y) % 12 < 6;
            let expected = if outline[index] {
                outline_count += 1;
                [sel_r, sel_g, sel_b, 255]
            } else if ordinary[index] {
                ordinary_count += 1;
                [edge_r, edge_g, edge_b, 255]
            } else if facet == Some(flagged_id) && stripe {
                hatched += 1;
                [hatch_r, hatch_g, hatch_b, 255]
            } else {
                if facet.is_some() && facet != Some(flagged_id) && stripe {
                    plain_stripes += 1;
                }
                if facet == Some(selected_id) {
                    selected_interior += 1;
                }
                [0, 0, 0, 0]
            };
            assert_eq!(*pixel, expected, "pixel ({x}, {y}) of facet {facet:?}");
        }
        assert!(
            hatched > 100,
            "the flagged facet has {hatched} stripe pixels"
        );
        assert!(ordinary_count > 100 && outline_count > 20);
        assert!(
            plain_stripes > 100,
            "unflagged facets have {plain_stripes} pixels on a stripe: none is hatched"
        );
        assert!(
            selected_interior > 100,
            "the selected facet's {selected_interior} interior pixels stay transparent"
        );
    }

    /// The hatch of a flagged facet is in the layer: opaque in the hatch color, on the
    /// pixels the opaque render's pick buffer shows that facet at.
    #[test]
    fn the_layer_carries_the_hatch_stripes_of_flagged_facets() {
        let mut cache = MeshCache::default();
        let facet_count = rbc_mesh(&mut cache).facet_centroids.len();
        let style = SolidStyle {
            show_orientation_marker: false,
            flagged: vec![true; facet_count],
            ..SolidStyle::default()
        };
        let (edges, opaque) = layer_and_opaque(&style);
        let (layer_pixels, _) = edges.color().as_chunks::<4>();
        let (opaque_pixels, _) = opaque.color().as_chunks::<4>();
        let hatch = [
            style.hatch_color[0],
            style.hatch_color[1],
            style.hatch_color[2],
            255,
        ];
        let hatch_pixels = layer_pixels.iter().filter(|&&pixel| pixel == hatch).count();
        assert!(hatch_pixels > 100, "only {hatch_pixels} hatch pixels");
        // Wherever the opaque render shows a hatch pixel (not overpainted by an edge), the
        // layer shows the same.
        for (opaque_pixel, layer_pixel) in opaque_pixels.iter().zip(layer_pixels) {
            if opaque_pixel[..3] == style.hatch_color {
                assert_eq!(*layer_pixel, hatch);
            }
        }
    }
}
