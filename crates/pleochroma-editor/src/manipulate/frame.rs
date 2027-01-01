//! [`FacetFrame`]: the local axes of one facet.
//!
//! They are the normal, the angle tangent and the index tangent, built from the facet's
//! angle, wheel position and cheater offset the way the plane builder
//! (`StandardGemCuts::from_asc_schedule`, its `raw_asc_planes`) builds the plane, which the
//! facet map takes its planes from through `Design::planes_with_provenance`: the normal is
//! the plane builder's normal for the facet's wheel position and angle (to the bit when the
//! tier has no cheater offset), and both tangents turn with it.

use glam::Vec3;
use pleochroma::{
    cast::f64_to_f32,
    geometry::{cuts::StandardGemCuts, plane::tier_is_crown_side},
};
use pleochroma_cut_core::ConstraintTier;
use pleochroma_solid::facet_map::FacetMap;

/// `(theta, phi)` in radians: `theta = |angle|` narrowed to f32 first, and `phi` the azimuth of
/// wheel position `position` under the design's `gear_index_offset`, from the very function
/// the plane builder calls (`StandardGemCuts::from_asc_schedule`'s `raw_asc_planes` goes
/// through `StandardGemCuts::schedule_index_to_azimuth`), on the position and the offset
/// exactly as the design stores them, so the frame and the drawn plane agree to the bit also
/// where the sum passes a full turn. Where that function refuses the gear data, the plain
/// `2 pi position / teeth` azimuth is used.
fn theta_phi(angle_deg: f64, position: f64, gear_index_offset: f64, gear_teeth: u32) -> (f32, f32) {
    let teeth = gear_teeth.max(1);
    let gear = glam::UVec2::splat(teeth).as_vec2().x;
    let theta = f64_to_f32(angle_deg.abs()).to_radians();
    let phi = StandardGemCuts::schedule_index_to_azimuth(position, teeth, gear_index_offset)
        .unwrap_or_else(|_| 2.0 * std::f32::consts::PI * f64_to_f32(position) / gear);
    (theta, phi)
}

/// `(sin, cos)` of a facet's azimuth: the wheel azimuth `phi` for a tier with index-wheel
/// positions, and exactly `(1, 0)` for a tier with NONE -- `raw_asc_planes` gives such a
/// tier the normal `(0, +-cos t, sin t)`, which is `phi = pi/2` with an exact zero `x`
/// component rather than `cos(pi/2)`'s rounding residue -- then turned by the cheater offset
/// `cheater_rad` (positive toward higher index numbers, as the plane rotation does). The
/// normal and both tangents read this one azimuth, so they stay orthogonal.
fn sin_cos_azimuth(phi: f32, indexless: bool, cheater_rad: f32) -> (f32, f32) {
    let (sin, cos) = if indexless {
        (1.0, 0.0)
    } else {
        (phi.sin(), phi.cos())
    };
    if cheater_rad == 0.0 {
        return (sin, cos);
    }
    let (turn_sin, turn_cos) = (cheater_rad.sin(), cheater_rad.cos());
    (
        sin.mul_add(turn_cos, cos * turn_sin),
        cos.mul_add(turn_cos, -(sin * turn_sin)),
    )
}

/// The gear index offset as the wheel-position sum sees it: narrowed to `f32` and widened
/// back to `f64`, so adding it to a wheel position is exact in `f64` and the sum narrows to
/// `f32` as the plane builder's compact azimuth sum (`f32(index) + f32(offset)` in
/// `StandardGemCuts::schedule_index_to_azimuth`) does for a position that is exact in `f32`.
pub(super) fn offset_as_planes_see_it(gear_index_offset: f64) -> f64 {
    f64::from(f64_to_f32(gear_index_offset))
}

/// The outward unit normal of a facet at `angle_deg` on wheel position `position` of a
/// `gear_teeth` gear under `gear_index_offset`, for a tier with index-wheel positions and
/// no cheater offset, built as [`FacetFrame::from_tier_with_offset`] builds it: the offset
/// goes in exactly as the design stores it, so the normal is bit for bit the one
/// `StandardGemCuts::from_asc_schedule` builds from the same tier. A tier without an
/// index-wheel position is handled by [`FacetFrame::from_tier`].
pub(super) fn facet_normal(
    angle_deg: f64,
    position: f64,
    gear_index_offset: f64,
    gear_teeth: u32,
) -> Vec3 {
    facet_normal_with(
        angle_deg,
        (position, gear_index_offset),
        gear_teeth,
        false,
        0.0,
    )
}

/// [`facet_normal`] with the indexless special case and a cheater offset -- see
/// [`sin_cos_azimuth`].
fn facet_normal_with(
    angle_deg: f64,
    (position, gear_index_offset): (f64, f64),
    gear_teeth: u32,
    indexless: bool,
    cheater_rad: f32,
) -> Vec3 {
    let (theta, phi) = theta_phi(angle_deg, position, gear_index_offset, gear_teeth);
    let (sin_theta, cos_theta) = (theta.sin(), theta.cos());
    let (sin_phi, cos_phi) = sin_cos_azimuth(phi, indexless, cheater_rad);
    let normal = if tier_is_crown_side(angle_deg) {
        Vec3::new(sin_theta * cos_phi, cos_theta, sin_theta * sin_phi)
    } else {
        Vec3::new(sin_theta * cos_phi, -cos_theta, sin_theta * sin_phi)
    };
    normal.normalize()
}

/// One facet's local frame in world space (`+Y` toward the crown, index 0 toward `+X`,
/// `phi` growing toward `+Z`).
///
/// [`Self::normal`] is the normal the plane builder (`StandardGemCuts::from_asc_schedule`,
/// its `raw_asc_planes`) gives the facet's angle, wheel position and gear index offset,
/// bit for bit, turned by the cheater offset; the two tangents are its partial derivatives
/// at the same azimuth, so a screen-space drag along a tangent's projection maps to a
/// change of angle or of index and the three axes are orthogonal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FacetFrame {
    /// The facet's centroid (world space): where the handles are anchored.
    pub centroid: Vec3,
    /// The facet's outward unit normal.
    pub normal: Vec3,
    /// The tier's signed angle in degrees (negative is pavilion, `-0.0` the culet).
    pub angle_deg: f64,
    /// The facet's wheel position on the gear (a fraction of a tooth when the index is
    /// fractional): the position the design lists plus the gear index offset narrowed to
    /// `f32` and widened back.
    pub index_on_gear: f64,
    /// The gear's tooth count (at least 1).
    pub gear_teeth: u32,
    /// Whether the facet has no index-wheel position (a lone facet of a tier without
    /// indices, which the plane builder places at `phi = pi/2` exactly) -- see
    /// [`sin_cos_azimuth`].
    indexless: bool,
    /// The cheater offset in radians the facet is rotated by, `0.0` for none.
    cheater_rad: f32,
    /// The wheel position and the design's gear index offset the azimuth is made from, as the
    /// plane builder is given them (`index_on_gear` above is their sum).
    azimuth_source: (f64, f64),
}

impl FacetFrame {
    /// The frame of `tier`'s facet at `index_on_gear` on a `gear_teeth` gear, anchored
    /// at `centroid`, with no cheater offset. A tier with no index-wheel positions is
    /// placed at `phi = pi/2` exactly, as the plane builder does (`index_on_gear` is ignored
    /// for such a tier; the facet map reports `None` for it).
    #[must_use]
    pub fn from_tier(
        tier: &ConstraintTier,
        index_on_gear: f64,
        gear_teeth: u32,
        centroid: Vec3,
    ) -> Self {
        let index = (!tier.indices.is_empty()).then_some(index_on_gear);
        Self::build(tier, index, (0.0, 0.0), gear_teeth, centroid)
    }

    /// The one constructor: `index_on_gear` is the facet's exact wheel position, `None` for a
    /// facet without one (an indexless frame: no index handle, the plane builder's own
    /// azimuth); `cheater_offset_deg` turns the azimuth for the normal and both tangents
    /// alike.
    fn build(
        tier: &ConstraintTier,
        position: Option<f64>,
        (cheater_offset_deg, gear_index_offset): (f64, f64),
        gear_teeth: u32,
        centroid: Vec3,
    ) -> Self {
        let gear_teeth = gear_teeth.max(1);
        let indexless = position.is_none();
        let position = position.unwrap_or(0.0);
        let azimuth_source = (position, gear_index_offset);
        // The sum with the offset as the plane builder's f32 plane sees it.
        let index_on_gear = if indexless {
            0.0
        } else {
            position + offset_as_planes_see_it(gear_index_offset)
        };
        // Narrowed to f32 as the plane builder narrows its angles; a rotation of `0.0` is the
        // exact azimuth.
        let cheater_rad = f64_to_f32(cheater_offset_deg).to_radians();
        Self {
            centroid,
            normal: facet_normal_with(
                tier.angle_deg,
                azimuth_source,
                gear_teeth,
                indexless,
                cheater_rad,
            ),
            angle_deg: tier.angle_deg,
            index_on_gear,
            gear_teeth,
            indexless,
            cheater_rad,
            azimuth_source,
        }
    }

    /// The frame of the facet `facet_id` of `map`, the facet as it is drawn: at the wheel
    /// azimuth `StandardGemCuts::schedule_index_to_azimuth` gives the facet's wheel position
    /// and the design's gear index offset (the function `raw_asc_planes` calls), turned by
    /// the facet's own cheater offset ([`FacetMap::cheater_offset_deg`]), so [`Self::normal`]
    /// is the plane builder's normal for that facet and the angle and index tangents are
    /// those of the same azimuth.
    ///
    /// `gear_index_offset` is the offset in teeth exactly as the design stores it and goes
    /// into the azimuth as stored. A facet without a wheel position (the table, the culet, a
    /// tier without indices) gets an indexless frame: the index handle has nothing to turn,
    /// and the gear index offset is not applied, as the plane builder does not apply it.
    #[must_use]
    pub fn from_drawn_facet(
        tier: &ConstraintTier,
        map: &FacetMap,
        facet_id: usize,
        gear_index_offset: f64,
        gear_teeth: u32,
        centroid: Vec3,
    ) -> Self {
        Self::from_drawn(
            tier,
            map.index_on_gear(facet_id),
            map.cheater_offset_deg(facet_id),
            gear_index_offset,
            gear_teeth,
            centroid,
        )
    }

    /// [`Self::from_drawn_facet`] from the facet's own numbers: its exact wheel position
    /// (`None` for a facet without one) and its cheater offset in degrees.
    #[must_use]
    pub fn from_drawn(
        tier: &ConstraintTier,
        index_on_gear: Option<f64>,
        cheater_offset_deg: f64,
        gear_index_offset: f64,
        gear_teeth: u32,
        centroid: Vec3,
    ) -> Self {
        Self::build(
            tier,
            index_on_gear,
            (cheater_offset_deg, gear_index_offset),
            gear_teeth,
            centroid,
        )
    }

    /// [`Self::from_tier`] for a design whose index wheel has a gear index offset.
    ///
    /// The plane builder (`StandardGemCuts::from_asc_schedule`, its `raw_asc_planes`) puts
    /// a facet at the azimuth `StandardGemCuts::schedule_index_to_azimuth` gives the index
    /// and the design's gear index offset, so a frame built from the plain index would sit
    /// on a different facet than the one drawn whenever the offset is not zero.
    /// `gear_index_offset` is the offset in teeth exactly as the design stores it
    /// ([`pleochroma_cut_core::ScheduleMeta::gear_index_offset`], or a `DiagramLayout`'s
    /// own) and enters the azimuth as stored, so the normal is bit-identical to the plane
    /// builder's for every index, fractional ones included. The frame's `index_on_gear`
    /// reports the wheel position with the offset narrowed to `f32` and widened back
    /// added. A tier with no index-wheel positions ignores the offset, as the plane builder
    /// does.
    #[must_use]
    pub fn from_tier_with_offset(
        tier: &ConstraintTier,
        index_on_gear: f64,
        gear_index_offset: f64,
        gear_teeth: u32,
        centroid: Vec3,
    ) -> Self {
        let position = (!tier.indices.is_empty()).then_some(index_on_gear);
        Self::build(
            tier,
            position,
            (0.0, gear_index_offset),
            gear_teeth,
            centroid,
        )
    }

    /// Whether the tier has no index-wheel positions (its index handle turns nothing).
    #[must_use]
    pub const fn is_indexless(&self) -> bool {
        self.indexless
    }

    /// Whether turning the facet around the index wheel changes nothing: it has no
    /// index-wheel positions, or it lies on the axis (angle `0.0`, either signed zero: a
    /// table or a culet), which is the same plane at every index.
    #[must_use]
    pub const fn turns_nothing(&self) -> bool {
        self.indexless || self.angle_deg == 0.0
    }

    /// Whether the facet is on the crown side (a positive angle or `+0.0`).
    #[must_use]
    pub const fn is_crown(&self) -> bool {
        tier_is_crown_side(self.angle_deg)
    }

    /// `d normal / d theta` (`theta = |angle|` in radians): the direction the normal
    /// moves as the facet gets steeper. Crown: `(cos t cos p, -sin t, cos t sin p)`;
    /// pavilion: `(cos t cos p, sin t, cos t sin p)`. A unit vector.
    #[must_use]
    pub fn tangent_theta(&self) -> Vec3 {
        let (position, offset) = self.azimuth_source;
        let (theta, phi) = theta_phi(self.angle_deg, position, offset, self.gear_teeth);
        let (sin_theta, cos_theta) = (theta.sin(), theta.cos());
        let (sin_phi, cos_phi) = sin_cos_azimuth(phi, self.indexless, self.cheater_rad);
        let y = if self.is_crown() {
            -sin_theta
        } else {
            sin_theta
        };
        Vec3::new(cos_theta * cos_phi, y, cos_theta * sin_phi)
    }

    /// `d normal / d phi` direction: `(-sin p, 0, cos p)`, the way the facet's normal
    /// turns around the stone as the index grows. A unit vector.
    #[must_use]
    pub fn tangent_phi(&self) -> Vec3 {
        let (position, offset) = self.azimuth_source;
        let (_, phi) = theta_phi(self.angle_deg, position, offset, self.gear_teeth);
        let (sin_phi, cos_phi) = sin_cos_azimuth(phi, self.indexless, self.cheater_rad);
        Vec3::new(-sin_phi, 0.0, cos_phi)
    }
}
