//! The export sheet: its options, the request, the time estimate and the file name.

use pleochroma_formats::native::design::portable_file_stem;

use super::{SIZE_PRESETS, SPP_PRESETS};
use crate::{
    render::{ExportColorSpace, ExportRequest},
    settings::RenderSettings,
};

/// The export sizes (long edge, px) the sheet offers under the settings' cap: the presets
/// at or below it, or the cap itself when it is below them all.
#[must_use]
pub fn size_options(cap_px: u32) -> Vec<u32> {
    options_under(&SIZE_PRESETS, cap_px)
}

/// The export sample counts the sheet offers under the settings' cap.
#[must_use]
pub fn spp_options(cap_spp: u32) -> Vec<u32> {
    options_under(&SPP_PRESETS, cap_spp)
}

fn options_under(presets: &[u32], cap: u32) -> Vec<u32> {
    let cap = cap.max(1);
    let options: Vec<u32> = presets.iter().copied().filter(|&p| p <= cap).collect();
    if options.is_empty() {
        vec![cap]
    } else {
        options
    }
}

/// The export color space the sheet's segmented control numbers (`0` sRGB, `1` Display P3).
#[must_use]
pub const fn color_space_from_index(index: i32) -> ExportColorSpace {
    if index == 1 {
        ExportColorSpace::DisplayP3
    } else {
        ExportColorSpace::Srgb
    }
}

/// The export request for the sheet's choices (indices past the end pick the last option;
/// the caps of `settings` bound both numbers).
#[must_use]
pub fn export_request(
    settings: &RenderSettings,
    size_index: usize,
    spp_index: usize,
    color_space: ExportColorSpace,
) -> ExportRequest {
    let sizes = size_options(settings.export_cap_px);
    let spps = spp_options(settings.export_cap_spp);
    let pick = |options: &[u32], index: usize| {
        options
            .get(index.min(options.len().saturating_sub(1)))
            .copied()
            .unwrap_or(1)
    };
    ExportRequest {
        long_edge_px: pick(&sizes, size_index).min(settings.export_cap_px.max(1)),
        spp: pick(&spps, spp_index).min(settings.export_cap_spp.max(1)),
        color_space,
    }
}

/// A measured time for one export size, scaled to other sizes (the cost is proportional to
/// the pixels times the samples).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExportEstimate {
    seconds: Option<f32>,
    long_edge_px: u32,
    spp: u32,
}

impl ExportEstimate {
    /// `seconds` (from `ExportJob::estimate_seconds`) for a job of `request`'s size.
    #[must_use]
    pub fn new(request: &ExportRequest, seconds: Option<f32>) -> Self {
        Self {
            seconds: seconds.filter(|s| s.is_finite() && *s >= 0.0),
            long_edge_px: request.long_edge_px.max(1),
            spp: request.spp.max(1),
        }
    }

    /// The estimate for `request`, if there is a measurement.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        reason = "an estimate in seconds does not need f64"
    )]
    pub fn for_request(&self, request: &ExportRequest) -> Option<f32> {
        let seconds = self.seconds?;
        let ratio = |a: u32, b: u32| f64::from(a.max(1)) / f64::from(b);
        let edge = ratio(request.long_edge_px, self.long_edge_px);
        let scale = edge * edge * ratio(request.spp, self.spp);
        Some((f64::from(seconds) * scale) as f32)
    }
}

/// The sentence under the export options.
#[must_use]
pub fn estimate_text(seconds: Option<f32>) -> String {
    match seconds {
        None => "Time estimate unavailable until the preview has run.".to_owned(),
        Some(s) if s < 10.0 => "Under 10 seconds.".to_owned(),
        Some(s) if s < 90.0 => format!("About {} seconds.", round_to_5(s)),
        Some(s) => {
            let minutes = (s / 60.0).round().max(2.0);
            format!("About {minutes:.0} minutes.")
        }
    }
}

/// `value` rounded to the nearest multiple of 5.
fn round_to_5(value: f32) -> f32 {
    (value / 5.0).round() * 5.0
}

/// A file size for the sheet: "850 KB", "1.4 MB".
#[must_use]
pub fn byte_size_text(bytes: usize) -> String {
    const KB: f64 = 1024.0;
    let value = bytes as f64;
    if value < KB {
        format!("{bytes} bytes")
    } else if value < KB * KB {
        format!("{:.0} KB", value / KB)
    } else {
        format!("{:.1} MB", value / (KB * KB))
    }
}

/// The file name an exported picture suggests: the design's title with characters a file
/// name cannot hold replaced by spaces, at most 60 characters, then `.png`.
///
/// The phone keeps blanks where the desktop writes `_`; [`portable_file_stem`] then only
/// marks a Windows device name (`CON`), for a picture shared to a computer.
#[must_use]
pub fn export_file_name(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '(' | ')') {
                c
            } else {
                ' '
            }
        })
        .collect();
    let words: Vec<&str> = cleaned.split_whitespace().collect();
    let joined = words.join(" ");
    let trimmed: String = joined.chars().take(60).collect();
    let stem = portable_file_stem(trimmed.trim().trim_matches('.').trim(), 60);
    if stem.is_empty() {
        "Pleochroma Render.png".to_owned()
    } else {
        format!("{stem}.png")
    }
}
