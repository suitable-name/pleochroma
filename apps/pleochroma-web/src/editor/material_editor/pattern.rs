//! The Gem Material Editor's Color Pattern section: the browser's half of the desktop's
//! `ColorPatternSection` (`ui/components/material_editor/color_pattern_section.slint`) and its
//! three buttons (`gui/color_pattern/entry.rs`).
//!
//! The section state and its buttons are the editor crate's rule (`pleochroma_editor::color_pattern::section`):
//! at most one of "Add Pattern...", the strip with "Edit Pattern..." and "Remove Pattern", the
//! built-in note, or "Pick a color for this material first." shows, or the section is hidden.
//! `section_view` adds what the strip and the summary show and whether the relative checkbox
//! is offered, computed from the material's library record.
//!
//! - **Add Pattern...** seeds a Uniform pattern with the form's own band color and opens the
//!   Color Pattern window on the material (`color_pattern::open`); a material not saved under
//!   the typed name must be saved first, as on the desktop.
//! - **Edit Pattern...** opens the window on the stored pattern (or on the stored zones when
//!   there is no pattern text).
//! - **Remove Pattern** clears the stored pattern and zones, keeps the record's base color,
//!   writes the record to the browser's library and rebuilds the catalogue.
//!
//! While the Color Pattern window is open, `SaveBlocker::PatternWindowOpen` blocks the dialog's
//! Save buttons (`pattern::refresh` runs when the window opens, closes or stores a pattern).

use pleochroma::{
    cast::f64_to_f32,
    optics::materials::{GemMaterial, zone_swatches},
};
use pleochroma_cut_core::{
    material::{
        ColorMode, absorption_bands_from_json,
        pattern::{ColorPattern, decode_pattern, rows_from_bands},
    },
    rough_plan::zoned_plan::decode_zoned,
};
use pleochroma_editor::{
    color_pattern::{
        colors::{SwatchStone, pattern_swatches},
        model::pattern_summary,
        records::{pattern_from_zones, uniform_pattern_from_bands},
        section::{
            BUILT_IN_SUMMARY, NEEDS_COLOR_SENTENCE, SAVE_FIRST_SENTENCE, STATE_BUILT_IN,
            STATE_HAS_PATTERN, SectionButton, SectionDecision, StoredLooks, StoredPatternInfo,
            button_refusal, section_decision, stored_zones_summary,
        },
        session::PatternTarget,
    },
    lch_color::{face_up_path_mm, swatch_bytes},
};
use pleochroma_web_core::{
    custom_material_store::{StoredCustomMaterial, stored_without_pattern},
    design_color::stone_width_mm,
};
use slint::{ComponentHandle, ModelRc, VecModel};

use crate::{
    ColorPatternModel, ColorPatternSectionModel, MaterialEditorModel,
    app::{
        Ctx,
        push::{MessageKind, push_settings, show_message},
    },
    storage::custom_materials,
};

use super::{with_form, with_open};

/// The Color Pattern section as the dialog shows it.
#[derive(Debug, Clone, PartialEq)]
struct SectionView {
    decision: SectionDecision,
    summary: String,
    swatches: Vec<[u8; 3]>,
    relative_to_stone: bool,
}

impl SectionView {
    /// The section of a closed dialog or a material without one.
    const fn hidden() -> Self {
        Self {
            decision: section_decision(None, false),
            summary: String::new(),
            swatches: Vec::new(),
            relative_to_stone: false,
        }
    }
}

/// The stone width the section's swatches are drawn for: the open design's width, or the
/// default width while no design is open.
fn stone_width(ctx: &Ctx) -> f64 {
    let width = ctx.state.try_borrow().ok().and_then(|app| {
        app.design
            .as_ref()
            .map(|state| stone_width_mm(&state.session.design))
    });
    width.unwrap_or_else(|| f64::from(pleochroma::render_setup::PHYSICS_DEFAULT_STONE_WIDTH_MM))
}

/// The stored custom material called `name` (any ASCII letter case), when the library holds
/// it.
fn library_record(ctx: &Ctx, name: &str) -> Option<StoredCustomMaterial> {
    ctx.state
        .try_borrow()
        .ok()
        .and_then(|app| app.custom_record(name).cloned())
}

/// The built-in material called `name` (ASCII letter case ignored; `by_name` also matches
/// substrings, which a custom material must not borrow).
fn built_in_material(name: &str) -> Option<GemMaterial> {
    GemMaterial::by_name(name).filter(|material| material.name.eq_ignore_ascii_case(name))
}

/// Whether the built-in material `name` has color zones of its own (Ametrine).
fn built_in_pattern(name: &str) -> bool {
    built_in_material(name).is_some_and(|material| material.zoning.is_some())
}

/// Whether the material record's color is band rows a pattern can start from.
fn color_is_bands(record: &StoredCustomMaterial) -> bool {
    record
        .record
        .absorption_bands_json
        .as_deref()
        .and_then(absorption_bands_from_json)
        .is_some_and(|bands| !bands.is_empty())
}

/// Whether the material's stored color recipe is a physics recipe, which owns the color: that
/// material cannot have a pattern.
fn has_physics_recipe(record: &StoredCustomMaterial) -> bool {
    record
        .record
        .color_recipe_json
        .as_deref()
        .and_then(ColorMode::from_json)
        .is_some_and(|mode| mode.is_physics())
}

/// The swatch colors of the zones of the built-in material `name` for a stone `width` mm wide.
fn built_in_swatches(name: &str, width: f64) -> Vec<[u8; 3]> {
    let Some(zoning) = built_in_material(name).and_then(|material| material.zoning) else {
        return Vec::new();
    };
    let zoned = GemMaterial::diamond().with_zoning(zoning);
    zone_swatches(&zoned, f64_to_f32(width))
        .into_iter()
        .map(swatch_bytes)
        .collect()
}

/// The pattern a stored record holds for the section and the window: its stored pattern, or
/// the stored zones turned back into a pattern, at a stone `width` mm wide.
fn stored_pattern(record: &StoredCustomMaterial, width: f64) -> Result<ColorPattern, String> {
    if let Some(text) = record.pattern_json.as_deref() {
        return decode_pattern(text).map_err(|error| error.to_string());
    }
    let Some(zoning_json) = record.zoning_json.as_deref() else {
        return Err("This material has no pattern to edit.".to_owned());
    };
    let zoning = decode_zoned(zoning_json).map_err(|error| error.to_string())?;
    Ok(pattern_from_zones(&zoning, record.zoning_relative, width))
}

/// The strip colors of `pattern` for a stone `width` mm wide, base zone first.
fn pattern_strip(pattern: &ColorPattern, width: f64) -> Vec<[u8; 3]> {
    let stone = SwatchStone {
        path_mm: face_up_path_mm(Some(width)),
        width_mm: width,
        host: None,
    };
    pattern_swatches(pattern, &stone)
        .into_iter()
        .map(|swatch| swatch.blend)
        .collect()
}

/// What the section's rule reads of a stored material.
fn info_of(stored: &StoredCustomMaterial) -> StoredPatternInfo {
    StoredPatternInfo {
        looks: StoredLooks {
            pattern: stored.pattern_json.is_some(),
            zoning: stored.zoning_json.is_some(),
        },
        physics_recipe: has_physics_recipe(stored),
        color_is_bands: color_is_bands(stored),
    }
}

/// What the section decides for `record` (`None` for a built-in) listed as `listed`.
fn decision_of(record: Option<&StoredCustomMaterial>, listed: &str) -> SectionDecision {
    section_decision(record.map(info_of).as_ref(), built_in_pattern(listed))
}

/// Whether the callback of `button` must do nothing for `stored`; the reason is shown.
fn refused_button(ctx: &Ctx, stored: &StoredCustomMaterial, button: SectionButton) -> bool {
    let info = info_of(stored);
    let built_in = built_in_pattern(&stored.record.name);
    let Some(sentence) = button_refusal(Some(&info), built_in, button) else {
        return false;
    };
    show_message(ctx, MessageKind::Warning, sentence);
    true
}

/// The section's view for `record` (the opened material's library record, `None` for a
/// built-in) listed as `listed` (the material the dialog opened on), at a stone `width` mm
/// wide.
fn section_view(record: Option<&StoredCustomMaterial>, listed: &str, width: f64) -> SectionView {
    let mut view = SectionView::hidden();
    view.decision = decision_of(record, listed);
    if view.decision.state == STATE_HAS_PATTERN {
        if let Some(stored) = record
            && let Ok(pattern) = stored_pattern(stored, width)
        {
            view.summary = if stored.pattern_json.is_some() {
                pattern_summary(&pattern)
            } else {
                stored_zones_summary(pattern.zones.len() + 1, stored.zoning_relative)
            };
            view.swatches = pattern_strip(&pattern, width);
        }
    } else if view.decision.state == STATE_BUILT_IN {
        BUILT_IN_SUMMARY.clone_into(&mut view.summary);
        view.swatches = built_in_swatches(listed, width);
    }
    view.relative_to_stone = record.is_some_and(|stored| stored.zoning_relative);
    view
}

/// A Slint color model from sRGB byte triples.
fn colors_of(items: &[[u8; 3]]) -> ModelRc<slint::Color> {
    ModelRc::new(VecModel::from(
        items
            .iter()
            .map(|&[red, green, blue]| slint::Color::from_rgb_u8(red, green, blue))
            .collect::<Vec<_>>(),
    ))
}

/// Fills `ColorPatternSectionModel` from the open dialog's material: its section state, the
/// strip, the summary and the relative checkbox. A closed dialog hides the section.
pub fn push_section(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<ColorPatternSectionModel>();
    let view = with_open(|open| {
        let record = open
            .saved_origin()
            .and_then(|origin| library_record(ctx, &origin.record.name));
        section_view(record.as_ref(), &open.listed, stone_width(ctx))
    })
    .unwrap_or_else(SectionView::hidden);
    push_renamed(ctx);
    model.set_state(view.decision.state);
    model.set_can_add(view.decision.buttons.add);
    model.set_can_edit(view.decision.buttons.edit);
    model.set_can_remove(view.decision.buttons.remove);
    model.set_summary(view.summary.into());
    model.set_swatches(colors_of(&view.swatches));
    model.set_show_relative(view.decision.show_relative);
    model.set_relative_to_stone(view.relative_to_stone);
}

/// Tells the section whether the name field names another material than the saved one it
/// shows.
pub(super) fn push_renamed(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let renamed = with_open(|open| {
        open.saved_origin()
            .is_some_and(|origin| !open.names(&origin.record.name))
    })
    .unwrap_or(false);
    ui.global::<ColorPatternSectionModel>().set_renamed(renamed);
}

/// The Color Pattern window opened, closed or stored a pattern: the open dialog's Save
/// blocker and its section follow.
pub fn refresh(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let Some((form, saved, kept)) = with_open(|open| {
        let saved = open.saved_origin().map(|origin| origin.record.clone());
        let kept = open.kept_color.as_ref().map(|kept| kept.from);
        (open.form.clone(), saved, kept)
    }) else {
        return;
    };
    let model = ui.global::<MaterialEditorModel>();
    let window_open = ui.global::<ColorPatternModel>().get_open();
    super::push::push_checks(&model, &form, saved.as_ref(), window_open, kept);
    push_section(ctx);
}

/// The stored material the section's buttons act on: the saved one the dialog shows, while
/// its name field still names it. Never another material that merely has the typed name.
fn target(ctx: &Ctx) -> Option<StoredCustomMaterial> {
    let name = with_open(|open| {
        open.saved_origin()
            .filter(|origin| open.names(&origin.record.name))
            .map(|origin| origin.record.name.clone())
    })
    .flatten()?;
    library_record(ctx, &name)
}

/// The band rows a new pattern starts from: the form's picked body-color rows when it has
/// them, else the stored record's band column.
fn seed_bands(record: &StoredCustomMaterial) -> Option<Vec<[f32; 3]>> {
    let form = with_form(Clone::clone)?;
    if let Some(bands) = form.body_bands.filter(|bands| !bands.is_empty()) {
        return Some(bands);
    }
    if let Some(rays) = form.body_rays {
        let rows = rows_from_bands(&rays.to_tensor().o_ray);
        if !rows.is_empty() {
            return Some(rows);
        }
    }
    record
        .record
        .absorption_bands_json
        .as_deref()
        .and_then(absorption_bands_from_json)
        .filter(|bands| !bands.is_empty())
}

/// "Add Pattern...": opens the Color Pattern window on a Uniform pattern seeded with the
/// material's own band color.
fn add_pattern(ctx: &Ctx) {
    let Some(stored) = target(ctx) else {
        show_message(ctx, MessageKind::Warning, SAVE_FIRST_SENTENCE);
        return;
    };
    // A button the section does not offer refuses too: a stored pattern is never seeded over.
    if refused_button(ctx, &stored, SectionButton::Add) {
        return;
    }
    let Some(bands) = seed_bands(&stored) else {
        show_message(ctx, MessageKind::Warning, NEEDS_COLOR_SENTENCE);
        return;
    };
    let seed = uniform_pattern_from_bands(bands, stone_width(ctx));
    crate::editor::color_pattern::open(
        ctx,
        PatternTarget::Material {
            name: stored.record.name,
        },
        seed,
    );
}

/// "Edit Pattern...": opens the Color Pattern window on the stored pattern.
fn edit_pattern(ctx: &Ctx) {
    let Some(stored) = target(ctx) else {
        show_message(ctx, MessageKind::Warning, SAVE_FIRST_SENTENCE);
        return;
    };
    if refused_button(ctx, &stored, SectionButton::Edit) {
        return;
    }
    match stored_pattern(&stored, stone_width(ctx)) {
        Ok(pattern) => {
            crate::editor::color_pattern::open(
                ctx,
                PatternTarget::Material {
                    name: stored.record.name,
                },
                pattern,
            );
        }
        Err(sentence) => show_message(ctx, MessageKind::Warning, &sentence),
    }
}

/// After a change of the library: pushes the section again and refreshes the Stone tab, the
/// settings and the pictures.
pub(super) fn refresh_after_store(ctx: &Ctx) {
    push_section(ctx);
    crate::editor::inspector::refresh(ctx);
    if let Some(ui) = ctx.ui.upgrade() {
        push_settings(&ui, &ctx.state.borrow());
    }
    crate::views::request_refresh(ctx);
    crate::render::request_sync(ctx);
}

/// "Remove Pattern": clears the stored pattern and zones, keeps the material's base color,
/// writes the record and re-registers the material.
fn remove_pattern(ctx: &Ctx) {
    let Some(existing) = target(ctx) else {
        show_message(ctx, MessageKind::Warning, SAVE_FIRST_SENTENCE);
        return;
    };
    if refused_button(ctx, &existing, SectionButton::Remove) {
        return;
    }
    let Some(session) = super::begin_write(ctx) else {
        return;
    };
    let cleared = stored_without_pattern(&existing);
    let ctx = ctx.clone();
    crate::platform::spawn_local(async move {
        let outcome = custom_materials::put(&cleared, Some(&existing)).await;
        super::end_write(&ctx, &session);
        match outcome {
            Ok(committed) => {
                let name = &committed.record.name;
                super::follow_store(&ctx, name, Some(&committed));
                super::pattern_changed(&ctx);
                refresh_after_store(&ctx);
                show_message(
                    &ctx,
                    MessageKind::Success,
                    &format!("Removed the color pattern of '{name}'."),
                );
            }
            Err(refusal) => super::refused(&ctx, &refusal),
        }
    });
}

/// Registers the Color Pattern section's callbacks.
pub(super) fn wire(ui: &crate::AppWindow, ctx: &Ctx) {
    let model = ui.global::<ColorPatternSectionModel>();
    let c = ctx.clone();
    model.on_add_pattern(move || add_pattern(&c));
    let c = ctx.clone();
    model.on_edit_pattern(move || edit_pattern(&c));
    let c = ctx.clone();
    model.on_remove_pattern(move || remove_pattern(&c));
}
