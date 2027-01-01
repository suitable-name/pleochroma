//! How the pictures of each color space are tagged in a video file.

use pleochroma::color::ColorSpace;

/// How the pictures of one color space are written into a video file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gui::tilt::video_export) struct VideoColor {
    /// The color primaries as ffmpeg names them.
    pub(super) primaries: &'static str,
    /// The transfer curve as ffmpeg names it.
    pub(super) transfer: &'static str,
    /// The YUV matrix as the tags name it.
    pub(super) matrix: &'static str,
    /// The same matrix as ffmpeg's scaler names it.
    pub(super) scaler_matrix: &'static str,
}

impl VideoColor {
    /// The row of `space`, `None` for linear light, which has no place in an 8-bit video.
    pub(in crate::gui::tilt::video_export) const fn of(space: ColorSpace) -> Option<Self> {
        match space {
            ColorSpace::Srgb => Some(Self {
                primaries: "bt709",
                transfer: "iec61966-2-1",
                matrix: "bt709",
                scaler_matrix: "bt709",
            }),
            ColorSpace::DisplayP3 => Some(Self {
                primaries: "smpte432",
                transfer: "iec61966-2-1",
                matrix: "bt709",
                scaler_matrix: "bt709",
            }),
            ColorSpace::Rec2020 => Some(Self {
                primaries: "bt2020",
                transfer: "bt2020-10",
                matrix: "bt2020nc",
                scaler_matrix: "bt2020",
            }),
            ColorSpace::AcesCg => None,
        }
    }
}
