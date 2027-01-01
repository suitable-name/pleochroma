//! The two rock layers of Optical Diagnostics: "Static When Rocked" and "Viewer's Reflection".
//!
//! The layer flags, the crown-entry cell lookup, the painting and the trace of the stack are
//! `pleochroma_editor::optical_view::patterns`, shared with the browser. This module is the
//! desktop's lifecycle around them: the stack is traced on its own thread, only when the user
//! presses "Look at This Design", and at most once for one stone (planes, tools, finishes) and
//! material: a new capture of the same stone under another camera, light or exposure reuses it.
//! The look starts at the press, needs only a solved stone with a known material, and goes on
//! when the view changes. A design edit drops it, switches both layers off and brings the button
//! back. Nothing is traced in the background. A link to a layer starts the look too; the layer goes
//! on when it lands, and waits while another stone is on the picture.
//!
//! The layers are drawn only while the camera is above the girdle plane.
#[cfg(test)]
mod tests;
use super::{
    paint::{Painter, Pixels, painting, unpainted},
    snapshot::{OpticalSnapshot, StoneInputs},
};
use crate::{
    MainWindow, OpticalModel,
    bridge::{
        center_card,
        render_thread::{PlanesOwner, stone_key_of},
    },
    gui::{
        background::{JobControl, JobPoll, PolledJob},
        latest_worker::LatestWorker,
        thread_start::refusal_sentence,
    },
};
use pleochroma::{
    color::metrics::{RegionFigures, pattern_figures},
    geometry::plane::GpuFacetPlane,
    optics::raytracer::{Camera, FacetFinish},
    renderer::optical_overlay::OpticalPresentation,
};
use pleochroma_editor::{
    explore_view::RockLayer,
    optical_view::patterns::{
        self, CellGrid, HitKey, HitMap, NOTE_FAILED, Paint, PatternStone, Traced, flags_of,
        paint_map, trace_hits,
    },
    trials::NoPattern,
};
use slint::ComponentHandle;
use std::sync::Arc;

/// Everything the window shows of a finished look, made with the look on its own thread.
struct Looked {
    traced: Traced,
    flags: Vec<u8>,
    center: RegionFigures,
    stone_key: String,
}

impl Looked {
    fn new(stone: &StoneInputs, finishes: &[FacetFinish], traced: Traced) -> Self {
        Self {
            flags: flags_of(&traced.stack),
            center: pattern_figures(&traced.stack).center,
            stone_key: stone_key_of(stone.geometry(), finishes, &stone.material.name),
            traced,
        }
    }

    /// What the cell lookup reads of the stack.
    const fn grid(&self) -> CellGrid<'_> {
        CellGrid {
            stack: &self.traced.stack,
            half_extent: self.traced.half_extent,
            half_cell_shift: self.traced.half_cell_shift,
        }
    }
}

/// A finished stack of one stone.
struct Sensed {
    stone: Arc<StoneInputs>,
    looked: Arc<Looked>,
    /// Counts the stacks of this session; part of the draw key.
    id: u64,
}

/// A look in flight; dropping it cancels the job.
struct Running {
    stone: Arc<StoneInputs>,
    job: PolledJob<Result<Looked, NoPattern>>,
}

/// The work of the job's thread: the stack of `stone` under the grading tray.
fn look_at(stone: &StoneInputs, control: &JobControl) -> Result<Looked, NoPattern> {
    let finishes = stone.finishes();
    let traced = patterns::trace(
        &PatternStone {
            planes: &stone.planes,
            tools: &stone.tools,
            finishes: &finishes,
            material: &stone.material,
        },
        || control.cancelled(),
    )?;
    Ok(Looked::new(stone, &finishes, traced))
}

/// What the property `pattern_image` holds, so an unchanged draw is not repeated: the geometry
/// the cells were traced for and how they are painted.
#[derive(Clone, Copy, PartialEq, Eq)]
struct DrawKey {
    hits: HitKey,
    layers: [bool; 2],
    high_contrast: bool,
    opacity: u32,
}

impl DrawKey {
    const fn new(hits: HitKey, paint: Paint) -> Self {
        Self {
            hits,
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
    Set(Pixels),
}

/// What a painting of the rock layers reads.
struct RockPaint {
    planes: Arc<Vec<GpuFacetPlane>>,
    looked: Arc<Looked>,
    camera: Camera,
    frame: [u32; 2],
    paint: Paint,
}

/// Paints the rock layers and keeps the cells of the last camera: a change of style paints the
/// same cells again.
#[derive(Default)]
struct RockPainter {
    hits: Option<HitMap>,
    /// How often the cells were looked up (the seam the reuse test counts).
    #[cfg(test)]
    lookups: u64,
}

impl RockPainter {
    fn paint(&mut self, key: &DrawKey, job: &RockPaint) -> Pixels {
        if self.hits.as_ref().is_none_or(|hits| hits.key() != key.hits) {
            #[cfg(test)]
            {
                self.lookups += 1;
            }
            self.hits = trace_hits(key.hits, &job.planes, &job.looked.grid(), &job.camera);
        }
        let Some(hits) = &self.hits else {
            return Pixels::new(0, 0);
        };
        let map = paint_map(hits, &job.looked.flags, job.frame, &job.paint);
        Pixels::clone_from_slice(&map.bytes, map.width, map.height)
    }
}

/// The painter of the rock layers.
fn rock_painter() -> Painter<DrawKey, RockPaint> {
    Painter::new(|answer| {
        let mut rock = RockPainter::default();
        LatestWorker::new(
            "optical-rock",
            |job: &(DrawKey, RockPaint)| job.0,
            painting(answer.clone(), move |key: &DrawKey, job: &RockPaint| {
                rock.paint(key, job)
            }),
            unpainted(answer),
        )
    })
}

/// What to do with the live figures' "Center" card after a tick.
enum CenterChange {
    Keep,
    /// A stack landed: its center's figures and the stone they were measured on.
    Show(RegionFigures, String),
    /// The stack was dropped (a design edit): the card goes away.
    Hide,
}

/// The state of both layers; the overlay controller of one window owns it.
pub(super) struct State {
    sensed: Option<Sensed>,
    running: Option<Running>,
    /// Looks the cells up and paints the layers off the window thread.
    painter: Painter<DrawKey, RockPaint>,
    /// Why the layers could not be drawn.
    paint_note: Option<String>,
    /// The key of the map the image property holds, if it holds one.
    shown: Option<DrawKey>,
    /// The sentence under the button and the stone it is about; no stone means the press was
    /// refused and nothing was looked at.
    note: Option<(Option<Arc<StoneInputs>>, String)>,
    next_id: u64,
    /// The id of the stack whose center the "Center" card shows (`None`: this module put
    /// nothing there, so it takes nothing away).
    center_shown: Option<u64>,
    /// The layer that goes on with the look that runs or with the stack that is there.
    wanted: Option<RockLayer>,
    /// The layer that waits for the design to claim the picture, and who held it when asked.
    waiting: Option<(RockLayer, PlanesOwner)>,
}

impl State {
    pub(super) fn new() -> Self {
        Self {
            sensed: None,
            running: None,
            painter: rock_painter(),
            paint_note: None,
            shown: None,
            note: None,
            next_id: 0,
            center_shown: None,
            wanted: None,
            waiting: None,
        }
    }

    /// The "Look at This Design" button was pressed: starts the look of `stone`, or keeps the
    /// reason why there is none.
    pub(super) fn look(&mut self, stone: Result<Arc<StoneInputs>, String>) {
        self.look_with(stone, look_at);
    }

    /// The link of a layer was pressed: [`Self::look`], with `layer` switched on once there is
    /// a stack of this stone.
    pub(super) fn look_for(&mut self, stone: Result<Arc<StoneInputs>, String>, layer: RockLayer) {
        self.look_for_with(stone, layer, look_at);
    }

    /// [`Self::look_for`] with the work of the job given. A refusal keeps a stack that is there,
    /// but that stack belongs to an older stone, so no layer waits for it.
    fn look_for_with(
        &mut self,
        stone: Result<Arc<StoneInputs>, String>,
        layer: RockLayer,
        work: impl FnOnce(&StoneInputs, &JobControl) -> Result<Looked, NoPattern> + Send + 'static,
    ) {
        let refused = stone.is_err();
        self.waiting = None;
        self.look_with(stone, work);
        self.wanted =
            (!refused && (self.sensed.is_some() || self.running.is_some())).then_some(layer);
    }

    /// The layer to switch on now: handed out once, when the stack is there.
    const fn take_wanted(&mut self) -> Option<RockLayer> {
        if self.sensed.is_some() {
            self.wanted.take()
        } else {
            None
        }
    }

    /// No layer is to be switched on any more: Optical Diagnostics is off.
    pub(super) const fn forget_wanted(&mut self) {
        self.wanted = None;
        self.waiting = None;
    }

    /// Lets `layer` wait for the design to claim the picture, which `held_by` holds now.
    pub(super) const fn wait_for_design(&mut self, layer: RockLayer, held_by: PlanesOwner) {
        self.waiting = Some((layer, held_by));
        self.wanted = None;
    }

    /// The layer whose wait ends now that the design holds the picture. Another stone on the
    /// picture than the one that held it at the press ends the wait without a layer.
    pub(super) fn design_arrived(&mut self, now: PlanesOwner) -> Option<RockLayer> {
        let (layer, held_by) = self.waiting?;
        if matches!(now, PlanesOwner::Editor { .. }) {
            self.waiting = None;
            return Some(layer);
        }
        if now != held_by {
            self.waiting = None;
        }
        None
    }

    /// Whether a look runs or a layer waits for the design.
    #[must_use]
    pub(super) const fn busy(&self) -> bool {
        self.looking() || self.waiting.is_some()
    }

    /// [`Self::look`] with the work of the job given.
    fn look_with(
        &mut self,
        stone: Result<Arc<StoneInputs>, String>,
        work: impl FnOnce(&StoneInputs, &JobControl) -> Result<Looked, NoPattern> + Send + 'static,
    ) {
        let stone = match stone {
            Ok(stone) => stone,
            Err(reason) => {
                self.note = Some((None, reason));
                return;
            }
        };
        self.keep_current(&stone);
        if self.sensed.is_some() || self.running.is_some() {
            return;
        }
        self.note = None;
        let for_job = Arc::clone(&stone);
        match PolledJob::start("optical-look", 1, move |control| work(&for_job, control)) {
            Ok(job) => self.running = Some(Running { stone, job }),
            Err(error) => {
                let sentence = refusal_sentence("The look could not be started", &error);
                self.note = Some((Some(stone), sentence));
            }
        }
    }

    /// Whether a look runs.
    pub(super) const fn looking(&self) -> bool {
        self.running.is_some()
    }

    /// The change of the "Center" card this tick: the center of a stack that landed, or the card
    /// taken away after the stack was dropped. Each stack is shown once.
    fn center_change(&mut self) -> CenterChange {
        let id = self.sensed.as_ref().map(|sensed| sensed.id);
        if id == self.center_shown {
            return CenterChange::Keep;
        }
        self.center_shown = id;
        self.sensed.as_ref().map_or(CenterChange::Hide, |sensed| {
            CenterChange::Show(sensed.looked.center, sensed.looked.stone_key.clone())
        })
    }

    /// Drops what belongs to another stone: a design edit switches the layers off. Light,
    /// camera and exposure are not part of a stone. A note without a stone goes too, because
    /// a stone could be captured.
    pub(super) fn keep_current(&mut self, stone: &Arc<StoneInputs>) {
        if self
            .sensed
            .as_ref()
            .is_some_and(|sensed| !sensed.stone.same_stone(stone))
        {
            self.sensed = None;
            self.painter.forget();
            self.paint_note = None;
            self.wanted = None;
        }
        if self
            .running
            .as_ref()
            .is_some_and(|running| !running.stone.same_stone(stone))
        {
            // Dropping the job cancels it.
            self.running = None;
            self.wanted = None;
        }
        if self.note.as_ref().is_some_and(|(about, _)| {
            about
                .as_ref()
                .is_none_or(|about| !about.same_stone(stone))
        }) {
            self.note = None;
        }
    }

    /// Takes the answer of the look, if there is one.
    pub(super) fn poll(&mut self) {
        let Some(running) = self.running.as_mut() else {
            return;
        };
        let looked = match running.job.poll() {
            JobPoll::Running { .. } => return,
            JobPoll::Finished(looked) => looked.ok(),
            JobPoll::Died(_) => None,
        };
        let Some(running) = self.running.take() else {
            return;
        };
        if let Some(looked) = looked {
            self.next_id += 1;
            self.sensed = Some(Sensed {
                stone: running.stone,
                looked: Arc::new(looked),
                id: self.next_id,
            });
        } else {
            self.note = Some((Some(running.stone), NOTE_FAILED.to_owned()));
            self.wanted = None;
        }
    }

    /// The image change for this tick.
    ///
    /// # Errors
    ///
    /// Why the layers have no picture: a refused thread or a painting that panicked.
    fn image_change(
        &mut self,
        scene: &OpticalSnapshot,
        camera: Option<Camera>,
        frame: [u32; 2],
        paint: Paint,
        from_above: bool,
    ) -> Result<ImageChange, String> {
        let wanted = paint.static_layer || paint.viewer_layer;
        let drawable = wanted && from_above && frame[0] > 0 && frame[1] > 0;
        let Some((sensed, camera)) = self.sensed.as_ref().zip(camera).filter(|_| drawable) else {
            return Ok(self.clear_image());
        };
        let hit_key = HitKey::new(
            sensed.id,
            scene.pose,
            scene.camera_roll,
            scene.camera_pan,
            frame,
        );
        let key = DrawKey::new(hit_key, paint);
        if self.shown == Some(key) {
            return Ok(ImageChange::Keep);
        }
        let picture = self.painter.want(&key, || RockPaint {
            planes: Arc::clone(&scene.stone.planes),
            looked: Arc::clone(&sensed.looked),
            camera,
            frame,
            paint,
        })?;
        Ok(match picture {
            Some(pixels) => {
                self.shown = Some(key);
                ImageChange::Set(pixels)
            }
            // The picture on screen lies on another camera.
            None if self.shown.is_some_and(|shown| shown.hits != key.hits) => self.clear_image(),
            None => ImageChange::Keep,
        })
    }

    /// The change that empties the image property, when it holds one.
    const fn clear_image(&mut self) -> ImageChange {
        if self.shown.take().is_some() {
            ImageChange::Clear
        } else {
            ImageChange::Keep
        }
    }
}

/// Shows the state of the look, apart from any drawing: call it on every beat and press.
///
/// Without a stack the layers are switched off and their picture and the "Center" card go.
pub(super) fn show_state(ui: &MainWindow, state: &mut State) {
    let m = ui.global::<OpticalModel>();
    let sensed = state.sensed.is_some();
    if m.get_pattern_sensed() != sensed {
        m.set_pattern_sensed(sensed);
    }
    let looking = state.looking();
    if m.get_pattern_looking() != looking {
        m.set_pattern_looking(looking);
    }
    let note = state
        .note
        .as_ref()
        .map(|(_, note)| note.as_str())
        .or(state.paint_note.as_deref())
        .unwrap_or("");
    if m.get_pattern_note().as_str() != note {
        m.set_pattern_note(note.into());
    }
    if !sensed {
        if m.get_static_when_rocked() || m.get_viewer_reflection() {
            m.set_static_when_rocked(false);
            m.set_viewer_reflection(false);
        }
        if matches!(state.clear_image(), ImageChange::Clear) {
            m.set_pattern_image(slint::Image::default());
            m.set_pattern_ready(false);
        }
    }
    match state.take_wanted() {
        Some(RockLayer::StaticWhenRocked) => m.set_static_when_rocked(true),
        Some(RockLayer::ViewerReflection) => m.set_viewer_reflection(true),
        Some(RockLayer::None) | None => {}
    }
    match state.center_change() {
        CenterChange::Keep => {}
        CenterChange::Show(center, stone) => center_card::show(ui, Some((&center, &stone))),
        CenterChange::Hide => center_card::show(ui, None),
    }
}

/// Draws the rock layers over `scene`: asks the painter for the picture and shows it when it is
/// there.
///
/// `frame` is the size of the beauty frame the overlay is laid on.
pub(super) fn draw(
    ui: &MainWindow,
    state: &mut State,
    scene: &OpticalSnapshot,
    frame: [u32; 2],
    style: &OpticalPresentation,
) {
    let m = ui.global::<OpticalModel>();
    // A pose that makes no camera draws no map.
    let camera = scene.camera().ok();
    let from_above = camera.as_ref().is_some_and(|camera| camera.origin.y >= 0.0);
    let paint = Paint {
        static_layer: m.get_static_when_rocked(),
        viewer_layer: m.get_viewer_reflection(),
        high_contrast: style.high_contrast,
        opacity: style.opacity,
    };
    let image = match state.image_change(scene, camera, frame, paint, from_above) {
        Ok(change) => {
            state.paint_note = None;
            change
        }
        Err(text) => {
            state.paint_note = Some(text);
            state.clear_image()
        }
    };
    m.set_pattern_from_above(from_above);
    match image {
        ImageChange::Keep => {}
        ImageChange::Clear => {
            m.set_pattern_image(slint::Image::default());
            m.set_pattern_ready(false);
        }
        ImageChange::Set(pixels) => {
            m.set_pattern_image(crate::bridge::pixel_buffer::rgba_image(pixels));
            m.set_pattern_ready(true);
        }
    }
}
