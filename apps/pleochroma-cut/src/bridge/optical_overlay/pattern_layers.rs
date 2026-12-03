//! The two rock layers of Optical Diagnostics: "Static When Rocked" and "Viewer's Reflection".
//!
//! The states come from the pattern stack of the stone (table up, rocked, under the grading tray),
//! not from the viewport light. Each viewport pixel looks up the stone-fixed cell its ray enters
//! through: the entry point on a crown facet, projected along the stone axis onto the girdle plane
//! (`y = 0`), is the point handed to `pattern_cell_at`. That is exact for the table-up pose the
//! states were scored at.
//!
//! The stack is traced on its own thread, only when the user presses "Look at This Design", and at
//! most once for one stone (planes, tools, finishes) and material: a new capture of the same stone
//! under another camera, light or exposure reuses it. A design edit drops it, switches both layers
//! off and brings the button back. Nothing is traced in the background.
//!
//! The layers are drawn only for rays that enter on the crown side, and only while the camera is
//! above the girdle plane. Tools (cylinder cuts) are not part of the entry search; the cells are
//! still the stack's, which traced the whole stone.
//!
//! Hook-up (see the lane report): `setup` once beside the other `on_*` handlers of the overlay,
//! `update` once per tick after the scene is ready. Both are free functions over this module's own
//! state, so the overlay controller does not change shape.
use super::snapshot::OpticalSnapshot;
use crate::{MainWindow, OpticalModel, ViewportModel};
use glam::Vec3;
use pleochroma::{
    color::metrics::{
        FinishedStone, PatternRequest, PatternStack, RegionFigures,
        evaluate_pattern_stack_finished, pattern_figures, pattern_grid_half_extent,
    },
    geometry::plane::GpuFacetPlane,
    optics::raytracer::Camera,
    renderer::{
        optical_overlay::OpticalPresentation,
        pattern_overlay::{PatternLayer, pattern_cell_at},
        tonemap::live_cpu_budget,
    },
};
use pleochroma_cut_core::optimize::canonical_environment;
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, TryRecvError},
    },
};

/// The longer edge of the drawn map in pixels, as the refined diagnostic pass.
const MAP_EDGE: u32 = 320;

/// The hatch period, in beauty pixels, of the static layer. The windowing layer uses 7 on the
/// other diagonal, so the two never read as one.
const HATCH_PERIOD: u32 = 6;

/// The smallest upward normal component of a crown facet. Girdle facets stand upright (zero) and
/// pavilion facets point down, so neither lets a layer through.
const CROWN_MIN_NORMAL_Y: f32 = 1.0e-3;

/// A ray this close to parallel with a facet plane is treated as parallel.
const PARALLEL_EPSILON: f32 = 1.0e-9;

/// Bit of a cell's flags: the same lit state in every pose.
const STATIC_BIT: u8 = 1;

/// Bit of a cell's flags: the viewer's reflection at the table-up pose.
const VIEWER_BIT: u8 = 2;

/// The static layer's data colors, normal and high contrast: the Extinction colors of the
/// optical overlay, as the table-up maps of `pattern_overlay` use them.
const STATIC_RGB: [[f32; 3]; 2] = [[0.85, 0.3, 0.75], [1.0, 0.45, 0.9]];

/// The viewer's reflection data colors, normal and high contrast: the Windowing colors of the
/// optical overlay, as the table-up maps of `pattern_overlay` use them.
const VIEWER_RGB: [[f32; 3]; 2] = [[0.0, 0.65, 1.0], [0.0, 0.85, 1.0]];

/// Shown when the trace could not be started.
const NOTE_NOT_STARTED: &str = "The look could not be started.";

/// Shown when the trace ended without a stack.
const NOTE_FAILED: &str = "This design could not be looked at.";

/// The stone's identity for the stack: planes, tools, finishes and material.
///
/// Light, camera, exposure and sample targets are not part of it, because the stack is rated
/// under the grading tray, table up.
fn same_stone(a: &OpticalSnapshot, b: &OpticalSnapshot) -> bool {
    (Arc::ptr_eq(&a.planes, &b.planes) || a.planes == b.planes)
        && (Arc::ptr_eq(&a.tools, &b.tools) || a.tools == b.tools)
        && (Arc::ptr_eq(&a.finishes, &b.finishes) || a.finishes == b.finishes)
        && a.material == b.material
}

/// A traced stack with what the lookup needs.
struct Traced {
    stack: PatternStack,
    half_extent: f32,
    half_cell_shift: bool,
}

/// A finished stack of one stone, with its per-cell layer flags.
struct Sensed {
    scene: Arc<OpticalSnapshot>,
    traced: Traced,
    flags: Vec<u8>,
    /// Counts the stacks of this session; part of the draw key.
    id: u64,
}

impl Sensed {
    fn new(scene: Arc<OpticalSnapshot>, traced: Traced, id: u64) -> Self {
        let flags = flags_of(&traced.stack);
        Self {
            scene,
            traced,
            flags,
            id,
        }
    }

    fn grid(&self) -> CellGrid<'_> {
        CellGrid {
            stack: &self.traced.stack,
            half_extent: self.traced.half_extent,
            half_cell_shift: self.traced.half_cell_shift,
            flags: &self.flags,
        }
    }
}

/// Everything the per-pixel lookup reads.
struct CellGrid<'a> {
    stack: &'a PatternStack,
    half_extent: f32,
    half_cell_shift: bool,
    flags: &'a [u8],
}

/// The layer bits of every cell, row-major.
fn flags_of(stack: &PatternStack) -> Vec<u8> {
    let cells = usize::from(stack.grid) * usize::from(stack.grid);
    (0..cells)
        .map(|index| {
            let mut flags = 0;
            if PatternLayer::StaticWhenRocked.contains(stack, index) {
                flags |= STATIC_BIT;
            }
            if PatternLayer::ViewerReflection.contains(stack, index) {
                flags |= VIEWER_BIT;
            }
            flags
        })
        .collect()
}

/// A trace in flight.
struct Running {
    scene: Arc<OpticalSnapshot>,
    cancel: Arc<AtomicBool>,
    receiver: mpsc::Receiver<Option<Traced>>,
}

/// Traces the stack of the scene's stone under the grading tray; `None` when cancelled or when
/// the stone does not measure.
fn trace(scene: &OpticalSnapshot, cancel: &AtomicBool) -> Option<Traced> {
    let half_extent = pattern_grid_half_extent(&scene.planes)?;
    let request = PatternRequest::rock();
    let threads = live_cpu_budget::partition().1;
    let stack = evaluate_pattern_stack_finished(
        FinishedStone::new(scene.geometry(), &scene.finishes),
        &scene.material,
        canonical_environment(),
        &request,
        Some(threads),
        &|| cancel.load(Ordering::Acquire),
    )?;
    Some(Traced {
        stack,
        half_extent,
        half_cell_shift: request.half_cell_shift,
    })
}

/// Starts the trace thread; `None` when the thread cannot be spawned.
fn spawn_trace(scene: &Arc<OpticalSnapshot>) -> Option<Running> {
    let (sender, receiver) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_scene = Arc::clone(scene);
    let worker_cancel = Arc::clone(&cancel);
    std::thread::Builder::new()
        .name("pleochroma-pattern".to_string())
        .spawn(move || {
            // A closed receiver means the result is no longer wanted.
            let _ = sender.send(trace(&worker_scene, &worker_cancel));
        })
        .ok()?;
    Some(Running {
        scene: Arc::clone(scene),
        cancel,
        receiver,
    })
}

/// The point where a ray enters the stone through a crown facet, or `None`.
///
/// The stone is the convex solid `n . x + d <= 0` over the planes. A ray that misses it, enters
/// through a girdle or pavilion facet, or starts inside it has no entry here.
fn crown_entry(planes: &[GpuFacetPlane], origin: Vec3, dir: Vec3) -> Option<Vec3> {
    let mut enter = f32::NEG_INFINITY;
    let mut enter_plane = None;
    let mut leave = f32::INFINITY;
    for (index, plane) in planes.iter().enumerate() {
        let normal = Vec3::from_array(plane.normal);
        let slope = normal.dot(dir);
        let room = -(normal.dot(origin) + plane.d);
        if slope.abs() < PARALLEL_EPSILON {
            if room < 0.0 {
                return None;
            }
            continue;
        }
        let at = room / slope;
        if slope < 0.0 {
            if at > enter {
                enter = at;
                enter_plane = Some(index);
            }
        } else if at < leave {
            leave = at;
        }
        if enter > leave {
            return None;
        }
    }
    let facet = planes.get(enter_plane?)?;
    (enter > 0.0 && enter <= leave && facet.normal[1] > CROWN_MIN_NORMAL_Y)
        .then_some(origin + dir * enter)
}

/// Which layers are drawn, and how.
struct Paint {
    static_layer: bool,
    viewer_layer: bool,
    high_contrast: bool,
    opacity: f32,
}

/// An 8-bit channel from a value already scaled to `0..=255`: rounded, saturating.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the value is clamped to 0..=255 before the cast"
)]
const fn to_byte(scaled: f32) -> u8 {
    scaled.round().clamp(0.0, 255.0) as u8
}

/// The straight-alpha bytes of a layer color at `alpha`.
fn rgba(color: [f32; 3], alpha: u8) -> [u8; 4] {
    let [red, green, blue] = color.map(|channel| to_byte(channel * 255.0));
    [red, green, blue, alpha]
}

/// Whether beauty pixel `(x, y)` is on the static layer's hatch line (the anti-diagonal), summed
/// in 64 bits so a coordinate near `u32::MAX` cannot overflow.
const fn on_hatch(x: u32, y: u32) -> bool {
    let period = HATCH_PERIOD as u64;
    (x as u64 + period - (y as u64 % period)).is_multiple_of(period)
}

/// The color of one pixel from its cell's flags, or `None` for a pixel the layers leave clear.
///
/// The viewer's reflection is a fill and wins over the static hatch where both mark a cell.
fn pixel_color(flags: u8, beauty: [u32; 2], paint: &Paint) -> Option<[u8; 4]> {
    let alpha = to_byte(paint.opacity.clamp(0.0, 1.0) * 255.0);
    let mode = usize::from(paint.high_contrast);
    if paint.viewer_layer && flags & VIEWER_BIT != 0 {
        return Some(rgba(VIEWER_RGB[mode], alpha));
    }
    (paint.static_layer && flags & STATIC_BIT != 0 && on_hatch(beauty[0], beauty[1]))
        .then(|| rgba(STATIC_RGB[mode], alpha))
}

/// The camera and the two pixel grids: the beauty frame and the drawn map.
struct Projection<'a> {
    camera: &'a Camera,
    frame: [u32; 2],
    map: [u32; 2],
}

/// The map extent for a beauty frame: the longer edge becomes `MAP_EDGE`, never larger than the
/// frame.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the scaled edge is positive, rounded and bounded by the frame size"
)]
fn map_extent(frame: [u32; 2]) -> [u32; 2] {
    let longest = frame[0].max(frame[1]).max(1);
    let scale = (MAP_EDGE as f32 / longest as f32).min(1.0);
    frame.map(|edge| (edge as f32 * scale).round().max(1.0) as u32)
}

/// The beauty-frame coordinate of map pixel `at` on one axis.
fn beauty_coord(at: u32, frame: u32, map: u32) -> u32 {
    u32::try_from(u64::from(at) * u64::from(frame) / u64::from(map.max(1))).unwrap_or(u32::MAX)
}

/// The color of map pixel `at`: its ray's entry point, the cell there, the layers' mark.
fn sample(
    planes: &[GpuFacetPlane],
    grid: &CellGrid<'_>,
    view: &Projection<'_>,
    at: [u32; 2],
    paint: &Paint,
) -> Option<[u8; 4]> {
    let to_frame = |axis: usize| {
        (at[axis] as f32 + 0.5) * view.frame[axis] as f32 / view.map[axis].max(1) as f32
    };
    let ray = view.camera.generate_ray(
        to_frame(0),
        to_frame(1),
        view.frame[0] as f32,
        view.frame[1] as f32,
        0.0,
        0.0,
    );
    let entry = crown_entry(planes, ray.origin, ray.dir)?;
    let cell = pattern_cell_at(
        grid.stack,
        grid.half_extent,
        grid.half_cell_shift,
        (entry.x, entry.z),
    )?;
    let beauty = [
        beauty_coord(at[0], view.frame[0], view.map[0]),
        beauty_coord(at[1], view.frame[1], view.map[1]),
    ];
    pixel_color(grid.flags.get(cell).copied().unwrap_or(0), beauty, paint)
}

/// A drawn map: straight-alpha RGBA8, top row first.
struct MapImage {
    width: u32,
    height: u32,
    bytes: Vec<u8>,
}

/// Draws the layers for one camera over a beauty frame of `frame` pixels.
///
/// `None` for an empty frame. A pixel whose ray misses the stone, enters below the crown or lands
/// in no cell stays transparent.
fn draw_map(
    planes: &[GpuFacetPlane],
    grid: &CellGrid<'_>,
    camera: &Camera,
    frame: [u32; 2],
    paint: &Paint,
) -> Option<MapImage> {
    if frame[0] == 0 || frame[1] == 0 {
        return None;
    }
    let map = map_extent(frame);
    let view = Projection { camera, frame, map };
    let mut bytes = vec![0_u8; map[0] as usize * map[1] as usize * 4];
    for (index, pixel) in bytes.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let index = u32::try_from(index).unwrap_or(u32::MAX);
        let at = [index % map[0], index / map[0]];
        if let Some(color) = sample(planes, grid, &view, at, paint) {
            pixel.copy_from_slice(&color);
        }
    }
    Some(MapImage {
        width: map[0],
        height: map[1],
        bytes,
    })
}

/// What the property `pattern_image` holds, so an unchanged draw is not repeated.
#[derive(Clone, Copy, PartialEq, Eq)]
struct DrawKey {
    sensed: u64,
    pose: [u32; 3],
    roll: u32,
    pan: [u32; 2],
    frame: [u32; 2],
    layers: [bool; 2],
    high_contrast: bool,
    opacity: u32,
}

impl DrawKey {
    fn new(sensed: &Sensed, scene: &OpticalSnapshot, frame: [u32; 2], paint: &Paint) -> Self {
        Self {
            sensed: sensed.id,
            pose: scene.pose.map(f32::to_bits),
            roll: scene.camera_roll.to_bits(),
            pan: scene.camera_pan.map(f32::to_bits),
            frame,
            layers: [paint.static_layer, paint.viewer_layer],
            high_contrast: paint.high_contrast,
            opacity: paint.opacity.to_bits(),
        }
    }
}

/// What to do with the layer image after a tick.
enum ImageChange {
    Keep,
    Clear,
    Set(MapImage),
}

/// What to do with the live figures' "Center" card after a tick.
enum CenterChange {
    Keep,
    /// A stack landed: its center's figures.
    Show(RegionFigures),
    /// The stack was dropped (a design edit): the card goes away.
    Hide,
}

/// What a tick tells the UI.
struct View {
    sensed: bool,
    looking: bool,
    from_above: bool,
    note: &'static str,
    image: ImageChange,
    center: CenterChange,
}

/// The state of both layers.
struct State {
    sensed: Option<Sensed>,
    running: Option<Running>,
    /// The key of the map the image property holds, if it holds one.
    shown: Option<DrawKey>,
    failed: Option<(Arc<OpticalSnapshot>, &'static str)>,
    /// The button was pressed and the trace has not started yet.
    look: bool,
    next_id: u64,
    /// The id of the stack whose center the "Center" card shows (`None`: this module put
    /// nothing there, so it takes nothing away).
    center_shown: Option<u64>,
}

impl State {
    const fn new() -> Self {
        Self {
            sensed: None,
            running: None,
            shown: None,
            failed: None,
            look: false,
            next_id: 0,
            center_shown: None,
        }
    }

    /// The change of the "Center" card this tick: the center of a stack that landed, or the card
    /// taken away after the stack was dropped. The figures are taken once per stack.
    fn center_change(&mut self) -> CenterChange {
        let id = self.sensed.as_ref().map(|sensed| sensed.id);
        if id == self.center_shown {
            return CenterChange::Keep;
        }
        self.center_shown = id;
        self.sensed.as_ref().map_or(CenterChange::Hide, |sensed| {
            CenterChange::Show(pattern_figures(&sensed.traced.stack).center)
        })
    }

    /// Drops what belongs to another stone: a design edit switches the layers off.
    fn keep_current(&mut self, scene: &OpticalSnapshot) {
        if self
            .sensed
            .as_ref()
            .is_some_and(|sensed| !same_stone(&sensed.scene, scene))
        {
            self.sensed = None;
        }
        if self
            .running
            .as_ref()
            .is_some_and(|running| !same_stone(&running.scene, scene))
            && let Some(running) = self.running.take()
        {
            running.cancel.store(true, Ordering::Release);
            self.look = false;
        }
        if self
            .failed
            .as_ref()
            .is_some_and(|(failed, _)| !same_stone(failed, scene))
        {
            self.failed = None;
        }
    }

    /// Takes the finished trace, if any.
    fn poll(&mut self) {
        let Some(running) = &self.running else {
            return;
        };
        let traced = match running.receiver.try_recv() {
            Err(TryRecvError::Empty) => return,
            Ok(traced) => traced,
            Err(TryRecvError::Disconnected) => None,
        };
        let Some(running) = self.running.take() else {
            return;
        };
        if let Some(traced) = traced {
            self.next_id += 1;
            self.sensed = Some(Sensed::new(running.scene, traced, self.next_id));
        } else {
            self.failed = Some((running.scene, NOTE_FAILED));
        }
    }

    /// Starts the trace the user asked for, for the stone of `scene`.
    fn start_if_asked(&mut self, scene: &Arc<OpticalSnapshot>) {
        if !self.look {
            return;
        }
        self.look = false;
        if self.sensed.is_some() || self.running.is_some() {
            return;
        }
        self.failed = None;
        match spawn_trace(scene) {
            Some(running) => self.running = Some(running),
            None => self.failed = Some((Arc::clone(scene), NOTE_NOT_STARTED)),
        }
    }

    /// The image change for this tick.
    fn image_change(
        &mut self,
        scene: &OpticalSnapshot,
        frame: [u32; 2],
        paint: &Paint,
        from_above: bool,
    ) -> ImageChange {
        let wanted = paint.static_layer || paint.viewer_layer;
        let Some(sensed) = self.sensed.as_ref().filter(|_| wanted && from_above) else {
            return self.clear_image();
        };
        let key = DrawKey::new(sensed, scene, frame, paint);
        if self.shown == Some(key) {
            return ImageChange::Keep;
        }
        match draw_map(&scene.planes, &sensed.grid(), &scene.camera(), frame, paint) {
            Some(map) => {
                self.shown = Some(key);
                ImageChange::Set(map)
            }
            None => self.clear_image(),
        }
    }

    /// The change that empties the image property, when it holds one.
    const fn clear_image(&mut self) -> ImageChange {
        if self.shown.take().is_some() {
            ImageChange::Clear
        } else {
            ImageChange::Keep
        }
    }

    /// One tick: drop what is stale, take a finished trace, start a requested one, draw.
    fn tick(
        &mut self,
        scene: &Arc<OpticalSnapshot>,
        frame: [u32; 2],
        style: &OpticalPresentation,
        layers: [bool; 2],
    ) -> View {
        self.keep_current(scene);
        self.poll();
        self.start_if_asked(scene);
        let from_above = scene.camera().origin.y >= 0.0;
        let paint = Paint {
            static_layer: layers[0],
            viewer_layer: layers[1],
            high_contrast: style.high_contrast,
            opacity: style.opacity,
        };
        let image = self.image_change(scene, frame, &paint, from_above);
        let center = self.center_change();
        View {
            sensed: self.sensed.is_some(),
            looking: self.look || self.running.is_some(),
            from_above,
            note: self.failed.as_ref().map_or("", |&(_, note)| note),
            image,
            center,
        }
    }
}

thread_local! {
    static STATE: RefCell<State> = const { RefCell::new(State::new()) };
}

/// Wires the "Look at This Design" button. Call once, beside the overlay's other handlers.
pub fn setup(ui: &MainWindow) {
    let weak = ui.as_weak();
    ui.global::<OpticalModel>().on_look_at_design(move || {
        STATE.with(|state| state.borrow_mut().look = true);
        if let Some(ui) = weak.upgrade() {
            ui.global::<OpticalModel>().set_pattern_looking(true);
        }
    });
}

/// Puts the center's figures on the live figures' "Center" card, or takes the card away for
/// `None`. The twin of `gui::editor::center_figures::show`, which the bridge cannot reach (the
/// GUI modules are private to `gui`); both write the same three `ViewportModel` properties.
fn show_center(ui: &MainWindow, center: Option<&RegionFigures>) {
    let model = ui.global::<ViewportModel>();
    if let Some(center) = center {
        model.set_center_reflection_pct(center.observer_pct);
        model.set_center_static_pct(center.static_pct);
        model.set_center_light_mix(center.zone_evenness * 100.0);
    } else {
        model.set_center_reflection_pct(-1.0);
        model.set_center_static_pct(0.0);
        model.set_center_light_mix(0.0);
    }
}

/// Runs one tick of the rock layers; call it every tick while the overlay's scene is ready.
///
/// `frame` is the size of the beauty frame the overlay is laid on. Drawing is cheap and cached
/// per camera; only the stack is traced off the UI thread, and only on request.
pub fn update(
    ui: &MainWindow,
    scene: &Arc<OpticalSnapshot>,
    frame: [u32; 2],
    style: &OpticalPresentation,
) {
    let m = ui.global::<OpticalModel>();
    let layers = [m.get_static_when_rocked(), m.get_viewer_reflection()];
    let view = STATE.with(|state| state.borrow_mut().tick(scene, frame, style, layers));
    if !view.sensed && (layers[0] || layers[1]) {
        m.set_static_when_rocked(false);
        m.set_viewer_reflection(false);
    }
    m.set_pattern_sensed(view.sensed);
    m.set_pattern_looking(view.looking);
    m.set_pattern_from_above(view.from_above);
    if m.get_pattern_note().as_str() != view.note {
        m.set_pattern_note(view.note.into());
    }
    match view.center {
        CenterChange::Keep => {}
        CenterChange::Show(center) => show_center(ui, Some(&center)),
        CenterChange::Hide => show_center(ui, None),
    }
    match view.image {
        ImageChange::Keep => {}
        ImageChange::Clear => {
            m.set_pattern_image(slint::Image::default());
            m.set_pattern_ready(false);
        }
        ImageChange::Set(map) => {
            let mut buffer =
                slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(map.width, map.height);
            buffer.make_mut_bytes().copy_from_slice(&map.bytes);
            m.set_pattern_image(crate::bridge::pixel_buffer::rgba_image(buffer));
            m.set_pattern_ready(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::{frame_cache::stone_width::StoneWidthCache, render_thread::RenderContext};
    use pleochroma::{
        color::metrics::{CellState, PatternCell, PatternPose},
        optics::materials::GemMaterial,
    };

    /// A box: `x` and `z` within 1, `y` within 0.5.
    fn slab() -> Vec<GpuFacetPlane> {
        [
            (Vec3::Y, -0.5),
            (Vec3::NEG_Y, -0.5),
            (Vec3::X, -1.0),
            (Vec3::NEG_X, -1.0),
            (Vec3::Z, -1.0),
            (Vec3::NEG_Z, -1.0),
        ]
        .map(|(normal, offset)| GpuFacetPlane::new(normal, offset))
        .to_vec()
    }

    fn cell(state: CellState) -> PatternCell {
        PatternCell {
            state,
            zone: [0.0; 3],
            exit: [0.0; 3],
            path: 0,
        }
    }

    /// A 2 by 2 stack on the stone, one column of states per pose.
    fn stack(poses: &[[CellState; 4]]) -> PatternStack {
        PatternStack {
            grid: 2,
            region: vec![1; 4],
            poses: poses
                .iter()
                .map(|states| PatternPose {
                    cells: states.iter().copied().map(cell).collect(),
                })
                .collect(),
        }
    }

    fn scene(ctx: &mut RenderContext) -> Arc<OpticalSnapshot> {
        Arc::new(OpticalSnapshot::capture(ctx, &mut StoneWidthCache::new()).unwrap())
    }

    fn paint(static_layer: bool, viewer_layer: bool) -> Paint {
        Paint {
            static_layer,
            viewer_layer,
            high_contrast: false,
            opacity: 0.5,
        }
    }

    #[test]
    fn a_ray_from_above_enters_through_the_table() {
        let planes = slab();
        let entry = crown_entry(&planes, Vec3::new(0.2, 5.0, 0.3), Vec3::NEG_Y).unwrap();
        assert!(entry.abs_diff_eq(Vec3::new(0.2, 0.5, 0.3), 1e-5), "{entry}");
    }

    #[test]
    fn a_ray_from_below_a_side_or_a_miss_has_no_crown_entry() {
        let planes = slab();
        assert!(crown_entry(&planes, Vec3::new(0.2, -5.0, 0.3), Vec3::Y).is_none());
        assert!(crown_entry(&planes, Vec3::new(5.0, 0.0, 0.0), Vec3::NEG_X).is_none());
        assert!(crown_entry(&planes, Vec3::new(3.0, 5.0, 0.0), Vec3::NEG_Y).is_none());
        assert!(crown_entry(&planes, Vec3::new(0.0, 0.0, 0.0), Vec3::NEG_Y).is_none());
    }

    #[test]
    fn the_flags_follow_the_layer_rules_of_the_overlay() {
        use CellState::{Lit, Observer, Unlit};
        let flags = flags_of(&stack(&[
            [Observer, Lit, Lit, Unlit],
            [Unlit, Lit, Unlit, Unlit],
        ]));
        assert_eq!(
            flags[0],
            STATIC_BIT | VIEWER_BIT,
            "unlit in both, observer first"
        );
        assert_eq!(flags[1], STATIC_BIT, "lit in both");
        assert_eq!(flags[2], 0, "lit, then unlit");
        assert_eq!(flags[3], STATIC_BIT, "unlit in both");
    }

    #[test]
    fn the_viewer_fill_wins_and_the_static_layer_is_hatched() {
        let both = STATIC_BIT | VIEWER_BIT;
        assert_eq!(
            pixel_color(both, [1, 1], &paint(true, true)),
            Some([0, 166, 255, 128])
        );
        assert_eq!(pixel_color(STATIC_BIT, [2, 1], &paint(true, true)), None);
        assert_eq!(
            pixel_color(STATIC_BIT, [6, 0], &paint(true, false)),
            Some([217, 77, 191, 128])
        );
        assert_eq!(pixel_color(VIEWER_BIT, [6, 0], &paint(true, false)), None);
        assert_eq!(pixel_color(both, [6, 0], &paint(false, false)), None);
    }

    #[test]
    fn the_map_is_drawn_for_a_camera_above_and_empty_from_below() {
        let planes = slab();
        let stack = stack(&[[CellState::Observer; 4]]);
        let flags = flags_of(&stack);
        let grid = CellGrid {
            stack: &stack,
            half_extent: 1.0,
            half_cell_shift: false,
            flags: &flags,
        };
        let above = Camera::new(0.0, 1.2, 5.0, 40.0);
        let map = draw_map(&planes, &grid, &above, [64, 48], &paint(false, true)).unwrap();
        assert_eq!([map.width, map.height], [64, 48]);
        let at = |x: usize, y: usize| &map.bytes[(y * 64 + x) * 4..(y * 64 + x) * 4 + 4];
        assert_eq!(at(32, 24), [0, 166, 255, 128], "the table is marked");
        assert_eq!(at(1, 1)[3], 0, "off the stone stays clear");
        let below = Camera::new(0.0, -1.2, 5.0, 40.0);
        let none = draw_map(&planes, &grid, &below, [64, 48], &paint(false, true)).unwrap();
        assert!(
            none.bytes.iter().all(|&byte| byte == 0),
            "nothing from below"
        );
        assert!(draw_map(&planes, &grid, &above, [0, 48], &paint(false, true)).is_none());
    }

    #[test]
    fn the_map_extent_keeps_the_aspect_and_never_grows_the_frame() {
        assert_eq!(map_extent([1600, 800]), [320, 160]);
        assert_eq!(map_extent([100, 80]), [100, 80]);
        assert_eq!(map_extent([1, 5000]), [1, 320]);
    }

    #[test]
    fn a_stack_belongs_to_a_stone_and_a_material_not_to_a_camera() {
        let mut ctx = RenderContext::default();
        let first = scene(&mut ctx);
        ctx.exposure *= 2.0;
        ctx.light_yaw += 0.5;
        ctx.yaw += 0.4;
        let moved = scene(&mut ctx);
        assert!(same_stone(&first, &moved));
        ctx.material_override = Some(GemMaterial::sapphire());
        let other = scene(&mut ctx);
        assert!(!same_stone(&first, &other));
    }

    #[test]
    fn a_design_edit_drops_the_stack_and_a_cancelled_trace_gives_none() {
        let mut ctx = RenderContext::default();
        let first = scene(&mut ctx);
        let traced = Traced {
            stack: stack(&[[CellState::Lit; 4]]),
            half_extent: 1.0,
            half_cell_shift: false,
        };
        let mut state = State::new();
        state.sensed = Some(Sensed::new(Arc::clone(&first), traced, 1));
        state.keep_current(&first);
        assert!(state.sensed.is_some(), "the same stone keeps its stack");
        ctx.material_override = Some(GemMaterial::sapphire());
        state.keep_current(&scene(&mut ctx));
        assert!(state.sensed.is_none(), "another material drops it");
        assert!(trace(&first, &AtomicBool::new(true)).is_none());
    }

    #[test]
    fn the_center_card_follows_the_stack_and_only_what_this_module_put_there() {
        let mut ctx = RenderContext::default();
        let first = scene(&mut ctx);
        let mut state = State::new();
        assert!(
            matches!(state.center_change(), CenterChange::Keep),
            "nothing shown, nothing taken away"
        );
        let traced = Traced {
            stack: stack(&[[CellState::Lit; 4]]),
            half_extent: 1.0,
            half_cell_shift: false,
        };
        state.sensed = Some(Sensed::new(first, traced, 1));
        assert!(matches!(state.center_change(), CenterChange::Show(_)));
        assert!(matches!(state.center_change(), CenterChange::Keep));
        state.sensed = None;
        assert!(matches!(state.center_change(), CenterChange::Hide));
        assert!(matches!(state.center_change(), CenterChange::Keep));
    }
}
