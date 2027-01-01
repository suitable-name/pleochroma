//! Drawing a scene: the frame renderer, the request it answers and the pick buffer it
//! returns with a frame.
//!
//! The renderer draws on the calling thread; each front end decides when it is called (the
//! desktop on its render thread, the browser on the page). It keeps the composed frame it
//! drew last. A request that differs from the last one only in the hover marker reuses that
//! frame and draws just the marker, so moving the pointer over the rough costs a copy, not a
//! raster.
//!
//! A frame is returned as plain RGBA bytes with its size ([`ViewFrame`]). A frame for a
//! window carries, besides the pixels, the pick buffer of exactly those pixels, the camera
//! and the image area ([`RenderedFrame`]): the window takes all of them together, so a pick
//! never reads a buffer that belongs to other pixels.

use super::{
    compose::{self, HOVER_MARK, INCLUSION_EDGE, Layers, ROUGH_EDGE, RoughLayer, SAW_EDGE},
    picking::{BoxTarget, surviving_points},
    scene::{BASE_GREY, FitScene, ModelScene, Scene, SceneKind},
};
use glam::Vec3;
use pleochroma::{geometry::stone_metrics::SolidMesh, optics::raytracer::Camera};
use pleochroma_solid::{
    preview::{
        CameraPose,
        camera::{fit_distance_for_radius, orbit_distance_bounds},
    },
    raster::{FillMode, MAX_FRAME_PIXELS, SolidRasterizer, SolidStyle, project_point},
};
use std::sync::Arc;

/// The vertical field of view every viewport of the app uses.
pub const FIELD_OF_VIEW: f32 = 42.0;

/// The frame background: the theme's `bg-input` color (`#12141c`).
pub const BACKGROUND: [u8; 4] = [0x12, 0x14, 0x1c, 0xff];

/// The yaw of the reset view.
pub const RESET_YAW: f32 = 0.60;

/// The pitch of the reset view.
pub const RESET_PITCH: f32 = 0.45;

/// The camera every frame is drawn with.
///
/// `None` when the pose does not make a camera: nothing is drawn or picked for it.
#[must_use]
pub fn camera_for(pose: CameraPose) -> Option<Camera> {
    Camera::new(pose.yaw, pose.pitch, pose.distance, FIELD_OF_VIEW)
        .ok()
        .map(|camera| camera.with_roll(pose.roll))
}

/// How much further out the camera must be for an image of `aspect` than for a square one.
///
/// `aspect` is the image's width over its height. The field of view is the vertical one, so a
/// tall image needs `1 / aspect` times the distance.
#[must_use]
pub fn widen(aspect: f32) -> f32 {
    if aspect.is_finite() && aspect > 0.0 {
        1.0 / aspect.min(1.0)
    } else {
        1.0
    }
}

/// The reset view for an image of `aspect` (width over height).
///
/// The standard angle, at a distance that frames the unit sphere of a scene and is further
/// out for a tall image.
#[must_use]
pub fn reset_pose(aspect: f32) -> CameraPose {
    let (near, far) = orbit_distance_bounds(super::scene::SCENE_RADIUS);
    CameraPose {
        roll: 0.0,
        pan: [0.0, 0.0],
        yaw: RESET_YAW,
        pitch: RESET_PITCH,
        distance: (fit_distance_for_radius(super::scene::SCENE_RADIUS) * widen(aspect))
            .clamp(near, far),
    }
}

/// The camera `distance` after the image changed from `old_aspect` to `new_aspect`.
///
/// The zoom the user chose relative to the framing is kept, so the scene still fits the
/// narrower side.
#[must_use]
pub fn refit_distance(distance: f32, old_aspect: f32, new_aspect: f32) -> f32 {
    let (near, far) = orbit_distance_bounds(super::scene::SCENE_RADIUS);
    (distance * widen(new_aspect) / widen(old_aspect)).clamp(near, far)
}

/// What the pointer is over, as far as the drawing is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Hover {
    /// Nothing worth marking.
    #[default]
    None,
    /// An edge or corner of the rough block, marked on top of the frame.
    Box(BoxTarget),
    /// A facet of the model, outlined (the face-from-view mode).
    Facet(usize),
}

/// How the faces of the cuts are drawn in the model view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CutFaces {
    /// Each cut's faces carry the cut's color.
    Tinted,
    /// The faces keep the color of the rough.
    Plain,
}

impl CutFaces {
    /// Whether the faces are tinted.
    #[must_use]
    pub const fn tinted(self) -> bool {
        matches!(self, Self::Tinted)
    }

    /// `Tinted` for `true`, as the window's checkbox says.
    #[must_use]
    pub const fn of(tinted: bool) -> Self {
        if tinted { Self::Tinted } else { Self::Plain }
    }
}

/// The switches of a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderOptions {
    /// Model: how the faces of the cuts are drawn.
    pub cut_faces: CutFaces,
    /// Fit: draw the rough as a glass volume.
    pub show_rough: bool,
    /// Fit: draw the saw pieces.
    pub show_saw: bool,
    /// Fit: draw the stones.
    pub show_stones: bool,
    /// Model: the cut whose face is outlined.
    pub selected_cut: Option<usize>,
    /// Fit: the design group whose stones are outlined.
    pub highlight_group: Option<usize>,
    /// What the pointer is over.
    pub hover: Hover,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            cut_faces: CutFaces::Tinted,
            show_rough: true,
            show_saw: true,
            show_stones: true,
            selected_cut: None,
            highlight_group: None,
            hover: Hover::None,
        }
    }
}

/// One frame to draw.
pub struct RenderRequest {
    /// Increases with every request; the UI drops a frame older than the one it shows.
    pub generation: u64,
    /// The scene to draw.
    pub scene: Arc<Scene>,
    /// The camera.
    pub pose: CameraPose,
    /// The frame size in pixels.
    pub size: (u32, u32),
    /// The image area in logical pixels the frame is drawn for.
    ///
    /// The window maps a pointer position to the frame's pixels with it.
    pub area: (f32, f32),
    /// The switches.
    pub options: RenderOptions,
}

/// The pick buffer of a frame drawn from a scene.
///
/// The buffer is shared: a copy of the snapshot costs a reference count, so handing it out
/// with a frame is free and the caller may scan an older snapshot while the next frame is
/// drawn.
#[derive(Debug, Default, Clone)]
pub struct PickSnapshot {
    /// The scene the buffer belongs to.
    pub serial: u64,
    /// The buffer's width in pixels.
    pub width: u32,
    /// The buffer's height in pixels.
    pub height: u32,
    /// `facet id + 1` per pixel, `0` for background.
    pub pick: Arc<Vec<u32>>,
}

impl PickSnapshot {
    /// The facet under the point `(fx, fy)` of the image, both in `0..1` from the top
    /// left.
    #[must_use]
    pub fn facet_at(&self, fx: f32, fy: f32) -> Option<usize> {
        if self.width == 0
            || self.height == 0
            || !(0.0..1.0).contains(&fx)
            || !(0.0..1.0).contains(&fy)
        {
            return None;
        }
        // fx and fy lie in 0..1, so the products are non-negative and below the image size.
        let x = pleochroma::cast::f32_to_usize(fx * self.width as f32);
        let y = pleochroma::cast::f32_to_usize(fy * self.height as f32);
        let value = *self.pick.get(y * self.width as usize + x)?;
        value.checked_sub(1).map(|facet| facet as usize)
    }
}

/// A finished frame: plain RGBA8 pixels and their size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewFrame {
    /// `width * height * 4` bytes, rows from the top.
    pub rgba: Vec<u8>,
    /// The frame's width in pixels.
    pub width: u32,
    /// The frame's height in pixels.
    pub height: u32,
}

/// What the window needs of a frame besides its pixels.
///
/// It is the camera and the image area the frame was drawn for, and its pick buffer; all
/// taken over together with the pixels.
#[derive(Debug, Clone)]
pub struct FrameMeta {
    /// The camera the frame was drawn with.
    pub pose: CameraPose,
    /// The image area in logical pixels the frame was drawn for.
    pub area: (f32, f32),
    /// The pick buffer of exactly these pixels; empty when nothing was drawn.
    pub pick: PickSnapshot,
}

/// A finished frame: its pixels and what they were drawn for.
pub struct RenderedFrame {
    /// The generation of the request it answers.
    pub generation: u64,
    /// The pixels.
    pub frame: ViewFrame,
    /// What the pixels were drawn for.
    pub meta: FrameMeta,
}

/// The size of the frame drawn for a size the rasterizer refuses: one background pixel.
const REFUSED_SIZE: (u32, u32) = (1, 1);

/// Everything that decides the composed frame except the hover marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FrameKey {
    serial: u64,
    pose: [u32; 4],
    size: (u32, u32),
    options: RenderOptions,
}

impl FrameKey {
    /// The key of `request`, with the options reduced to what changes the raster of its scene.
    ///
    /// A model scene ignores the layer switches and the outlined design group, a fit scene
    /// ignores the cut tint, the selected cut and the facet hover, and a box hover is only a
    /// marker drawn afterwards.
    fn of(request: &RenderRequest) -> Self {
        let options = request.options;
        let options = match request.scene.kind {
            SceneKind::Model(_) => RenderOptions {
                show_rough: false,
                show_saw: false,
                show_stones: false,
                highlight_group: None,
                hover: match options.hover {
                    Hover::Facet(id) => Hover::Facet(id),
                    Hover::None | Hover::Box(_) => Hover::None,
                },
                ..options
            },
            SceneKind::Fit(_) => RenderOptions {
                cut_faces: CutFaces::Plain,
                selected_cut: None,
                hover: Hover::None,
                ..options
            },
        };
        Self {
            serial: request.scene.serial,
            pose: [
                request.pose.yaw.to_bits(),
                request.pose.pitch.to_bits(),
                request.pose.distance.to_bits(),
                request.pose.roll.to_bits(),
            ],
            size: request.size,
            options,
        }
    }
}

/// Sizes `raster` to `size`; `false` (after a warning) when the size is one it refuses, so the
/// pass is skipped and the frame stays empty.
fn resized(raster: &mut SolidRasterizer, size: (u32, u32)) -> bool {
    match raster.resize(size.0, size.1) {
        Ok(()) => true,
        Err(error) => {
            tracing::warn!("Rough planner: a pass is not drawn: {error}");
            false
        }
    }
}

/// A style for a pass that only draws edges: no fill shows, the edges are opaque.
fn edge_pass_style(edge: [u8; 3]) -> SolidStyle {
    SolidStyle {
        background: [0, 0, 0, 0],
        fill_mode: FillMode::Transparent,
        edge_color: edge,
        show_orientation_marker: false,
        ..SolidStyle::default()
    }
}

/// The style of the model view: base faces grey, cut faces tinted, the selected cut's face
/// outlined, the hovered facet marked.
fn model_style(scene: &ModelScene, options: &RenderOptions) -> SolidStyle {
    let mut selected = vec![false; scene.base_facets + scene.cut_count];
    if let Some(cut) = options.selected_cut
        && let Some(flag) = selected.get_mut(scene.base_facets + cut)
    {
        *flag = true;
    }
    SolidStyle {
        background: BACKGROUND,
        base_color: BASE_GREY,
        facet_base_colors: scene.facet_colors(options.cut_faces.tinted()),
        selected,
        hovered: match options.hover {
            Hover::Facet(id) => u32::try_from(id).ok(),
            Hover::None | Hover::Box(_) => None,
        },
        show_orientation_marker: false,
        ..SolidStyle::default()
    }
}

/// Draws the marker of a hovered edge or corner of the rough block on `out`: `world` are
/// the points of the target that the cuts left (see [`surviving_points`]).
fn draw_box_hover(
    out: &mut [u8],
    size: (u32, u32),
    camera: &Camera,
    target: BoxTarget,
    world: &[Vec3],
) {
    let points: Vec<(f32, f32)> = world
        .iter()
        .filter_map(|&p| project_point(camera, p, size.0, size.1).map(|s| (s.0, s.1)))
        .collect();
    match (target, points.as_slice()) {
        (BoxTarget::Edge(_), &[a, b]) => compose::draw_line(out, size, a, b, 3, HOVER_MARK),
        (BoxTarget::Corner(_), &[c]) => compose::draw_dot(out, size, c, 6, HOVER_MARK),
        _ => {}
    }
}

/// The renderer's state: the composed frame and what it was drawn for.
///
/// The rasterizers draw the stones or the model, the rough, the saw pieces and the inclusion
/// shells.
pub struct ViewRenderer {
    main: SolidRasterizer,
    rough: SolidRasterizer,
    saw: SolidRasterizer,
    /// The model's inclusion shells, drawn as a pass of their own.
    ///
    /// They show through the opaque rough, and their pick buffer is only read as coverage,
    /// never published.
    inclusions: SolidRasterizer,
    /// The composed frame without the hover marker; always `size * 4` bytes long.
    base: Vec<u8>,
    key: Option<FrameKey>,
    /// Whether the raster of `base` was drawn (not refused, not skipped).
    drawn: bool,
    /// The key `pick` belongs to.
    pick_key: Option<FrameKey>,
    /// The pick buffer of `base`, handed out with every frame.
    pick: PickSnapshot,
    /// The style of the fit scene drawn last, which never changes for a scene.
    fit_style: Option<(u64, SolidStyle)>,
    /// The pick buffer handed out last.
    latest_pick: Option<Arc<Vec<u32>>>,
    /// The pick buffer handed out before the last one, which the caller has most likely let
    /// go of: filled again instead of allocating a new one.
    spare_pick: Option<Arc<Vec<u32>>>,
    /// The most pixels a frame may have; a larger one is refused. The rasterizer's own limit.
    pixel_limit: usize,
}

impl Default for ViewRenderer {
    fn default() -> Self {
        Self {
            main: SolidRasterizer::one_pixel(),
            rough: SolidRasterizer::one_pixel(),
            saw: SolidRasterizer::one_pixel(),
            inclusions: SolidRasterizer::one_pixel(),
            base: Vec::new(),
            key: None,
            drawn: false,
            pick_key: None,
            pick: PickSnapshot::default(),
            fit_style: None,
            latest_pick: None,
            spare_pick: None,
            pixel_limit: MAX_FRAME_PIXELS,
        }
    }
}

impl ViewRenderer {
    /// Draws `request` and returns its pixels alone (the thumbnails need no pick buffer).
    #[must_use]
    pub fn render(&mut self, request: &RenderRequest) -> ViewFrame {
        self.frame(request, false).frame
    }

    /// Draws `request` and returns the frame for a window: the pixels with the pick buffer
    /// and the camera and area they were drawn for, as one value.
    #[must_use]
    pub fn render_frame(&mut self, request: &RenderRequest) -> RenderedFrame {
        self.frame(request, true)
    }

    /// Whether a frame of `size` is one the renderer draws.
    fn accepts(&self, size: (u32, u32)) -> bool {
        u64::from(size.0) * u64::from(size.1) <= u64::try_from(self.pixel_limit).unwrap_or(u64::MAX)
    }

    /// Makes `self.base` exactly `size * 4` bytes of frame: a base that a refused pass left
    /// short is the plain background, so copying it into the output never meets another length.
    fn complete_base(&mut self, size: (u32, u32)) {
        let pixels = (size.0 as usize) * (size.1 as usize);
        if self.base.len() != pixels * 4 {
            self.base.clear();
            self.base
                .extend(BACKGROUND.iter().copied().cycle().take(pixels * 4));
        }
    }

    /// [`Self::render`] and [`Self::render_frame`]: `with_pick` also builds the pick buffer.
    fn frame(&mut self, request: &RenderRequest, with_pick: bool) -> RenderedFrame {
        let wanted = request.size;
        let sized = wanted.0 > 0 && wanted.1 > 0;
        let accepted = sized && self.accepts(wanted);
        // A canvas of no size or a size that is refused draws one background pixel and no
        // pick: the next request of another size draws normally.
        let size = if accepted { wanted } else { REFUSED_SIZE };
        let key = FrameKey::of(request);
        if self.key.as_ref() != Some(&key) {
            self.drawn = if accepted {
                self.draw_base(request, size)
            } else {
                if sized {
                    tracing::warn!("Rough planner: a frame of {wanted:?} pixels is not drawn");
                }
                self.base.clear();
                false
            };
            self.complete_base(size);
            self.key = Some(key);
        }
        if with_pick && self.pick_key.as_ref() != Some(&key) {
            self.pick = self.snapshot(request.scene.serial);
            self.pick_key = Some(key);
        }
        let mut rgba = self.base.clone();
        if let (Hover::Box(target), SceneKind::Model(model)) =
            (request.options.hover, &request.scene.kind)
            && let Some(world) = surviving_points(target, model.half_extents, &model.cut_planes)
            && let Some(camera) = camera_for(request.pose)
        {
            draw_box_hover(&mut rgba, size, &camera, target, &world);
        }
        RenderedFrame {
            generation: request.generation,
            frame: ViewFrame {
                rgba,
                width: size.0,
                height: size.1,
            },
            meta: FrameMeta {
                pose: request.pose,
                area: request.area,
                pick: self.pick.clone(),
            },
        }
    }

    /// The pick buffer of the raster just drawn, copied out of the main rasterizer; empty when
    /// nothing was drawn (the pixels are then the plain background).
    fn snapshot(&mut self, serial: u64) -> PickSnapshot {
        if !self.drawn {
            return PickSnapshot {
                serial,
                ..PickSnapshot::default()
            };
        }
        let mut buffer = self
            .spare_pick
            .take()
            .and_then(|spare| Arc::try_unwrap(spare).ok())
            .unwrap_or_default();
        buffer.clear();
        buffer.extend_from_slice(self.main.pick());
        let fresh = Arc::new(buffer);
        self.spare_pick = self.latest_pick.replace(Arc::clone(&fresh));
        PickSnapshot {
            serial,
            width: self.main.width(),
            height: self.main.height(),
            pick: fresh,
        }
    }

    /// Draws the raster and the composed passes of `request` into `self.base`. Returns whether
    /// the main raster was drawn; when not, `self.base` may be short ([`Self::complete_base`]).
    fn draw_base(&mut self, request: &RenderRequest, size: (u32, u32)) -> bool {
        self.base.clear();
        if !resized(&mut self.main, size) {
            // A size the rasterizer refuses draws nothing.
            return false;
        }
        // A pose that makes no camera draws the empty frame.
        let Some(camera) = camera_for(request.pose) else {
            return false;
        };
        match &request.scene.kind {
            SceneKind::Model(model) => {
                let style = model_style(model, &request.options);
                // A mesh the rasterizer cannot number draws nothing, like a refused size.
                if self.main.try_render(&model.mesh, &camera, &style).is_err() {
                    return false;
                }
                self.base.extend_from_slice(self.main.color());
                self.draw_inclusions(model, &camera, size);
                true
            }
            SceneKind::Fit(fit) => {
                self.draw_fit(request.scene.serial, fit, &camera, size, &request.options)
            }
        }
    }

    /// Composes the model's inclusion shells over the opaque rough in `self.base`.
    ///
    /// The shells have a transparent pass of their own, so the rough does not hide them. They
    /// are tinted where they cover and edged. Nothing of them reaches the published pick buffer
    /// (`self.main.pick`), so Face from View, the hover and a click see the rough only.
    fn draw_inclusions(&mut self, model: &ModelScene, camera: &Camera, size: (u32, u32)) {
        if model.inclusions.rings.is_empty() {
            return;
        }
        if !resized(&mut self.inclusions, size) {
            return;
        }
        let edges = edge_pass_style(INCLUSION_EDGE);
        if self
            .inclusions
            .try_render(&model.inclusions, camera, &edges)
            .is_err()
        {
            return;
        }
        compose::compose(
            &mut self.base,
            &Layers {
                rough: None,
                inclusions: Some(RoughLayer {
                    edges: self.inclusions.color(),
                    cover: self.inclusions.pick(),
                }),
                saw: None,
            },
        );
    }

    /// The fit scene: stones, then the rough and the saw pieces composed over them, then
    /// the outline of the highlighted design. Returns whether the stones were drawn.
    fn draw_fit(
        &mut self,
        serial: u64,
        fit: &FitScene,
        camera: &Camera,
        size: (u32, u32),
        options: &RenderOptions,
    ) -> bool {
        if self
            .fit_style
            .as_ref()
            .is_none_or(|(known, _)| *known != serial)
        {
            let style = SolidStyle {
                background: BACKGROUND,
                facet_base_colors: fit.facet_colors.clone(),
                show_orientation_marker: false,
                ..SolidStyle::default()
            };
            self.fit_style = Some((serial, style));
        }
        let Some((_, style)) = &self.fit_style else {
            return false;
        };
        let nothing = SolidMesh::default();
        let stones = if options.show_stones {
            &fit.stones
        } else {
            &nothing
        };
        self.base.clear();
        // A mesh the rasterizer cannot number draws nothing, like a refused size.
        if self.main.try_render(stones, camera, style).is_err() {
            return false;
        }
        self.base.extend_from_slice(self.main.color());

        let show_rough = options.show_rough
            && !fit.rough.rings.is_empty()
            && resized(&mut self.rough, size)
            && self
                .rough
                .try_render(&fit.rough, camera, &edge_pass_style(ROUGH_EDGE))
                .is_ok();
        let show_saw = options.show_saw
            && !fit.saw.rings.is_empty()
            && resized(&mut self.saw, size)
            && self
                .saw
                .try_render(&fit.saw, camera, &edge_pass_style(SAW_EDGE))
                .is_ok();
        compose::compose(
            &mut self.base,
            &Layers {
                rough: show_rough.then_some(RoughLayer {
                    edges: self.rough.color(),
                    cover: self.rough.pick(),
                }),
                inclusions: None,
                saw: show_saw.then_some(self.saw.color()),
            },
        );

        if let Some(group) = options.highlight_group
            && options.show_stones
        {
            let flags = fit.facets_of_group(group);
            let selected = |pick: u32| {
                (pick as usize)
                    .checked_sub(1)
                    .and_then(|facet| flags.get(facet))
                    .copied()
                    .unwrap_or(false)
            };
            let thickness = if size.0 >= 600 { 2 } else { 1 };
            compose::outline_region(&mut self.base, self.main.pick(), size, &selected, thickness);
        }
        true
    }
}

#[cfg(test)]
mod tests;
