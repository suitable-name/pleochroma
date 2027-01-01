//! Camera/ray generation.
//!
//! The pinhole [`Camera`] model plus the [`Ray`] and [`HitRecord`] primitives every
//! intersection routine in this module tree operates on, and [`FacetFinish`] (a
//! facet's surface finish, looked up per-hit alongside its [`HitRecord::facet_idx`]).

use glam::Vec3;

/// A ray with an origin and a direction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ray {
    /// Ray origin.
    pub origin: Vec3,
    /// Ray direction.
    pub dir: Vec3,
}

/// The hit of a ray against a faceted solid: the entry, or the exit of a ray that starts inside.
#[derive(Clone, Copy, Debug)]
pub struct HitRecord {
    /// Ray parameter of the hit.
    pub t: f32,
    /// Outward normal of the hit facet.
    pub normal: Vec3,
    /// Index of the hit facet in the plane slice.
    pub facet_idx: usize,
}

/// A facet's surface finish, looked up per hit via `HitRecord::facet_idx` in a slice
/// parallel to the facet planes.
///
/// It is a separate slice rather than a field on `GpuFacetPlane`, so that struct's byte
/// layout and the GPU intersection kernel stay unchanged. See `surface::ground::apply_ground_bounce`
/// for what `Frosted` models on the CPU, and `trace_spectral_ray_with_finish` for why it has its
/// own entry point.
///
/// The GPU kernels handle `Frosted` too, through the ground arm (`ground_sample` with
/// `nee_contribution_ground`), not through a Lambertian bounce.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FacetFinish {
    /// A smooth optical interface: specular Dirac-delta Fresnel. Scenes that call the
    /// unmodified `trace_spectral_ray` are all `Polished`.
    #[default]
    Polished,
    /// A ground/lapped ("bruted") surface: diffusely scattering rather than mirror-like.
    Frosted,
}

/// The vertical field of view, in degrees, every renderer front end builds its
/// [`Camera`] with.
///
/// The CPU tracer, the GPU megakernel's camera uniform, the rasterised Solid view and
/// its orbit "Fit" distance must all agree on it, or the fitted pose would not match
/// what ends up on screen.
pub const DEFAULT_FOV_DEG: f32 = 42.0;

/// The pitch of the table-up view, the pole of the orbit camera.
pub const FACE_UP_PITCH: f32 = std::f32::consts::FRAC_PI_2;

/// How far from [`FACE_UP_PITCH`], in degrees, a view still counts as table-up.
pub const TABLE_UP_TOLERANCE_DEG: f32 = 0.5;

/// Whether a camera pitch (radians) is that of the table-up view.
///
/// True within [`TABLE_UP_TOLERANCE_DEG`] of [`FACE_UP_PITCH`], whatever the yaw: a turn about
/// the line of sight changes no light. The pole below the stone is not table-up.
#[must_use]
pub const fn is_table_up(pitch: f32) -> bool {
    let tolerance = TABLE_UP_TOLERANCE_DEG.to_radians();
    pitch >= FACE_UP_PITCH - tolerance && pitch <= FACE_UP_PITCH + tolerance
}

/// An orbit camera pose: `yaw` and `pitch` in radians, `distance` in scene units.
///
/// The three arguments [`Camera::new`] takes before the field of view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrbitPose {
    /// Azimuth around the vertical axis, in radians.
    pub yaw: f32,
    /// Elevation above the horizon, in radians.
    pub pitch: f32,
    /// Distance from the orbit centre, in scene units.
    pub distance: f32,
}

/// The pose a fresh session and every "Reset" camera action start from.
///
/// Yaw 0.60 (about 35 degrees azimuth), pitch 0.45 (about 26 degrees elevation, showing
/// crown, table and pavilion sparkle in 3D) and distance 2.4.
pub const DEFAULT_POSE: OrbitPose = OrbitPose {
    yaw: 0.60,
    pitch: 0.45,
    distance: 2.4,
};

/// The largest pan component (in image half-heights) a renderer accepts; the viewport clamps far
/// tighter (to the visible picture), this only bounds what a peer may send.
pub const MAX_CAMERA_PAN: f32 = 4.0;

/// The argument [`Camera::new`] refused.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CameraError {
    /// The yaw or the pitch is not finite.
    Angle,
    /// The distance is not finite or not greater than zero; holds the refused value.
    Distance(f32),
    /// The field of view is not finite, not inside `(0, 180)` degrees, or so narrow that its
    /// projection scale rounds to zero; holds the refused value.
    FieldOfView(f32),
}

impl std::fmt::Display for CameraError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Angle => write!(f, "camera yaw and pitch must be finite"),
            Self::Distance(d) => {
                write!(f, "camera distance must be finite and positive, got {d}")
            }
            Self::FieldOfView(v) => write!(
                f,
                "camera field of view must be between 0 and 180 degrees and give a nonzero \
                 projection scale, got {v}"
            ),
        }
    }
}

impl std::error::Error for CameraError {}

/// Orbit pinhole camera looking at the origin.
pub struct Camera {
    /// Eye position.
    pub origin: Vec3,
    /// Unit viewing direction.
    pub forward: Vec3,
    /// Unit right vector of the image plane.
    pub right: Vec3,
    /// Unit up vector of the image plane.
    pub up: Vec3,
    /// Tangent of the half field of view.
    pub fov_tan: f32,
}

/// The eye position and the unit `(forward, right, up)` frame of an orbit view at `yaw` and
/// `pitch` (radians) and `distance` from the origin, returned as `(origin, forward, right, up)`.
///
/// It builds no camera and checks nothing: a non-finite angle gives a non-finite frame, and the
/// frame does not depend on the distance beyond rounding (any positive distance looks at the
/// origin along the same direction).
#[must_use]
pub(crate) fn view_frame(yaw: f32, pitch: f32, distance: f32) -> (Vec3, Vec3, Vec3, Vec3) {
    let cos_p = pitch.cos();
    let sin_p = pitch.sin();
    let cos_y = yaw.cos();
    let sin_y = yaw.sin();

    // 3D camera position orbiting origin (0, 0, 0)
    let origin = Vec3::new(
        distance * cos_p * sin_y,
        distance * sin_p,
        distance * cos_p * cos_y,
    );

    // A distance so small or so large that the squared length of `origin` is zero, subnormal
    // (only a few bits of precision are left, so the quotient is not unit length) or infinite
    // cannot be normalized; the unit direction of the same angles is the frame then.
    let forward = if origin.length_squared().is_normal() {
        (-origin).normalize()
    } else {
        Vec3::new(-cos_p * sin_y, -sin_p, -cos_p * cos_y).normalize()
    };
    // Past +/-90 deg of pitch the camera is over the pole, so `world_up` flips to `-Y`
    // to keep `right = (cos_yaw, 0, -sin_yaw)` continuous and the image unmirrored.
    // Exactly at either pole the cross product degenerates; `right` then follows the yaw
    // circle's tangent `(cos_yaw, 0, -sin_yaw)`, the same vector both sides of the pole
    // give, so the Top and Bottom views turn with yaw like every other view and an orbit
    // crosses either pole without a half turn of the image.
    let right = if cos_p.abs() < 1e-4 {
        Vec3::new(cos_y, 0.0, -sin_y)
    } else {
        let world_up = if cos_p < 0.0 { Vec3::NEG_Y } else { Vec3::Y };
        forward.cross(world_up).normalize()
    };
    let up = right.cross(forward).normalize();
    (origin, forward, right, up)
}

/// Whether `fov_tan` can project an image: finite and greater than zero.
///
/// The one rule for [`Camera::new`] and for everything that admits a camera.
pub(crate) const fn is_projection_scale(fov_tan: f32) -> bool {
    fov_tan.is_finite() && fov_tan > 0.0
}

/// The length of `v` without the overflow of squaring: scaled by its largest component first,
/// so `1e20` does not overflow to infinity and `1e-30` does not underflow to 0.
fn scale_safe_length(v: Vec3) -> f32 {
    let largest = v.abs().max_element();
    if largest == 0.0 || !largest.is_finite() {
        return largest;
    }
    // Where the squares stay normal `f32` numbers the plain length is exact to the last bit, and
    // every ordinary camera keeps the bits it always had.
    if (1e-15..=1e18).contains(&largest) {
        return v.length();
    }
    largest * (v / largest).length()
}

impl Camera {
    /// Builds an orbit camera from yaw and pitch in radians, distance in scene units and
    /// vertical field of view in degrees.
    ///
    /// The arguments are checked in this order and the first failure is returned:
    /// `yaw` and `pitch` must be finite ([`CameraError::Angle`]), `distance` finite and
    /// greater than zero ([`CameraError::Distance`]), and `fov_deg` finite, inside `(0, 180)`
    /// and with a half-angle tangent that is finite and above zero in `f32`
    /// ([`CameraError::FieldOfView`]). Every accepted camera has a finite orthonormal basis
    /// and a usable projection scale.
    ///
    /// # Errors
    ///
    /// Returns the [`CameraError`] of the first refused argument.
    pub fn new(yaw: f32, pitch: f32, distance: f32, fov_deg: f32) -> Result<Self, CameraError> {
        if !(yaw.is_finite() && pitch.is_finite()) {
            return Err(CameraError::Angle);
        }
        if !(distance.is_finite() && distance > 0.0) {
            return Err(CameraError::Distance(distance));
        }
        let fov_tan = (fov_deg.to_radians() * 0.5).tan();
        // A `NaN` field of view fails both comparisons.
        if !(fov_deg > 0.0 && fov_deg < 180.0 && is_projection_scale(fov_tan)) {
            return Err(CameraError::FieldOfView(fov_deg));
        }
        let (origin, forward, right, up) = view_frame(yaw, pitch, distance);

        Ok(Self {
            origin,
            forward,
            right,
            up,
            fov_tan,
        })
    }

    /// Rotates the image plane clockwise without changing the viewing direction,
    /// eye position, distance or field of view. Zero keeps the original basis exact.
    #[must_use]
    pub fn with_roll(mut self, radians: f32) -> Self {
        if radians != 0.0 {
            let (sin, cos) = radians.sin_cos();
            let right = self.right * cos + self.up * sin;
            self.up = self.up * cos - self.right * sin;
            self.right = right;
        }
        self
    }

    /// Moves the eye parallel to the image plane so the orbit centre appears at `pan` (image
    /// half-heights, x right, y up, in the picture's axes). `[0.0, 0.0]` keeps the camera
    /// exact. Apply after [`Camera::with_roll`]. A component beyond [`MAX_CAMERA_PAN`] is clamped
    /// to it and a non-finite one counts as zero.
    #[must_use]
    pub fn with_pan(mut self, pan: [f32; 2]) -> Self {
        let pan = pan.map(|p| {
            if p.is_finite() {
                p.clamp(-MAX_CAMERA_PAN, MAX_CAMERA_PAN)
            } else {
                0.0
            }
        });
        if pan[0] != 0.0 || pan[1] != 0.0 {
            let scale = scale_safe_length(self.origin) * self.fov_tan;
            let moved = self.origin - (self.right * pan[0] + self.up * pan[1]) * scale;
            // A pan the eye position cannot represent (an eye distance near `f32::MAX`) is not
            // applied: the camera never stores a non-finite origin.
            if moved.is_finite() {
                self.origin = moved;
            }
        }
        self
    }

    /// Generates the primary ray through a (jittered) pixel position.
    #[must_use]
    pub fn generate_ray(
        &self,
        screen_x: f32,
        screen_y: f32,
        width: f32,
        height: f32,
        jitter_x: f32,
        jitter_y: f32,
    ) -> Ray {
        let aspect = width / height;
        let u = ((screen_x + jitter_x) / width - 0.5) * 2.0 * aspect * self.fov_tan;
        let v = (0.5 - (screen_y + jitter_y) / height) * 2.0 * self.fov_tan;
        let dir = (self.forward + self.right * u + self.up * v).normalize();

        Ray {
            origin: self.origin,
            dir,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Camera, CameraError, FACE_UP_PITCH, TABLE_UP_TOLERANCE_DEG, is_table_up};
    use glam::Vec3;
    use std::f32::consts::FRAC_PI_2;

    /// Fails when the tolerance is not half a degree, excludes its own edge, or takes
    /// the pole below the stone for table-up.
    #[test]
    fn a_pitch_within_half_a_degree_of_the_pole_is_table_up() {
        let below = |deg: f32| FACE_UP_PITCH - deg.to_radians();
        assert!(is_table_up(FACE_UP_PITCH));
        assert!(is_table_up(below(0.3)));
        assert!(
            is_table_up(below(TABLE_UP_TOLERANCE_DEG)),
            "the edge itself"
        );
        assert!(!is_table_up(below(0.6)));
        assert!(!is_table_up(below(1.0)));
        assert!(!is_table_up(-FACE_UP_PITCH));
        assert!(!is_table_up(f32::NAN));
    }

    /// A 2:1 image with `fov_tan = 0.5` maps the centre pixel to `forward` and the corners to
    /// `forward +- 2 fov_tan right +- fov_tan up` (the half height is `fov_tan`, the half
    /// width `aspect * fov_tan`), every number exactly representable, compared bit for bit.
    #[test]
    fn generate_ray_maps_the_centre_and_corner_pixels_to_the_hand_computed_directions() {
        let camera = Camera {
            origin: Vec3::new(0.0, 0.0, 5.0),
            forward: Vec3::NEG_Z,
            right: Vec3::X,
            up: Vec3::Y,
            fov_tan: 0.5,
        };
        let bits = |v: Vec3| v.to_array().map(f32::to_bits);
        let cases = [
            // (screen x, screen y, jitter x, jitter y, unnormalised direction)
            (100.0, 50.0, 0.0, 0.0, Vec3::NEG_Z),
            (99.5, 49.5, 0.5, 0.5, Vec3::NEG_Z),
            (0.0, 0.0, 0.0, 0.0, Vec3::new(-1.0, 0.5, -1.0)),
            (200.0, 0.0, 0.0, 0.0, Vec3::new(1.0, 0.5, -1.0)),
            (0.0, 100.0, 0.0, 0.0, Vec3::new(-1.0, -0.5, -1.0)),
            (200.0, 100.0, 0.0, 0.0, Vec3::new(1.0, -0.5, -1.0)),
        ];
        for (x, y, jx, jy, raw) in cases {
            let ray = camera.generate_ray(x, y, 200.0, 100.0, jx, jy);
            assert_eq!(bits(ray.origin), bits(camera.origin));
            assert_eq!(
                bits(ray.dir),
                bits(raw.normalize()),
                "pixel ({x}, {y}) jitter ({jx}, {jy})"
            );
        }
    }

    #[test]
    fn image_roll_preserves_every_view_direction_and_zoom_including_the_poles() {
        for (yaw, pitch) in [
            (0.0, 0.0),
            (0.0, FRAC_PI_2),
            (0.0, -FRAC_PI_2),
            (-FRAC_PI_2, 0.0),
            (FRAC_PI_2, 0.0),
            (0.6, 0.45),
        ] {
            let original =
                Camera::new(yaw, pitch, 3.7, 42.0).expect("a fixed pose is a valid camera");
            let turned = Camera::new(yaw, pitch, 3.7, 42.0)
                .expect("a fixed pose is a valid camera")
                .with_roll(FRAC_PI_2);
            assert_eq!(turned.origin, original.origin);
            assert_eq!(turned.forward, original.forward);
            assert_eq!(turned.fov_tan, original.fov_tan);
            assert!(turned.right.abs_diff_eq(original.up, 1e-6));
            assert!(turned.up.abs_diff_eq(-original.right, 1e-6));
            let restored = Camera::new(yaw, pitch, 3.7, 42.0)
                .expect("a fixed pose is a valid camera")
                .with_roll(4.0 * FRAC_PI_2);
            assert!(restored.right.abs_diff_eq(original.right, 1e-6));
            assert!(restored.up.abs_diff_eq(original.up, 1e-6));
        }
    }

    const POSES: [(f32, f32, f32); 5] = [
        (0.6, 0.45, 2.4),
        (-1.2, 0.3, 3.7),
        (0.0, FRAC_PI_2, 2.4),
        (0.7, -FRAC_PI_2, 5.0),
        (2.0, -0.8, 1.5),
    ];

    #[test]
    fn zero_pan_leaves_the_camera_bit_identical() {
        for (yaw, pitch, distance) in POSES {
            let a = Camera::new(yaw, pitch, distance, 42.0)
                .expect("a fixed pose is a valid camera")
                .with_roll(0.3);
            let b = Camera::new(yaw, pitch, distance, 42.0)
                .expect("a fixed pose is a valid camera")
                .with_roll(0.3)
                .with_pan([0.0, 0.0]);
            assert_eq!(a.origin, b.origin);
            assert_eq!(a.forward, b.forward);
            assert_eq!(a.right, b.right);
            assert_eq!(a.up, b.up);
            assert_eq!(a.fov_tan, b.fov_tan);
        }
    }

    /// The orbit centre projects to the picture coordinates `pan`, and the basis and field of
    /// view never change.
    #[test]
    fn pan_puts_the_orbit_centre_at_the_pan_position() {
        let pan = [0.4, -0.25];
        for (yaw, pitch, distance) in POSES {
            for roll in [0.0, 0.9] {
                let base = Camera::new(yaw, pitch, distance, 42.0)
                    .expect("a fixed pose is a valid camera")
                    .with_roll(roll);
                let panned = Camera::new(yaw, pitch, distance, 42.0)
                    .expect("a fixed pose is a valid camera")
                    .with_roll(roll)
                    .with_pan(pan);
                assert_eq!(panned.forward, base.forward);
                assert_eq!(panned.right, base.right);
                assert_eq!(panned.up, base.up);
                assert_eq!(panned.fov_tan, base.fov_tan);
                let to_centre = -panned.origin;
                let depth = to_centre.dot(panned.forward);
                let x = to_centre.dot(panned.right) / depth / panned.fov_tan;
                let y = to_centre.dot(panned.up) / depth / panned.fov_tan;
                assert!((x - pan[0]).abs() < 1e-4, "x {x} for {yaw} {pitch}");
                assert!((y - pan[1]).abs() < 1e-4, "y {y} for {yaw} {pitch}");
            }
        }
    }

    #[test]
    fn pan_keeps_the_centre_at_the_same_place_for_another_distance() {
        let pan = [-0.6, 0.5];
        for distance in [1.5_f32, 2.4, 6.0] {
            let c = Camera::new(0.6, 0.45, distance, 42.0)
                .expect("a fixed pose is a valid camera")
                .with_pan(pan);
            let to_centre = -c.origin;
            let depth = to_centre.dot(c.forward);
            assert!((to_centre.dot(c.right) / depth / c.fov_tan - pan[0]).abs() < 1e-4);
            assert!((to_centre.dot(c.up) / depth / c.fov_tan - pan[1]).abs() < 1e-4);
        }
    }

    /// A pan beyond `MAX_CAMERA_PAN` is clamped to it and a non-finite component counts as
    /// zero, so a peer cannot move the eye to infinity or make the basis `NaN`.
    #[test]
    fn pan_is_clamped_and_non_finite_pan_counts_as_zero() {
        let base = Camera::new(0.6, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
        let clamped = Camera::new(0.6, 0.45, 2.4, 42.0)
            .expect("a fixed pose is a valid camera")
            .with_pan([1.0e9, -1.0e9]);
        let at_max = Camera::new(0.6, 0.45, 2.4, 42.0)
            .expect("a fixed pose is a valid camera")
            .with_pan([super::MAX_CAMERA_PAN, -super::MAX_CAMERA_PAN]);
        assert_eq!(clamped.origin, at_max.origin);
        assert!(clamped.origin.is_finite());
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let camera = Camera::new(0.6, 0.45, 2.4, 42.0)
                .expect("a fixed pose is a valid camera")
                .with_pan([bad, bad]);
            assert_eq!(camera.origin, base.origin, "pan {bad}");
        }
    }

    /// The view exactly at the bottom pole is the limit of the view just beside it, so
    /// an orbit that starts on the Bottom preset does not turn the image by a half turn. At
    /// the pole and beside it `right` is `(cos yaw, 0, -sin yaw)` and `up` is
    /// `(sin yaw, 0, cos yaw)` (`+X` and `+Z` at yaw 0).
    #[test]
    fn the_bottom_pole_view_is_continuous_with_the_view_beside_it() {
        for yaw in [0.0_f32, 0.7, -2.0, 3.0] {
            let at_pole =
                Camera::new(yaw, -FRAC_PI_2, 2.4, 42.0).expect("a fixed pose is a valid camera");
            // Above the 1e-4 degenerate branch, so this takes the cross-product branch; `up.y`
            // is `cos(pitch)`, about 1e-3 here.
            let beside = Camera::new(yaw, -FRAC_PI_2 + 1e-3, 2.4, 42.0)
                .expect("a fixed pose is a valid camera");
            assert!(
                at_pole.right.abs_diff_eq(beside.right, 1e-3),
                "yaw {yaw}: {:?} vs {:?}",
                at_pole.right,
                beside.right
            );
            assert!(
                at_pole.up.abs_diff_eq(beside.up, 1e-2),
                "yaw {yaw}: {:?} vs {:?}",
                at_pole.up,
                beside.up
            );
        }
        let bottom =
            Camera::new(0.0, -FRAC_PI_2, 2.4, 42.0).expect("a fixed pose is a valid camera");
        assert!(
            bottom.right.abs_diff_eq(glam::Vec3::X, 1e-6),
            "{:?}",
            bottom.right
        );
        assert!(
            bottom.up.abs_diff_eq(glam::Vec3::Z, 1e-6),
            "{:?}",
            bottom.up
        );
    }

    /// A free orbit crosses the pole without the image mirroring: `right` on either
    /// side of +90 deg agrees, and the far side's `forward` still looks at the origin.
    #[test]
    fn right_vector_is_continuous_through_the_pole() {
        let yaw = 0.7;
        let before =
            Camera::new(yaw, FRAC_PI_2 - 0.01, 2.4, 42.0).expect("a fixed pose is a valid camera");
        let after =
            Camera::new(yaw, FRAC_PI_2 + 0.01, 2.4, 42.0).expect("a fixed pose is a valid camera");
        assert!(
            (before.right - after.right).length() < 1e-3,
            "right flipped through the pole: {:?} vs {:?}",
            before.right,
            after.right
        );
        assert!((after.forward + after.origin.normalize()).length() < 1e-6);
        assert!((after.up.dot(after.forward)).abs() < 1e-6);
    }

    /// Exactly at the pole the picture turns with the yaw (a quarter turn of yaw is a
    /// quarter turn of the image), matches the view just short of the pole, and keeps the
    /// yaw-0 orientation of the top view.
    #[test]
    fn the_pole_views_turn_with_the_yaw() {
        for pitch in [FRAC_PI_2, -FRAC_PI_2] {
            let base = Camera::new(0.0, pitch, 2.4, 42.0).expect("a fixed pose is a valid camera");
            assert!(
                base.right.abs_diff_eq(glam::Vec3::X, 1e-6),
                "{:?}",
                base.right
            );
            let turned =
                Camera::new(FRAC_PI_2, pitch, 2.4, 42.0).expect("a fixed pose is a valid camera");
            assert!(
                turned.right.dot(base.right).abs() < 1e-6,
                "a quarter turn of yaw"
            );
            assert!(turned.forward.abs_diff_eq(base.forward, 1e-6));
            assert!((turned.right.dot(turned.forward)).abs() < 1e-6);
            assert!((turned.up.dot(turned.forward)).abs() < 1e-6);
        }
        let yaw = 0.7;
        let at_pole =
            Camera::new(yaw, FRAC_PI_2, 2.4, 42.0).expect("a fixed pose is a valid camera");
        let near_pole =
            Camera::new(yaw, FRAC_PI_2 - 0.01, 2.4, 42.0).expect("a fixed pose is a valid camera");
        assert!((at_pole.right - near_pole.right).length() < 1e-3);
    }

    /// A zero or non-finite distance, a non-finite yaw or pitch and a field of view
    /// outside `(0, 180)` are refused with the matching error, and the extremes that are still
    /// valid give a camera whose whole basis is finite.
    #[test]
    fn a_camera_refuses_a_zero_or_non_finite_distance_angle_or_field_of_view() {
        for distance in [0.0, -0.0, -1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            match Camera::new(0.6, 0.45, distance, 42.0) {
                Err(CameraError::Distance(d)) => assert_eq!(d.to_bits(), distance.to_bits()),
                other => panic!("distance {distance}: {:?}", other.map(|_| ())),
            }
        }
        for bad in [f32::NAN, f32::INFINITY] {
            assert!(matches!(
                Camera::new(bad, 0.45, 2.4, 42.0),
                Err(CameraError::Angle)
            ));
            assert!(matches!(
                Camera::new(0.6, bad, 2.4, 42.0),
                Err(CameraError::Angle)
            ));
        }
        for fov in [0.0, -10.0, 180.0, 200.0, f32::NAN, f32::INFINITY] {
            assert!(
                matches!(
                    Camera::new(0.6, 0.45, 2.4, fov),
                    Err(CameraError::FieldOfView(_))
                ),
                "field of view {fov}"
            );
        }
        for (distance, fov) in [
            (f32::MIN_POSITIVE, 42.0),
            (1.0e-30, 42.0),
            (f32::MAX, 42.0),
            (2.4, 179.9),
        ] {
            let camera = Camera::new(0.6, 0.45, distance, fov).expect("an extreme valid pose");
            let finite = [camera.origin, camera.forward, camera.right, camera.up]
                .iter()
                .all(|v| v.is_finite());
            assert!(finite && camera.fov_tan.is_finite(), "{distance} {fov}");
            let ordinary = Camera::new(0.6, 0.45, 2.4, fov).expect("an ordinary pose");
            assert!(
                camera.forward.abs_diff_eq(ordinary.forward, 1.0e-6),
                "{distance}: the frame does not depend on the distance"
            );
        }
    }

    /// The metrics' view basis is the frame of the render camera at the same angles
    /// (distance 1), bit for bit, including both poles.
    #[test]
    fn the_metrics_view_basis_equals_the_render_camera_frame() {
        let bits = |v: Vec3| v.to_array().map(f32::to_bits);
        for (yaw, pitch) in [
            (0.35, 0.28),
            (0.6, 0.45),
            (0.0, -FRAC_PI_2),
            (0.7, FRAC_PI_2),
            (0.0, -FRAC_PI_2),
        ] {
            let camera =
                Camera::new(yaw, pitch, 1.0, 42.0).expect("a fixed pose is a valid camera");
            let (forward, right, up) = crate::color::metrics::camera_view_basis(yaw, pitch);
            assert_eq!(bits(forward), bits(camera.forward), "{yaw} {pitch}");
            assert_eq!(bits(right), bits(camera.right), "{yaw} {pitch}");
            assert_eq!(bits(up), bits(camera.up), "{yaw} {pitch}");
        }
    }

    /// A copy of the constructor body without the argument checks.
    fn unchecked_reference(yaw: f32, pitch: f32, distance: f32, fov_deg: f32) -> Camera {
        let cos_p = pitch.cos();
        let sin_p = pitch.sin();
        let cos_y = yaw.cos();
        let sin_y = yaw.sin();
        let origin = Vec3::new(
            distance * cos_p * sin_y,
            distance * sin_p,
            distance * cos_p * cos_y,
        );
        let forward = (-origin).normalize();
        let right = if cos_p.abs() < 1e-4 {
            Vec3::new(cos_y, 0.0, -sin_y)
        } else {
            let world_up = if cos_p < 0.0 { Vec3::NEG_Y } else { Vec3::Y };
            forward.cross(world_up).normalize()
        };
        let up = right.cross(forward).normalize();
        let fov_tan = (fov_deg.to_radians() * 0.5).tan();
        Camera {
            origin,
            forward,
            right,
            up,
            fov_tan,
        }
    }

    /// The argument checks do not change a valid camera; the basis is bit for bit the
    /// one the unchecked body builds.
    #[test]
    fn a_valid_camera_has_the_same_basis_as_before_the_check() {
        // The reference is the unchecked body.
        let bits = |c: &Camera| {
            [c.origin, c.forward, c.right, c.up]
                .map(|v| v.to_array().map(f32::to_bits))
                .concat()
                .into_iter()
                .chain([c.fov_tan.to_bits()])
                .collect::<Vec<u32>>()
        };
        for (yaw, pitch, distance, fov) in [
            (0.35, 0.28, 5.0, 18.0),
            (0.6, 0.45, 2.4, 42.0),
            (0.0, -FRAC_PI_2, 2.4, 42.0),
        ] {
            let checked = Camera::new(yaw, pitch, distance, fov).expect("a valid pose");
            let reference = unchecked_reference(yaw, pitch, distance, fov);
            assert_eq!(bits(&checked), bits(&reference), "{yaw} {pitch}");
        }
    }
}
