//! The view's camera rules and click rules, shared by the desktop and the browser.
//!
//! The camera steps per key (the arrows orbit, Plus and Minus zoom, Home resets), the
//! Front, Top, Side and Reset poses, the half-size rule while the view is being moved, the
//! click rules of the 3D view and the double-click reset are pure functions that run with no
//! window and no clock: every front end supplies its own time and redraws when a rule says
//! the view changed.

use super::{picking::BoxTarget, renderer::reset_pose, scene::SCENE_RADIUS};
use pleochroma_solid::preview::{
    CameraPose,
    camera::{FreeBand, OrbitDrag, StandardView, standard_view, zoom_step},
};

/// The double-click interval after a click that asks for a cut, in milliseconds.
pub const DOUBLE_CLICK_INTERVAL_MS: f64 = 500.0;

/// How close, in logical pixels, a second click must be to the first to be a
/// double-click (the distance the window toolkit itself uses).
const SAME_SPOT_PX: f32 = 10.0;

/// The orbit step of one arrow key press, in logical pixels.
pub const KEY_ORBIT_STEP_PX: f32 = 20.0;

/// The zoom step of one Plus or Minus key press.
pub const KEY_ZOOM_STEP: f32 = 60.0;

/// A view key: the arrows orbit, Plus and Minus zoom, Home resets the view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewKey {
    /// Turn the view left.
    Left,
    /// Turn the view right.
    Right,
    /// Turn the view up.
    Up,
    /// Turn the view down.
    Down,
    /// Zoom in.
    ZoomIn,
    /// Zoom out.
    ZoomOut,
    /// The reset view.
    Home,
}

/// The pose after `key` is pressed on the view at `pose`.
///
/// The image is drawn for `aspect` (width over height). Each arrow press is one drag step of
/// [`KEY_ORBIT_STEP_PX`] from the pose it starts at; Plus and Minus are one zoom step of
/// [`KEY_ZOOM_STEP`]; Home is the reset pose.
#[must_use]
pub fn key_pose(pose: CameraPose, key: ViewKey, aspect: f32) -> CameraPose {
    let (dx, dy) = match key {
        ViewKey::Left => (-KEY_ORBIT_STEP_PX, 0.0),
        ViewKey::Right => (KEY_ORBIT_STEP_PX, 0.0),
        ViewKey::Up => (0.0, -KEY_ORBIT_STEP_PX),
        ViewKey::Down => (0.0, KEY_ORBIT_STEP_PX),
        ViewKey::ZoomIn => {
            return CameraPose {
                distance: zoom_step(pose.distance, KEY_ZOOM_STEP, SCENE_RADIUS, FreeBand::FULL),
                ..pose
            };
        }
        ViewKey::ZoomOut => {
            return CameraPose {
                distance: zoom_step(pose.distance, -KEY_ZOOM_STEP, SCENE_RADIUS, FreeBand::FULL),
                ..pose
            };
        }
        ViewKey::Home => return reset_pose(aspect),
    };
    OrbitDrag::begin(pose).step(pose, dx, dy)
}

/// The pose of a view button: `0` Front, `1` Top, `2` Side, `3` Reset.
///
/// Reset is the reset pose for an image of `aspect`; any number but `1`, `2` and `3` is the
/// Front view.
#[must_use]
pub fn preset_pose(kind: i32, pose: CameraPose, aspect: f32) -> CameraPose {
    match kind {
        3 => reset_pose(aspect),
        1 => standard_pose(pose, StandardView::Top),
        2 => standard_pose(pose, StandardView::Right),
        _ => standard_pose(pose, StandardView::Front),
    }
}

/// `view` applied to `pose` in the whole picture.
fn standard_pose(pose: CameraPose, view: StandardView) -> CameraPose {
    standard_view(view, pose, SCENE_RADIUS, FreeBand::FULL).pose
}

/// The scale of a frame while the view is being moved.
///
/// It is half size while the pointer is held on the image, wheel ticks are coming or the
/// window is resized, and the full size when the view is still.
#[must_use]
pub const fn drag_scale(dragging: bool) -> f32 {
    if dragging { 0.5 } else { 1.0 }
}

/// The image's width over its height; `1.5` while the image has no height yet.
#[must_use]
pub const fn aspect_of(size: (f32, f32)) -> f32 {
    if size.1 > 0.0 { size.0 / size.1 } else { 1.5 }
}

/// What a click on the image does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClickAction {
    /// Add the default cut of an edge or corner of the rough block.
    AddBoxCut(BoxTarget),
    /// Cut the model facet flat (face-from-view).
    AddFaceCut(usize),
    /// Select the cut whose face was clicked.
    SelectCut(usize),
    /// Select the design of the stone clicked in a result.
    SelectStone(usize),
    /// Clear the outlined design group of the shown result.
    ClearGroup,
    /// Nothing.
    Nothing,
}

/// What the planner window shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    /// The rough model is shown.
    Model,
    /// A result is shown.
    Result,
}

/// What decides the action of a click besides what is under the pointer.
#[derive(Debug, Clone, Copy)]
pub struct ClickContext {
    /// What the click landed on.
    pub picked: Picked,
    /// No plan is running (only then the model can be edited).
    pub editable: bool,
    /// A result scene is being built, so what is on screen is about to change.
    pub building: bool,
    /// Whether a result or the model is shown.
    pub mode: ViewMode,
    /// A design group of the shown result is outlined.
    pub group_selected: bool,
}

/// The action of a click.
///
/// Edge, corner and facet clicks edit the model, so they need an idle planner; the rest only
/// selects. While a result is being built nothing is clicked, because the scene on screen is
/// not the one being asked for.
#[must_use]
pub fn click_action(context: &ClickContext) -> ClickAction {
    if context.building {
        return ClickAction::Nothing;
    }
    match context.picked {
        Picked::Box(target) if context.editable => ClickAction::AddBoxCut(target),
        Picked::Facet(facet) if context.editable => ClickAction::AddFaceCut(facet),
        Picked::Cut(cut) => ClickAction::SelectCut(cut),
        Picked::Stone(stone) => ClickAction::SelectStone(stone),
        Picked::Nothing if context.mode == ViewMode::Result && context.group_selected => {
            ClickAction::ClearGroup
        }
        _ => ClickAction::Nothing,
    }
}

/// What the pointer is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Picked {
    /// Nothing that can be clicked.
    Nothing,
    /// An edge or corner of the rough block.
    Box(BoxTarget),
    /// A facet of the model (only looked for in the face-from-view mode).
    Facet(usize),
    /// The face of a cut of the model.
    Cut(usize),
    /// A stone of the selected result.
    Stone(usize),
    /// A face of the rough or the scan that a click does nothing to.
    Surface,
}

impl Picked {
    /// What a facet that is there picks: the face of cut `cut`, or a [`Picked::Surface`]
    /// for a facet that belongs to no cut.
    #[must_use]
    pub fn picked_facet(cut: Option<usize>) -> Self {
        cut.map_or(Self::Surface, Self::Cut)
    }
}

/// Whether a double-click on what is under the pointer resets the view.
///
/// Only a double-click on empty space resets it; one on a face of the rough, a cut face or a
/// stone does nothing beyond what its two clicks did.
#[must_use]
pub const fn double_click_resets(picked: Picked) -> bool {
    matches!(picked, Picked::Nothing)
}

/// A click that asks for a cut, held back until it is clear it is not half of a
/// double-click.
#[derive(Debug, Clone, Copy, PartialEq)]
struct PendingAdd<T> {
    /// What the click asked for.
    what: T,
    /// Where it happened, in logical pixels.
    at: (f32, f32),
    /// When it happened, in milliseconds of the caller's clock.
    when_ms: f64,
    /// The model revision it saw; a cut is added only to that model.
    revision: u64,
}

impl<T> PendingAdd<T> {
    /// Whether a click at `at`, `now_ms`, continues the gesture of this one.
    fn continued_by(&self, at: (f32, f32), now_ms: f64) -> bool {
        same_gesture((self.at, self.when_ms), (at, now_ms))
    }
}

/// Whether the click `second` belongs to the gesture of the click `first`, each a place in
/// logical pixels and its time in milliseconds: soon enough and on the same spot, which is
/// what makes the window toolkit report a double-click.
fn same_gesture(first: ((f32, f32), f64), second: ((f32, f32), f64)) -> bool {
    let (dx, dy) = (second.0.0 - first.0.0, second.0.1 - first.0.1);
    let elapsed = (second.1 - first.1).max(0.0);
    elapsed < DOUBLE_CLICK_INTERVAL_MS && dx.mul_add(dx, dy * dy) < SAME_SPOT_PX * SAME_SPOT_PX
}

/// The last click a tool of the view used (the brush, an axis pick, a handle).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ToolClick {
    /// Where it was, in logical pixels, and when, in milliseconds of the caller's clock.
    last: Option<((f32, f32), f64)>,
}

impl ToolClick {
    /// A tool used the click at `at`, `now_ms`.
    pub const fn note(&mut self, at: (f32, f32), now_ms: f64) {
        self.last = Some((at, now_ms));
    }

    /// Whether a click at `at`, `now_ms` is the second half of the gesture a tool used.
    #[must_use]
    pub fn is_continued_by(&self, at: (f32, f32), now_ms: f64) -> bool {
        self.last
            .is_some_and(|first| same_gesture(first, (at, now_ms)))
    }
}

/// The clicks that asked for a cut and wait out the double-click interval.
///
/// A click on the image that would add a cut does not add it at once: the second click of
/// a double-click would otherwise land on a model the first click had already changed. The
/// click is stored here and a timer of [`DOUBLE_CLICK_INTERVAL_MS`] is started; the cut is
/// added when the timer fires and nothing has cancelled or replaced the click, or at once
/// when the double-click arrives ([`Self::due`] serves both). Time comes in milliseconds of
/// the caller's clock.
#[derive(Debug)]
pub struct ClickAdds<T> {
    pending: Option<PendingAdd<T>>,
}

impl<T> Default for ClickAdds<T> {
    fn default() -> Self {
        Self { pending: None }
    }
}

impl<T: Copy> ClickAdds<T> {
    /// Takes the earlier pending click when a click does not continue its gesture.
    ///
    /// Returns what that click asked for, or `None` when the model changed since (`revision`
    /// is the model's now). A click at `at`, `now_ms` continues the gesture when it is soon
    /// enough and on the same spot; then the pending one stays and `None` is returned: the
    /// pair is a double-click and the next `click` replaces the pending one.
    #[must_use]
    pub fn settle(&mut self, at: (f32, f32), now_ms: f64, revision: u64) -> Option<T> {
        let pending = self.pending?;
        if pending.continued_by(at, now_ms) {
            return None;
        }
        self.pending = None;
        (pending.revision == revision).then_some(pending.what)
    }

    /// Stores the click that asked for `what` at `at`, `now_ms`, on the model of `revision`.
    pub const fn click(&mut self, what: T, at: (f32, f32), now_ms: f64, revision: u64) {
        self.pending = Some(PendingAdd {
            what,
            at,
            when_ms: now_ms,
            revision,
        });
    }

    /// The double-click interval ran out: takes the pending click.
    ///
    /// Returns what it asked for when the model is still the one it saw (`revision`) and
    /// `may_edit` says it can be edited.
    #[must_use]
    pub fn due(&mut self, revision: u64, may_edit: bool) -> Option<T> {
        let pending = self.pending.take()?;
        (may_edit && pending.revision == revision).then_some(pending.what)
    }

    /// Whether a click is waiting.
    #[must_use]
    pub const fn is_pending(&self) -> bool {
        self.pending.is_some()
    }
}
