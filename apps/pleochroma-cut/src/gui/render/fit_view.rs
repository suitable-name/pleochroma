//! The app's own framing of the stone: the pose pills' "Fit" (`ViewportModel.set_view(5)`), the
//! framing of a newly loaded design ([`auto_frame_distance`]) and the startup framing of the
//! stand-in stone ([`frame_stand_in_stone`]). Each yields a [`Framing`]: the orbit distance that
//! shows the whole stone in the picture on screen, and the vertical shift that moves the stone
//! into the part of the picture the overlays leave free. The band-aware camera math itself
//! (`Framing`, `framed_view`, the zoom range) lives in `pleochroma_solid::preview::camera`;
//! this module only says which stone and which picture (`FreeBand`) are on screen.
//!
//! The toolbar rows, the banners, the hint line and the figures card lie over the top of the
//! design picture, the Cut To scrubber and the caption over its bottom. The viewport publishes
//! their extents (`SolidPreviewModel.frame-top-cover` and `frame-bottom-cover`), and
//! the crate's `framed_view` fits the stone into the free band between them and centres it
//! there. The shift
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
//!   is on screen it keeps the drawn frame's radius when that is larger, since the Cut slider
//!   draws the partly cut stone, which can be bigger than the finished one.
//! - The image. The camera's field of view is the vertical one, so a picture taller than
//!   wide needs the stone further away (`fit_distance_for_view`).

use crate::{
    MainWindow, SolidPreviewModel,
    bridge::render_thread::{PlanesOwner, RenderContext},
};
use pleochroma::{geometry::plane::GpuFacetPlane, optics::raytracer::DEFAULT_POSE};
use pleochroma_solid::preview::{
    StoneGeometryBuf,
    camera::{Framing, FreeBand, MIN_BAND_FRACTION, planar_bounding_radius},
};
use slint::ComponentHandle;
use std::{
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

impl<T> Default for PlanarRadiusCache<T> {
    fn default() -> Self {
        Self { measured: None }
    }
}

impl<T> PlanarRadiusCache<T> {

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

crate::gui::window_local::window_local! {
    /// Fit runs on the UI thread only.
    static PLANAR_RADIUS: PlanarRadiusCache<Vec<GpuFacetPlane>>, holds: |_| false;
}

/// The picture the stone is framed in, from the viewport's size and the overlay covers (both
/// over the viewport).
///
/// `image_aspect` is the traced image's own aspect, which is letterboxed into the viewport
/// (`image-fit: contain`); the covers only count where they reach into the image. `None` is the
/// solid raster, which fills the viewport.
fn shown_picture(view: (f32, f32), covers: (f32, f32), image_aspect: Option<f32>) -> FreeBand {
    let (view_width, view_height) = view;
    let (top, bottom) = covers;
    let Some(aspect) = image_aspect else {
        return FreeBand::new(view_width, view_height, top, bottom);
    };
    if view_width.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater)
        || view_height.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater)
    {
        return FreeBand::new(aspect, 1.0, 0.0, 0.0);
    }
    let height = view_height.min(view_width / aspect);
    let pad = (view_height - height) * 0.5;
    FreeBand::new(
        height * aspect,
        height,
        (top - pad).max(0.0),
        (bottom - pad).max(0.0),
    )
}

/// The viewport's size and overlay covers as the solid picture shows them.
fn viewport_picture(
    solid: &SolidPreviewModel,
    mode: crate::gui::view_modes::EditViewMode,
    render_size: (u32, u32),
) -> FreeBand {
    let covers = (solid.get_frame_top_cover(), solid.get_frame_bottom_cover());
    picture_for_mode(
        mode,
        render_size,
        (solid.get_viewport_width(), solid.get_viewport_height()),
        covers,
    )
}

/// The band every framing path uses (explicit Fit, automatic framing at a load, the startup
/// stand-in and the resize reframing): in a traced mode the traced image of `render_size`
/// letterboxed into the `view`, otherwise the whole viewport.
fn picture_for_mode(
    mode: crate::gui::view_modes::EditViewMode,
    render_size: (u32, u32),
    view: (f32, f32),
    covers: (f32, f32),
) -> FreeBand {
    shown_picture(view, covers, traced_aspect(mode, render_size))
}

/// The Fit framing for the picture on screen now ([`fit_basis`] framed).
pub fn fit_distance(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    frame_radius: &Mutex<f64>,
) -> Framing {
    let (radius, band) = fit_basis(ui, render_ctx, frame_radius);
    Framing::of(radius, band)
}

/// What Fit frames: the radius of the stone to show and the picture it is shown in, for the
/// picture on screen now. The crate's `standard_view` turns them into the Fit pose.
///
/// In a traced-only mode (Path-Traced, Ray-Traced) the measured radius is also stored as the
/// frame radius, so the zoom clamp that reads it afterwards does not pull the fitted
/// camera back in.
///
/// The stone is measured at most once per plane set ([`PlanarRadiusCache`]), outside the
/// `RenderContext` lock, which the render thread shares.
pub fn fit_basis(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    frame_radius: &Mutex<f64>,
) -> (f64, FreeBand) {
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
    let picture = viewport_picture(&solid, mode, render_size);
    // Concave tools only remove material, so the planes alone bound the stone.
    let current = PLANAR_RADIUS.with_mut(|cache| {
        cache.get_or_measure(&planes, || {
            planar_bounding_radius(&StoneGeometryBuf {
                planes: planes.as_ref().clone(),
                ..StoneGeometryBuf::default()
            })
        })
    });
    let radius = read_frame_radius(frame_radius, current, traced_only);
    (radius, picture)
}

/// The radius Fit takes from the measured stone (`current`) and the stored frame radius
/// ([`fit_radius`]), read through a poisoned lock.
///
/// A traced-only mode also stores the radius it returns as the frame radius.
fn read_frame_radius(frame_radius: &Mutex<f64>, current: Option<f64>, traced_only: bool) -> f64 {
    let mut stored = frame_radius.lock().unwrap_or_else(PoisonError::into_inner);
    let radius = fit_radius(current, *stored, traced_only);
    if traced_only {
        *stored = radius;
    }
    drop(stored);
    radius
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
    let (planes, render_size) = {
        let ctx = RenderContext::lock(render_ctx);
        if !is_unframed_stand_in(ctx.planes_owner, ctx.distance) {
            return;
        }
        (Arc::clone(&ctx.active_planes), (ctx.width, ctx.height))
    };
    // Measured outside the `RenderContext` lock, which the render thread shares.
    let radius = PLANAR_RADIUS.with_mut(|cache| {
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
    let framing = shown_framing(ui, radius, render_size);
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

crate::gui::window_local::window_local! {
    /// The distance [`auto_frame_distance`] last chose (UI thread only), so a later load can tell
    /// "still where the app put the camera" from "the cutter zoomed".
    static AUTO_FRAMED: Option<f32>, holds: |_| false;
}

/// Whether the cutter has not chosen the zoom: the camera sits at the default pose distance
/// (also what Reset Camera restores) or where [`auto_frame_distance`] last put it. Anything
/// else is a wheel zoom or a Fit, which a load leaves alone.
pub fn is_unzoomed(distance: f32) -> bool {
    (distance - DEFAULT_POSE.distance).abs() < 1e-4
        || AUTO_FRAMED.with(|framed| *framed)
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
/// per load, not per edit. A zoomed view is asked about first, so it costs no solid.
pub fn auto_frame_distance(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    planes: &[GpuFacetPlane],
) -> Option<Framing> {
    let render_size = unzoomed_size(render_ctx)?;
    let radius = stone_radius(planes)?;
    Some(shown_framing(ui, radius, render_size))
}

/// The radius of the stone `planes` closes, `None` when they close no solid. It builds the
/// solid, so call it on a worker where one has the planes.
pub fn stone_radius(planes: &[GpuFacetPlane]) -> Option<f64> {
    #[cfg(feature = "ui-harness")]
    crate::harness_support::note_stone_measured();
    planar_bounding_radius(&StoneGeometryBuf {
        planes: planes.to_vec(),
        ..StoneGeometryBuf::default()
    })
}

/// [`auto_frame_distance`] for a `radius` that is known already: `None` when the cutter's own
/// zoom is to be kept.
pub fn framing_of(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    radius: f64,
) -> Option<Framing> {
    let render_size = unzoomed_size(render_ctx)?;
    Some(shown_framing(ui, radius, render_size))
}

/// The render size while the cutter has not chosen the zoom, `None` once they have.
fn unzoomed_size(render_ctx: &Arc<Mutex<RenderContext>>) -> Option<(u32, u32)> {
    let (current, render_size) = {
        let ctx = RenderContext::lock(render_ctx);
        (ctx.distance, (ctx.width, ctx.height))
    };
    is_unzoomed(current).then_some(render_size)
}

/// The framing of a stone of `radius` in the picture the cutter is looking at, free band between
/// the overlays included. In a traced mode the picture is the traced image letterboxed into the
/// viewport (the same band explicit Fit uses, [`fit_basis`]), not the whole viewport.
fn shown_framing(ui: &MainWindow, radius: f64, render_size: (u32, u32)) -> Framing {
    Framing::of(radius, shown_band(ui, render_size))
}

/// The picture on screen now for a render of `render_size`: the one band automatic framing, the
/// resize reframing and explicit Fit all use.
fn shown_band(ui: &MainWindow, render_size: (u32, u32)) -> FreeBand {
    let solid = ui.global::<SolidPreviewModel>();
    let mode = crate::gui::view_modes::EditViewMode::from_raw(solid.get_view_mode());
    viewport_picture(&solid, mode, render_size)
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
/// distance; only the app's own shift follows the free band ([`follow_band`]). The picture of a
/// render job keeps the job's own camera.
pub fn reframe_for_viewport(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    reframe(render_ctx, |render_size| shown_band(ui, render_size));
}

/// [`reframe_for_viewport`] with the free band of the picture, for a render of the given size,
/// taken from `band_of`.
fn reframe(render_ctx: &Mutex<RenderContext>, band_of: impl Fn((u32, u32)) -> FreeBand) {
    let (owner, current, current_shift, planes, render_size) = {
        let ctx = RenderContext::lock(render_ctx);
        (
            ctx.planes_owner,
            ctx.distance,
            ctx.frame_shift,
            Arc::clone(&ctx.active_planes),
            (ctx.width, ctx.height),
        )
    };
    if matches!(owner, PlanesOwner::Job { .. }) {
        return;
    }
    let auto_framed = AUTO_FRAMED.with(|framed| *framed)
        .is_some_and(|framed| (current - framed).abs() < 1e-4);
    if !auto_framed {
        follow_band(render_ctx, current_shift, band_of(render_size));
        return;
    }
    // Measured outside the `RenderContext` lock, which the render thread shares.
    let radius = PLANAR_RADIUS.with_mut(|cache| {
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
    let framing = Framing::of(radius, band_of(render_size));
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
/// A current shift of `0.0` is a framing that wants the stone centred (Product Shot) and is
/// left alone; so is a band too small to frame into ([`band_shift`]). A
/// DESIRED shift of zero (the overlays that offset the stone are gone, or cover top and bottom
/// equally) is followed like any other: the stone moves back to the center.
fn follow_band(render_ctx: &Mutex<RenderContext>, current: f32, band: FreeBand) {
    if current.abs() < 1e-6 {
        return;
    }
    let Some(shift) = band_shift(band) else {
        return;
    };
    if (shift - current).abs() < 1e-4 {
        return;
    }
    let mut ctx = RenderContext::lock(render_ctx);
    // The lock was released meanwhile: only a shift nobody changed.
    if (ctx.frame_shift - current).abs() < 1e-6 {
        ctx.frame_shift = shift;
        ctx.dirty = true;
    }
}

/// The shift that centres the stone in the free band of `picture`, or `None` when the band is
/// too small to frame into (the crate's `framed_view` then frames the whole picture). Unlike the
/// shift itself, which is `0.0` for a centred band, `None` says "leave the camera alone".
fn band_shift(picture: FreeBand) -> Option<f32> {
    let FreeBand {
        width,
        height,
        top,
        bottom,
    } = picture;
    let finite = [width, height, top, bottom].iter().all(|v| v.is_finite());
    if !finite || width <= 0.0 || height <= 0.0 {
        return None;
    }
    let (top, bottom) = (top.max(0.0), bottom.max(0.0));
    (height - top - bottom >= MIN_BAND_FRACTION * height).then_some((top - bottom) / height)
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
mod tests;
