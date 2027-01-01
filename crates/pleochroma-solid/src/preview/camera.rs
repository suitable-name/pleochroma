//! The orbit camera's pose math, shared by the desktop's
//! `gui::render::camera_lighting` and the web app's Solid view.
//!
//! Pure functions over [`CameraPose`]: the distance clamp and the fit distances, the
//! drag ([`OrbitDrag`]), pan, zoom and standard-view ([`StandardView`]) steps, and
//! [`RESET_POSE`]. The fit distances and [`planar_bounding_radius`] are checked against
//! projected stone meshes in `camera/tests.rs`.
//!
//! Zoom, Fit and the zoom range are band-aware ([`FreeBand`]): an app whose overlays cover
//! part of the picture frames the stone into the free part, and every app gets the same rule.
//! An app with nothing over its picture passes [`FreeBand::FULL`].

mod band;

pub use band::{Framing, FreeBand, MIN_BAND_FRACTION, framed_view, orbit_distance_bounds_in};

use super::types::{CameraPose, StoneGeometryBuf};
use crate::{
    diagram2d::narrow,
    mesh_cache::{CachedMesh, MeshCache},
};
use pleochroma::{
    geometry::stone_metrics::measure_solid_with_vertices,
    optics::raytracer::{DEFAULT_FOV_DEG, DEFAULT_POSE, MAX_CAMERA_PAN, camera::FACE_UP_PITCH},
};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// How much of the image the fitted stone leaves free: its outline spans `1 / FIT_MARGIN`
/// of the half-extent of the image's shorter side.
const FIT_MARGIN: f32 = 1.15;

/// The narrowest picture (width over height) the zoom range must still fit a whole stone
/// into: a phone held upright with the view beside a tool strip.
pub const NARROWEST_FIT_ASPECT: f32 = 0.5;

/// Radians of orbit per logical pixel of drag.
const ORBIT_RADIANS_PER_PIXEL: f32 = 0.008;

/// The fraction of the current distance one logical pixel of wheel scroll zooms by.
pub const ZOOM_FRACTION_PER_PIXEL: f32 = 0.0004;

/// The Reset pose: the shared [`DEFAULT_POSE`].
pub const RESET_POSE: CameraPose = CameraPose {
    roll: 0.0,
    yaw: DEFAULT_POSE.yaw,
    pitch: DEFAULT_POSE.pitch,
    distance: DEFAULT_POSE.distance,
    pan: [0.0, 0.0],
};

/// The orbit camera's zoom clamp for a picture with nothing over it.
///
/// This is [`orbit_distance_bounds_in`] with [`FreeBand::FULL`]. A picture whose overlays leave
/// a smaller free band has a farther far end ([`orbit_distance_bounds_in`]).
///
/// A fixed range would clip a large stone's facets at minimum distance and leave a
/// small one lost at maximum, so the clamp scales with the mesh.
///
/// The nearest distance stays outside the bounding sphere (factor `1.05`, above `1`): a
/// camera inside it can sit inside the stone, where every facet crosses the camera plane.
/// The farthest distance is derived from the fit distance of the narrowest picture
/// ([`NARROWEST_FIT_ASPECT`]) with a tenth of headroom, so the Fit view of any picture the
/// viewports draw is inside the range and is never clamped into cropping the stone.
#[must_use]
pub fn orbit_distance_bounds(bounding_radius: f64) -> (f32, f32) {
    const MIN_FACTOR: f32 = 1.05;
    const HEADROOM: f32 = 1.1;
    let radius = narrow(bounding_radius).max(0.01);
    (
        radius * MIN_FACTOR,
        fit_distance_for_view(bounding_radius, NARROWEST_FIT_ASPECT) * HEADROOM,
    )
}

/// The orbit distance at which a sphere of `bounding_radius` fills the view's height.
///
/// The sphere touches the vertical edges of the field of view, times a small margin so the "Fit"
/// pose leaves a little room. Mirrors the `v = ... * fov_tan` term of `Camera::generate_ray`.
#[must_use]
pub fn fit_distance_for_radius(bounding_radius: f64) -> f32 {
    let half_fov_tan = (DEFAULT_FOV_DEG.to_radians() * 0.5).tan();
    narrow(bounding_radius).max(0.01) / half_fov_tan * FIT_MARGIN
}

/// The orbit distance at which a sphere of `bounding_radius` is seen whole in an image
/// of `aspect` (width over height), whatever the orbit angle.
///
/// The sphere is centred on the orbit centre; its outline sits at `1 / FIT_MARGIN` of
/// the shorter side's half-extent. The true outline is fitted (a sphere at distance `d`
/// spans `r / sqrt(d^2 - r^2)`, not `r / d`), using the narrower field of view. The
/// vertical field is fixed (`Camera::generate_ray`), so an image taller than wide sees
/// only `aspect` times as far sideways.
#[must_use]
pub fn fit_distance_for_view(bounding_radius: f64, aspect: f32) -> f32 {
    let narrowest = if aspect.is_finite() && aspect > 0.0 {
        aspect.min(1.0)
    } else {
        1.0
    };
    let outline_tan = (DEFAULT_FOV_DEG.to_radians() * 0.5).tan() * narrowest / FIT_MARGIN;
    // `r / sqrt(d^2 - r^2) = outline_tan` solved for `d`.
    narrow(bounding_radius).max(0.01) * outline_tan.recip().hypot(1.0)
}

/// The farthest corner of `stone`'s plane arrangement from the orbit centre, in the
/// model units the renderers draw in; `None` when the planes do not close a solid.
///
/// Measured from the planes, so it describes the stone the caller holds now, not the
/// last frame drawn. Concave tools are ignored: they only remove material, so the
/// planar solid encloses the carved one.
///
/// Taken from the vertex set of the plane arrangement ([`measure_solid_with_vertices`]):
/// no face rings and no mesh are built, and nothing is kept between calls. A caller that
/// owns the cache the renderer uses calls [`planar_bounding_radius_cached`] with that one
/// and builds nothing the renderer has already built.
#[must_use]
pub fn planar_bounding_radius(stone: &StoneGeometryBuf) -> Option<f64> {
    let planes: Vec<_> = stone
        .planes
        .iter()
        .map(|plane| plane.to_halfspace_f64())
        .collect();
    let (_, vertices) = measure_solid_with_vertices(&planes)?;
    Some(
        vertices
            .iter()
            .map(|vertex| vertex.length())
            .fold(0.0_f64, f64::max),
    )
}

/// [`planar_bounding_radius`] that reuses `cache`.
///
/// A stone with no tools has the planar key, so the mesh the renderer built for it answers
/// the question and nothing is built; the one mesh built otherwise stays in the cache for
/// the render that follows. A stone with tools is measured by its planes alone, without
/// touching the cache, so the carved mesh in it is not evicted.
#[must_use]
pub fn planar_bounding_radius_cached(
    stone: &StoneGeometryBuf,
    cache: &mut MeshCache,
) -> Option<f64> {
    if stone.tools.is_empty() {
        return cache
            .get_or_build_geometry(stone)
            .map(CachedMesh::bounding_radius);
    }
    planar_bounding_radius(stone)
}

/// Wraps an angle into `[-pi, pi)`; a non-finite angle stays as it is.
///
/// The camera may orbit freely over the poles and around the stone (see `Camera::new`'s
/// pole handling), the wrap only keeps the persisted value bounded.
#[must_use]
pub fn wrap_angle(angle: f32) -> f32 {
    if !angle.is_finite() {
        return angle;
    }
    (angle + PI).rem_euclid(TAU) - PI
}

/// Wraps an orbit pitch into `[-pi, pi)` ([`wrap_angle`]).
#[must_use]
pub fn wrap_pitch(pitch: f32) -> f32 {
    wrap_angle(pitch)
}

/// One orbit drag, from the press to the release.
///
/// The pitch passes over the pole freely, and past it the picture is upside down: a
/// horizontal drag must then turn the stone the other way round about the world's vertical
/// for it to keep following the hand. Which way is fixed ONCE, at the press: deciding it
/// at every step would flip the direction in the middle of a drag that crosses the pole.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrbitDrag {
    /// `1.0` when the picture was upright at the press, `-1.0` when it was upside down.
    sign: f32,
}

impl OrbitDrag {
    /// Starts a drag on a stone shown at `pose`.
    #[must_use]
    pub fn begin(pose: CameraPose) -> Self {
        Self {
            sign: if wrap_angle(pose.pitch).abs() > FACE_UP_PITCH {
                -1.0
            } else {
                1.0
            },
        }
    }

    /// The pose after `(dx, dy)` logical pixels of drag from `pose`, at 0.008 rad per pixel.
    ///
    /// The hand is on the gem, not on the camera, so horizontal drag is inverted (while
    /// the picture is upright); vertical keeps its sign. Yaw and pitch wrap
    /// ([`wrap_angle`]). Deltas are first mapped through the image-plane roll, so a rolled
    /// view drags along the picture. Distance, roll and pan are unchanged, and a
    /// non-finite delta leaves the pose as it is.
    #[must_use]
    pub fn step(self, pose: CameraPose, dx: f32, dy: f32) -> CameraPose {
        if !(dx.is_finite() && dy.is_finite()) {
            return pose;
        }
        let (dx, dy) = unroll_drag_delta(pose.roll, dx, dy);
        CameraPose {
            yaw: wrap_angle((dx * self.sign).mul_add(-ORBIT_RADIANS_PER_PIXEL, pose.yaw)),
            pitch: wrap_pitch(dy.mul_add(ORBIT_RADIANS_PER_PIXEL, pose.pitch)),
            ..pose
        }
    }
}

/// The pose after a pan drag of `(dx, dy)` logical pixels (y down).
///
/// The viewport is `width x height` logical pixels. The stone follows the pointer, clamped so
/// its centre stays in the picture (`|x| <= width / height`, `|y| <= 1`) and within
/// [`MAX_CAMERA_PAN`], the most a worker accepts. A non-positive or non-finite size, or a
/// non-finite delta, returns the pose unchanged.
#[must_use]
pub fn pan_pose(pose: CameraPose, dx: f32, dy: f32, width: f32, height: f32) -> CameraPose {
    let sized = width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0;
    if !sized || !dx.is_finite() || !dy.is_finite() {
        return pose;
    }
    let limit_x = (width / height).min(MAX_CAMERA_PAN);
    let x = (2.0 * dx / height + pose.pan[0]).clamp(-limit_x, limit_x);
    let y = (pose.pan[1] - 2.0 * dy / height).clamp(-1.0, 1.0);
    CameraPose {
        pan: [x, y],
        ..pose
    }
}

/// Maps a screen-space drag into the camera's unrolled image plane.
///
/// Screen Y points down. This is the inverse of `Camera::with_roll`'s image
/// rotation; apply it to orbit/light deltas, not to picking coordinates that
/// already use a rolled camera. Zero roll preserves the original deltas exactly.
#[must_use]
pub fn unroll_drag_delta(roll: f32, dx: f32, dy: f32) -> (f32, f32) {
    if roll == 0.0 {
        return (dx, dy);
    }
    let (sin, cos) = roll.sin_cos();
    (cos.mul_add(dx, sin * dy), cos.mul_add(dy, -sin * dx))
}

/// One wheel step of `delta` logical pixels: 0.04 % of the current distance per pixel,
/// scrolling up moves closer.
///
/// A fraction of the distance, not a fixed length, so a wheel notch zooms the same
/// proportion close to the stone and far from it. Clamped to [`orbit_distance_bounds_in`] of
/// the shown solid's `bounding_radius` in `band`, so a stone fitted into a small free band can
/// be zoomed back out to its Fit; a non-finite `delta` leaves the distance as it is.
#[must_use]
pub fn zoom_step(distance: f32, delta: f32, bounding_radius: f64, band: FreeBand) -> f32 {
    if !delta.is_finite() {
        return distance;
    }
    let (min, max) = orbit_distance_bounds_in(bounding_radius, band);
    (distance * delta.mul_add(-ZOOM_FRACTION_PER_PIXEL, 1.0)).clamp(min, max)
}

/// The desktop's pose pills (`ViewportModel.set_view`).
///
/// Each is a canonical yaw and pitch with the distance kept, except [`Self::Fit`] and
/// [`Self::Turn90`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StandardView {
    /// Girdle edge-on, index 0 towards the viewer.
    Front,
    /// Looking down on the table.
    Top,
    /// Looking up at the culet.
    Bottom,
    /// From the left.
    Left,
    /// From the right.
    Right,
    /// Keeps the angle and sets the distance from the shown solid's bounding radius.
    Fit,
    /// A quarter turn about the vertical axis ([`turn_quarter_yaw`]).
    Turn90,
}

impl StandardView {
    /// The view the UI index names: `0` Front, `1` Top, `2` Bottom, `3` Left, `4` Right,
    /// `5` Fit, `6` Turn 90; `None` for any other value.
    #[must_use]
    pub const fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::Front),
            1 => Some(Self::Top),
            2 => Some(Self::Bottom),
            3 => Some(Self::Left),
            4 => Some(Self::Right),
            5 => Some(Self::Fit),
            6 => Some(Self::Turn90),
            _ => None,
        }
    }
}

/// The pose a [`standard_view`] gives, and the framing shift that goes with it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StandardPose {
    /// The new pose.
    pub pose: CameraPose,
    /// The vertical shift of the stone into the free band ([`Framing::shift`]): `Some` for
    /// Fit only. An app keeps it as its own offset (the desktop's `frame_shift`) and never
    /// folds it into the pose's pan, so it never reaches an export.
    pub shift: Option<f32>,
}

/// `view` applied to `pose`.
///
/// Every view but Fit and Turn 90 sets a canonical angle and clears any roll and pan. Fit
/// keeps the angle, sets the distance from the shown solid's `bounding_radius` framed into
/// `band` ([`Framing::of`], not clamped to the far end of the zoom range, which
/// [`orbit_distance_bounds_in`] moves out to reach it), and clears the pan, which would
/// otherwise carry the stone out of the frame the fit distance was computed for. It returns
/// the framing shift in [`StandardPose::shift`]. Turn 90 turns the stone a quarter turn about
/// its vertical axis ([`turn_quarter_yaw`]), keeping tilt, zoom and pan.
///
/// `band` is the picture the stone is fitted into. The web and mobile callers draw the Solid
/// picture at least [`super::view::SOLID_MIN_ASPECT`] wide ([`super::view::with_min_aspect`]) with nothing over it, so
/// they pass [`FreeBand::FULL`]: the height is the shorter side there.
#[must_use]
pub fn standard_view(
    view: StandardView,
    pose: CameraPose,
    bounding_radius: f64,
    band: FreeBand,
) -> StandardPose {
    let (yaw, pitch) = match view {
        StandardView::Turn90 => {
            return StandardPose {
                pose: CameraPose {
                    yaw: turn_quarter_yaw(pose.yaw),
                    roll: 0.0,
                    ..pose
                },
                shift: None,
            };
        }
        StandardView::Fit => {
            let framing = Framing::of(bounding_radius, band);
            return StandardPose {
                pose: CameraPose {
                    distance: framing.distance,
                    pan: [0.0, 0.0],
                    ..pose
                },
                shift: Some(framing.shift),
            };
        }
        StandardView::Front => (0.0, 0.0),
        StandardView::Top => (0.0, FACE_UP_PITCH),
        StandardView::Bottom => (0.0, -FACE_UP_PITCH),
        StandardView::Left => (-FRAC_PI_2, 0.0),
        StandardView::Right => (FRAC_PI_2, 0.0),
    };
    StandardPose {
        pose: CameraPose {
            yaw,
            pitch,
            roll: 0.0,
            pan: [0.0, 0.0],
            ..pose
        },
        shift: None,
    }
}

/// The Turn 90 control: the stone turns a quarter turn about its vertical axis (the yaw),
/// wrapped like every orbit yaw ([`wrap_angle`]).
///
/// An oval that runs top to bottom in the Top view then lies across the picture, while
/// the drag directions stay those of every other view. The Top and Bottom views turn too,
/// because `Camera::new` orients the picture by the yaw there as well.
#[must_use]
pub fn turn_quarter_yaw(yaw: f32) -> f32 {
    wrap_angle(yaw + FRAC_PI_2)
}

#[cfg(test)]
mod band_tests;
#[cfg(test)]
mod degenerate_tests;
#[cfg(test)]
mod orbit_sign_tests;
#[cfg(test)]
mod roll_tests;
#[cfg(test)]
mod tests;
