//! The further curves of one axis of a sweep of all axes.

use super::{
    super::pose_batch::{PoseExtras, RatedPose},
    curve_181,
};

/// What an extras curve holds where there is no value: a pose without a sample, and for a
/// table curve also a stone without a table or a pose that meets no table cell.
///
/// No figure is negative, so this is never a measured zero. A chart leaves a gap and a mean
/// skips the point.
pub const NO_EXTRA_READING: f32 = -1.0;

/// Sixteen curves beside the three of [`AxisProfile`](super::AxisProfile), each indexed like
/// [`TILT_ANGLES_DEG`](super::super::profile::TILT_ANGLES_DEG), in percent.
///
/// They are read from the trace of the three curves, under the standard sky and head where
/// nothing else is said. Light figures are shares of the light on the cells, area figures
/// shares of the cells. A point without a value holds [`NO_EXTRA_READING`]. No score, filter
/// or verdict reads them.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AxisExtras {
    /// Glare: the light off the surface into the eye.
    #[serde(with = "curve_181")]
    pub glare_pct: [f32; 181],
    /// Head shadow: the light the viewer's head blocks.
    #[serde(with = "curve_181")]
    pub head_shadow_pct: [f32; 181],
    /// Leak: the light through the stone and out of its back.
    #[serde(with = "curve_181")]
    pub leak_pct: [f32; 181],
    /// Dark sky: the light out through the front toward the dark half of the sky.
    #[serde(with = "curve_181")]
    pub dark_sky_pct: [f32; 181],
    /// Unresolved: the light not followed further.
    #[serde(with = "curve_181")]
    pub unresolved_pct: [f32; 181],
    /// Brilliance with no head.
    #[serde(with = "curve_181")]
    pub open_brilliance_pct: [f32; 181],
    /// Brilliance when the viewer walks around the stone instead of rocking it.
    #[serde(with = "curve_181")]
    pub other_brilliance_pct: [f32; 181],
    /// Windowing of that second motion.
    #[serde(with = "curve_181")]
    pub other_windowing_pct: [f32; 181],
    /// Extinction of that second motion.
    #[serde(with = "curve_181")]
    pub other_extinction_pct: [f32; 181],
    /// Brightness under the even dome with a hard head of 10 degrees.
    #[serde(with = "curve_181")]
    pub even_brightness_pct: [f32; 181],
    /// Brightness under the fading dome with a hard head of 10 degrees.
    #[serde(with = "curve_181")]
    pub fading_brightness_pct: [f32; 181],
    /// Brilliance of the table cells.
    #[serde(with = "curve_181")]
    pub table_brilliance_pct: [f32; 181],
    /// Windowing of the table cells.
    #[serde(with = "curve_181")]
    pub table_windowing_pct: [f32; 181],
    /// Head shadow of the table cells.
    #[serde(with = "curve_181")]
    pub table_head_shadow_pct: [f32; 181],
    /// Brightness of the table cells under the even dome with a hard head of 10 degrees.
    #[serde(with = "curve_181")]
    pub even_table_brightness_pct: [f32; 181],
    /// Brightness of the table cells under the fading dome with a hard head of 10 degrees.
    #[serde(with = "curve_181")]
    pub fading_table_brightness_pct: [f32; 181],
}

impl AxisExtras {
    /// The curves of one axis from its poses, indexed by tilt.
    pub(super) fn from_poses(poses: &[RatedPose; 181]) -> Self {
        let curve = |figure: fn(&PoseExtras) -> f32| -> [f32; 181] {
            std::array::from_fn(|slot| figure(&poses[slot].extras))
        };
        Self {
            glare_pct: curve(|pose| pose.glare),
            head_shadow_pct: curve(|pose| pose.head_shadow),
            leak_pct: curve(|pose| pose.leak),
            dark_sky_pct: curve(|pose| pose.dark_sky),
            unresolved_pct: curve(|pose| pose.unresolved),
            open_brilliance_pct: curve(|pose| pose.open_brilliance),
            other_brilliance_pct: curve(|pose| pose.other_brilliance),
            other_windowing_pct: curve(|pose| pose.other_windowing),
            other_extinction_pct: curve(|pose| pose.other_extinction),
            even_brightness_pct: curve(|pose| pose.even_brightness),
            fading_brightness_pct: curve(|pose| pose.fading_brightness),
            table_brilliance_pct: curve(|pose| pose.table_brilliance),
            table_windowing_pct: curve(|pose| pose.table_windowing),
            table_head_shadow_pct: curve(|pose| pose.table_head_shadow),
            even_table_brightness_pct: curve(|pose| pose.even_table_brightness),
            fading_table_brightness_pct: curve(|pose| pose.fading_table_brightness),
        }
    }
}
