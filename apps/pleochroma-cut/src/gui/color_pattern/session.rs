//! The state of the open Color Pattern editor: one [`Session`] at a time, inside the [`Host`] that
//! owns the window, the two background workers and the handles to the vault and the render
//! context.
//!
//! The editing itself (the pattern, its history, the rows, colors and pattern-wide settings) is
//! the shared `pleochroma_editor::color_pattern::session::PatternSession`; a [`Session`] adds
//! what only the desktop window has, and every callback reaches the shared session through
//! [`Session::apply`].
//!
//! The host belongs to its main window: it is held by that window's [`DraftSession`] (through a
//! [`HostSlot`]), so two main windows have two hosts. Slint callbacks run on the UI thread and reach
//! it through the slot they captured. No `RefCell` borrow is held across a call that can run
//! another callback: handlers read what they need, drop the borrow, then act.

use super::{
    colors::{SolveWorker, SwatchStone},
    entry::MaterialPatternApply,
    picker::PickerState,
    preview::{OutlineKey, OutlineMm, PreviewWorker},
};
use crate::{
    ColorPatternWindow, MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        background::Question,
        editor::StoneOnView,
        optics::draft_session::{DraftSession, WeakDraftSession},
    },
};
use glam::Vec3;
use pleochroma::optics::materials::{
    GemMaterial,
    variants::{ColorVariant, TensorRank},
};
use pleochroma_cut_core::{
    Design,
    material::pattern::{ColorPattern, OwnColor, PatternAxis},
};
use pleochroma_editor::{
    color_pattern::{
        cross_section::Handle,
        gallery::{GallerySource, gallery},
        order::LayerId,
        pictures::{PlaneCache, TileThumbs},
        presets::PresetState,
        session::{Outcome, PatternAction, PatternContext, PatternSession, PatternTarget},
        simple::{HiddenShape, offered_shapes},
        stage_messages::StageMessages,
        stone::{StoneCheck, StonePatternApply},
        text, zone_variants,
    },
    lch_color::face_up_path_mm,
    stone_orientation::oriented_for_effects,
};
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};
use std::{
    any::Any,
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

/// The vault and the render context the editor saves into and refreshes.
#[derive(Clone)]
pub(super) struct Handles {
    pub db: Arc<Mutex<Database>>,
    pub render_ctx: Arc<Mutex<RenderContext>>,
}

/// [`Handles`] and the material editor dialog's drafts of the main window the editor belongs to.
#[derive(Clone)]
pub(super) struct Deps {
    pub db: Arc<Mutex<Database>>,
    pub render_ctx: Arc<Mutex<RenderContext>>,
    /// The material editor dialog's drafts of this window.
    pub drafts: DraftSession,
}

impl Deps {
    /// The part the host keeps (never the drafts: they hold the host).
    pub(super) fn handles(&self) -> Handles {
        Handles {
            db: Arc::clone(&self.db),
            render_ctx: Arc::clone(&self.render_ctx),
        }
    }
}

/// A handle that is being dragged in the Cross-Section.
#[derive(Debug, Clone, Copy)]
pub(super) struct Drag {
    /// The layer the handle belongs to.
    pub layer: LayerId,
    /// The handle at the moment the drag began.
    pub handle: Handle,
}

/// Why a part of the stage is missing; each goes when its next picture arrives.
#[derive(Default)]
pub(super) struct StageFailures {
    /// The main picture.
    pub main: Option<String>,
    /// The inset.
    pub inset: Option<String>,
    /// The stone's outline.
    pub outline: Option<String>,
}

impl StageFailures {
    /// The first sentence by rank (main picture, inset, outline); empty without one.
    pub(super) fn first(&self) -> &str {
        self.main
            .as_deref()
            .or(self.inset.as_deref())
            .or(self.outline.as_deref())
            .unwrap_or_default()
    }
}

/// The design the Stone view and the outline are drawn from.
pub(super) struct ShownDesign {
    /// New for every design taken: the key for everything solved from it.
    pub id: u64,
    pub design: Arc<Design>,
    /// The Crystal Axis the design gives the stone.
    pub c_axis: Vec3,
}

/// The next session's identity.
static NEXT_SESSION: AtomicU64 = AtomicU64::new(1);

/// The identity of the next design taken.
static NEXT_SHOWN: AtomicU64 = AtomicU64::new(1);

/// One open editor: the pattern being edited and everything around it.
pub(super) struct Session {
    /// The identity of this open editor: work that was started for an earlier session
    /// must not be taken in by a later one.
    pub id: u64,
    /// The saved material name, or the stone session's target label.
    pub material_name: String,
    /// A stone session writes through this guarded port, never to a material row.
    pub stone_apply: Option<Rc<StonePatternApply>>,
    /// Asks whether the stone of a stone session can still take the pattern.
    pub still_there: Option<Rc<StoneCheck>>,
    /// The stone this session was made for is gone: why Done cannot store into it.
    pub target_lost: Option<String>,
    /// A material session writes through this port, which answers when the library has written.
    pub material_apply: Option<Rc<MaterialPatternApply>>,
    /// Which design is on view, as last taken.
    pub viewed: StoneOnView,
    /// That design; `None` without one, or while the library has not answered.
    pub shown: Option<ShownDesign>,
    /// The newest question about the design of a library row.
    pub question: Question,
    /// A drag changed the pattern and the Stone picture has not caught up.
    pub undrawn_drag: bool,
    /// Whether the stone session writes a design rather than a view-only preview.
    pub targets_design: bool,
    /// The shared editing session: the pattern, its history, the selection, hidden zones, the
    /// stage view, the slice position and the bars over the editor.
    pub core: PatternSession,
    /// The stone width a pattern is resolved at, millimeters.
    pub stone_width_mm: f64,
    /// The reference light path colors are solved and shown for, millimeters.
    pub path_mm: f64,
    /// The most colors a picked zone color may have, by the rank of the material: one on a cubic
    /// or amorphous one, Along and Across on a uniaxial one (or a birefringent, non-cubic custom
    /// material), Alpha, Beta and Gamma on a biaxial one.
    pub rank: TensorRank,
    /// The cutter's saved color variants of the material.
    pub user_variants: Vec<ColorVariant>,
    /// The color variants of the material that fit it (the Material Default first): what the
    /// Variant source lists.
    pub variants: Vec<ColorVariant>,
    /// The window's color picker, while it is open.
    pub picker: Option<PickerState>,
    /// The presets the cutter saved.
    pub saved_presets: Vec<(String, ColorPattern)>,
    /// What this session is for or where its pattern came from; the strip under the header.
    pub note: Option<String>,
    /// Why the Current Design render failed, or what its picture has to say.
    pub messages: StageMessages,
    /// The stored presets this build cannot read (damaged, or written by a newer Pleochroma):
    /// the gallery lists them so they can be reached.
    pub unreadable_presets: Vec<(String, PresetState)>,
    /// The handles over the Cross-Section as last drawn.
    pub handles: Vec<Handle>,
    /// The handle being dragged.
    pub drag: Option<Drag>,
    /// The handle under the pointer.
    pub hover: Option<usize>,
    /// The material the Current Design preview renders the pattern in, shared with the jobs.
    pub base_material: Arc<GemMaterial>,
    /// The last Current Design render, for the main picture and the inset.
    pub design_image: Option<SharedPixelBuffer<Rgba8Pixel>>,
    /// `ColorPatternModel.render_state`: 0 idle, 1 refining, 2 updating.
    pub render_state: i32,
    /// The stone outline of the slice as the outline worker last delivered it, with what it was
    /// made for. Never worked out on the UI thread: the outline solves the design.
    pub outline: Option<(OutlineKey, OutlineMm)>,
    /// The outline the worker is making.
    pub outline_pending: Option<OutlineKey>,
    /// The picture area the pictures were last drawn for, logical pixels (a resize redraws them).
    pub drawn_area: (f32, f32),
    /// The inset the pictures were last drawn for, logical pixels.
    pub drawn_inset: (f32, f32),
    /// Why a part of the stage is missing.
    pub failures: StageFailures,
    /// The present gallery thumbnail of each tile id, with its swatch key; a new session starts
    /// empty, so they follow the stone and its material.
    pub thumbs: TileThumbs<Image>,
    /// The key each listed tile that can be drawn wants.
    pub thumb_keys: HashMap<String, u64>,
    /// The picker's `LCh` planes used last, by whole hue degree.
    pub planes: PlaneCache<Image>,
    /// The hue degree of the plane that is on its way.
    pub plane_asked: Option<i32>,
    /// The picker's hue strip.
    pub hue_strip: Option<Image>,
    /// The shape values the Simple interface can make on this stone.
    pub offered: Vec<HiddenShape>,
}

/// What the window knows about the stone a session opens on.
pub(super) struct Stone {
    /// The material the pattern is previewed on and ranked against.
    pub base_material: GemMaterial,
    /// The highest color rank a zone may have.
    pub rank: TensorRank,
    /// The stone width, millimeters.
    pub width_mm: f64,
    /// The stone's own color per direction, when the caller knows it.
    pub own: Option<OwnColor>,
    /// A design is on view, so the session starts in the Stone view.
    pub design_open: bool,
    /// What Save stores into.
    pub target: PatternTarget,
    /// The cutter's saved color variants of the material.
    pub user_variants: Vec<ColorVariant>,
    /// The saved presets.
    pub saved_presets: Vec<(String, ColorPattern)>,
    /// The stored presets this build cannot read.
    pub unreadable_presets: Vec<(String, PresetState)>,
}

/// The shared session's view of the desktop session's stone.
const fn context_of<'a>(
    host: &'a GemMaterial,
    rank: TensorRank,
    user_variants: &'a [ColorVariant],
    presets: &'a [(String, ColorPattern)],
    unreadable: &'a [(String, PresetState)],
    stone_width_mm: f64,
) -> PatternContext<'a> {
    PatternContext {
        host,
        rank,
        user_variants,
        presets,
        unreadable,
        stone_width_mm,
        own: None,
    }
}

impl Session {
    /// A session on `pattern` for `stone`, with nothing of the window set: no name, no port,
    /// no design picture. The window sets what it knows on top.
    pub(super) fn new(pattern: ColorPattern, stone: Stone) -> Self {
        let variants = zone_variants(&stone.base_material, stone.rank, &stone.user_variants);
        let core = PatternSession::new(
            pattern,
            stone.target,
            stone.design_open,
            &PatternContext {
                own: stone.own.as_ref(),
                ..context_of(
                    &stone.base_material,
                    stone.rank,
                    &stone.user_variants,
                    &stone.saved_presets,
                    &stone.unreadable_presets,
                    stone.width_mm,
                )
            },
        );
        // The tiles the gallery offers on their own, without the saved presets.
        let tiles = gallery(&GallerySource {
            current: core.pattern(),
            material_name: &stone.base_material.name,
            stone_width_mm: stone.width_mm,
            rank: stone.rank,
            own: core.own(),
            variants: &variants,
            saved_presets: &[],
            unreadable_presets: &[],
        });
        let offered = offered_shapes(&tiles, stone.width_mm);
        Self {
            id: NEXT_SESSION.fetch_add(1, Ordering::Relaxed),
            material_name: String::new(),
            stone_apply: None,
            still_there: None,
            target_lost: None,
            material_apply: None,
            viewed: StoneOnView::Nothing,
            shown: None,
            question: Question::default(),
            undrawn_drag: false,
            targets_design: false,
            core,
            stone_width_mm: stone.width_mm,
            path_mm: face_up_path_mm(Some(stone.width_mm)),
            rank: stone.rank,
            user_variants: stone.user_variants,
            variants,
            picker: None,
            saved_presets: stone.saved_presets,
            note: None,
            messages: StageMessages::default(),
            unreadable_presets: stone.unreadable_presets,
            handles: Vec::new(),
            drag: None,
            hover: None,
            base_material: Arc::new(stone.base_material),
            design_image: None,
            render_state: 0,
            outline: None,
            outline_pending: None,
            drawn_area: (0.0, 0.0),
            drawn_inset: (0.0, 0.0),
            failures: StageFailures::default(),
            thumbs: TileThumbs::default(),
            thumb_keys: HashMap::new(),
            planes: PlaneCache::default(),
            plane_asked: None,
            hue_strip: None,
            offered,
        }
    }

    /// A session on `pattern` with every other setting at its start value: no design, Slice view,
    /// a 7 mm stone, nothing selected, hidden or open.
    #[cfg(test)]
    pub(super) fn blank(pattern: ColorPattern, base_material: GemMaterial, own: OwnColor) -> Self {
        Self::new(
            pattern,
            Stone {
                base_material,
                rank: TensorRank::Isotropic,
                width_mm: 7.0,
                own: Some(own),
                design_open: false,
                target: PatternTarget::Stone,
                user_variants: Vec::new(),
                saved_presets: Vec::new(),
                unreadable_presets: Vec::new(),
            },
        )
    }

    /// Runs `run` on the shared session with this stone's context.
    pub(super) fn with_core<R>(
        &mut self,
        run: impl FnOnce(&mut PatternSession, &PatternContext<'_>) -> R,
    ) -> R {
        let ctx = context_of(
            &self.base_material,
            self.rank,
            &self.user_variants,
            &self.saved_presets,
            &self.unreadable_presets,
            self.stone_width_mm,
        );
        run(&mut self.core, &ctx)
    }

    /// What every window callback that edits does: applies `action` to the shared session at
    /// the clock reading `now_ms`. Every action but a handle move ends a drag. The picker
    /// closes when the shared session says so; a change drops the hover, except for a handle
    /// drag, which keeps the handle under the pointer.
    pub(super) fn apply(&mut self, action: PatternAction, now_ms: f64) -> Outcome {
        let dragging = matches!(
            action,
            PatternAction::DragHandle { .. } | PatternAction::DragEnd
        );
        if !action.keeps_drag() {
            self.drag = None;
        }
        let outcome = self.with_core(|core, ctx| core.apply(action, ctx, now_ms));
        if outcome.ends_pick {
            self.picker = None;
        }
        if outcome.changed && !dragging {
            self.hover = None;
        }
        outcome
    }

    /// Takes the design on view: `design` is `None` without one (or before the library has
    /// answered). Everything drawn from the design before it is dropped.
    pub(super) fn take_design(&mut self, viewed: StoneOnView, design: Option<Design>) {
        self.viewed = viewed;
        self.shown = design.map(|design| ShownDesign {
            id: NEXT_SHOWN.fetch_add(1, Ordering::Relaxed),
            c_axis: oriented_for_effects(
                GemMaterial::clone(&self.base_material),
                &design.render_effects,
            )
            .c_axis,
            design: Arc::new(design),
        });
        self.design_image = None;
        self.outline = None;
        self.outline_pending = None;
        self.messages = StageMessages::default();
        self.failures = StageFailures::default();
        self.core.set_design_open(self.shown.is_some());
    }

    /// The tooltip of the render status chip: why a render failed, and where a pattern shows.
    pub(super) fn render_hint(&self) -> String {
        [self.messages.sentence(), Some(text::PREVIEW_NOTE)]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ")
    }

    /// The axis the outline of the slice depends on, with whether the pattern has zones (a
    /// pattern without zones has no frame of its own).
    pub(super) const fn outline_axis(visible: &ColorPattern) -> (PatternAxis, bool) {
        (visible.axis, !visible.zones.is_empty())
    }

    /// The stone the swatches are drawn for: the session's light path for picked colors, its
    /// stone width and material for a color variant.
    pub(super) fn swatch_stone(&self) -> SwatchStone<'_> {
        SwatchStone {
            path_mm: self.path_mm,
            width_mm: self.stone_width_mm,
            host: Some(self.base_material.as_ref()),
        }
    }

    /// The sentence under the property panel; empty when the pattern can be applied and saved.
    pub(super) fn message(&self) -> String {
        self.core.message(&context_of(
            &self.base_material,
            self.rank,
            &self.user_variants,
            &self.saved_presets,
            &self.unreadable_presets,
            self.stone_width_mm,
        ))
    }
}

/// The window, its workers and the handles it needs. One exists once the editor was opened.
pub(super) struct Host {
    /// The window.
    pub window: ColorPatternWindow,
    /// The main window (it owns the dialog the editor was opened from).
    pub main: slint::Weak<MainWindow>,
    /// The vault and the render context.
    pub deps: Handles,
    /// The slot this host sits in, for the closures it owns (weak: the host owns them).
    pub slot: WeakHostSlot,
    /// What the worker threads hand over; each post wakes the UI thread, which runs it through
    /// the window's `ColorPatternModel.drain_inbox`.
    pub inbox: Inbox,
    /// The open session, if any.
    pub session: RefCell<Option<Session>>,
    /// The thread that solves colors.
    pub solver: SolveWorker,
    /// The threads that render the Current Design preview and work out the stone's outline.
    pub preview: PreviewWorker,
    /// Waits a moment after the last change of the picked color before it is solved.
    pub picker_timer: slint::Timer,
    /// Waits a moment after the last edit before the Stone render is asked for.
    pub render_timer: slint::Timer,
    /// When the host was made: the clock the undo history joins a run of changes by.
    pub opened: Instant,
}

impl Host {
    /// The host's clock, milliseconds.
    pub(super) fn now_ms(&self) -> f64 {
        self.opened.elapsed().as_secs_f64() * 1000.0
    }
}

/// A result a worker thread hands to the UI thread: it runs on the context (the host) there.
pub(super) type Delivery<C = Host> = Box<dyn FnOnce(&C) + Send>;

/// What an [`Inbox`] runs to wake the UI thread.
type Wake = Box<dyn FnMut() + Send>;

/// The queue and the waker an [`Inbox`] shares between its clones.
struct InboxShared<C> {
    queue: Mutex<Vec<Delivery<C>>>,
    wake: Mutex<Wake>,
}

/// The deliveries of the worker threads that wait for the UI thread. A worker thread cannot reach
/// the host (it is not `Send`), so it posts here; the post that finds the queue empty also runs the
/// waker, which asks the UI thread to drain it ([`Self::run_on`]). Posts that find work queued
/// already need no second wake: the drain that wake brings takes them too.
pub(super) struct Inbox<C = Host>(Arc<InboxShared<C>>);

impl<C> Clone for Inbox<C> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<C> Inbox<C> {
    /// An empty inbox whose posts wake the UI thread through `wake` (called from the posting
    /// thread; it must not block).
    pub(super) fn new(wake: impl FnMut() + Send + 'static) -> Self {
        Self(Arc::new(InboxShared {
            queue: Mutex::new(Vec::new()),
            wake: Mutex::new(Box::new(wake)),
        }))
    }

    /// Queues `delivery` for the UI thread, and wakes it when the queue was empty.
    pub(super) fn post(&self, delivery: impl FnOnce(&C) + Send + 'static) {
        let first = {
            let mut queue = self.0.queue.lock().unwrap_or_else(PoisonError::into_inner);
            queue.push(Box::new(delivery));
            queue.len() == 1
        };
        if first {
            let mut wake = self.0.wake.lock().unwrap_or_else(PoisonError::into_inner);
            (*wake)();
        }
    }

    /// Everything queued so far, oldest first; the queue is empty afterwards.
    pub(super) fn take(&self) -> Vec<Delivery<C>> {
        std::mem::take(&mut *self.0.queue.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Runs what the worker threads queued on `ctx`, oldest first, each once (UI thread).
    pub(super) fn run_on(&self, ctx: &C) {
        for delivery in self.take() {
            delivery(ctx);
        }
    }
}

/// A Slint callback that runs `$body` on the host a slot holds (and does nothing when there is
/// none): `on_host_cb!(slot, host, |row| actions::select_row(host, row))`. `$slot` is a
/// [`HostSlot`] or [`WeakHostSlot`]; the callback owns a clone of it.
macro_rules! on_host_cb {
    ($slot:expr, $host:ident, || $body:expr) => {{
        let slot = $slot.clone();
        move || slot.on_host(|$host| $body)
    }};
    ($slot:expr, $host:ident, |$($arg:ident),+| $body:expr) => {{
        let slot = $slot.clone();
        move |$($arg),+| slot.on_host(|$host| $body)
    }};
}
pub(super) use on_host_cb;

impl Drop for Host {
    /// The main window's callbacks are gone: stop the workers and hide the window.
    fn drop(&mut self) {
        self.solver.cancel();
        self.render_timer.stop();
        self.preview.next_ticket();
        let _ = self.window.hide();
    }
}

/// Where one main window keeps its Color Pattern editor and the handles it opens with: its
/// [`DraftSession`]. The main window's own callbacks hold a [`HostSlot`]; closures the host owns
/// hold a [`WeakHostSlot`].
#[derive(Clone)]
pub(super) struct HostSlot(DraftSession);

/// A [`HostSlot`] that does not keep the main window's session (and with it the host) alive.
#[derive(Clone)]
pub(super) struct WeakHostSlot(WeakDraftSession);

impl HostSlot {
    /// The slot of the window whose drafts these are.
    pub(super) fn of(drafts: &DraftSession) -> Self {
        Self(drafts.clone())
    }

    /// The slot for closures the host owns.
    pub(super) fn downgrade(&self) -> WeakHostSlot {
        WeakHostSlot(self.0.downgrade())
    }

    /// Remembers the handles the dialog's buttons open the editor with.
    pub(super) fn set_handles(&self, handles: Handles) {
        self.0.set_pattern_handles(Rc::new(handles));
    }

    /// The handles and the drafts, or `None` before the dialog's callbacks were set up.
    pub(super) fn deps(&self) -> Option<Deps> {
        let handles = self.0.pattern_handles()?.downcast::<Handles>().ok()?;
        Some(Deps {
            db: Arc::clone(&handles.db),
            render_ctx: Arc::clone(&handles.render_ctx),
            drafts: self.0.clone(),
        })
    }

    /// Stores the new host.
    pub(super) fn set_host(&self, host: &Rc<Host>) {
        let old = self
            .0
            .replace_pattern_host(Some(Rc::clone(host) as Rc<dyn Any>));
        drop(old);
    }

    /// The host, or `None` when the window was never created.
    pub(super) fn host(&self) -> Option<Rc<Host>> {
        self.0.pattern_host()?.downcast::<Host>().ok()
    }

    /// Runs `f` with the host, or returns `None` when the window was never created.
    pub(super) fn with_host<R>(&self, f: impl FnOnce(&Rc<Host>) -> R) -> Option<R> {
        let host = self.host()?;
        Some(f(&host))
    }

    /// [`Self::with_host`] for callbacks that return nothing.
    pub(super) fn on_host(&self, f: impl FnOnce(&Rc<Host>)) {
        let _ = self.with_host(f);
    }
}

impl WeakHostSlot {
    /// [`HostSlot::on_host`]; does nothing once the main window's session is gone.
    pub(super) fn on_host(&self, f: impl FnOnce(&Rc<Host>)) {
        if let Some(drafts) = self.0.upgrade() {
            HostSlot(drafts).on_host(f);
        }
    }

    /// The host while its open editor is the one with the id `session`: `None` for another
    /// editor, for none, and once the main window is gone.
    pub(super) fn host_of(&self, session: u64) -> Option<Rc<Host>> {
        let host = HostSlot(self.0.upgrade()?).host()?;
        host.main.upgrade()?;
        (with_session(&host, |open| open.id) == Some(session)).then_some(host)
    }
}

/// Runs `f` on the open session, or does nothing when no editor is open.
///
/// The session is borrowed for the call only: `f` must not call anything that borrows it again.
pub(super) fn with_session<R>(host: &Host, f: impl FnOnce(&mut Session) -> R) -> Option<R> {
    let mut guard = host.session.try_borrow_mut().ok()?;
    guard.as_mut().map(f)
}

#[cfg(test)]
mod tests;
