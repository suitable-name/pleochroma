//! The RGBA picture type of the Color Pattern pictures: row-major bytes, origin at the top left.
//!
//! Everything is plain `Vec<u8>`, so the pictures are testable without a window; each front
//! end turns a raster into its own image type.

/// An RGBA8 picture, row-major, origin at the top left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rgba {
    /// Width in pixels.
    pub width: usize,
    /// Height in pixels.
    pub height: usize,
    /// Four bytes per pixel.
    pub data: Vec<u8>,
}

impl Rgba {
    /// A picture filled with one color.
    #[must_use]
    pub fn filled(width: usize, height: usize, color: [u8; 4]) -> Self {
        let mut data = Vec::with_capacity(width * height * 4);
        for _ in 0..width * height {
            data.extend_from_slice(&color);
        }
        Self {
            width,
            height,
            data,
        }
    }

    /// The pixel at `(x, y)`.
    #[must_use]
    pub fn pixel(&self, x: usize, y: usize) -> [u8; 4] {
        let i = (y * self.width + x) * 4;
        [
            self.data[i],
            self.data[i + 1],
            self.data[i + 2],
            self.data[i + 3],
        ]
    }

    /// Sets the pixel at `(x, y)`.
    pub fn set(&mut self, x: usize, y: usize, color: [u8; 4]) {
        let i = (y * self.width + x) * 4;
        self.data[i..i + 4].copy_from_slice(&color);
    }

    /// Mixes `color` into the pixel at `(x, y)` with weight `alpha` (0 to 1).
    pub fn blend(&mut self, x: usize, y: usize, color: [u8; 3], alpha: f32) {
        let a = alpha.clamp(0.0, 1.0);
        let i = (y * self.width + x) * 4;
        for (channel, &source) in self.data[i..i + 3].iter_mut().zip(&color) {
            let mixed = f32::mul_add(f32::from(source), a, f32::from(*channel) * (1.0 - a));
            *channel = to_byte(mixed.round().clamp(0.0, 255.0));
        }
        self.data[i + 3] = 255;
    }

    /// Whether the picture has no pixels.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }
}

/// A rounded channel value as a byte; the conversion saturates to 0..=255 and maps NaN to 0.
fn to_byte(v: f32) -> u8 {
    pleochroma::cast::f32_to_u8(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_filled_picture_holds_its_color_at_every_pixel() {
        let mut image = Rgba::filled(2, 2, [1, 2, 3, 255]);
        assert!(!image.is_empty());
        assert_eq!(image.pixel(0, 0), [1, 2, 3, 255]);
        assert_eq!(image.pixel(1, 1), [1, 2, 3, 255]);
        image.set(1, 0, [9, 8, 7, 6]);
        assert_eq!(image.pixel(1, 0), [9, 8, 7, 6]);
        assert_eq!(image.pixel(0, 1), [1, 2, 3, 255]);
        assert!(Rgba::filled(0, 3, [0; 4]).is_empty());
        assert!(Rgba::filled(3, 0, [0; 4]).is_empty());
    }

    #[test]
    fn blending_mixes_and_clamps() {
        let mut image = Rgba::filled(2, 2, [100, 100, 100, 255]);
        image.blend(0, 0, [200, 0, 100], 0.5);
        assert_eq!(image.pixel(0, 0), [150, 50, 100, 255]);
        image.blend(1, 1, [200, 0, 100], 5.0);
        assert_eq!(image.pixel(1, 1), [200, 0, 100, 255]);
        assert_eq!(image.pixel(1, 0), [100, 100, 100, 255]);
    }
}
