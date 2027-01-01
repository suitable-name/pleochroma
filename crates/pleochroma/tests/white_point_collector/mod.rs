//! The one collector of the white-point neutrality checks: which regions are asserted, which
//! seeds a view renders with, and the report written under a root the caller supplies.

use super::{View, chromaticity, is_within};
use glam::Vec3;
use pleochroma::optics::raytracer::{LightingPreset, hash_u32};
use std::{fmt::Write as _, path::Path};

/// The render seed salt of one preset and view: the preset's index and the view's own
/// `seed_salt`. The view's name plays no part, so two views of equally long names still draw
/// their own seeds.
pub const fn render_salt(preset: LightingPreset, view: View) -> u32 {
    hash_u32(0x9E37_79B9 ^ preset.index().cast_unsigned() ^ hash_u32(view.seed_salt))
}

/// The mean pre-tone-map XYZ of the two regions of one render.
#[derive(Clone, Copy)]
pub struct Measurement {
    pub stone: Vec3,
    pub backdrop: Vec3,
    pub stone_pixels: usize,
    pub backdrop_pixels: usize,
}

/// One neutrality check: its report name and tolerances. The backdrop is only asserted when
/// `backdrop_tolerance` is `Some`.
#[derive(Clone, Copy)]
pub struct Collector {
    pub name: &'static str,
    pub stone_tolerance: f32,
    pub backdrop_tolerance: Option<f32>,
}

/// The stone of the direct sun is printed but not asserted: a polished stone sees the sun only
/// through a few facet flashes, so at this sample count its chromaticity is Monte-Carlo noise,
/// not bias. The equal-weight property is pinned by
/// `a_ray_into_the_sun_has_every_channel_at_equal_weight`. The backdrop is asserted.
fn stone_is_asserted(preset: LightingPreset) -> bool {
    preset != LightingPreset::DaylightSun
}

impl Collector {
    /// Measures every white-light preset in both views through `measure`, writes one line per
    /// preset and view to `root/<name>.txt` and returns one failure line per asserted region
    /// whose chromaticity is off D65. The ultraviolet presets and `Aset`, the false-color
    /// contrast view, are not measured.
    ///
    /// # Errors
    ///
    /// The error of creating `root` or writing the report.
    pub fn failures(
        self,
        root: &Path,
        views: [View; 2],
        mut measure: impl FnMut(LightingPreset, View) -> Measurement,
    ) -> std::io::Result<Vec<String>> {
        let mut failures = Vec::new();
        let mut report = String::new();
        for preset in LightingPreset::ALL {
            if preset.is_uv_lamp() || preset == LightingPreset::Aset {
                continue;
            }
            for view in views {
                let found = measure(preset, view);
                let (sx, sy) = chromaticity(found.stone);
                let (bx, by) = chromaticity(found.backdrop);
                let line = format!(
                    "{}\t{}\t{}\tstone ({sx:.4}, {sy:.4}, Y {:.4}, n {})\tbackdrop ({bx:.4}, {by:.4}, Y {:.4}, n {})",
                    preset.label(),
                    view.name,
                    render_salt(preset, view),
                    found.stone.y,
                    found.stone_pixels,
                    found.backdrop.y,
                    found.backdrop_pixels,
                );
                println!("{line}");
                writeln!(report, "{line}").map_err(std::io::Error::other)?;
                if stone_is_asserted(preset) && !is_within(found.stone, self.stone_tolerance) {
                    failures.push(format!(
                        "{} {} stone ({sx:.4}, {sy:.4})",
                        preset.label(),
                        view.name
                    ));
                }
                if let Some(tolerance) = self.backdrop_tolerance
                    && !is_within(found.backdrop, tolerance)
                {
                    failures.push(format!(
                        "{} {} backdrop ({bx:.4}, {by:.4})",
                        preset.label(),
                        view.name
                    ));
                }
            }
        }
        std::fs::create_dir_all(root)?;
        std::fs::write(root.join(format!("{}.txt", self.name)), report)?;
        Ok(failures)
    }
}
