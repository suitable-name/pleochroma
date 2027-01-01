//! Slint types for the planner's palette and preview images, and the shared per-design
//! metrics.
//!
//! The metric list of a layout's card is the editor crate's
//! `pleochroma_editor::rough_planner::metrics`, re-exported here;
//! [`decode_preview_pixels`] can run on any thread.

pub use pleochroma_editor::rough_planner::{
    metrics::{DesignFacts, ModelGeometry, SavedShape, group_metrics},
    results::PALETTE,
};

/// Returns the Slint palette color for design group at index `i`.
#[must_use]
pub const fn palette_swatch(i: usize) -> slint::Color {
    let [r, g, b] = PALETTE[i % PALETTE.len()];
    slint::Color::from_argb_u8(255, r, g, b)
}

/// Decodes raw PNG image bytes into a pixel buffer. Unlike a [`slint::Image`] the buffer
/// can cross to another thread, so worker threads decode and the UI thread wraps it with
/// `slint::Image::from_rgba8`. The pixels are decoded by
/// [`pleochroma_editor::rough_planner::results::decode_preview_pixels`].
#[must_use]
pub fn decode_preview_pixels(bytes: &[u8]) -> Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>> {
    let pixels = pleochroma_editor::rough_planner::results::decode_preview_pixels(bytes)?;
    let mut buffer =
        slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(pixels.width, pixels.height);
    let slice = buffer.make_mut_slice();
    let (src_pixels, _) = pixels.rgba.as_chunks::<4>();
    for (src, dst) in src_pixels.iter().zip(slice.iter_mut()) {
        dst.r = src[0];
        dst.g = src[1];
        dst.b = src[2];
        dst.a = src[3];
    }
    Some(buffer)
}

/// Layouts built by the real planner entry points, shared by the tests of this module and
/// of the plan text in `format`.
#[cfg(test)]
pub(in crate::gui::rough_plan) mod fixtures {
    use pleochroma_cut_core::rough_plan::{
        CandidateDesign, DesignHull, PlanSettings, RoughBlock, RoughLayout, SingleFit, StonePose,
        layout_from_single_fit, plan_rough,
    };

    /// The exact fit of a 2 mm cube (design 7, corners at +-1 model unit, 1 mm per unit)
    /// whose frame is turned about Z with the table normal `(0.6, 0.8, 0)`, centred at
    /// `(5, 4, 3)` mm in a 100 mm^3 rough.
    ///
    /// By hand: the table normal is 0.8 along +Y, so the table is tilted
    /// `acos(0.8) = 36.87` degrees (37 rounded) from the Top face; the cube's corners
    /// reach `0.8 + 0.6 = 1.4` mm from the centre along X and Y and 1 mm along Z, so the
    /// stone box is 2.8 x 2.8 x 2.0 mm.
    pub(in crate::gui::rough_plan) fn exact_fit_layout() -> RoughLayout {
        let corner = |bit: usize, at: usize| if (bit >> at) & 1 == 0 { -1.0 } else { 1.0 };
        let hull = DesignHull {
            entry_id: 7,
            vertices: (0..8)
                .map(|bit| [corner(bit, 0), corner(bit, 1), corner(bit, 2)])
                .collect(),
            volume: 8.0,
            width: 2.0,
        };
        let fit = SingleFit {
            entry_id: 7,
            pose: StonePose {
                center_mm: [5.0, 4.0, 3.0],
                axes: [[0.8, -0.6, 0.0], [0.6, 0.8, 0.0], [0.0, 0.0, 1.0]],
                mm_per_unit: 1.0,
            },
            volume_mm3: 8.0,
            carat: 0.106,
        };
        layout_from_single_fit(&fit, &hull, 100.0)
    }

    /// The four-stone layout the planner returns for equal cubes in a 10 x 10 x 5 mm
    /// block with no kerf, allowance or skin.
    ///
    /// By hand: a cube stone is limited by the 5 mm height, so four cubes of 5 mm fill
    /// the block exactly (500 mm^3, yield 1), which no layout of fewer stones reaches. Stones
    /// are not capped (`max_stones` is 0), but smaller cubes only tie that total (32 cubes
    /// of 2.5 mm fill it too) and a tie keeps the fewest stones, so the best layout is these
    /// four. How the two 5 mm splits are assigned to slab, bar and piece depends on the cut
    /// order the planner prefers, so callers rely only on the stone count.
    pub(in crate::gui::rough_plan) fn planned_four_stone_layout() -> RoughLayout {
        let rough = RoughBlock {
            x_mm: 10.0,
            y_mm: 10.0,
            z_mm: 5.0,
        };
        let settings = PlanSettings {
            max_designs: 1,
            max_stones: 0,
            kerf_mm: 0.0,
            allowance_mm: 0.0,
            skin_mm: 0.0,
            min_width_mm: 0.01,
            specific_gravity: 2.65,
        };
        let cube = CandidateDesign {
            entry_id: 1,
            width: 1.0,
            length: 1.0,
            height: 1.0,
            volume: 1.0,
            orientation: None,
        };
        plan_rough(&rough, &settings, &[cube], &mut |_| true)
            .expect("the plan is not cancelled")
            .into_iter()
            .find(|layout| layout.stone_count() == 4)
            .expect("four cubes fill the block, so a four-stone layout is ranked")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preview_becomes_a_buffer_of_its_own_size_and_bad_bytes_give_none() {
        let picture = image::RgbaImage::from_raw(2, 1, vec![255, 0, 0, 255, 0, 0, 255, 128])
            .expect("two pixels");
        let mut bytes = std::io::Cursor::new(Vec::new());
        picture
            .write_to(&mut bytes, image::ImageFormat::Png)
            .expect("encoded");
        let bytes = bytes.into_inner();
        let check = || {
            let buffer = decode_preview_pixels(&bytes).expect("a picture");
            assert_eq!((buffer.width(), buffer.height()), (2, 1));
            let pixels: Vec<[u8; 4]> = buffer
                .as_slice()
                .iter()
                .map(|pixel| [pixel.r, pixel.g, pixel.b, pixel.a])
                .collect();
            assert_eq!(pixels, [[255, 0, 0, 255], [0, 0, 255, 128]]);
        };
        check();
        std::thread::scope(|scope| {
            scope.spawn(check);
        });
        assert!(decode_preview_pixels(b"no picture").is_none());
        assert!(decode_preview_pixels(&[]).is_none());
    }

    #[test]
    fn the_palette_repeats_after_eight_groups() {
        assert_eq!(palette_swatch(0), palette_swatch(8));
        assert_ne!(palette_swatch(0), palette_swatch(1));
    }
}
