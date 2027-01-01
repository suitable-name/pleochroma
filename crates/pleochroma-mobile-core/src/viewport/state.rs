//! The operations of [`ViewportState`]: configuration, queries, the camera and view, pointer
//! input, and how jobs are made and finished frames land. The type and its fields are in the
//! parent module, which this module imports from by name.

use std::{collections::BTreeSet, sync::Arc};

use pleochroma_editor::manipulate::{
    HandleTarget, ProvisionalSlice, ScreenPoint, gesture::kind_to_int, target::masts_of_generation,
    text,
};
use pleochroma_solid::preview::{
    CameraPose, DEFAULT_MESH_BOUNDING_RADIUS,
    camera::{self, OrbitDrag, RESET_POSE, StandardView},
    panel_kind_from_index,
    view::{ContainFit, panel_index_or_none, toggle_enlarged_panel},
};

use super::{
    Env, FIT_VIEW, FrameKey, HandleOverlay, JobInputs, Options, Outcome, Pinch, Pointer,
    RESET_VIEW, ViewMode, ViewportState,
    frame::{self, FrameKind, RasterFrame, RasterJob},
    gesture::{Button, Context, EDGE_GUARD_PX, Gesture},
    handle_scale_for, pinch_distance, sane_scale, slice,
    transform::{MAX_ZOOM, ViewTransform, pixel_at},
};

impl ViewportState {
    // ---- configuration -------------------------------------------------------------

    /// Records the viewport's size (logical px) and the display scale.
    ///
    /// `compact` says the viewport spans the window's width, so its left and right edges
    /// belong to the system back gesture. Returns whether anything changed.
    pub fn set_view(&mut self, width: f32, height: f32, scale_factor: f32, compact: bool) -> bool {
        if !(width.is_finite() && height.is_finite()) {
            // A view that has not laid out yet can report NaN: keep the last real size.
            return false;
        }
        let guard = if compact { EDGE_GUARD_PX } else { 0.0 };
        let scale = sane_scale(scale_factor);
        let changed = self.view_size != (width, height)
            || (self.scale_factor.get() - scale).abs() > f32::EPSILON
            || (self.edge_guard - guard).abs() > f32::EPSILON;
        self.view_size = (width, height);
        self.scale_factor.set(scale);
        self.edge_guard = guard;
        self.tracker.set_view(width, height, guard);
        changed
    }

    /// Notes the display's scale factor as the window reports it now.
    ///
    /// The window can learn its real scale after the first layout without a later resize, and
    /// a raster at the wrong scale is blurry, so every push calls this. Returns whether the
    /// scale changed (the next frame key then picks up the new raster size).
    pub fn note_scale_factor(&self, scale_factor: f32) -> bool {
        let scale = sane_scale(scale_factor);
        let changed = (self.scale_factor.get() - scale).abs() > f32::EPSILON;
        self.scale_factor.set(scale);
        changed
    }

    /// Applies the settings the viewport reads: whether handles are large (and whether
    /// the window is compact, which makes them larger still), snapping, and the raster
    /// cap (battery saver lowers it).
    pub fn set_options(&self, large_handles: bool, compact: bool, snap: bool, max_edge: u32) {
        self.options.set(Options {
            handle_scale: handle_scale_for(large_handles, compact),
            snap,
            max_edge,
            single_panel: compact,
        });
    }

    /// The diagram panel drawn now: `0` Crown, `1` Pavilion, `2` Profile, or `-1` for all
    /// three. A compact window always draws one (the Crown until another is chosen).
    #[must_use]
    pub fn panel(&self) -> i32 {
        if self.options.get().single_panel && !(0..=2).contains(&self.enlarged_panel) {
            0
        } else {
            self.enlarged_panel
        }
    }

    /// Chooses the diagram panel (the phone's Crown / Pavilion / Profile segment).
    /// Returns whether the picture changed.
    pub fn set_diagram_panel(&mut self, panel: i32) -> bool {
        if !(0..=2).contains(&panel) || self.panel() == panel {
            return false;
        }
        self.enlarged_panel = panel;
        self.diagram_view = ViewTransform::IDENTITY;
        self.info = None;
        self.info_facet = None;
        self.touch();
        true
    }

    /// Marks the picture as owing a new job.
    pub(crate) const fn touch(&mut self) {
        self.revision += 1;
    }

    /// The open design was replaced wholesale (New, Open, Load, close). The generation
    /// counter continues across the replacement, so the next job carries a new epoch: the
    /// raster worker then drops the previous design's mesh cache, masts and planes, and no
    /// frame of the old stone can be drawn (a design that does not close would otherwise
    /// show the last closed stone of the previous one).
    pub(crate) const fn design_replaced(&mut self) {
        self.design_epoch += 1;
        self.touch();
    }

    /// Shows or hides the manipulation handles (the Handles chip).
    pub const fn set_handles_on(&mut self, on: bool) {
        if self.handles_on != on {
            self.handles_on = on;
            self.touch();
        }
    }

    // ---- queries -------------------------------------------------------------------

    /// The raster size the current view, mode and settings ask for.
    #[must_use]
    pub fn raster_size(&self) -> (u32, u32) {
        frame::raster_size(
            self.mode,
            self.panel() >= 0,
            self.view_size,
            self.scale_factor.get(),
            self.options.get().max_edge,
        )
    }

    /// The pan and zoom of the current mode.
    #[must_use]
    pub const fn transform(&self) -> ViewTransform {
        self.transform_of(self.mode)
    }

    /// The size of the picture on screen (the newest landed frame), if there is one.
    #[must_use]
    pub fn image_size(&self) -> Option<(u32, u32)> {
        self.frame
            .as_ref()
            .map(|frame| frame.size)
            .filter(|size| size.0 > 0 && size.1 > 0)
    }

    /// Where the newest picture sits in the view.
    #[must_use]
    pub fn image_fit(&self) -> Option<ContainFit> {
        let frame = self.frame.as_ref()?;
        self.transform_of(frame.shown)
            .fit(self.view_size, self.image_size()?)
    }

    /// The pan and zoom that belong to a picture of `shown`.
    const fn transform_of(&self, shown: ViewMode) -> ViewTransform {
        match shown {
            ViewMode::Solid | ViewMode::Render => self.solid_view,
            ViewMode::Diagram => self.diagram_view,
        }
    }

    /// The picture's rectangle in view coordinates as `(x, y, width, height)`.
    #[must_use]
    pub fn image_rect(&self) -> Option<(f32, f32, f32, f32)> {
        let fit = self.image_fit()?;
        let (width, height) = self.image_size()?;
        Some((
            fit.offset_x,
            fit.offset_y,
            width as f32 * fit.scale,
            height as f32 * fit.scale,
        ))
    }

    /// The shown solid's bounding radius (zoom clamp and Fit).
    #[must_use]
    pub fn bounding_radius(&self) -> f64 {
        self.frame
            .as_ref()
            .map_or(DEFAULT_MESH_BOUNDING_RADIUS, |frame| frame.bounding_radius)
    }

    /// The pick-frame point under the view position `(x, y)` (not clamped).
    pub(crate) fn pick_point(&self, x: f32, y: f32) -> Option<ScreenPoint> {
        let (px, py) = self.image_fit()?.to_image(x, y);
        Some(ScreenPoint::new(px, py))
    }

    /// The facet under the view position `(x, y)` in the newest picture.
    #[must_use]
    pub fn facet_at(&self, x: f32, y: f32) -> Option<u32> {
        let frame = self.frame.as_ref()?;
        let size = self.image_size()?;
        let fit = self.transform_of(frame.shown).fit(self.view_size, size)?;
        let (px, py) = pixel_at(fit, size, x, y)?;
        match frame.shown {
            // A frame is only ever drawn as Solid or Diagram (`raster_mode`).
            ViewMode::Solid | ViewMode::Render => frame.pick.as_ref()?.facet_at(px, py),
            ViewMode::Diagram => frame.diagram.as_ref()?.pick_at(px, py),
        }
    }

    /// The tier that owns `facet` in the newest picture.
    #[must_use]
    pub fn tier_of_facet(&self, facet: u32) -> Option<usize> {
        self.frame
            .as_ref()?
            .tables
            .facet_tier
            .get(facet as usize)
            .copied()
            .flatten()
    }

    /// The handle target that is on show: in Slice mode only the provisional tier's, else
    /// the selected tier's (when handles are on and the Solid view is shown).
    pub(crate) fn active_target(&self, selected_tier: Option<usize>) -> Option<&HandleTarget> {
        let solid = self
            .frame
            .as_ref()
            .is_some_and(|frame| frame.shown == ViewMode::Solid)
            && !self.mode.is_render();
        if !solid {
            return None;
        }
        let target = self.target.as_ref()?;
        if self.slice.mode {
            return target.provisional.then_some(target);
        }
        (self.handles_on && !target.provisional && selected_tier == Some(target.tier))
            .then_some(target)
    }

    /// The handles to draw for `selected_tier`, in view coordinates.
    #[must_use]
    pub fn handle_overlay(&self, selected_tier: Option<usize>) -> HandleOverlay {
        let hidden = HandleOverlay {
            active: -1,
            ..HandleOverlay::default()
        };
        let (Some(target), Some(fit)) = (self.active_target(selected_tier), self.image_fit())
        else {
            return hidden;
        };
        let at = |p: ScreenPoint| fit.to_view(p.x, p.y);
        let layout = &target.layout;
        let dragged = self.drag.as_ref().map(|drag| drag.start.kind);
        // A hidden handle is neither drawn nor hit; the one being dragged stays.
        HandleOverlay {
            visible: true,
            anchor: at(layout.anchor),
            angle: at(layout.angle_tip),
            depth: at(layout.depth_tip),
            index: at(layout.index_tip),
            shown: target.shown_handles(true, dragged),
            active: dragged.map_or(-1, kind_to_int),
        }
    }

    /// The hint line to show: the transient hint, else what the Slice tool or the
    /// selected tier's handles do.
    #[must_use]
    pub fn hint_text(&self, selected_tier: Option<usize>) -> String {
        if !self.hint.is_empty() {
            return self.hint.clone();
        }
        if self.slice.mode {
            return if self.slice.session.is_none() {
                slice::SLICE_MODE_HINT.to_owned()
            } else {
                self.provisional_hint()
            };
        }
        self.active_target(selected_tier).map_or_default(|target| {
            target.driven_by.as_deref().map_or_else(
                || {
                    let shown = target.shown_handles(true, None);
                    text::handle_select_hint_for(&target.label, shown)
                },
                |relation| text::angle_follows_relation_hint(&target.label, relation),
            )
        })
    }

    // ---- camera and view -----------------------------------------------------------

    /// Switches between Solid and Diagram.
    pub fn set_mode(&mut self, mode: ViewMode) -> bool {
        if self.mode == mode {
            return false;
        }
        self.mode = mode;
        self.render_live.reset();
        self.info = None;
        self.info_facet = None;
        self.touch();
        true
    }

    /// Applies a camera pill: `0` Front, `1` Top, `2` Bottom, `3` Left, `4` Right,
    /// [`FIT_VIEW`] Fit, [`RESET_VIEW`] Reset.
    pub fn set_standard_view(&mut self, kind: i32) {
        let before = self.camera;
        self.camera = if kind == RESET_VIEW {
            RESET_POSE
        } else if let Some(view) = StandardView::from_index(kind) {
            camera::standard_view(
                view,
                self.camera,
                self.bounding_radius(),
                camera::FreeBand::FULL,
            )
            .pose
        } else {
            // An unknown pill leaves the picture as it is.
            return;
        };
        self.solid_view = ViewTransform::IDENTITY;
        if kind == RESET_VIEW || kind == FIT_VIEW {
            self.diagram_view = ViewTransform::IDENTITY;
        }
        self.note_camera_change(before);
    }

    /// Orbits by `(dx, dy)` logical px.
    pub fn orbit(&mut self, dx: f32, dy: f32) {
        let before = self.camera;
        // Which way up the picture is, is taken once, at the first step of the drag.
        let drag = *self
            .orbit_drag
            .get_or_insert_with(|| OrbitDrag::begin(before));
        self.camera = drag.step(before, dx, dy);
        self.note_camera_change(before);
    }

    /// Zooms the Solid view by `factor` (above 1 moves the camera closer).
    pub fn zoom_camera(&mut self, factor: f32) {
        let before = self.camera;
        self.camera.distance = pinch_distance(self.camera.distance, factor, self.bounding_radius());
        self.note_camera_change(before);
    }

    /// In the Render mode a moved camera shows the live Solid raster and owes a trace.
    fn note_camera_change(&mut self, before: CameraPose) {
        if self.mode.is_render() && self.camera != before {
            self.render_live.camera_moved();
        }
    }

    /// Pans the current view by `(dx, dy)` logical px.
    pub fn pan(&mut self, dx: f32, dy: f32) {
        let size = self.image_size().unwrap_or((1, 1));
        let view = self.view_size;
        match self.mode {
            ViewMode::Solid => self.solid_view = self.solid_view.panned(dx, dy).clamped(view, size),
            ViewMode::Diagram => {
                self.diagram_view = self.diagram_view.panned(dx, dy).clamped(view, size);
            }
            // The rendered picture always sits centered; two fingers only zoom it.
            ViewMode::Render => {}
        }
    }

    /// Zooms the current view by `factor` about `(x, y)`: the camera in Solid, the
    /// picture (1x to 6x) in Diagram.
    pub fn zoom_about(&mut self, factor: f32, x: f32, y: f32) {
        match self.mode {
            ViewMode::Solid | ViewMode::Render => self.zoom_camera(factor),
            ViewMode::Diagram => {
                let size = self.image_size().unwrap_or((1, 1));
                self.diagram_view = self
                    .diagram_view
                    .zoomed(factor, (x, y), self.view_size, MAX_ZOOM)
                    .clamped(self.view_size, size);
            }
        }
    }

    /// A double tap at `(x, y)`: resets the Solid view, enlarges or restores a diagram
    /// panel.
    pub(super) fn double_tap(&mut self, x: f32, y: f32) {
        match self.mode {
            ViewMode::Solid | ViewMode::Render => self.set_standard_view(RESET_VIEW),
            // One panel at a time: there is nothing to enlarge, the double tap fits it.
            ViewMode::Diagram if self.options.get().single_panel => {
                self.enlarged_panel = self.panel();
                self.diagram_view = ViewTransform::IDENTITY;
            }
            ViewMode::Diagram => {
                let panel = self.frame.as_ref().and_then(|frame| {
                    let size = self.image_size()?;
                    let fit = self.transform_of(frame.shown).fit(self.view_size, size)?;
                    let (px, py) = pixel_at(fit, size, x, y)?;
                    frame.diagram.as_ref()?.panel_at(px, py)
                });
                let current = panel_kind_from_index(self.enlarged_panel);
                self.enlarged_panel = panel_index_or_none(toggle_enlarged_panel(current, panel));
                self.diagram_view = ViewTransform::IDENTITY;
            }
        }
    }

    // ---- pointer input -------------------------------------------------------------

    /// Feeds a raw pointer event through the recognizer and acts on the result.
    pub fn pointer(&mut self, event: Pointer, env: &mut Env<'_>) -> Outcome {
        // A press, release or cancel ends the orbit drag that was running; a move
        // continues it.
        if !matches!(event, Pointer::Move { .. }) {
            self.orbit_drag = None;
        }
        let gesture = match event {
            Pointer::Down {
                finger,
                button,
                x,
                y,
            } => {
                let render = self.mode.is_render();
                let context = Context {
                    handle_hit: button == Button::Left
                        && !render
                        && self.hit_handle(x, y, *env.selected_tier).is_some(),
                    slice_mode: self.slice.mode && !render,
                    drag_pans: self.mode == ViewMode::Diagram,
                };
                self.tracker.down(env.now, finger, button, x, y, context)
            }
            Pointer::Move { x, y } => self.tracker.moved(x, y),
            Pointer::Up { finger, x, y } => self.tracker.up(env.now, finger, x, y),
            Pointer::Cancel => self.tracker.cancel(),
        };
        gesture.map_or_else(Outcome::default, |gesture| self.gesture(gesture, env))
    }

    /// Fires the long press if the held press is due.
    pub fn long_press_tick(&mut self, env: &mut Env<'_>) -> Outcome {
        self.tracker
            .poll_long_press(env.now)
            .map_or_else(Outcome::default, |gesture| self.gesture(gesture, env))
    }

    /// Feeds a mouse-wheel step (positive zooms in).
    pub fn wheel(&mut self, delta_y: f32, x: f32, y: f32, env: &mut Env<'_>) -> Outcome {
        let gesture = self.tracker.wheel(delta_y, x, y);
        self.gesture(gesture, env)
    }

    /// Feeds a two-finger pinch event.
    pub fn pinch(&mut self, event: Pinch, env: &mut Env<'_>) -> Outcome {
        let gesture = match event {
            Pinch::Begin { x, y } => {
                // A pinch takes over from whatever one-finger gesture was running.
                let mut out = Outcome::default();
                if let Some(cancelled) = self.tracker.cancel() {
                    out.merge(self.gesture(cancelled, env));
                }
                self.tracker.pinch_begin(x, y);
                return out;
            }
            Pinch::Update { scale, x, y } => self.tracker.pinch_update(scale, x, y),
            Pinch::End => {
                self.tracker.pinch_end();
                None
            }
        };
        gesture.map_or_else(Outcome::default, |gesture| self.gesture(gesture, env))
    }

    /// Acts on one recognized gesture.
    pub fn gesture(&mut self, gesture: Gesture, env: &mut Env<'_>) -> Outcome {
        match gesture {
            Gesture::Orbit { dx, dy } => {
                self.orbit(dx, dy);
                Outcome::redraw()
            }
            Gesture::Pan { dx, dy } => {
                self.pan(dx, dy);
                Outcome::redraw()
            }
            Gesture::Zoom { factor, x, y } => {
                self.zoom_about(factor, x, y);
                Outcome::redraw()
            }
            Gesture::Pinch {
                factor,
                x,
                y,
                dx,
                dy,
            } => {
                self.zoom_about(factor, x, y);
                self.pan(dx, dy);
                Outcome::redraw()
            }
            Gesture::Tap { x, y } => self.tap(x, y, env),
            Gesture::DoubleTap { x, y } => {
                self.double_tap(x, y);
                Outcome::redraw()
            }
            Gesture::LongPress { x, y } => self.long_press(x, y),
            Gesture::HandleBegin { x, y } => self.handle_begin(x, y, env),
            Gesture::HandleMove { x, y } => self.handle_move(x, y, env),
            Gesture::HandleEnd => self.handle_end(env),
            Gesture::HandleCancel => self.handle_cancel(env),
            Gesture::SliceBegin { x, y } => self.slice_begin(x, y),
            Gesture::SliceMove { x, y } => self.slice_move(x, y),
            Gesture::SliceEnd { x, y } => self.slice_end(x, y, env),
            Gesture::SliceCancel => self.slice_cancel(),
        }
    }

    /// A tap at `(x, y)`: selects the facet's tier, or clears the selection when it hit
    /// nothing. While a provisional slice exists taps select nothing.
    fn tap(&mut self, x: f32, y: f32, env: &mut Env<'_>) -> Outcome {
        if self.slice.session.is_some() || self.slice.mode || self.mode.is_render() {
            return Outcome::default();
        }
        let had_info = self.info.take().is_some();
        self.info_facet = None;
        let facet = self.facet_at(x, y);
        let generation = self.frame.as_ref().map_or(0, |frame| frame.generation);
        self.remembered_facet = facet;
        self.remembered_generation = generation;
        self.hint.clear();
        self.touch();
        let mut out = Outcome::redraw();
        out.refresh = had_info;
        match facet {
            None => {
                env.select(None);
                out.select = Some(None);
                out.refresh = true;
            }
            Some(facet) => {
                // A facet with no tier (a preform plane) stays lit but selects nothing.
                if let Some(tier) = self.tier_of_facet(facet) {
                    env.select(Some(tier));
                    out.select = Some(Some(tier));
                    out.refresh = true;
                }
            }
        }
        out
    }

    /// A long press at `(x, y)`: opens the text card of the facet under it.
    fn long_press(&mut self, x: f32, y: f32) -> Outcome {
        if self.mode.is_render() {
            return Outcome::default();
        }
        let Some(facet) = self.facet_at(x, y) else {
            return Outcome::default();
        };
        let text = self
            .frame
            .as_ref()
            .and_then(|frame| frame.tables.hover_text.get(facet as usize))
            .filter(|text| !text.is_empty())
            .cloned();
        let Some(text) = text else {
            return Outcome::default();
        };
        self.info = Some(text);
        self.info_facet = Some(facet);
        self.touch();
        Outcome::redraw()
    }

    /// Closes the long-press card.
    pub fn close_info(&mut self) -> bool {
        let was_open = self.info.take().is_some();
        if was_open {
            self.info_facet = None;
            self.touch();
        }
        was_open
    }

    // ---- jobs and frames -----------------------------------------------------------

    /// The facet to outline as selected, if it still describes `generation` and the
    /// selected tier.
    fn outlined_facet(&self, generation: u64, selected_tier: Option<usize>) -> Option<u32> {
        if let Some(facet) = self.info_facet {
            return Some(facet);
        }
        let facet = self.remembered_facet?;
        let tier = self.tier_of_facet(facet)?;
        (self.remembered_generation == generation && selected_tier == Some(tier)).then_some(facet)
    }

    /// The facet the handles anchor on. It survives edits (the facet ids of one tier stay
    /// put while it is dragged); the worker only uses it while it belongs to the tier.
    const fn anchor_facet(&self) -> Option<u32> {
        self.remembered_facet
    }

    /// The key that tells whether a new job is needed: `generation` is the session's,
    /// `solved` says whether a solve is current for it.
    #[must_use]
    pub fn frame_key(
        &self,
        generation: u64,
        solved: bool,
        selected_tier: Option<usize>,
        multi_selected: &BTreeSet<usize>,
    ) -> FrameKey {
        FrameKey {
            // A provisional design is keyed by its revision, so an edit of it replans.
            generation: self
                .slice
                .session
                .as_ref()
                .map_or(generation, ProvisionalSlice::generation),
            solved,
            selected_tier,
            multi_selected: multi_selected.clone(),
            camera: self.camera,
            size: self.raster_size(),
            mode: self.mode.raster_mode(),
            enlarged_panel: self.panel(),
            want_handles: self.handles_on,
            revision: self.revision,
        }
    }

    /// The job for the current state: the committed design, or the Slice tool's
    /// provisional design while it exists.
    #[must_use]
    pub fn job(&self, token: u64, inputs: JobInputs) -> RasterJob {
        let provisional = self.slice.session.as_ref();
        let (design, generation, chain) = match provisional {
            Some(session) => {
                // Chained from only when solved for the session's own base design.
                let committed = masts_of_generation(
                    self.committed_solve(),
                    session.tier_index,
                    session.base_generation,
                );
                let (masts, dirty) = session.replan_chain(committed);
                (
                    Arc::clone(&session.design),
                    session.generation(),
                    masts.map(|masts| (masts, dirty)),
                )
            }
            None => (Arc::clone(&inputs.design), inputs.generation, None),
        };
        RasterJob {
            token,
            design,
            generation,
            solved: if provisional.is_some() {
                None
            } else {
                inputs.solved
            },
            chain,
            camera: self.camera,
            size: self.raster_size(),
            mode: self.mode.raster_mode(),
            selected_tier: inputs.selected_tier,
            multi_selected: inputs.multi_selected,
            high_contrast: inputs.high_contrast,
            display_scale: self.scale_factor.get(),
            design_epoch: self.design_epoch,
            selected_facet: self.outlined_facet(inputs.generation, inputs.selected_tier),
            provisional_facets: self.slice.outline.clone(),
            moved_facets: self.moved_facets.clone(),
            enlarged_panel: self.panel(),
            remembered_facet: self.anchor_facet(),
            want_handles: self.handles_on,
            provisional: provisional.is_some(),
        }
    }

    /// The diagram of a frame that was replaced, if any: hand it to
    /// [`frame::RasterWorker::recycle_diagram`] before the next job runs. Never the diagram
    /// that is on screen, so `pick_at` and `panel_at` keep answering on the held frame.
    pub const fn take_spent_diagram(
        &mut self,
    ) -> Option<pleochroma_solid::diagram2d::DiagramFrame> {
        self.spent_diagram.take()
    }

    /// The Solid pick buffer of a frame that was replaced, if any: hand it to
    /// [`frame::RasterWorker::recycle_pick`] before the next job runs. Never the buffer of the
    /// frame on screen, so a lookup keeps answering on the held frame.
    pub const fn take_spent_pick(&mut self) -> Option<pleochroma_solid::preview::PickBuffer> {
        self.spent_pick.take()
    }

    /// Takes a finished frame. The caller makes the image from `frame.rgba` first; the
    /// pixels are dropped here.
    pub fn land(&mut self, mut frame: RasterFrame) -> Outcome {
        if frame.kind == FrameKind::Waiting {
            self.status = frame.status;
            return Outcome::redraw();
        }
        frame.rgba = Vec::new();
        if let Some(masts) = frame.masts.take() {
            if frame.provisional {
                // Only the picture of the design as it is now: a frame that was in flight
                // when an edit landed solved the design before it.
                if let Some(session) = self.slice.session.as_mut()
                    && session.answers(frame.generation)
                {
                    session.note_masts(masts);
                }
            } else {
                self.committed_masts = Some((frame.masts_generation, masts));
            }
        }
        self.status.clone_from(&frame.status);
        let drawn = pleochroma_editor::manipulate::DrawnFrame::of(&frame.tables, frame.held_over);
        let target = if frame.provisional {
            frame.geometry.as_ref().and_then(|geometry| {
                self.slice
                    .session
                    .as_mut()
                    .filter(|session| session.answers(frame.generation))
                    .and_then(|session| session.place(geometry, drawn))
            })
        } else {
            frame.target.clone()
        };
        self.target = target;
        // The frame it replaces is no longer read: its diagram becomes the spent one (the
        // newer spent diagram wins when the app has not taken the last one yet).
        if let Some(old) = self.frame.replace(frame) {
            if let Some(spent) = old.diagram {
                self.spent_diagram = Some(spent);
            }
            if let Some(pick) = old.pick {
                self.spent_pick = Some(pick);
            }
        }
        let outline_changed = self.slice_sync_outline();
        if outline_changed {
            self.touch();
        }
        self.refresh_drag_feedback();
        Outcome::redraw()
    }
}
