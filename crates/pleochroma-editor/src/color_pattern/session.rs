//! One Color Pattern editing session: the window's state and what each window action does to it,
//! as pure rules shared by both front ends.
//!
//! [`PatternSession`] holds the pattern being edited and the window state around it: the undo
//! stack, the zones hidden for this session, the selected zone, the stage view, the slice
//! position, the save target, the baseline the pattern is compared against for "unsaved changes",
//! and the gallery, discard-bar and preset-name flags. [`PatternSession::apply`] takes one
//! [`PatternAction`] (what a window callback sends, as data), the [`PatternContext`] of the stone
//! (its material, rank, variants, saved presets, stone width and own color) and the caller's
//! clock in milliseconds, and answers an [`Outcome`].
//!
//! The actions are the window's callbacks as data: the gallery ([`PatternAction::OpenGallery`],
//! [`PatternAction::CloseGallery`], `TemplatePicked`, `TypicalPicked`, `PresetPicked`,
//! `SavePreset`, `PresetNameCommitted`, `PresetNameCancelled`); the layer rows (`SelectRow`,
//! `AddZone`, `DuplicateRow`, `DeleteRow`, `MoveRow`, `ReorderRow`, `ToggleHidden`, `RenameRow`,
//! `ShapeChanged`, `ParamChanged`, `SizeChanged`); the colors (`VariantPicked`, `ConvertLegacy`,
//! `PickerApplied`); the pattern-wide settings (`AxisChanged`, `TiltTurnChanged`,
//! `ScaleModeChanged`, `SoftnessChanged`); the stage (`ViewChanged`, `SwapViews`,
//! `SliceChanged`); the handle drag (`DragHandle`, `DragEnd`); and the buttons (`Undo`,
//! `Redo`, `Cancel`, `DiscardConfirmed`, `DiscardDeclined`, `Save`).
//!
//! The session has no clock, no thread and no window: the caller supplies `now_ms`, runs the
//! color solves and does the window work. After each [`Outcome`] the caller:
//!
//! * pushes the session to its models after every apply, and redraws the stage when `changed` is
//!   true; a reading that changed nothing (a slider echoing a value, a blank name) is pushed
//!   too, so the window shows the stored values again;
//! * solves the `needs_colors` `[L*, C*, h]` values in the background (the desktop on its color
//!   thread, the browser on its figures Worker) and, when a solve arrives, calls
//!   [`PatternSession::take_solved`] and [`PatternSession::ensure_solved`] again;
//! * shows `message` to the cutter;
//! * raises `event` as a guide viewing event ([`crate::guide::viewing_events`]) — the glue
//!   raises `PATTERN_EDITOR_OPENED` when the window opens and `PATTERN_SAVED` after a successful
//!   store;
//! * on `close`: with [`Close::Now`] closes the window at once; with [`Close::AfterSave`] stores
//!   `save` at [`PatternSession::target`] first and closes when the store succeeded;
//! * on `save` alone stores the pattern at the target (a material save builds its records with
//!   [`super::records::pattern_save_records`]). After any successful store it calls
//!   [`PatternSession::saved`] with the stored pattern.
//!
//! On opening the window the glue calls [`PatternSession::ensure_solved`] once, so the pattern's
//! unsolved colors reach its solver.
//!
//! # What stays with the caller
//!
//! * The picker's own state (the open tile, the picked `[L*, C*, h]`, the plane and the hue
//!   strip): its pictures and gamut rules are in [`super::lch`], and its "Use Color" is
//!   [`PatternAction::PickerApplied`]. A Cancel while the picker is open closes only the
//!   picker; the caller handles it and does not pass it on.
//! * Saving and deleting presets (the store), the gallery's delete bar and the preset name
//!   field's text: [`PatternAction::PresetNameCommitted`] checks the name against the built-in
//!   names and the readable saved presets of [`PatternContext::presets`] and asks for a second
//!   save on a taken name; a `None` message means the caller writes the preset through its
//!   store. The gallery's delete prompt is kept here through [`PatternSession::set_delete_prompt`].
//! * Which handle the pointer is on and where it is (the edit a drag makes is
//!   [`PatternAction::DragHandle`]), the hover, the gallery thumbnails and the preview
//!   pictures: [`super::cross_section`], [`super::thumbs`] and [`PatternSession::visible`].

use super::{
    colors::{SolveCache, Solved, cache_key, fill_from_cache, lch_of_rows, missing_colors},
    edit,
    lch::SOLVER_ACCURACY,
    model::{AXIS_CUSTOM, AXIS_IMPORTED, axis_index},
    order::{Hidden, LayerId, LayerIds, Remap, row_to_stored},
    own::own_color,
    presets::PresetDeletePrompt,
    undo::{EditKey, Snapshot, UndoStack},
    variants::zone_variants,
};
use crate::lch_color::{axis_lch_from_tensor, face_up_path_mm};
use pleochroma::optics::materials::{
    AbsorptionUnit,
    variants::{ColorVariant, tensor_rank},
};
use pleochroma_cut_core::material::pattern::{
    ColorPattern, OwnColor, PatternError, ZoneRankFit, zone_rank_fit,
};

mod layers;
mod settings;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_gestures;
mod types;
use types::Turn;
pub use types::{
    Close, NARROW_BANDS_NOTE, NoticeKind, Open, Outcome, PatternAction, PatternContext,
    PatternTarget, VIEW_CRYSTAL, VIEW_SLICE, VIEW_STONE,
};

/// What the cutter chose in this session that the pattern itself does not say.
#[derive(Debug, Clone, Copy, Default)]
struct Choices {
    /// The cutter chose the Custom axis, so Tilt and Turn are editable even where they equal
    /// a preset.
    custom_axis: bool,
    /// A Watermelon was picked from the gallery.
    watermelon_picked: bool,
    /// The view the cutter asked for; `None` until then.
    view: Option<i32>,
}

/// One open Color Pattern editor.
pub struct PatternSession {
    /// The pattern as edited.
    pattern: ColorPattern,
    /// The pattern as last stored (or opened); the window is "dirty" while they differ.
    baseline: ColorPattern,
    /// Undo and Redo.
    undo: UndoStack,
    /// The zones the cutter hid with the eye; session-only, the stored pattern never changes.
    hidden: Hidden,
    /// The identities of the pattern's layers, by stored index.
    layers: LayerIds,
    /// The number of the next new layer.
    next_layer: i32,
    /// The zone the property panel shows: 0 is the base.
    selected_zone: usize,
    /// `VIEW_STONE`, `VIEW_SLICE` or `VIEW_CRYSTAL`.
    view: i32,
    /// The Cross-Section's position along the axis, 0 to 1.
    slice_pos: f32,
    /// What Save stores the pattern into.
    target: PatternTarget,
    /// Whether a design is on view (the Stone view needs one).
    design_open: bool,
    /// Which bars and panels are open over the editor.
    open: Open,
    /// The gallery's delete bar: what it says, and whether it offers Delete.
    delete_prompt: Option<PresetDeletePrompt>,
    /// The stored name (lower case) a preset Save was refused for, so the next Save of that name
    /// is the cutter's explicit replacement.
    replace_preset: Option<String>,
    /// Why the last preset name was not saved.
    name_refusal: Option<String>,
    /// The Custom axis and the Watermelon pick.
    choices: Choices,
    /// Colors solved so far.
    cache: SolveCache,
    /// A solve is running.
    solving: bool,
    /// The stone's own color per direction: what a typical pattern is built on.
    own: OwnColor,
    /// A handle drag has recorded its undo step.
    dragging: bool,
}

/// The solved colors a pattern already holds, so an undo back to them needs no new solve.
///
/// Only a color whose rows still show its sliders is seeded: a base color written back from
/// the material dialog replaces the rows and may keep the old sliders; seeding those would hand
/// the edited rows to any other color picked at the old sliders.
fn seed_cache(pattern: &ColorPattern, path_mm: f64) -> SolveCache {
    let mut cache = SolveCache::new();
    for zone in std::iter::once(&pattern.base).chain(&pattern.zones) {
        for color in zone.color.zone_colors() {
            if color.is_solved()
                && super::lch::delta_e(color.lch, lch_of_rows(&color.bands, path_mm))
                    <= SOLVER_ACCURACY
            {
                cache.insert(cache_key(color.lch, path_mm), color.bands.clone());
            }
        }
    }
    cache
}

/// Whether two slider readings are the same value (a reading that echoes a value Rust wrote).
pub(super) fn same(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-4 * a.abs().max(b.abs()).max(1.0)
}

/// The color variants of the stone's material that fit it.
pub(super) fn variants_of(ctx: &PatternContext<'_>) -> Vec<ColorVariant> {
    zone_variants(ctx.host, ctx.rank, ctx.user_variants)
}

impl PatternSession {
    /// Opens a session on `pattern` for `target` with the stone `ctx` describes.
    ///
    /// `design_open` says a design is on view: the session starts in the Stone view then, else
    /// in the Slice. The pattern's already-solved colors seed the solve cache, so an undo back
    /// to them needs no new solve.
    #[must_use]
    pub fn new(
        pattern: ColorPattern,
        target: PatternTarget,
        design_open: bool,
        ctx: &PatternContext<'_>,
    ) -> Self {
        let path_mm = face_up_path_mm(Some(ctx.stone_width_mm));
        let variants = variants_of(ctx);
        let own = ctx.own.cloned().unwrap_or_else(|| {
            own_color(
                ctx.host,
                None,
                &variants,
                pattern.base_lch(),
                ctx.stone_width_mm,
            )
        });
        let mut layers = LayerIds::default();
        let mut next_layer = 1;
        layers.follow(Remap::Clear, pattern.zones.len(), &mut next_layer);
        Self {
            baseline: pattern.clone(),
            cache: seed_cache(&pattern, path_mm),
            pattern,
            undo: UndoStack::new(),
            hidden: Hidden::default(),
            layers,
            next_layer,
            selected_zone: 0,
            view: if design_open { VIEW_STONE } else { VIEW_SLICE },
            slice_pos: 0.5,
            target,
            design_open,
            open: Open::default(),
            delete_prompt: None,
            replace_preset: None,
            name_refusal: None,
            choices: Choices::default(),
            solving: false,
            own,
            dragging: false,
        }
    }

    /// Applies `action` and answers what the caller does next; see the module doc.
    pub fn apply(
        &mut self,
        action: PatternAction,
        ctx: &PatternContext<'_>,
        now_ms: f64,
    ) -> Outcome {
        let path_mm = face_up_path_mm(Some(ctx.stone_width_mm));
        // Any other action ends a handle drag.
        self.dragging &= action.keeps_drag();
        let layer = self.selected_layer();
        let turn = self.apply_turn(action, ctx, now_ms, path_mm);
        let ends_pick = turn.edited || self.selected_layer() != layer || self.open.gallery;
        let needs_colors = if turn.edited {
            self.ensure_solved(ctx)
        } else {
            Vec::new()
        };
        Outcome {
            changed: turn.changed,
            ends_pick,
            needs_colors,
            message: turn.message,
            event: turn.event,
            save_event: turn.save_event,
            close: turn.close,
            save: turn.save,
        }
    }

    /// One action's arm: the state change itself, before the missing colors are read.
    fn apply_turn(
        &mut self,
        action: PatternAction,
        ctx: &PatternContext<'_>,
        now_ms: f64,
        path_mm: f64,
    ) -> Turn {
        match action {
            PatternAction::OpenGallery => layers::open_gallery(self),
            PatternAction::CloseGallery => layers::close_gallery(self),
            PatternAction::TemplatePicked(index) => {
                layers::template_picked(self, index, ctx, now_ms, path_mm)
            }
            PatternAction::TypicalPicked(index) => {
                layers::typical_picked(self, index, ctx, now_ms, path_mm)
            }
            PatternAction::PresetPicked(index) => {
                layers::preset_picked(self, index, ctx, now_ms, path_mm)
            }
            PatternAction::SavePreset => layers::save_preset(self),
            PatternAction::PresetNameCommitted(name) => {
                layers::preset_name_committed(self, &name, ctx)
            }
            PatternAction::PresetNameCancelled => layers::preset_name_cancelled(self),
            PatternAction::SelectRow(row) => layers::select_row(self, row),
            PatternAction::AddZone(index) => layers::add_zone(self, index, ctx, now_ms, path_mm),
            PatternAction::DuplicateRow(row) => {
                layers::duplicate_row(self, row, ctx, now_ms, path_mm)
            }
            PatternAction::DeleteRow(row) => layers::delete_row(self, row, now_ms, path_mm),
            PatternAction::MoveRow(row, delta) => {
                layers::move_row(self, row, delta, now_ms, path_mm)
            }
            PatternAction::ReorderRow(from, to) => {
                layers::reorder_row(self, from, to, now_ms, path_mm)
            }
            PatternAction::ToggleHidden(row) => layers::toggle_hidden(self, row),
            PatternAction::RenameRow(row, name) => {
                layers::rename_row(self, row, &name, now_ms, path_mm)
            }
            PatternAction::ShapeChanged(index) => {
                layers::shape_changed(self, index, ctx, now_ms, path_mm)
            }
            PatternAction::ParamChanged(row, value) => {
                layers::param_changed(self, row, value, ctx, now_ms, path_mm)
            }
            PatternAction::SizeChanged(value) => {
                layers::size_changed(self, value, ctx, now_ms, path_mm)
            }
            PatternAction::VariantPicked(index) => {
                layers::variant_picked(self, index, ctx, now_ms, path_mm)
            }
            PatternAction::ConvertLegacy => layers::convert_legacy(self, ctx, now_ms, path_mm),
            PatternAction::AxisChanged(index) => {
                settings::axis_changed(self, index, now_ms, path_mm)
            }
            PatternAction::TiltTurnChanged(tilt, turn) => {
                settings::tilt_turn_changed(self, tilt, turn, now_ms, path_mm)
            }
            PatternAction::ScaleModeChanged(relative) => {
                settings::scale_mode_changed(self, relative, ctx, now_ms, path_mm)
            }
            PatternAction::SoftnessChanged(slider) => {
                settings::softness_changed(self, slider, ctx, now_ms, path_mm)
            }
            PatternAction::ViewChanged(view) => settings::view_changed(self, view),
            PatternAction::SwapViews => settings::swap_views(self),
            PatternAction::SliceChanged(position) => settings::slice_changed(self, position),
            PatternAction::Undo => settings::undo(self, path_mm),
            PatternAction::Redo => settings::redo(self, path_mm),
            PatternAction::Cancel => settings::cancel(self),
            PatternAction::DiscardConfirmed => settings::discard_confirmed(),
            PatternAction::DiscardDeclined => settings::discard_declined(self),
            PatternAction::DragHandle {
                zone,
                parameter,
                value,
            } => settings::drag_handle(self, zone, parameter, value, now_ms),
            PatternAction::DragEnd => settings::drag_end(self),
            PatternAction::Save => settings::save(self, ctx),
            PatternAction::PickerApplied {
                zone,
                which,
                lch,
                from_variant,
            } => layers::picker_applied(
                self,
                &layers::PickedColor {
                    zone,
                    which,
                    lch,
                    from_variant,
                },
                ctx,
                now_ms,
                path_mm,
            ),
        }
    }

    /// Fills every color the cache knows into the pattern, remembers whether colors are missing
    /// (the window then shows "Solving colors") and returns the `[L*, C*, h]` still to solve.
    pub fn ensure_solved(&mut self, ctx: &PatternContext<'_>) -> Vec<[f64; 3]> {
        let path_mm = face_up_path_mm(Some(ctx.stone_width_mm));
        let _ = fill_from_cache(&mut self.pattern, &self.cache, path_mm);
        let missing = missing_colors(&self.pattern, &self.cache, path_mm);
        self.solving = !missing.is_empty();
        missing
    }

    /// A finished solve arrives: remembers `solved` in the cache and fills the pattern from it;
    /// after a failed solve the busy state is released, so the window never waits for work that
    /// no longer runs. Returns whether the pattern got a color.
    pub fn take_solved(&mut self, solved: Solved, failed: bool, ctx: &PatternContext<'_>) -> bool {
        let path_mm = face_up_path_mm(Some(ctx.stone_width_mm));
        for (lch, bands) in solved {
            self.cache.insert(cache_key(lch, path_mm), bands);
        }
        let filled = fill_from_cache(&mut self.pattern, &self.cache, path_mm);
        if failed {
            self.solving = false;
        }
        filled
    }

    /// The caller stored `pattern` (the pattern Save validated): it becomes the baseline the
    /// session compares against, and the discard bar closes.
    pub fn saved(&mut self, pattern: &ColorPattern) {
        self.baseline = pattern.clone();
        // Edits made while the store was busy are still unsaved: their question stays.
        self.open.confirm_discard &= self.dirty();
    }

    /// Shows `prompt` in the gallery's delete bar (the caller planned the delete with
    /// [`super::presets::delete_plan`]).
    pub fn set_delete_prompt(&mut self, prompt: PresetDeletePrompt) {
        self.delete_prompt = Some(prompt);
        // The gallery asks one thing at a time.
        self.open.naming_preset = false;
    }

    /// Closes the gallery with everything open in it: the name field, the replace question and
    /// the delete question.
    fn leave_gallery(&mut self) {
        self.open.gallery = false;
        self.open.naming_preset = false;
        self.delete_prompt = None;
        self.replace_preset = None;
        self.name_refusal = None;
    }

    /// Closes the gallery's delete bar (its Cancel or Close, or after the delete ran).
    pub fn clear_delete_prompt(&mut self) {
        self.delete_prompt = None;
    }

    /// The pattern as edited.
    #[must_use]
    pub const fn pattern(&self) -> &ColorPattern {
        &self.pattern
    }

    /// The pattern as last stored (or opened).
    #[must_use]
    pub const fn baseline(&self) -> &ColorPattern {
        &self.baseline
    }

    /// What Save stores the pattern into.
    #[must_use]
    pub const fn target(&self) -> &PatternTarget {
        &self.target
    }

    /// The stone's own color per direction, which typical patterns are built on.
    #[must_use]
    pub const fn own(&self) -> &OwnColor {
        &self.own
    }

    /// Whether the cutter hid the layer at stored index `stored` with the eye.
    #[must_use]
    pub fn is_hidden(&self, stored: usize) -> bool {
        self.layers
            .id_at(stored)
            .is_some_and(|id| self.hidden.contains(id))
    }

    /// The identity of the layer at stored index `stored` (0 is the base).
    #[must_use]
    pub fn layer_at(&self, stored: usize) -> Option<LayerId> {
        self.layers.id_at(stored)
    }

    /// The stored index of the layer `id`, while the pattern has it.
    #[must_use]
    pub fn index_of_layer(&self, id: LayerId) -> Option<usize> {
        self.layers.index_of(id)
    }

    /// The identity of the selected layer.
    #[must_use]
    pub fn selected_layer(&self) -> LayerId {
        self.layers
            .id_at(self.selected())
            .unwrap_or(LayerId::BASE)
    }

    /// A design came on view, or the last one went. The Stone view follows it: shown when the
    /// cutter asked for it or for nothing yet; without a design the Slice stands in.
    pub fn set_design_open(&mut self, open: bool) {
        self.design_open = open;
        if open {
            self.view = self.choices.view.unwrap_or(VIEW_STONE);
        } else if self.view == VIEW_STONE {
            self.view = VIEW_SLICE;
        }
    }

    /// Whether there is an undo step to take back.
    #[must_use]
    pub const fn can_undo(&self) -> bool {
        self.undo.can_undo()
    }

    /// Whether there is a redo step to bring back.
    #[must_use]
    pub const fn can_redo(&self) -> bool {
        self.undo.can_redo()
    }

    /// `VIEW_STONE`, `VIEW_SLICE` or `VIEW_CRYSTAL`.
    #[must_use]
    pub const fn view(&self) -> i32 {
        self.view
    }

    /// The Cross-Section's position along the axis, 0 to 1.
    #[must_use]
    pub const fn slice_pos(&self) -> f32 {
        self.slice_pos
    }

    /// The Custom axis entry is chosen in the axis menu.
    #[must_use]
    pub const fn custom_axis(&self) -> bool {
        self.choices.custom_axis
    }

    /// The "Start From..." gallery is open.
    #[must_use]
    pub const fn gallery_open(&self) -> bool {
        self.open.gallery
    }

    /// The preset name field is open.
    #[must_use]
    pub const fn naming_preset(&self) -> bool {
        self.open.naming_preset
    }

    /// The "Discard the changes?" bar is open.
    #[must_use]
    pub const fn confirm_discard(&self) -> bool {
        self.open.confirm_discard
    }

    /// The gallery's delete bar, while it is open.
    #[must_use]
    pub const fn delete_prompt(&self) -> Option<&PresetDeletePrompt> {
        self.delete_prompt.as_ref()
    }

    /// Why the last preset name was not saved; it stands under the name field.
    #[must_use]
    pub fn preset_name_refusal(&self) -> Option<&str> {
        self.name_refusal.as_deref()
    }

    /// The next Save of the unchanged name replaces a stored preset.
    #[must_use]
    pub const fn replaces_preset(&self) -> bool {
        self.replace_preset.is_some()
    }

    /// The name field was edited: an earlier refusal and an open replace question are over.
    pub fn preset_name_edited(&mut self) {
        self.name_refusal = None;
        self.replace_preset = None;
    }

    /// The caller could not store the accepted name: the field opens again with the reason.
    /// The reason comes back when the gallery was closed meanwhile; the caller then says it.
    pub fn preset_not_stored(&mut self, reason: String) -> Option<String> {
        if !self.open.gallery {
            return Some(reason);
        }
        self.open.naming_preset = true;
        self.replace_preset = None;
        self.name_refusal = Some(reason);
        None
    }

    /// A color solve is running.
    #[must_use]
    pub const fn solving(&self) -> bool {
        self.solving
    }

    /// Band rows solved so far, by what they were solved for ([`super::colors::cache_key`]).
    #[must_use]
    pub const fn cache(&self) -> &SolveCache {
        &self.cache
    }

    /// Whether the pattern differs from the stored one.
    #[must_use]
    pub fn dirty(&self) -> bool {
        self.pattern != self.baseline
    }

    /// The zone the property panel shows, kept inside the pattern.
    #[must_use]
    pub fn selected(&self) -> usize {
        self.selected_zone.min(self.pattern.zones.len())
    }

    /// The axis menu's current entry: the Custom one while the cutter chose it (or the axis is
    /// no preset), else the preset the axis equals, or "Imported".
    #[must_use]
    pub fn axis_menu_index(&self) -> i32 {
        let index = axis_index(&self.pattern.axis);
        if self.choices.custom_axis && index != AXIS_IMPORTED {
            AXIS_CUSTOM
        } else {
            index
        }
    }

    /// The sentence under the property panel; empty when the pattern can be applied and saved.
    #[must_use]
    pub fn message(&self, ctx: &PatternContext<'_>) -> String {
        if !self.pattern.unsolved_colors().is_empty() {
            return if self.solving {
                "Solving colors. This takes a moment.".to_owned()
            } else {
                PatternError::NeedsColor {
                    zone: String::new(),
                }
                .to_string()
            };
        }
        if let Err(error) = self.pattern.to_zoned() {
            return error.to_string();
        }
        self.rank_message(ctx)
    }

    /// The sentence for a zone whose color does not fit the material, or an empty one. A
    /// one-color zone on a pleochroic material is the legacy case: it renders as saved and is
    /// not a problem.
    fn rank_message(&self, ctx: &PatternContext<'_>) -> String {
        let fits = |color| zone_rank_fit(color, ctx.host, ctx.rank);
        for zone in std::iter::once(&self.pattern.base).chain(&self.pattern.zones) {
            match fits(&zone.color) {
                ZoneRankFit::Fits | ZoneRankFit::Legacy => {}
                ZoneRankFit::TooRich => {
                    return format!(
                        "The zone \u{201c}{}\u{201d} has more colors than this material can show. Choose its form again.",
                        zone.name
                    );
                }
                ZoneRankFit::BadVariant(_) => {
                    return format!(
                        "The variant in the zone \u{201c}{}\u{201d} does not fit this material. Choose another one.",
                        zone.name
                    );
                }
            }
        }
        String::new()
    }

    /// Whether Save (and Done) may run.
    #[must_use]
    pub fn can_store(&self, ctx: &PatternContext<'_>) -> bool {
        self.message(ctx).is_empty()
    }

    /// The pattern the pictures show: the pattern without the hidden zones, and the stored
    /// index of each of its zones (the base first), so a picture's zone index maps back to the
    /// list.
    #[must_use]
    pub fn visible(&self) -> (ColorPattern, Vec<usize>) {
        let mut pattern = self.pattern.clone();
        let mut kept = vec![0];
        let zones = std::mem::take(&mut pattern.zones);
        for (at, zone) in zones.into_iter().enumerate() {
            let stored = at + 1;
            if !self.is_hidden(stored) {
                pattern.zones.push(zone);
                kept.push(stored);
            }
        }
        (pattern, kept)
    }

    /// The stored index of list row `row`, if the list has it.
    fn stored_of(&self, row: usize) -> Option<usize> {
        row_to_stored(i32::try_from(row).ok()?, self.pattern.zones.len())
    }

    /// Replaces the pattern with `next` and selects `selected`, as one undo step (`key` joins a
    /// run of one control's changes); `remap` keeps the layers' numbers on their layers. Colors the
    /// solver already knows are filled in. Returns whether anything changed.
    fn commit(
        &mut self,
        mut next: ColorPattern,
        selected: usize,
        key: Option<EditKey>,
        remap: Remap,
        now_ms: f64,
        path_mm: f64,
    ) -> bool {
        let _ = fill_from_cache(&mut next, &self.cache, path_mm);
        if next == self.pattern && selected == self.selected() {
            return false;
        }
        let before = std::mem::replace(&mut self.pattern, next);
        if before != self.pattern {
            let layers = self.layers.clone();
            self.undo.record(
                Snapshot {
                    pattern: before,
                    layers,
                },
                key,
                now_ms,
            );
            self.layers
                .follow(remap, self.pattern.zones.len(), &mut self.next_layer);
        }
        self.selected_zone = selected;
        self.open.confirm_discard = false;
        true
    }

    /// [`Self::commit`] for an edit that keeps the selected zone and the zone indices.
    fn edit(
        &mut self,
        next: Option<ColorPattern>,
        key: Option<EditKey>,
        now_ms: f64,
        path_mm: f64,
    ) -> bool {
        let Some(next) = next else {
            return false;
        };
        let selected = self.selected();
        self.commit(next, selected, key, Remap::Keep, now_ms, path_mm)
    }

    /// [`Self::commit`] for an edit that returns the pattern and the zone it selects.
    fn edit_select(
        &mut self,
        next: Option<(ColorPattern, usize)>,
        key: Option<EditKey>,
        remap: Remap,
        now_ms: f64,
        path_mm: f64,
    ) -> bool {
        let Some((next, selected)) = next else {
            return false;
        };
        self.commit(next, selected, key, remap, now_ms, path_mm)
    }

    /// The pattern and the layers' identities as they are now.
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            pattern: self.pattern.clone(),
            layers: self.layers.clone(),
        }
    }

    /// Puts the state of an undo or redo step in place; the selection stays on its layer while
    /// the pattern has it.
    fn put_step(&mut self, step: Snapshot) {
        let selected = self.selected_layer();
        let held = self.selected();
        self.pattern = step.pattern;
        self.layers = step.layers;
        self.selected_zone = self
            .layers
            .index_of(selected)
            .unwrap_or_else(|| held.min(self.pattern.zones.len()));
    }

    /// The pattern with zone `zone`'s variant turned into a picked color of the same rank.
    ///
    /// The color keeps the variant's band rows. It is `None` when the zone holds a picked color
    /// already or does not exist. A variant whose bands the rows cannot carry keeps its color
    /// per direction and gets bands solved for it (see [`edit::custom_color_resolves`]).
    fn custom_of(
        &self,
        zone: usize,
        ctx: &PatternContext<'_>,
        path_mm: f64,
    ) -> Option<ColorPattern> {
        let width_mm = ctx.stone_width_mm;
        edit::with_custom_color(
            &self.pattern,
            zone,
            ctx.rank,
            |rows| lch_of_rows(rows, path_mm),
            |tensor| {
                axis_lch_from_tensor(tensor, AbsorptionUnit::PerMm, tensor_rank(tensor), width_mm)
            },
        )
    }
}
