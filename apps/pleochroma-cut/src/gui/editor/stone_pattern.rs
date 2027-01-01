//! The Stone tab's per-design and preview-only color pattern actions.
//!
//! The Color popup and the Stone tab also offer the typical zoning of the stone's species
//! ([`typical`]), applied through the same guarded [`Port::apply`] as the Color Pattern editor.

pub(super) mod on_view;
mod typical;

#[cfg(test)]
mod tests;

use crate::gui::messages::MessageKind;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex, atomic::Ordering},
};

use pleochroma::optics::materials::{
    AbsorptionUnit, GemMaterial,
    variants::{ColorVariant, TensorRank, host_rank},
};
use pleochroma_cut_core::{
    CrystalAxis, Edit, MaterialSelection,
    material::pattern::{ColorPattern, OwnColor, VARIANT_SEED_LCH},
};
use pleochroma_editor::{
    color_pattern::{
        own_color,
        stone::{
            CaptureFacts, CaptureMaterial, CaptureRefusal, DESIGN_BUSY_HINT, MATERIAL_CHANGED_HINT,
            MATERIAL_UNKNOWN_HINT, NO_DESIGN_HINT, PREVIEW_PATTERN_HINT, STONE_CHANGED_HINT,
            STONE_PATTERN_HINT, StoneCheck, StonePatternOpening, StoneSource, TYPICAL_STONE_CHANGED_HINT,
            TypicalState, axis_can_lay_layers_upright, capture_refusal, seed_stone_pattern,
            state_of, stone_pattern_apply_edit, stone_source, stone_source_refusal,
            takes_two_colors, typical_pattern_edit,
        },
    },
    lch_color::shown_stone_width_mm,
    material_lookup::{EditorMaterialLookup, resolve_stone_material},
};
use slint::ComponentHandle;

pub(in crate::gui::editor) use typical::drop_request as drop_typical_request;

use super::{render_color::DesignEdit, state::EditorState};
use crate::{
    MainWindow, ViewportModel, Zoning,
    bridge::render_thread::{ColorTarget, PlanesOwner, RenderContext},
    gui::{
        background::{Lost, Question},
        color_pattern::{
            open_stone_pattern, saved_zone_variants, stone_on_view_moved, zone_variants,
        },
        optics::draft_session::DraftSession,
        show_toast, vault_desk,
    },
};

/// The open design is another one now (an edit, Undo, Redo, a jump, New, Open): the color
/// controls and the Color Zoning card show it. Called with no borrow of the editor state held.
pub(super) fn design_moved(ui: &MainWindow) {
    ui.global::<ViewportModel>().invoke_render_color_refresh();
}

/// The preview's pattern changed. An edit of the design is announced by `design_moved`.
fn refresh_preview(ui: &MainWindow, on_design: bool) {
    if !on_design {
        ui.global::<ViewportModel>().invoke_render_color_refresh();
    }
}

#[derive(Clone)]
struct Target {
    owner: PlanesOwner,
    material: GemMaterial,
    rendered: GemMaterial,
    /// The custom materials the design resolves its material in.
    custom: Arc<Vec<GemMaterial>>,
    width: f32,
    /// The open design's stone, when the view shows it; `None` for a preview.
    design: Option<StoneSource>,
    /// The open design a preview of the editor's own stone belongs to; 0 for any other stone.
    epoch: u64,
    pattern: Option<ColorPattern>,
}

impl Target {
    /// The stone's material as it looks without a pattern: what a typical pattern takes its
    /// color from. (`material` and `rendered` carry the pattern the stone has, if any.) A design
    /// resolves its selection with the pattern dropped; a preview that has a pattern shows the
    /// untinted source; otherwise the stone shows its own color (a view tint included).
    fn own_material(&self) -> GemMaterial {
        match &self.design {
            // The traced name is pinned in the selection, so the legacy index (0.0) is never
            // read. A refusal keeps the stone's own captured material, which is the stone the
            // pattern edit is about, not another species.
            Some(design) => resolve_stone_material(
                &MaterialSelection {
                    name: Some(self.material.name.clone()),
                    ..design.selection.clone().with_color_pattern(None)
                },
                0.0,
                &EditorMaterialLookup::new(&self.custom),
            )
            .map_or_else(
                |_| self.material.clone(),
                |stone| stone.rendered(shown_stone_width_mm(self.width)),
            ),
            None if self.pattern.is_some() => self.material.clone(),
            None => self.rendered.clone(),
        }
    }
}

/// Whether a preview is still the one an edit was prepared for. Camera movement is harmless.
fn same_target(before: &Target, now: &Target) -> bool {
    before.width.to_bits() == now.width.to_bits()
        && same_owner(before.owner, now.owner)
        && before.epoch == now.epoch
        && before.material.name == now.material.name
        && before.pattern == now.pattern
}

/// Whether both owners hold the same preview: the editor's stone whatever its edit, else the
/// very same owner.
fn same_owner(a: PlanesOwner, b: PlanesOwner) -> bool {
    matches!(
        (a, b),
        (PlanesOwner::Editor { .. }, PlanesOwner::Editor { .. })
    ) || a == b
}

/// Why an edit prepared for `before` may not be applied to the stone `now`, or `None`. A
/// design follows the shared rule; a preview, [`same_target`].
fn stale_refusal(before: &Target, now: &Target) -> Option<&'static str> {
    match (&before.design, &now.design) {
        (Some(a), Some(b)) => stone_source_refusal(a, Some(b)),
        (None, None) => (!same_target(before, now)).then_some(STONE_CHANGED_HINT),
        _ => Some(STONE_CHANGED_HINT),
    }
}

/// Whether the stone `expected` was left: `target` and `owner` are what the view shows now,
/// `epoch` is the open design's.
fn was_left(expected: &Target, target: ColorTarget, owner: PlanesOwner, epoch: u64) -> bool {
    expected.design.as_ref().map_or_else(
        || target == ColorTarget::Design || !owner.same_stone(expected.owner),
        |design| target != ColorTarget::Design || design.epoch != epoch,
    )
}

/// The sentence a chip shows for the refusal `why`: the two texts about the Color Pattern window
/// become the chip's own.
fn chip_refusal(why: &str) -> &str {
    if why == STONE_CHANGED_HINT || why == MATERIAL_CHANGED_HINT {
        TYPICAL_STONE_CHANGED_HINT
    } else {
        why
    }
}

/// The title of the pattern editor opened on the stone `target`.
fn opening_label(target: &Target) -> String {
    let kind = if target.design.is_some() {
        "This Stone"
    } else {
        "Preview"
    };
    format!("{} — {kind}", target.material.name)
}

/// What `capture` reads of the stone on view, under the lock.
struct OnView {
    target: ColorTarget,
    owner: PlanesOwner,
    material: GemMaterial,
    rendered: GemMaterial,
    width: f32,
    pattern: Option<ColorPattern>,
    custom: Arc<Vec<GemMaterial>>,
}

/// The stone on view as the render context holds it, or why it cannot be edited. Whether a
/// design is open is asked by the caller, after the lock is released.
fn on_view(ctx: &RenderContext) -> Result<OnView, CaptureRefusal> {
    let base = ctx.base_pattern_material();
    let material = if ctx.material_unresolved.is_some() {
        CaptureMaterial::Unresolved
    } else if ctx.physics_color() {
        CaptureMaterial::PhysicsRecipe
    } else {
        base.as_ref().map_or(CaptureMaterial::Unknown, |found| {
            CaptureMaterial::Resolved(&found.name)
        })
    };
    if let Some(refusal) = capture_refusal(&CaptureFacts {
        material,
        has_planes: !ctx.active_planes.is_empty(),
        has_design: true,
    }) {
        return Err(refusal);
    }
    let material = base.ok_or(CaptureRefusal::MaterialUnknown)?;
    Ok(OnView {
        target: ctx.color_target(),
        owner: ctx.planes_owner,
        rendered: ctx
            .tinted_material_override()
            .unwrap_or_else(|| material.clone()),
        material,
        width: ctx.stone_width_mm,
        pattern: ctx.current_view_color_pattern().cloned(),
        custom: Arc::clone(&ctx.custom_materials),
    })
}

#[derive(Clone)]
struct Port {
    state: Rc<RefCell<EditorState>>,
    ctx: Arc<Mutex<RenderContext>>,
    edit: DesignEdit,
    /// The main window's drafts: the pattern editor opens in that window.
    drafts: DraftSession,
    /// The newest press of Edit Zones; all copies of the port share it.
    opening: Question,
}

impl Port {
    fn capture(&self) -> Result<Target, String> {
        let OnView {
            target,
            owner,
            material,
            rendered,
            width,
            pattern,
            custom,
        } = {
            let ctx = RenderContext::lock(&self.ctx);
            on_view(&ctx).map_err(|refusal| refusal.hint().to_owned())?
        };
        let design = if target == ColorTarget::Design {
            let st = self.state.try_borrow().map_err(|_| DESIGN_BUSY_HINT)?;
            if !st.has_design {
                return Err(NO_DESIGN_HINT.into());
            }
            Some(
                stone_source(
                    &st.design,
                    &custom,
                    st.design_epoch.load(Ordering::SeqCst),
                )
                .ok_or(MATERIAL_UNKNOWN_HINT)?,
            )
        } else {
            None
        };
        let pattern = design
            .as_ref()
            .map_or(pattern, |d| d.selection.color_pattern_override.clone());
        let epoch = match (owner, &design) {
            (PlanesOwner::Editor { .. }, None) => {
                let st = self.state.try_borrow().map_err(|_| DESIGN_BUSY_HINT)?;
                st.design_epoch.load(Ordering::SeqCst)
            }
            (PlanesOwner::Editor { .. }, Some(source)) => source.epoch,
            _ => 0,
        };
        Ok(Target {
            owner,
            material,
            rendered,
            custom,
            width,
            design,
            epoch,
            pattern,
        })
    }

    /// The stone on view, when it is still the one `expected` was captured from.
    fn current(&self, expected: &RefCell<Target>) -> Result<Target, String> {
        let now = self.capture()?;
        if let Some(refusal) = stale_refusal(&expected.borrow(), &now) {
            return Err(refusal.to_owned());
        }
        if !RenderContext::lock(&self.ctx).matches_pattern_material(&expected.borrow().material) {
            return Err(MATERIAL_CHANGED_HINT.to_owned());
        }
        Ok(now)
    }

    /// Whether the stone `expected` can still take a pattern; `None` while the design is being
    /// edited, when it cannot be told.
    fn still_there(&self, expected: &RefCell<Target>) -> Option<Result<(), String>> {
        if self.state.try_borrow().is_err() {
            return None;
        }
        Some(self.current(expected).map(|_| ()))
    }

    /// Puts `pattern` on the stone `expected` (`None`: removes it). `false` when the stone
    /// already had it: nothing was edited.
    fn apply(
        &self,
        expected: &RefCell<Target>,
        pattern: Option<ColorPattern>,
    ) -> Result<bool, String> {
        let now = self.current(expected)?;
        let changed = if now.design.is_some() {
            let edit = {
                let st = self.state.try_borrow().map_err(|_| DESIGN_BUSY_HINT)?;
                stone_pattern_apply_edit(&st.design, &now.material, pattern, f64::from(now.width))?
            };
            self.edit_design(edit)?
        } else {
            let changed = now.pattern != pattern;
            if changed {
                RenderContext::lock(&self.ctx).set_view_color_pattern(pattern)?;
            }
            changed
        };
        // Repeated Apply in the same window is allowed, but an unrelated edit is not.
        *expected.borrow_mut() = self.capture()?;
        Ok(changed)
    }

    /// Applies a species' typical `pattern` to the stone `expected`. On a design a
    /// Watermelon's Crystal Axis through the table is part of the same undo step, and a
    /// refused axis leaves the pattern off too; a preview takes the pattern alone.
    fn apply_typical_pattern(
        &self,
        expected: &RefCell<Target>,
        pattern: ColorPattern,
    ) -> Result<(), String> {
        let now = self.current(expected)?;
        if now.design.is_none() {
            return self.apply(expected, Some(pattern)).map(|_| ());
        }
        let edit = {
            let st = self.state.try_borrow().map_err(|_| DESIGN_BUSY_HINT)?;
            typical_pattern_edit(&st.design, &now.custom, pattern)?
        };
        self.edit_design(edit)?;
        *expected.borrow_mut() = self.capture()?;
        Ok(())
    }

    /// Applies `edit` to the open design; `false` when there is nothing to apply.
    fn edit_design(&self, edit: Option<Edit>) -> Result<bool, String> {
        let Some(edit) = edit else {
            return Ok(false);
        };
        (self.edit)(edit)?;
        Ok(true)
    }

    /// Whether the stone `expected` is not the one on view any more. A state that is held
    /// answers `false`: the apply then says that the design is busy.
    fn left_behind(&self, expected: &Target) -> bool {
        let (target, owner) = {
            let ctx = RenderContext::lock(&self.ctx);
            (ctx.color_target(), ctx.planes_owner)
        };
        let Ok(st) = self.state.try_borrow() else {
            return false;
        };
        was_left(expected, target, owner, st.design_epoch.load(Ordering::SeqCst))
    }

    fn present(&self, ui: &MainWindow) {
        #[cfg(feature = "ui-harness")]
        crate::harness_support::note_stone_card_refresh();
        let zoning = ui.global::<Zoning>();
        match self.capture() {
            Ok(target) => {
                zoning.set_stone_pattern_enabled(true);
                zoning.set_stone_pattern_overridden(target.pattern.is_some());
                zoning.set_stone_pattern_hint(
                    if target.design.is_some() {
                        STONE_PATTERN_HINT
                    } else {
                        PREVIEW_PATTERN_HINT
                    }
                    .into(),
                );
                typical::push(
                    &zoning,
                    &state_of(&target.material.name, target.pattern.as_ref()),
                );
                // The Stone tab compares the axis tilt itself, so the hint follows the axis
                // controls without another refresh.
                zoning.set_pattern_layers_across_axis(axis_can_lay_layers_upright(
                    target.pattern.as_ref(),
                    &target.material,
                ));
                zoning.set_material_axis_tilt_deg(pleochroma_editor::structure_card::narrow(
                    CrystalAxis::from_direction(target.material.c_axis.as_dvec3()).tilt_deg(),
                ));
            }
            Err(message) => {
                zoning.set_stone_pattern_enabled(false);
                zoning.set_stone_pattern_overridden(false);
                zoning.set_stone_pattern_hint(message.into());
                typical::push(&zoning, &TypicalState::default());
                zoning.set_pattern_layers_across_axis(false);
            }
        }
        stone_on_view_moved(&self.drafts, &self.ctx);
    }

    /// The pattern `material` would have as a Uniform seed, for the stone `width` millimeters
    /// wide. A model-unit color needs the stone's measured width.
    fn seed(&self, material: &GemMaterial, width: f64) -> Result<ColorPattern, String> {
        let model_width =
            if material.absorption_unit == AbsorptionUnit::ModelUnit && material.zoning.is_none() {
                let planes = Arc::clone(&RenderContext::lock(&self.ctx).active_planes);
                pleochroma::render_setup::measure_model_width(&planes)
            } else {
                None
            };
        seed_stone_pattern(material, width, model_width)
    }

    /// The color the stone has without a pattern, per direction: what the typical patterns are
    /// built on (`color_pattern::own_color`). `variants` are the color variants of the stone's
    /// material. The stone's color is read from the stone as it looks without a pattern; a stone
    /// without pleochroism needs its seed (an error when it cannot be read), a pleochroic one
    /// reads its tensor.
    fn own_color(
        &self,
        target: &Target,
        width: f64,
        variants: &[ColorVariant],
    ) -> Result<OwnColor, String> {
        let own_material = target.own_material();
        let seed_lch = match self.seed(&own_material, width) {
            Ok(seed) => seed.base_lch(),
            Err(error) if host_rank(&own_material) == TensorRank::Isotropic => return Err(error),
            Err(_) => VARIANT_SEED_LCH,
        };
        let choice = target
            .design
            .as_ref()
            .and_then(|design| design.selection.color_variant_override.as_ref());
        Ok(own_color(&own_material, choice, variants, seed_lch, width))
    }

    /// Captures the stone and asks the library for the saved colors of its material. The
    /// editor opens when they are here. The error is the sentence why the stone cannot be
    /// captured or seeded; nothing is asked then.
    fn open(&self, ui: &MainWindow) -> Result<(), String> {
        let target = self.capture()?;
        let pattern = match &target.pattern {
            Some(pattern) => pattern.clone(),
            None => self.seed(&target.rendered, shown_stone_width_mm(target.width))?,
        };
        let asked = self.opening.ask();
        let name = target.material.name.clone();
        let port = self.clone();
        vault_desk::read(
            ui,
            asked,
            move |vault| vault.read(|db| saved_zone_variants(db, &name)),
            move |ui: &MainWindow, answer| port.land_opening(ui, target, pattern, answer),
        );
        Ok(())
    }

    /// The library answered: opens the editor, unless the stone was left meanwhile.
    fn land_opening(
        &self,
        ui: &MainWindow,
        expected: Target,
        pattern: ColorPattern,
        answer: Result<Vec<ColorVariant>, Lost>,
    ) {
        let opened = match answer {
            Err(lost) => Err(lost.sentence("The zones could not be opened")),
            Ok(_) if self.left_behind(&expected) => return,
            Ok(saved) => self.open_with(ui, expected, pattern, &saved),
        };
        if let Err(message) = opened {
            show_toast(ui, &message, MessageKind::Warning);
        }
    }

    /// Opens the editor on the stone `expected` with the cutter's `saved` colors of its
    /// material. The error is the sentence why it cannot: the stone is another one now.
    fn open_with(
        &self,
        ui: &MainWindow,
        expected: Target,
        pattern: ColorPattern,
        saved: &[ColorVariant],
    ) -> Result<(), String> {
        let expected = RefCell::new(expected);
        self.current(&expected)?;
        let target = expected.borrow().clone();
        let width = shown_stone_width_mm(target.width);
        // What the editor's typical patterns are built on; a stone whose color cannot be read
        // back opens the editor without them being offered on the right color.
        let variants = zone_variants(&target.material, saved);
        let own = self.own_color(&target, width, &variants).ok();
        let label = opening_label(&target);
        let targets_design = target.design.is_some();
        let port = self.clone();
        let weak = ui.as_weak();
        let expected = Rc::new(expected);
        let (check_port, checked) = (self.clone(), Rc::clone(&expected));
        let still_there: Rc<StoneCheck> = Rc::new(move || check_port.still_there(&checked));
        open_stone_pattern(
            ui,
            &self.drafts,
            StonePatternOpening {
                label,
                pattern,
                stone_width_mm: width,
                two_colors_allowed: takes_two_colors(&target.material),
                own,
                base_material: target.material,
                targets_design,
                apply: Rc::new(move |pattern| {
                    let changed = port.apply(&expected, Some(pattern.clone()))?;
                    if changed && let Some(ui) = weak.upgrade() {
                        refresh_preview(&ui, targets_design);
                    }
                    Ok(changed)
                }),
                still_there,
            },
        );
        Ok(())
    }
}

/// Registers independent stone actions; the custom-material editor keeps its own callbacks.
pub(super) fn setup(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    ctx: &Arc<Mutex<RenderContext>>,
    edit: DesignEdit,
    drafts: &DraftSession,
) {
    let port = Port {
        state: Rc::clone(state),
        ctx: Arc::clone(ctx),
        edit,
        drafts: drafts.clone(),
        opening: Question::default(),
    };
    let (weak, opening) = (ui.as_weak(), port.clone());
    ui.global::<Zoning>().on_edit_stone_pattern(move || {
        if let Some(ui) = weak.upgrade()
            && crate::gui::editor::drain_pending_edits(&ui)
            && let Err(message) = opening.open(&ui)
        {
            show_toast(&ui, &message, MessageKind::Warning);
        }
    });
    let (weak, reset) = (ui.as_weak(), port.clone());
    ui.global::<Zoning>().on_reset_stone_pattern(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        if !crate::gui::editor::drain_pending_edits(&ui) {
            return;
        }
        let result = reset.capture().and_then(|target| {
            let on_design = target.design.is_some();
            reset
                .apply(&RefCell::new(target), None)
                .map(|_| on_design)
        });
        match result {
            Ok(on_design) => refresh_preview(&ui, on_design),
            Err(message) => show_toast(&ui, &message, MessageKind::Warning),
        }
    });
    let (weak, typical) = (ui.as_weak(), port.clone());
    ui.global::<Zoning>()
        .on_apply_typical_pattern(move |index| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            if !crate::gui::editor::drain_pending_edits(&ui) {
                return;
            }
            let Ok(index) = usize::try_from(index) else {
                return;
            };
            if let Err(message) = typical.apply_typical(&ui, index) {
                show_toast(&ui, &message, MessageKind::Warning);
            }
        });
    let weak = ui.as_weak();
    ui.global::<Zoning>().on_refresh_stone_pattern(move || {
        if let Some(ui) = weak.upgrade() {
            port.present(&ui);
        }
    });
    ui.global::<Zoning>().invoke_refresh_stone_pattern();
}

