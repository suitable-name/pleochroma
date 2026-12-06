//! The app's own framing of the stone: the pose pills' "Fit" (`ViewportModel.set_view(5)`), the
//! framing of a newly loaded design ([`auto_frame_distance`]) and the startup framing of the
//! stand-in stone ([`frame_stand_in_stone`]). Each yields a [`Framing`]: the orbit distance that
//! shows the whole stone in the picture on screen, and the vertical shift that moves the stone
//! into the part of the picture the overlays leave free.
//!
//! The toolbar rows, the banners, the hint line and the figures card lie over the top of the
//! design picture, the Cut To scrubber and the caption over its bottom. The viewport publishes
//! their extents (`SolidPreviewModel.frame-top-cover` and `frame-bottom-cover`), and
//! [`framed_view`] fits the stone into the free band between them and centres it there. The shift
//! is the app's, not the cutter's pan: it rides in `RenderContext::frame_shift` and is added only
//! when the picture is drawn (`RenderContext::view_pan`), never to an export, a render job or a
//! saved setting. Reset Camera and the named views leave it as it is.
//!
//! The distance takes two inputs:
//!
//! - The radius. The path-traced image draws `RenderContext::active_planes`
//!   directly, and no solid frame is redrawn for it, so the solid worker's last frame radius
//!   (`SlintSolidSink::mesh_bounding_radius`) can describe another stone. Fit therefore
//!   measures the stone the tracer holds ([`planar_bounding_radius`]). Where the solid raster
//!   is on screen it keeps the drawn frame's radius when that is larger, since Cutting mode
//!   and the Cut slider draw the partly cut stone, which can be bigger than the finished one.
//! - The image. The camera's field of view is the vertical one, so a picture taller than
//!   wide needs the stone further away ([`fit_distance_for_view`]).

use crate::{
    MainWindow, SolidPreviewModel,
    bridge::render_thread::{PlanesOwner, RenderContext},
};
use pleochroma::{geometry::plane::GpuFacetPlane, optics::raytracer::DEFAULT_POSE};
use pleochroma_solid::preview::{
    StoneGeometryBuf,
    camera::{fit_distance_for_view, orbit_distance_bounds, planar_bounding_radius},
};
use slint::ComponentHandle;
use std::{
    cell::{Cell, RefCell},
    sync::{Arc, Mutex, PoisonError},
};

/// The planar radius of the last plane set Fit measured.
///
/// Measuring builds the whole solid mesh, so a repeated Fit (or the harness' repeated
/// framing reads) on the same stone reuses the answer. The key is the plane set's `Arc`
/// itself, the identity `SceneIdentity` already uses: every writer of
/// `RenderContext::active_planes` installs a new `Arc`. The cache holds a clone of the
/// key, so its address cannot be reused by another allocation, and an in-place
/// `Arc::make_mut` writer copies instead of mutating the measured planes.
struct PlanarRadiusCache<T> {
    measured: Option<(Arc<T>, Option<f64>)>,
}

impl<T> PlanarRadiusCache<T> {
    const fn new() -> Self {
        Self { measured: None }
    }

    /// The cached radius when `planes` is the set measured last, otherwise `measure()`
    /// (remembered for the next call).
    fn get_or_measure(
        &mut self,
        planes: &Arc<T>,
        measure: impl FnOnce() -> Option<f64>,
    ) -> Option<f64> {
        let hit = match &self.measured {
            Some((held, radius)) if Arc::ptr_eq(held, planes) => Some(*radius),
            _ => None,
        };
        if let Some(radius) = hit {
            return radius;
        }
        let radius = measure();
        self.measured = Some((Arc::clone(planes), radius));
        radius
    }
}

thread_local! {
    /// Fit runs on the UI thread only.
    static PLANAR_RADIUS: RefCell<PlanarRadiusCache<Vec<GpuFacetPlane>>> =
        const { RefCell::new(PlanarRadiusCache::new()) };
}

/// A band narrower than this share of the picture's height is not worth framing into: the stone
/// would shrink to a dot, so [`framed_view`] frames the whole picture instead.
const MIN_BAND_FRACTION: f32 = 0.4;

/// How the app frames a stone: the orbit distance and the vertical shift that centres it in the
/// part of the picture the overlays leave free.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Framing {
    /// The orbit distance (`RenderContext::distance`).
    pub distance: f32,
    /// How far the stone sits below the picture's centre, in image half-heights
    /// (`RenderContext::frame_shift`); `0.0` for a stone centred in the whole picture.
    pub shift: f32,
}

impl Framing {
    /// The framing of a stone of `radius` in the picture `[width, height, top, bottom]`
    /// ([`framed_view`]).
    fn of(radius: f64, picture: [f32; 4]) -> Self {
        let [width, height, top, bottom] = picture;
        let (distance, shift) = framed_view(radius, width, height, top, bottom);
        Self { distance, shift }
    }
}

/// The distance and the shift that fit a stone of `radius` into a `width x height` picture whose
/// top `top` and bottom `bottom` (the same unit) are covered by overlays.
///
/// The stone is fitted into the free band `width x (height - top - bottom)` and centred in it.
/// The camera's field of view spans the whole picture height, so a band of `b` pixels sees
/// `b / height` of it: [`fit_distance_for_view`] gets the aspect `min(width, b) / height`, which
/// is the picture's own `min(aspect, 1)` when nothing is covered. The shift, in image
/// half-heights, is how far the band's centre lies below the picture's: `(top - bottom) /
/// height`.
///
/// A band under [`MIN_BAND_FRACTION`] of the height (a tiny window), a size that is not positive
/// and inputs that are not finite fall back to the whole picture with no shift.
fn framed_view(radius: f64, width: f32, height: f32, top: f32, bottom: f32) -> (f32, f32) {
    let (min, _) = orbit_distance_bounds(radius);
    let whole = || {
        (
            fit_distance_for_view(radius, ratio(width, height)).max(min),
            0.0,
        )
    };
    let finite = [width, height, top, bottom].iter().all(|v| v.is_finite());
    if !finite || width <= 0.0 || height <= 0.0 {
        return whole();
    }
    let (top, bottom) = (top.max(0.0), bottom.max(0.0));
    let band = height - top - bottom;
    if band < MIN_BAND_FRACTION * height {
        return whole();
    }
    // Not clamped to the far end: a very tall band needs the stone further out than the zoom
    // range allows, and clamping would crop it again.
    let distance = fit_distance_for_view(radius, width.min(band) / height).max(min);
    (distance, (top - bottom) / height)
}

/// The picture the stone is framed in: `[width, height, top cover, bottom cover]`, from the
/// viewport's size and the overlay covers (both over the viewport).
///
/// `image_aspect` is the traced image's own aspect, which is letterboxed into the viewport
/// (`image-fit: contain`); the covers only count where they reach into the image. `None` is the
/// solid raster, which fills the viewport.
fn shown_picture(view: (f32, f32), covers: (f32, f32), image_aspect: Option<f32>) -> [f32; 4] {
    let (view_width, view_height) = view;
    let (top, bottom) = covers;
    let Some(aspect) = image_aspect else {
        return [view_width, view_height, top, bottom];
    };
    if view_width.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater)
        || view_height.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater)
    {
        return [aspect, 1.0, 0.0, 0.0];
    }
    let height = view_height.min(view_width / aspect);
    let pad = (view_height - height) * 0.5;
    [
        height * aspect,
        height,
        (top - pad).max(0.0),
        (bottom - pad).max(0.0),
    ]
}

/// The viewport's size and overlay covers as the solid picture shows them.
///
/// Cutting mode ([`RADIUS_FLOOR`] set) draws its own picture in the viewport's place, with none
/// of the design viewport's overlays over it: the covers do not count there.
fn viewport_picture(solid: &SolidPreviewModel, image_aspect: Option<f32>) -> [f32; 4] {
    let covers = if RADIUS_FLOOR.get() > 0.0 {
        (0.0, 0.0)
    } else {
        (solid.get_frame_top_cover(), solid.get_frame_bottom_cover())
    };
    shown_picture(
        (solid.get_viewport_width(), solid.get_viewport_height()),
        covers,
        image_aspect,
    )
}

/// The Fit framing for the picture on screen now.
///
/// In a traced-only mode (Path-Traced, Ray-Traced) the measured radius is also stored as the
/// frame radius, so the zoom clamp that reads it afterwards does not pull the fitted
/// camera back in.
///
/// The stone is measured at most once per plane set ([`PlanarRadiusCache`]), outside the
/// `RenderContext` lock, which the render thread shares.
pub fn fit_distance(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    frame_radius: &Mutex<f64>,
) -> Framing {
    let (planes, render_size) = {
        let ctx = RenderContext::lock(render_ctx);
        (Arc::clone(&ctx.active_planes), (ctx.width, ctx.height))
    };
    let solid = ui.global::<SolidPreviewModel>();
    let mode = crate::gui::view_modes::EditViewMode::from_raw(solid.get_view_mode());
    // The traced image alone (no solid raster beside it) draws the tracer's planes.
    let traced_only = matches!(
        mode,
        crate::gui::view_modes::EditViewMode::PathTraced
            | crate::gui::view_modes::EditViewMode::RayTraced
    );
    let picture = viewport_picture(&solid, traced_aspect(mode, render_size));
    // Concave tools only remove material, so the planes alone bound the stone.
    let current = PLANAR_RADIUS.with_borrow_mut(|cache| {
        cache.get_or_measure(&planes, || {
            planar_bounding_radius(&StoneGeometryBuf {
                planes: planes.as_ref().clone(),
                ..StoneGeometryBuf::default()
            })
        })
    });
    let mut stored = frame_radius.lock().unwrap_or_else(PoisonError::into_inner);
    let radius = fit_radius(current, *stored, traced_only);
    if traced_only {
        *stored = radius;
    }
    drop(stored);
    // Cutting mode draws a different, bigger stone at every step: it fits the rough.
    let radius = radius.max(RADIUS_FLOOR.get());
    Framing::of(radius, picture)
}

/// The traced image's own aspect in a traced mode: the path-traced image is letterboxed to the
/// render resolution (`image-fit: contain`), so its aspect is what has to hold the stone. `None`
/// where the solid raster fills the viewport.
fn traced_aspect(
    mode: crate::gui::view_modes::EditViewMode,
    render_size: (u32, u32),
) -> Option<f32> {
    mode.is_traced()
        .then(|| ratio(render_size.0 as f32, render_size.1 as f32))
}

/// The live viewport's zoom range for a stone of `radius` (the wheel's clamp).
///
/// [`orbit_distance_bounds`], with the far end moved out where the Fit framing of the picture on
/// screen needs it. Overlays that leave a small band put Fit further out than the plain range
/// allows ([`framed_view`] does not clamp it), and a wheel clamped to the plain range would snap
/// the fitted stone closer on its first tick and could never zoom back out to Fit.
pub fn live_zoom_bounds(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    radius: f64,
) -> (f32, f32) {
    let render_size = {
        let ctx = RenderContext::lock(render_ctx);
        (ctx.width, ctx.height)
    };
    let solid = ui.global::<SolidPreviewModel>();
    let mode = crate::gui::view_modes::EditViewMode::from_raw(solid.get_view_mode());
    zoom_bounds(
        radius,
        viewport_picture(&solid, traced_aspect(mode, render_size)),
    )
}

/// [`live_zoom_bounds`] for a stone of `radius` in `picture` (`[width, height, top, bottom]`):
/// the far end keeps the plain range's headroom past the whole-picture fit, past the band's fit.
fn zoom_bounds(radius: f64, picture: [f32; 4]) -> (f32, f32) {
    let (min, max) = orbit_distance_bounds(radius);
    let headroom = max / fit_distance_for_view(radius, 1.0);
    (
        min,
        max.max(Framing::of(radius, picture).distance * headroom),
    )
}

/// Frames the built-in stand-in stone like Fit does (distance and shift), once at startup.
///
/// Before any design is opened the viewport shows the built-in round brilliant from the
/// default pose distance (`DEFAULT_POSE.distance`), which is closer than the stone's Fit
/// distance and would cut it by the frame on all sides. This sets the distance to the
/// stand-in's Fit distance, only while
///
/// - the stand-in is still what the render context holds ([`PlanesOwner::Builtin`]), and
/// - the distance still is the default pose distance (a saved, customised zoom is the
///   cutter's own and is left alone; so is a saved zoom that happens to be the default,
///   which is the very framing this replaces).
///
/// The value is not written back to the settings file: the persisted zoom stays the
/// default, so every start frames the stand-in again until the cutter zooms. The stone is
/// measured from its planes ([`planar_bounding_radius`]), not from the solid worker's frame
/// radius, which is still the `DEFAULT_MESH_BOUNDING_RADIUS` placeholder at startup. The
/// distance is recorded with [`note_auto_framed`], so the first loaded design still counts as
/// unzoomed and is framed.
pub fn frame_stand_in_stone(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    let planes = {
        let ctx = RenderContext::lock(render_ctx);
        if !is_unframed_stand_in(ctx.planes_owner, ctx.distance) {
            return;
        }
        Arc::clone(&ctx.active_planes)
    };
    // Measured outside the `RenderContext` lock, which the render thread shares.
    let radius = PLANAR_RADIUS.with_borrow_mut(|cache| {
        cache.get_or_measure(&planes, || {
            planar_bounding_radius(&StoneGeometryBuf {
                planes: planes.as_ref().clone(),
                ..StoneGeometryBuf::default()
            })
        })
    });
    let Some(radius) = radius else {
        return;
    };
    let framing = shown_framing(ui, radius);
    let mut ctx = RenderContext::lock(render_ctx);
    // The lock was released while measuring: only a context nobody touched meanwhile.
    if is_unframed_stand_in(ctx.planes_owner, ctx.distance) {
        ctx.distance = framing.distance;
        ctx.frame_shift = framing.shift;
        ctx.dirty = true;
        drop(ctx);
        // The app placed this camera, not the cutter: the first design opened or created frames
        // itself ([`is_unzoomed`]) instead of inheriting the stand-in's distance.
        note_auto_framed(framing.distance);
    }
}

/// Whether the stand-in is on screen at the untouched default pose distance.
fn is_unframed_stand_in(owner: PlanesOwner, distance: f32) -> bool {
    owner == PlanesOwner::Builtin && (distance - DEFAULT_POSE.distance).abs() < 1e-4
}

thread_local! {
    /// A radius [`fit_distance`] never fits below (UI thread only): `0.0` normally, the rough's
    /// radius while Cutting mode is open. Its picture shows the stone after each step, which
    /// is bigger than the finished stone Fit measures, so a Fit to the finished stone would
    /// cut the early steps off at the frame.
    static RADIUS_FLOOR: Cell<f64> = const { Cell::new(0.0) };
}

/// Sets the radius [`fit_distance`] fits at least ([`RADIUS_FLOOR`]); `0.0` lifts it. Returns
/// the previous value.
pub fn set_radius_floor(radius: f64) -> f64 {
    RADIUS_FLOOR.replace(radius.max(0.0))
}

thread_local! {
    /// The distance [`auto_frame_distance`] last chose (UI thread only), so a later load can tell
    /// "still where the app put the camera" from "the cutter zoomed".
    static AUTO_FRAMED: Cell<Option<f32>> = const { Cell::new(None) };
}

/// Whether the cutter has not chosen the zoom: the camera sits at the default pose distance
/// (also what Reset Camera restores) or where [`auto_frame_distance`] last put it. Anything
/// else is a wheel zoom or a Fit, which a load leaves alone.
pub fn is_unzoomed(distance: f32) -> bool {
    (distance - DEFAULT_POSE.distance).abs() < 1e-4
        || AUTO_FRAMED
            .get()
            .is_some_and(|framed| (distance - framed).abs() < 1e-4)
}

/// The framing of a newly loaded stone in the picture on screen.
///
/// `planes` is the plane set about to be claimed for the render context. Returns `None` when
/// the cutter's own zoom is to be kept ([`is_unzoomed`]) or the planes close no solid. Without
/// framing, a larger stone would be cut by the frame on every side. The caller sets the
/// returned distance and shift on the render context in the same lock that installs the planes,
/// and passes the distance to [`note_auto_framed`].
///
/// Measures the stone, which builds its solid: call it outside the `RenderContext` lock, once
/// per load, not per edit.
pub fn auto_frame_distance(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    planes: &[GpuFacetPlane],
) -> Option<Framing> {
    let current = RenderContext::lock(render_ctx).distance;
    if !is_unzoomed(current) {
        return None;
    }
    let radius = planar_bounding_radius(&StoneGeometryBuf {
        planes: planes.to_vec(),
        ..StoneGeometryBuf::default()
    })?;
    Some(shown_framing(ui, radius))
}

/// The framing of a stone of `radius` in the viewport picture the cutter is looking at, free
/// band between the overlays included.
fn shown_framing(ui: &MainWindow, radius: f64) -> Framing {
    Framing::of(
        radius,
        viewport_picture(&ui.global::<SolidPreviewModel>(), None),
    )
}

/// Records `distance` (what [`auto_frame_distance`] returned and the caller installed) as the
/// app's own framing, so the next load frames again until the cutter zooms.
pub fn note_auto_framed(distance: f32) {
    AUTO_FRAMED.set(Some(distance));
}

/// Frames the stone again for the viewport's current size, when the app placed the camera
/// itself ([`note_auto_framed`]) and the cutter has not zoomed since.
///
/// A load frames for the viewport size and the overlays at that instant, but a side list (the
/// Catalog) can still change the layout afterwards, and a banner or the figures card can come
/// or go. The viewport's resize signal, which the overlays' covers also raise, calls this once
/// the new layout is known. A camera the cutter zoomed (wheel, Fit, Reset Camera) keeps its
/// distance; only the app's own shift follows the free band ([`follow_band`]).
pub fn reframe_for_viewport(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    let (current, current_shift, planes) = {
        let ctx = RenderContext::lock(render_ctx);
        (
            ctx.distance,
            ctx.frame_shift,
            Arc::clone(&ctx.active_planes),
        )
    };
    let auto_framed = AUTO_FRAMED
        .get()
        .is_some_and(|framed| (current - framed).abs() < 1e-4);
    if !auto_framed {
        follow_band(ui, render_ctx, current_shift);
        return;
    }
    // Measured outside the `RenderContext` lock, which the render thread shares.
    let radius = PLANAR_RADIUS.with_borrow_mut(|cache| {
        cache.get_or_measure(&planes, || {
            planar_bounding_radius(&StoneGeometryBuf {
                planes: planes.as_ref().clone(),
                ..StoneGeometryBuf::default()
            })
        })
    });
    let Some(radius) = radius else {
        return;
    };
    let framing = shown_framing(ui, radius);
    if (framing.distance - current).abs() < 1e-3 && (framing.shift - current_shift).abs() < 1e-4 {
        return;
    }
    let mut ctx = RenderContext::lock(render_ctx);
    // The lock was released while measuring: only a camera nobody moved meanwhile.
    if (ctx.distance - current).abs() < 1e-4 {
        ctx.distance = framing.distance;
        ctx.frame_shift = framing.shift;
        ctx.dirty = true;
        drop(ctx);
        note_auto_framed(framing.distance);
    }
}

/// Moves the app's shift to the centre of the band the overlays leave free now, keeping the
/// cutter's zoom.
///
/// A shift of `0.0` (`current`) is a framing that wants the stone centred (a render job's view,
/// Product Shot) and is left alone; so is a band too small to frame into ([`framed_view`]).
fn follow_band(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>, current: f32) {
    if current.abs() < 1e-6 {
        return;
    }
    // The shift does not depend on the radius: any radius gives the band's.
    let shift = shown_framing(ui, 1.0).shift;
    if shift.abs() < 1e-6 || (shift - current).abs() < 1e-4 {
        return;
    }
    let mut ctx = RenderContext::lock(render_ctx);
    // The lock was released meanwhile: only a shift nobody changed.
    if (ctx.frame_shift - current).abs() < 1e-6 {
        ctx.frame_shift = shift;
        ctx.dirty = true;
    }
}

/// The radius to fit: the stone the tracer holds (`current`), or the drawn frame's
/// (`drawn`) where the solid raster is on screen and its stone is larger. `drawn`
/// alone when the planes do not close.
const fn fit_radius(current: Option<f64>, drawn: f64, traced_only: bool) -> f64 {
    match current {
        Some(current) if traced_only => current,
        Some(current) => current.max(drawn),
        None => drawn,
    }
}

/// `width / height`, or `1.0` before the picture has a size.
fn ratio(width: f32, height: f32) -> f32 {
    if width > 0.0 && height > 0.0 {
        width / height
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DEFAULT_POSE, PlanarRadiusCache, PlanesOwner, StoneGeometryBuf, fit_distance_for_view,
        fit_radius, framed_view, is_unframed_stand_in, orbit_distance_bounds,
        planar_bounding_radius, ratio, shown_picture, zoom_bounds,
    };
    use std::{cell::Cell, sync::Arc};

    #[test]
    fn the_same_plane_set_is_measured_once() {
        let planes = Arc::new(vec![1_u8]);
        let mut cache = PlanarRadiusCache::new();
        let calls = Cell::new(0);
        let measure = |cache: &mut PlanarRadiusCache<Vec<u8>>, planes: &Arc<Vec<u8>>| {
            cache.get_or_measure(planes, || {
                calls.set(calls.get() + 1);
                Some(1.5)
            })
        };
        assert_eq!(measure(&mut cache, &planes), Some(1.5));
        assert_eq!(measure(&mut cache, &planes), Some(1.5));
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn a_new_plane_set_is_measured_again_even_when_equal() {
        let first = Arc::new(vec![1_u8]);
        let second = Arc::new(vec![1_u8]);
        let mut cache = PlanarRadiusCache::new();
        assert_eq!(cache.get_or_measure(&first, || Some(1.0)), Some(1.0));
        assert_eq!(cache.get_or_measure(&second, || Some(2.0)), Some(2.0));
        // The cache now describes the second set.
        assert_eq!(
            cache.get_or_measure(&second, || panic!("cached")),
            Some(2.0)
        );
    }

    #[test]
    fn a_plane_set_that_closes_nothing_is_cached_too() {
        let planes = Arc::new(Vec::<u8>::new());
        let mut cache = PlanarRadiusCache::new();
        assert_eq!(cache.get_or_measure(&planes, || None), None);
        assert_eq!(cache.get_or_measure(&planes, || panic!("cached")), None);
    }

    #[test]
    fn the_traced_picture_fits_the_stone_the_tracer_holds() {
        // A stale, smaller frame radius (the worker drew another stone last) loses ...
        assert!((fit_radius(Some(1.4), 0.8, true) - 1.4).abs() < 1e-12);
        // ... and so does a stale, larger one.
        assert!((fit_radius(Some(1.4), 2.0, true) - 1.4).abs() < 1e-12);
    }

    #[test]
    fn the_solid_picture_keeps_the_larger_drawn_stone() {
        // The Cut slider's partly cut stone is bigger than the finished one.
        assert!((fit_radius(Some(1.4), 2.0, false) - 2.0).abs() < 1e-12);
        assert!((fit_radius(Some(1.4), 0.8, false) - 1.4).abs() < 1e-12);
    }

    #[test]
    fn planes_that_close_nothing_fall_back_to_the_drawn_frame() {
        assert!((fit_radius(None, 0.9, true) - 0.9).abs() < 1e-12);
        assert!((fit_radius(None, 0.9, false) - 0.9).abs() < 1e-12);
    }

    #[test]
    fn only_the_stand_in_at_the_default_distance_is_framed() {
        let default = DEFAULT_POSE.distance;
        assert!(is_unframed_stand_in(PlanesOwner::Builtin, default));
        // A zoom the cutter chose, or any stone but the stand-in, is left alone.
        assert!(!is_unframed_stand_in(PlanesOwner::Builtin, default + 0.5));
        assert!(!is_unframed_stand_in(
            PlanesOwner::Editor { generation: 1 },
            default
        ));
    }

    #[test]
    fn the_stand_in_fits_further_out_than_the_default_pose() {
        let planes = pleochroma::geometry::cuts::StandardGemCuts::standard_round_brilliant();
        let radius = planar_bounding_radius(&StoneGeometryBuf {
            planes,
            ..StoneGeometryBuf::default()
        })
        .expect("the built-in round brilliant closes");
        assert!(fit_distance_for_view(radius, 1.0) > DEFAULT_POSE.distance);
    }

    #[test]
    fn only_a_camera_the_app_placed_counts_as_unzoomed() {
        use super::{is_unzoomed, note_auto_framed};
        assert!(is_unzoomed(DEFAULT_POSE.distance), "the default, and Reset");
        assert!(
            !is_unzoomed(DEFAULT_POSE.distance + 0.7),
            "a wheel zoom or a Fit is the cutter's"
        );
        note_auto_framed(3.9);
        assert!(is_unzoomed(3.9), "where the last load framed the stone");
        assert!(!is_unzoomed(3.2));
        assert!(is_unzoomed(DEFAULT_POSE.distance));
    }

    /// The stone's outline as `(top, bottom)` pixels from the picture's top, for the camera at
    /// `distance` with the stone `shift` half-heights below the centre.
    fn outline_rows(radius: f32, distance: f32, shift: f32, height: f32) -> (f32, f32) {
        let tan_half = (pleochroma::optics::raytracer::DEFAULT_FOV_DEG.to_radians() * 0.5).tan();
        // A sphere at `distance` spans `r / sqrt(d^2 - r^2)` of the view's tangent.
        let outline = radius / distance.mul_add(distance, -radius * radius).sqrt();
        let half = outline / tan_half * height * 0.5;
        let centre = (height * 0.5) * (1.0 + shift);
        (centre - half, centre + half)
    }

    #[test]
    fn the_wheel_reaches_the_banded_fit_and_zooms_past_it() {
        let radius = 1.5;
        let (min, max) = orbit_distance_bounds(radius);
        // Nothing over a wide picture: the plain range.
        let (plain_min, plain_max) = zoom_bounds(radius, [1000.0, 650.0, 0.0, 0.0]);
        assert!((plain_min - min).abs() < 1e-6 && (plain_max - max).abs() < 1e-4);
        // A banner, the figures card and the scrubber leave a band of 0.45: Fit lies past the
        // plain far end, and the wheel's far end lies past Fit by the plain range's headroom.
        let picture = [1000.0, 650.0, 300.0, 57.0];
        let (fit, _) = framed_view(radius, picture[0], picture[1], picture[2], picture[3]);
        assert!(
            fit > max,
            "the band's fit is past the plain range: {fit} vs {max}"
        );
        let (banded_min, far) = zoom_bounds(radius, picture);
        assert!((banded_min - min).abs() < 1e-6);
        let headroom = max / fit_distance_for_view(radius, 1.0);
        assert!(
            fit.mul_add(-headroom, far).abs() < 1e-4,
            "{far} vs {fit} * {headroom}"
        );
    }

    #[test]
    fn the_stone_is_framed_in_the_band_the_overlays_leave_free() {
        let (width, height) = (1000.0, 650.0);
        let radius = 1.5_f32;
        let wide = f64::from(radius);
        let (min, _) = orbit_distance_bounds(wide);
        // Nothing over the picture: the whole-picture distance, centred.
        let (whole, centred) = framed_view(wide, width, height, 0.0, 0.0);
        assert!(
            (whole - fit_distance_for_view(wide, width / height).max(min)).abs() < 1e-6,
            "no covers keep the old distance"
        );
        assert!(centred.abs() < 1e-9);
        // A banner and a figures bar over the top, the scrubber under: the stone moves back and
        // down, and its whole outline lies in the free band.
        let (top, bottom) = (262.0, 54.0);
        let (distance, shift) = framed_view(wide, width, height, top, bottom);
        assert!(distance > whole, "the band is smaller than the picture");
        assert!((shift - (top - bottom) / height).abs() < 1e-6);
        assert!(shift > 0.0, "the stone moves down");
        let (first, last) = outline_rows(radius, distance, shift, height);
        assert!(
            first >= top - 0.5,
            "the stone's top clears the covers: {first}"
        );
        assert!(
            last <= height - bottom + 0.5,
            "the stone's bottom clears the scrubber: {last}"
        );
        // A top cover alone moves the stone down and back by its own share.
        let (top_only, top_shift) = framed_view(wide, width, height, top, 0.0);
        assert!(top_only > whole);
        assert!((top_shift - top / height).abs() < 1e-6);
        let (first, last) = outline_rows(radius, top_only, top_shift, height);
        assert!(first >= top - 0.5 && last <= height + 0.5);
    }

    #[test]
    fn a_tiny_band_frames_the_whole_picture() {
        let (radius, width, height) = (1.5, 800.0, 600.0);
        let whole = framed_view(radius, width, height, 0.0, 0.0);
        // Covers that leave under 40 % of the height free.
        assert_eq!(framed_view(radius, width, height, 300.0, 100.0), whole);
        // Covers that exceed the picture, and inputs that are not numbers.
        assert_eq!(framed_view(radius, width, height, 900.0, 900.0), whole);
        assert_eq!(framed_view(radius, width, height, f32::NAN, 0.0), whole);
        assert_eq!(
            framed_view(radius, width, height, 0.0, f32::INFINITY),
            whole
        );
        // An unsized picture counts as square, centred.
        let (distance, shift) = framed_view(radius, 0.0, 0.0, 10.0, 10.0);
        assert!((distance - fit_distance_for_view(radius, 1.0)).abs() < 1e-6);
        assert!(shift.abs() < 1e-9);
    }

    #[test]
    fn a_letterboxed_image_counts_the_covers_that_reach_into_it() {
        // The solid raster fills the viewport.
        assert_eq!(
            shown_picture((1000.0, 600.0), (120.0, 30.0), None),
            [1000.0, 600.0, 120.0, 30.0]
        );
        // A 2:1 image in a 1000 x 600 viewport is 1000 x 500 with 50 px bars above and below.
        let [width, height, top, bottom] = shown_picture((1000.0, 600.0), (120.0, 30.0), Some(2.0));
        assert!((width - 1000.0).abs() < 1e-3 && (height - 500.0).abs() < 1e-3);
        assert!((top - 70.0).abs() < 1e-3 && bottom.abs() < 1e-3);
        // A viewport not laid out yet leaves the image's own aspect.
        assert_eq!(
            shown_picture((0.0, 0.0), (120.0, 30.0), Some(1.5)),
            [1.5, 1.0, 0.0, 0.0]
        );
    }

    #[test]
    fn an_unsized_picture_counts_as_square() {
        assert!((ratio(0.0, 400.0) - 1.0).abs() < 1e-6);
        assert!((ratio(800.0, 400.0) - 2.0).abs() < 1e-6);
    }
}
