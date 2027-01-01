//! The window's data types for one Color Pattern editing session: what an action is, the stone
//! context it runs against, and what it answers.

use crate::color_pattern::presets::PresetState;
use pleochroma::optics::materials::{
    GemMaterial,
    variants::{ColorVariant, TensorRank},
};
use pleochroma_cut_core::{
    material::pattern::{ColorPattern, OwnColor},
    rough_plan::colour_fit::zones::ZoneParameter,
};

/// The note of a variant turned into a picked color whose bands have to be solved again. It
/// is information, not a warning.
pub const NARROW_BANDS_NOTE: &str = "This color has narrow bands a picked color cannot hold, so its color is kept and new bands are solved for it.";

/// How the window shows a session message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    /// A note about something that was done.
    Info,
    /// Something the cutter has to act on.
    Warning,
}

/// `ColorPatternModel.view`: the Current Design, Path-Traced.
pub const VIEW_STONE: i32 = 0;
/// `ColorPatternModel.view`: the flat cut through the stone, with handles.
pub const VIEW_SLICE: i32 = 1;
/// `ColorPatternModel.view`: the rod of stacked cuts.
pub const VIEW_CRYSTAL: i32 = 2;

/// What Save stores the pattern into.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatternTarget {
    /// A saved custom material, by its stored name.
    Material {
        /// The material's stored name.
        name: String,
    },
    /// One stone: the open design (one undo step) or a view-only preview.
    Stone,
}

/// What the caller does to the window when an action asks to close it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Close {
    /// Close the window at once (Cancel with no edits, or Discard).
    Now,
    /// Store `Outcome::save` first, and close only when the store succeeded.
    AfterSave,
}

/// The bars and panels open over the editor (independent of each other).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Open {
    /// The "Discard the changes?" bar.
    pub confirm_discard: bool,
    /// The preset name field.
    pub naming_preset: bool,
    /// The "Start From..." gallery.
    pub gallery: bool,
}

/// One window action of the Color Pattern editor, as data.
///
/// Each variant is one callback of the window: the gallery tiles, the layer rows, the property
/// panel and its colors, the pattern-wide settings, the stage and the window's buttons. List
/// rows are list rows (the top layer first, the base last); [`super::super::order::row_to_stored`]
/// maps them to stored zone indices.
#[derive(Debug, Clone, PartialEq)]
pub enum PatternAction {
    /// "Start From...": open the gallery.
    OpenGallery,
    /// Close the gallery.
    CloseGallery,
    /// A template tile was picked: index into [`super::super::presets::gallery_templates`].
    TemplatePicked(usize),
    /// A typical-pattern tile was picked: index into `typical_patterns` of the material.
    TypicalPicked(usize),
    /// A My Presets tile was picked: index into [`super::super::presets::gallery_presets`].
    PresetPicked(usize),
    /// "Save Current...": open the preset name field.
    SavePreset,
    /// The preset name field was committed with `name`.
    PresetNameCommitted(String),
    /// The preset name field was cancelled.
    PresetNameCancelled,
    /// A layer row was picked.
    SelectRow(usize),
    /// "Add" with the shape at `index` of the menu (`ShapeKind::from_index`).
    AddZone(usize),
    /// Duplicate the layer in list row `row`; the copy goes right above it and is selected.
    DuplicateRow(usize),
    /// Delete the layer in list row `row`.
    DeleteRow(usize),
    /// Move the layer in list row `row` one place: `delta` -1 up the list, +1 down.
    MoveRow(usize, i32),
    /// Drag a layer card: the layer in list row `from` ends up in list row `to`.
    ReorderRow(usize, usize),
    /// The eye of the layer in list row `row`: hide it in the pictures or show it again.
    ToggleHidden(usize),
    /// The layer in list row `row` was named `name`.
    RenameRow(usize, String),
    /// A Shape icon of the selected zone was picked (`ShapeKind::from_index` index).
    ShapeChanged(usize),
    /// Parameter slider `row` of the selected zone (Advanced) read `value` (in slider units).
    ParamChanged(usize, f64),
    /// The Size slider of the selected zone read `value` (in slider units).
    SizeChanged(f64),
    /// The From Variant menu: 0 turns the zone's variant into a picked color, `n` copies
    /// variant `n - 1` of the material into the zone.
    VariantPicked(usize),
    /// "Convert" of a legacy one-color zone: it takes the form of the material's rank.
    ConvertLegacy,
    /// The axis menu.
    AxisChanged(i32),
    /// The Tilt and Turn sliders of the Custom axis, in degrees.
    TiltTurnChanged(f64, f64),
    /// "Scales With Stone" (`true`) or "Fixed in mm".
    ScaleModeChanged(bool),
    /// The boundary slider (0 sharp to 1 soft).
    SoftnessChanged(f64),
    /// The view switch (0 Stone, 1 Slice, 2 Crystal); Stone needs an open design.
    ViewChanged(i32),
    /// The inset was clicked: the other picture becomes the main one.
    SwapViews,
    /// The slice rail (0 to 1 along the axis).
    SliceChanged(f64),
    /// Undo.
    Undo,
    /// Redo.
    Redo,
    /// Cancel (and Escape and the title bar): closes the gallery, then asks before discarding
    /// edits, else asks to close.
    Cancel,
    /// "Discard" in the discard bar.
    DiscardConfirmed,
    /// "Keep Editing" in the discard bar.
    DiscardDeclined,
    /// A Cross-Section handle of stored zone `zone` was dragged: `parameter` takes the stored
    /// `value`. Every change up to [`Self::DragEnd`] is one undo step.
    DragHandle {
        /// The stored zone the handle belongs to.
        zone: usize,
        /// The parameter of the zone's shape the handle sets.
        parameter: ZoneParameter,
        /// The value to store.
        value: f64,
    },
    /// The pointer left the handle (released or canceled): the next gesture is its own step.
    DragEnd,
    /// Save (and Done): validates the pattern and hands it to the caller to store.
    Save,
    /// "Use Color" of the picker: tile `which` of stored zone `zone` takes the picked `lch`;
    /// `from_variant` says the zone held a variant, which first turns into a picked color.
    PickerApplied {
        /// The stored zone the picker edits.
        zone: usize,
        /// The color tile (`PatternColorTile.slot`).
        which: i32,
        /// The picked `[L*, C*, h]`.
        lch: [f64; 3],
        /// The zone held a variant when the picker opened.
        from_variant: bool,
    },
}

impl PatternAction {
    /// Whether a handle drag goes on through this action: any other one ends it.
    #[must_use]
    pub const fn keeps_drag(&self) -> bool {
        matches!(self, Self::DragHandle { .. })
    }
}

/// The stone a session edits, as the caller knows it.
#[derive(Clone, Copy)]
pub struct PatternContext<'a> {
    /// The stone's material: its name, its built-in color and its form.
    pub host: &'a GemMaterial,
    /// The highest color rank a zone may have on the stone (`allowed_rank`).
    pub rank: TensorRank,
    /// The cutter's saved color variants for this material.
    pub user_variants: &'a [ColorVariant],
    /// The saved presets, by name: what the gallery's My Presets section lists.
    pub presets: &'a [(String, ColorPattern)],
    /// The stored presets this build cannot read, which a preset save never replaces.
    pub unreadable: &'a [(String, PresetState)],
    /// The stone width the pattern resolves at, millimeters.
    pub stone_width_mm: f64,
    /// The stone's own color per direction, when the caller knows it; `None` works it out from
    /// `host`, the variants and the pattern's opening base color
    /// ([`super::super::own::own_color`]).
    pub own: Option<&'a OwnColor>,
}

/// What one action did; see the module doc of [`super`] for what the caller does with each field.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    /// The session state changed: push it to the models and redraw.
    pub changed: bool,
    /// An open color picker has to close: the pattern was edited, another layer is selected or
    /// the gallery opened. Moving the slice, switching the view and hiding a layer leave it
    /// open.
    pub ends_pick: bool,
    /// The `[L*, C*, h]` colors the pattern still needs solved, each once; empty when nothing
    /// new is missing.
    pub needs_colors: Vec<[f64; 3]>,
    /// A sentence for the cutter.
    pub message: Option<String>,
    /// The guide viewing event to raise ([`crate::guide::viewing_events`]).
    pub event: Option<&'static str>,
    /// The event of `save` to raise once the caller stored it, beside `PATTERN_SAVED`.
    pub save_event: Option<&'static str>,
    /// The window should close.
    pub close: Option<Close>,
    /// The pattern Save validated: the caller stores it at the session's target.
    pub save: Option<ColorPattern>,
}

impl Outcome {
    /// The message with how to show it, when there is one: [`NARROW_BANDS_NOTE`] as
    /// information, everything else as a warning.
    #[must_use]
    pub fn notice(&self) -> Option<(NoticeKind, &str)> {
        let message = self.message.as_deref()?;
        let kind = if message == NARROW_BANDS_NOTE {
            NoticeKind::Info
        } else {
            NoticeKind::Warning
        };
        Some((kind, message))
    }
}

/// What one action arm did, before the outcome is assembled.
pub(super) struct Turn {
    pub(super) changed: bool,
    pub(super) edited: bool,
    pub(super) message: Option<String>,
    pub(super) event: Option<&'static str>,
    pub(super) save_event: Option<&'static str>,
    pub(super) close: Option<Close>,
    pub(super) save: Option<ColorPattern>,
}

impl Turn {
    /// Nothing changed.
    pub(super) const fn none() -> Self {
        Self {
            changed: false,
            edited: false,
            message: None,
            event: None,
            save_event: None,
            close: None,
            save: None,
        }
    }

    /// The view state changed; the pattern was not edited.
    pub(super) fn changed() -> Self {
        Self {
            changed: true,
            ..Self::none()
        }
    }

    /// The pattern was edited: `changed` says whether the edit took.
    pub(super) fn edited(changed: bool) -> Self {
        Self {
            changed,
            edited: changed,
            ..Self::none()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The one rule for how both front ends show a session message. Fails when the
    /// narrow-bands note is shown as a warning or another message as information.
    #[test]
    fn only_the_narrow_bands_note_is_information() {
        let outcome = |message: Option<&str>| Outcome {
            changed: false,
            ends_pick: false,
            needs_colors: Vec::new(),
            message: message.map(str::to_owned),
            event: None,
            save_event: None,
            close: None,
            save: None,
        };
        let note = "This color has narrow bands a picked color cannot hold, so its color is kept and new bands are solved for it.";
        assert_eq!(outcome(Some(note)).notice(), Some((NoticeKind::Info, note)));
        let refusal = "That name belongs to a built-in preset. Choose another one.";
        assert_eq!(
            outcome(Some(refusal)).notice(),
            Some((NoticeKind::Warning, refusal))
        );
        assert_eq!(outcome(None).notice(), None);
    }

    /// The one rule of the desktop and the browser for when a handle drag goes on.
    #[test]
    fn only_a_handle_move_keeps_a_drag() {
        let drag = PatternAction::DragHandle {
            zone: 1,
            parameter: ZoneParameter::Offset,
            value: 0.2,
        };
        assert!(drag.keeps_drag());
        for other in [
            PatternAction::DragEnd,
            PatternAction::Undo,
            PatternAction::Redo,
            PatternAction::MoveRow(0, 1),
            PatternAction::SliceChanged(0.3),
            PatternAction::ViewChanged(2),
            PatternAction::SwapViews,
            PatternAction::ToggleHidden(0),
            PatternAction::SelectRow(0),
            PatternAction::Cancel,
        ] {
            assert!(!other.keeps_drag(), "{other:?}");
        }
    }
}
