//! The values the render hands to the UI and takes from it: raster, picture, status, export.

use std::fmt;

use pleochroma::color::ColorSpace;

#[cfg(doc)]
use super::start;

/// The raster the render traces, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderView {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

/// One picture of the render.
#[derive(Clone, PartialEq, Eq)]
pub struct RenderFrame {
    /// The epoch ([`start`]'s return value) this picture belongs to.
    pub epoch: u64,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Tone-mapped sRGB, 8-bit RGBA, row-major, `width * height * 4` bytes.
    pub rgba: Vec<u8>,
    /// Samples per pixel merged into the picture.
    pub samples: u32,
    /// The epoch's sample target.
    pub target: u32,
    /// Whether the picture went through the denoiser.
    pub denoised: bool,
}

impl fmt::Debug for RenderFrame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RenderFrame")
            .field("epoch", &self.epoch)
            .field("size", &(self.width, self.height))
            .field("rgba_len", &self.rgba.len())
            .field("samples", &self.samples)
            .field("target", &self.target)
            .field("denoised", &self.denoised)
            .finish()
    }
}

/// Why tracing is paused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PauseReason {
    /// The user paused it.
    User,
    /// The app is in the background.
    Background,
    /// The device is too hot.
    Hot,
}

/// What the render is doing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenderStatus {
    /// Nothing runs.
    Idle,
    /// Tracing: `samples` of `target` samples per pixel are merged.
    Tracing {
        /// Merged samples per pixel.
        samples: u32,
        /// The target.
        target: u32,
    },
    /// The target is reached.
    Done {
        /// Samples per pixel in the final picture.
        samples: u32,
    },
    /// Tracing is paused; the last picture stays.
    Paused(PauseReason),
    /// There is nothing to show; the text says why (shown to the user as it is).
    Failed(String),
    /// A GPU step is in flight and nothing is merged yet: the graphics card starts, the
    /// shaders build, the stone uploads or the first pass runs.
    Preparing {
        /// The step in flight.
        step: pleochroma::diag::PrepareStep,
        /// Kernels built so far in this step.
        done: u32,
        /// Kernels this step builds in all, or 0 when it has no count.
        total: u32,
        /// Whole seconds the step has taken so far.
        elapsed_s: u32,
    },
}

/// The color space of an exported picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportColorSpace {
    /// sRGB (untagged PNG).
    Srgb,
    /// Display P3 (PNG with an embedded profile).
    DisplayP3,
}

impl ExportColorSpace {
    pub(super) const fn space(self) -> ColorSpace {
        match self {
            Self::Srgb => ColorSpace::Srgb,
            Self::DisplayP3 => ColorSpace::DisplayP3,
        }
    }
}

/// What the export sheet asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportRequest {
    /// The long edge of the picture in pixels (capped by `settings.render.export_cap_px`).
    pub long_edge_px: u32,
    /// Samples per pixel (capped by `settings.render.export_cap_spp`).
    pub spp: u32,
    /// The color space of the file.
    pub color_space: ExportColorSpace,
}
