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
/// layout and the GPU intersection kernel stay unchanged. See `apply_frosted_bounce` for what
/// `Frosted` models, and `trace_spectral_ray_with_finish` for why it has its own entry point.
///
/// The GPU megakernel handles `Frosted` too: `apply_frosted_bounce` has a WGSL translation in
/// `shaders/transport_physics/03_dispersion_absorption_frosted.wgsl`, checked against the CPU
/// function by the Tier 2 `run_frosted_bounce` self-test. Biaxial materials
/// (`GemMaterial::gpu_supported`) are the CPU-only case, not frosted facets.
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

impl Camera {
    /// Builds an orbit camera from yaw and pitch in radians, distance in scene units and
    /// vertical field of view in degrees.
    ///
    /// `distance` must be finite and positive and `fov_deg` finite and inside `(0, 180)`: the
    /// constructor does not check them, and a zero or non-finite distance makes the basis `NaN`.
    /// Scenes from the network are rejected before they get here
    /// (`pleochroma-net` `scene/validate.rs`), and the interactive orbit controls clamp the
    /// distance.
    #[must_use]
    pub fn new(yaw: f32, pitch: f32, distance: f32, fov_deg: f32) -> Self {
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

        let forward = (-origin).normalize();
        // Past +/-90 deg of pitch the camera is over the pole, so `world_up` flips to `-Y`
        // to keep `right = (cos_yaw, 0, -sin_yaw)` continuous and the image unmirrored.
        // Exactly at the pole the cross product degenerates; `right` then follows the yaw
        // circle's tangent (signed by the pole), so the Top and Bottom views turn with yaw
        // like every other view. At yaw 0 this equals `forward x -Z`. The Bottom view
        // deliberately keeps the image-up of the Top view (`up = -Z` at yaw 0, the faceting
        // diagram convention), so it is a half turn away from the orbit limit just beside the
        // bottom pole, where `right` is `+(cos_yaw, 0, -sin_yaw)`.
        let right = if cos_p.abs() < 1e-4 {
            Vec3::new(cos_y, 0.0, -sin_y) * sin_p.signum()
        } else {
            let world_up = if cos_p < 0.0 { Vec3::NEG_Y } else { Vec3::Y };
            forward.cross(world_up).normalize()
        };
        let up = right.cross(forward).normalize();
        let fov_tan = (fov_deg.to_radians() * 0.5).tan();

        Self {
            origin,
            forward,
            right,
            up,
            fov_tan,
        }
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
            let scale = self.origin.length() * self.fov_tan;
            self.origin -= (self.right * pan[0] + self.up * pan[1]) * scale;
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
    use super::Camera;
    use glam::Vec3;
    use std::f32::consts::FRAC_PI_2;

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
            let original = Camera::new(yaw, pitch, 3.7, 42.0);
            let turned = Camera::new(yaw, pitch, 3.7, 42.0).with_roll(FRAC_PI_2);
            assert_eq!(turned.origin, original.origin);
            assert_eq!(turned.forward, original.forward);
            assert_eq!(turned.fov_tan, original.fov_tan);
            assert!(turned.right.abs_diff_eq(original.up, 1e-6));
            assert!(turned.up.abs_diff_eq(-original.right, 1e-6));
            let restored = Camera::new(yaw, pitch, 3.7, 42.0).with_roll(4.0 * FRAC_PI_2);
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
            let a = Camera::new(yaw, pitch, distance, 42.0).with_roll(0.3);
            let b = Camera::new(yaw, pitch, distance, 42.0)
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
                let base = Camera::new(yaw, pitch, distance, 42.0).with_roll(roll);
                let panned = Camera::new(yaw, pitch, distance, 42.0)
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
            let c = Camera::new(0.6, 0.45, distance, 42.0).with_pan(pan);
            let to_centre = -c.origin;
            let depth = to_centre.dot(c.forward);
            assert!((to_centre.dot(c.right) / depth / c.fov_tan - pan[0]).abs() < 1e-4);
            assert!((to_centre.dot(c.up) / depth / c.fov_tan - pan[1]).abs() < 1e-4);
        }
    }

    /// The Bottom view keeps the image-up of the Top view: at yaw 0, `right` is `-X` and `up` is
    /// `-Z`, the same `up` as at the top pole. Just beside the pole `right` is `+X`, so the
    /// view at the pole is a half turn from the orbit limit.
    #[test]
    fn the_bottom_pole_keeps_the_up_of_the_top_pole() {
        let bottom = Camera::new(0.0, -FRAC_PI_2, 2.4, 42.0);
        let top = Camera::new(0.0, FRAC_PI_2, 2.4, 42.0);
        assert!(
            bottom.right.abs_diff_eq(glam::Vec3::NEG_X, 1e-6),
            "{:?}",
            bottom.right
        );
        assert!(
            bottom.up.abs_diff_eq(glam::Vec3::NEG_Z, 1e-6),
            "{:?}",
            bottom.up
        );
        assert!(bottom.up.abs_diff_eq(top.up, 1e-6));
        let beside = Camera::new(0.0, -FRAC_PI_2 + 0.01, 2.4, 42.0);
        assert!(beside.right.abs_diff_eq(glam::Vec3::X, 1e-3));
    }

    /// A free orbit crosses the pole without the image mirroring: `right` on either
    /// side of +90 deg agrees, and the far side's `forward` still looks at the origin.
    #[test]
    fn right_vector_is_continuous_through_the_pole() {
        let yaw = 0.7;
        let before = Camera::new(yaw, FRAC_PI_2 - 0.01, 2.4, 42.0);
        let after = Camera::new(yaw, FRAC_PI_2 + 0.01, 2.4, 42.0);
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
            let base = Camera::new(0.0, pitch, 2.4, 42.0);
            let expected_right = glam::Vec3::X * pitch.signum();
            assert!(
                base.right.abs_diff_eq(expected_right, 1e-6),
                "{:?}",
                base.right
            );
            let turned = Camera::new(FRAC_PI_2, pitch, 2.4, 42.0);
            assert!(
                turned.right.dot(base.right).abs() < 1e-6,
                "a quarter turn of yaw"
            );
            assert!(turned.forward.abs_diff_eq(base.forward, 1e-6));
            assert!((turned.right.dot(turned.forward)).abs() < 1e-6);
            assert!((turned.up.dot(turned.forward)).abs() < 1e-6);
        }
        let yaw = 0.7;
        let at_pole = Camera::new(yaw, FRAC_PI_2, 2.4, 42.0);
        let near_pole = Camera::new(yaw, FRAC_PI_2 - 0.01, 2.4, 42.0);
        assert!((at_pole.right - near_pole.right).length() < 1e-3);
    }
}
