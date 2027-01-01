//! Azimuth conversion and the 57-facet (built as 74 half-spaces) Standard Round Brilliant
//! reference cut.

use std::f32::consts::PI;

use glam::Vec3;

use super::StandardGemCuts;
use crate::geometry::plane::GpuFacetPlane;

/// Facet-index range of the girdle band in [`StandardGemCuts::standard_round_brilliant`].
///
/// These are the 16 true girdle facets, pushed as step 5 of that function (see its
/// "5. 16 Girdle Facets" comment). The table, star, crown main and upper girdle break
/// facets (33 planes) come before them. A frosted-girdle variant can mark these indices
/// `optics::raytracer::FacetFinish::Frosted`. A test in `girdle` checks the range against
/// the planes.
pub const STANDARD_ROUND_BRILLIANT_GIRDLE_FACETS: std::ops::Range<usize> = 33..49;

impl StandardGemCuts {
    /// Converts an index-wheel position to an azimuth (radians about the vertical axis).
    ///
    /// `index` and `gear_index_offset` are in index-wheel tooth units, as used by
    /// [`pleochroma_formats::asc::AscTier::indices`] and
    /// [`pleochroma_formats::asc::AscSchedule::gear_index_offset`], not degrees:
    /// `phi = 2 pi (index + offset) / teeth`. The
    /// `.asc` format does not document this. Real files keep the offset within
    /// `[0, gear_teeth]`, which only a tooth-count unit explains.
    ///
    /// The offset is a plain additive offset on the index. It rotates the whole
    /// azimuth frame and never flips index growth, so existing scenes keep their handedness.
    /// In-range angles preserve the existing f32 mapping, including a full turn.
    ///
    /// `gear_teeth` must be the absolute tooth count (see
    /// [`pleochroma_formats::asc::AscSchedule::gear_teeth_abs`]). Invalid or
    /// imprecise inputs yield NaN. Use [`Self::try_index_to_azimuth`] for a typed error.
    #[must_use]
    pub fn index_to_azimuth(index: f32, gear_teeth: f32, gear_index_offset: f32) -> f32 {
        let gear = crate::cast::f32_to_u32(gear_teeth);
        if gear as f32 != gear_teeth
            || super::gear::validate_gear(gear).is_err()
            || index.abs() >= 8_388_608.0
            || gear_index_offset.abs() >= 8_388_608.0
        {
            return f32::NAN;
        }
        let total = index + gear_index_offset;
        if (0.0..=gear_teeth).contains(&total) {
            return 2.0 * PI * total / gear_teeth;
        }
        Self::try_index_to_azimuth(f64::from(index), gear, f64::from(gear_index_offset))
            .unwrap_or(f32::NAN)
    }

    /// Converts wide index and offset values after reducing each modulo the gear.
    ///
    /// # Errors
    ///
    /// Rejects an out-of-domain gear or a non-finite or imprecise tooth position.
    pub fn try_index_to_azimuth(
        index: f64,
        gear_teeth: u32,
        offset: f64,
    ) -> Result<f32, super::GearAngleError> {
        let tooth = super::gear::reduce_index(index, gear_teeth)?;
        let offset = super::gear::reduce_index(offset, gear_teeth)?;
        let gear = f64::from(gear_teeth);
        let turn = ((tooth + offset) % gear) / gear;
        Ok(crate::cast::f64_to_f32(std::f64::consts::TAU * turn))
    }

    /// Azimuth for a stored cutting schedule, shared by flat facets and dop frames.
    ///
    /// Compact expressions preserve the original f32 arithmetic when their
    /// residual has sufficient precision. Wider inputs are reduced before narrowing.
    ///
    /// # Errors
    ///
    /// Rejects an out-of-domain gear or a non-finite or imprecise tooth position.
    pub fn schedule_index_to_azimuth(
        index: f64,
        teeth: u32,
        offset: f64,
    ) -> Result<f32, super::GearAngleError> {
        use crate::cast::f64_to_f32;
        let periodic_index = super::gear::reduce_index(index, teeth)?;
        let periodic_offset = super::gear::reduce_index(offset, teeth)?;
        let gear = f64::from(teeth);
        let gear_f32 = teeth as f32;
        let sum = index + offset;
        let compact = f64_to_f32(index) + f64_to_f32(offset);
        let tolerance = f64::from(f32::EPSILON) * sum.abs();
        if index.abs() <= gear
            && offset.abs() <= gear
            && (f64::from(compact) - sum).abs() <= tolerance
        {
            return Ok(2.0 * PI * compact / gear_f32);
        }
        let periodic = (periodic_index + periodic_offset).rem_euclid(gear);
        let narrowed = f64_to_f32(periodic);
        if f64::from(narrowed) == periodic {
            return Ok(2.0 * PI * narrowed / gear_f32);
        }
        Ok(f64_to_f32(std::f64::consts::TAU * (periodic / gear)))
    }

    /// Generates exact 3D half-space planes for the 57-facet Standard Round Brilliant (SRB)
    /// cut with standard ideal proportions (crown height ~15% diameter, table ~56% width,
    /// pavilion depth ~43%).
    ///
    /// 57 is the conventional facet count; the cut is built as 74 half-spaces, the girdle
    /// as 16 planes and the culet as one.
    #[must_use]
    pub fn standard_round_brilliant() -> Vec<GpuFacetPlane> {
        let mut planes = Vec::with_capacity(74);
        let gear_teeth = 96.0f32;

        // 1. Crown Table Facet (Top flat facet at Y = +0.32)
        planes.push(GpuFacetPlane::new(Vec3::new(0.0, 1.0, 0.0), -0.32));

        // 2. 8 Crown Star Facets (15.0°, index 6, 18, 30, 42, 54, 66, 78, 90)
        let star_angle = 15.0f32.to_radians();
        for &g in &[6.0, 18.0, 30.0, 42.0, 54.0, 66.0, 78.0, 90.0] {
            let phi = Self::index_to_azimuth(g, gear_teeth, 0.0);
            let n = Vec3::new(
                star_angle.sin() * phi.cos(),
                star_angle.cos(),
                star_angle.sin() * phi.sin(),
            );
            planes.push(GpuFacetPlane::new(n, -0.45));
        }

        // 3. 8 Crown Kite / Main Facets (34.5°, index 96, 12, 24, 36, 48, 60, 72, 84)
        let crown_main_angle = 34.5f32.to_radians();
        for &g in &[0.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 84.0] {
            let phi = Self::index_to_azimuth(g, gear_teeth, 0.0);
            let n = Vec3::new(
                crown_main_angle.sin() * phi.cos(),
                crown_main_angle.cos(),
                crown_main_angle.sin() * phi.sin(),
            );
            planes.push(GpuFacetPlane::new(n, -0.59));
        }

        // 4. 16 Upper Girdle Break Facets (41.0°, index 95, 1, 11, 13, 23, 25, 35, 37, 47, 49, 59, 61, 71, 73, 83, 85)
        let upper_girdle_angle = 41.0f32.to_radians();
        for &g in &[
            95.0, 1.0, 11.0, 13.0, 23.0, 25.0, 35.0, 37.0, 47.0, 49.0, 59.0, 61.0, 71.0, 73.0,
            83.0, 85.0,
        ] {
            let phi = Self::index_to_azimuth(g, gear_teeth, 0.0);
            let n = Vec3::new(
                upper_girdle_angle.sin() * phi.cos(),
                upper_girdle_angle.cos(),
                upper_girdle_angle.sin() * phi.sin(),
            );
            planes.push(GpuFacetPlane::new(n, -0.67));
        }

        // 5. 16 Girdle Facets (90.0° vertical cylinder of radius 1.0)
        for i in 0..16 {
            let phi = 2.0 * PI * (i as f32) / 16.0;
            let n = Vec3::new(phi.cos(), 0.0, phi.sin());
            planes.push(GpuFacetPlane::new(n, -1.0));
        }

        // 6. 8 Pavilion Main Facets (-41.0°, index 96, 12, 24, 36, 48, 60, 72, 84)
        let pav_main_angle = 41.0f32.to_radians();
        for &g in &[0.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 84.0] {
            let phi = Self::index_to_azimuth(g, gear_teeth, 0.0);
            let n = Vec3::new(
                pav_main_angle.sin() * phi.cos(),
                -pav_main_angle.cos(),
                pav_main_angle.sin() * phi.sin(),
            );
            planes.push(GpuFacetPlane::new(n, -0.67));
        }

        // 7. 16 Lower Girdle Break Facets (-42.5°, index 95, 1, 11, 13, 23, 25, 35, 37, 47, 49, 59, 61, 71, 73, 83, 85)
        let lower_girdle_angle = 42.5f32.to_radians();
        for &g in &[
            95.0, 1.0, 11.0, 13.0, 23.0, 25.0, 35.0, 37.0, 47.0, 49.0, 59.0, 61.0, 71.0, 73.0,
            83.0, 85.0,
        ] {
            let phi = Self::index_to_azimuth(g, gear_teeth, 0.0);
            let n = Vec3::new(
                lower_girdle_angle.sin() * phi.cos(),
                -lower_girdle_angle.cos(),
                lower_girdle_angle.sin() * phi.sin(),
            );
            planes.push(GpuFacetPlane::new(n, -0.68));
        }

        // 8. Culet (Bottom point at Y = -0.88)
        planes.push(GpuFacetPlane::new(Vec3::new(0.0, -1.0, 0.0), -0.88));

        planes
    }
}
