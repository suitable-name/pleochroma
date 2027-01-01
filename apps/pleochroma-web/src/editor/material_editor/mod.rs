//! The Gem Material Editor dialog: the desktop's Gem Material Editor
//! (`apps/pleochroma-cut/ui/components/material_editor_dialog.slint`) as the browser's
//! `MaterialEditorDialog` (`ui/editor/material_editor.slint`), opened from the Stone tab's
//! Material Menu item "New/Edit Material..." on the material the Material list shows.
//!
//! Every rule is the editor crate's (`pleochroma_editor::material_editor`): the preset
//! templates, the optics validity check and the Save-blocking reasons, the save resolution,
//! the opening prefill and dirty baseline, the toasts and the confirmation texts. The dialog
//! keeps no rule of its own: it maps its controls to a `MaterialForm`, asks those functions and
//! stores the resulting record with the browser's custom-material library
//! (`storage::custom_materials`) and the page's catalogue and records.
//!
//! The dialog is filled from the stored custom material of the listed name, else from the
//! listed built-in's copy source when it has color zones (Ametrine), else from the Custom
//! template. A write belongs to the opening of the dialog it was asked from: what arrives
//! after that dialog is gone or edited neither closes another one nor changes the design.
//!
//! - [`push`]: the model pushes (the form's fields and the checks that gate Save);
//! - [`save`]: Save, Save & Apply and Delete, with their confirmations;
//! - [`color`]: the "Pick..." L*C*h editor inside the card;
//! - [`dispersion`]: the Refractive Index Curve section (Simple sliders or Sellmeier/Cauchy
//!   coefficients with their readout and curve);
//! - [`curves`]: the Per-Axis Curves section (the extraordinary ray of a uniaxial material, or
//!   the alpha and gamma rays of a biaxial one, typed as Sellmeier or Cauchy coefficients);
//! - [`pattern`]: the Color Pattern section (its state, strip and summary) and the Add, Edit
//!   and Remove Pattern buttons.

mod color;
mod curves;
mod dispersion;
mod pattern;
mod push;
mod save;

use std::{cell::RefCell, rc::Rc};

use crate::{
    AppWindow, ColorPatternModel, MaterialEditorModel, PerAxisCurvesModel,
    app::{
        Ctx,
        diagnostics::console_warn,
        persist::schedule_save,
        push::{MessageKind, show_message},
        state::WebApp,
    },
};
use pleochroma::optics::materials::OpticalCharacter;
use pleochroma_editor::{
    lch_color::stone_width_mm,
    material_editor::{
        CUSTOM_KEEP_COLOR_INDEX, DELETE_TITLE, DISCARD_TEXT, DISCARD_TITLE, EditorBaseline,
        KeptColorFields, KeptFrom, LibraryMaterialRecord, MaterialForm, OVERWRITE_TITLE,
        ResolvedSave, TEMPLATES_NOTE, apply_template, carried_copy_name, carried_material,
        curves::curves_keep,
        delete_text,
        dispersion::{KindTexts, ModelKind},
        optical_character_from_index, overwrite_text, pick_swatch, prefill, resolve_material_save,
        save_failed_text, template_labels, without_unusable_gravity, zoned_built_in,
    },
};
use pleochroma_web_core::{
    custom_material_store::{
        STORED_CUSTOM_MATERIAL_VERSION, StoredCustomMaterial,
        commit::{WriteRefusal, register_stored},
    },
    document_material::autosave_follows,
};
use slint::ComponentHandle;

/// The confirmation card open over the dialog.
enum Confirm {
    None,
    /// Delete the stored custom material called `name`.
    Delete {
        name: String,
    },
    /// Save `resolved`, after the Overwrite confirmation; `apply` is the Save & Apply button.
    Overwrite {
        resolved: Box<ResolvedSave>,
        apply: bool,
    },
    /// Discard the unsaved edits and close.
    Discard,
}

/// The dialog as it was opened.
struct Open {
    /// Tells this opening of the dialog from any other.
    session: Rc<()>,
    /// The form the fields were last read into; its hidden sections keep the stored values.
    form: MaterialForm,
    /// The form the unsaved-changes check compares against.
    opened: MaterialForm,
    /// The material the dialog was filled from: a stored custom material, or the copy source
    /// of a zoned built-in; `None` for a new material.
    origin: Option<StoredCustomMaterial>,
    /// Whether `origin` is in the library, so Delete and the pattern buttons act on it.
    saved: bool,
    /// The material the Stone tab's Material list showed when the dialog opened.
    listed: String,
    confirm: Confirm,
    /// A write asked from this dialog has not finished.
    saving: bool,
    /// What the model lists keep for each kind: the main curve (0) and the two per-axis curves
    /// (1 and 2).
    kept: KindTexts,
    /// The plain numbers the typed coefficients were left with: the main curve's (0) and the
    /// per-axis curves' (1). Empty while the section shows its fields.
    left_at: [Vec<f32>; 2],
    /// The whole color behind the "Keep" swatch, `None` while there is none.
    kept_color: Option<KeptColorFields>,
}

impl Open {
    /// The stored material the dialog was filled from.
    fn saved_origin(&self) -> Option<&StoredCustomMaterial> {
        self.origin.as_ref().filter(|_| self.saved)
    }

    /// The record the form's kept columns come from.
    fn source_record(&self) -> Option<&LibraryMaterialRecord> {
        self.origin.as_ref().map(|origin| &origin.record)
    }

    /// Whether the name field still names `name`.
    fn names(&self, name: &str) -> bool {
        self.form.name.trim().eq_ignore_ascii_case(name)
    }
}

thread_local! {
    /// The open dialog, `None` while it is closed.
    static RUNTIME: RefCell<Option<Open>> = const { RefCell::new(None) };
}

/// Runs `f` on the open dialog, `None` while it is closed.
fn with_open<R>(f: impl FnOnce(&Open) -> R) -> Option<R> {
    RUNTIME.with(|rt| rt.borrow().as_ref().map(f))
}

/// Runs `f` on the open dialog for mutation, `None` while it is closed.
fn with_open_mut<R>(f: impl FnOnce(&mut Open) -> R) -> Option<R> {
    RUNTIME.with(|rt| rt.borrow_mut().as_mut().map(f))
}

/// Runs `f` on the dialog's current form, `None` while it is closed.
pub fn with_form<R>(f: impl FnOnce(&MaterialForm) -> R) -> Option<R> {
    with_open(|open| f(&open.form))
}

/// The texts the fields of typed curve `curve` show after its model list picked `to`; `fields`
/// are the texts at the pick. `None` while the dialog is closed.
fn switch_kind(curve: usize, to: ModelKind, fields: &[String]) -> Option<Vec<String>> {
    with_open_mut(|open| open.kept.switch(curve, to, fields))
}

/// The fields of typed curve `curve` were seeded and belong to `kind` now.
fn curve_refilled(curve: usize, kind: ModelKind) {
    let _ = with_open_mut(|open| open.kept.refilled(curve, kind));
}

/// Notes the numbers `section`'s texts are left with, on the way to the Simple mode.
fn note_left(section: usize, numbers: Vec<f32>) {
    let _ = with_open_mut(|open| open.left_at[section] = numbers);
}

/// The numbers `section`'s texts were left with; the section shows its fields from now on.
fn take_left(section: usize) -> Vec<f32> {
    with_open_mut(|open| std::mem::take(&mut open.left_at[section])).unwrap_or_default()
}

/// The record the dialog was filled from, `None` for a new material.
pub(super) fn stored_record() -> Option<LibraryMaterialRecord> {
    with_open(|open| open.source_record().cloned()).flatten()
}

/// Changes the dialog's current form (the color picker stores its solved rows here).
pub(super) fn update_form(f: impl FnOnce(&mut MaterialForm)) {
    let _ = with_open_mut(|open| f(&mut open.form));
}

/// Remembers the color just applied in the picker as the one "Keep" brings back. A pick that
/// lands exactly on a swatch without rows leaves the older one.
pub(super) fn keep_pick() {
    let _ = with_open_mut(|open| {
        if let Some(kept) = KeptColorFields::of(&open.form, KeptFrom::Picked) {
            open.kept_color = Some(kept);
        }
    });
}

/// The Color Pattern window opened, closed or stored a pattern: the open dialog takes the
/// stored record over, and its Save blocker and Color Pattern section follow.
pub fn pattern_changed(ctx: &Ctx) {
    adopt_stored(ctx);
    pattern::refresh(ctx);
}

/// Makes the page's records and catalogue hold `current` as the material called `name` (or
/// nothing of that name), as the library now does. The autosave of an open design that names
/// a stored material is written again with its data; a deleted material's data stays in it.
pub fn follow_store(ctx: &Ctx, name: &str, current: Option<&StoredCustomMaterial>) {
    let (problems, autosave) = {
        let mut state = ctx.state.borrow_mut();
        let app = &mut *state;
        let problems = register_stored(
            &mut app.custom_materials,
            &mut app.custom_records,
            name,
            current,
        );
        let autosave = current.is_some()
            && app
                .design
                .as_ref()
                .is_some_and(|open| autosave_follows(&open.session.design, name));
        (problems, autosave)
    };
    for problem in problems {
        console_warn(&problem);
    }
    if autosave {
        schedule_save(ctx);
    }
}

/// The page takes over what the library holds when a write found something else there.
fn take_over(ctx: &Ctx, refusal: &WriteRefusal) {
    if let WriteRefusal::Changed { name, current } = refusal {
        follow_store(ctx, name, current.as_deref());
        pattern_changed(ctx);
        pattern::refresh_after_store(ctx);
    }
}

/// The library refused a write other than the dialog's Save: the page takes over what the
/// library holds instead, and says why nothing was written.
pub fn refused(ctx: &Ctx, refusal: &WriteRefusal) {
    take_over(ctx, refusal);
    show_message(ctx, MessageKind::Error, &refusal.to_string());
}

/// [`refused`] for the dialog's Save of the material called `name`, in the words of both
/// dialogs ([`WriteRefusal::save_sentence`]).
fn save_refused(ctx: &Ctx, name: &str, refusal: &WriteRefusal) {
    take_over(ctx, refusal);
    show_message(ctx, MessageKind::Error, &refusal.save_sentence(name));
}

/// Gives `form` the values of `stored` that the dialog holds but does not draw (the specific
/// gravity and the default crystal axis), which the user therefore cannot have changed here: a
/// later save must not write the ones of an older record.
fn take_undrawn(form: &mut MaterialForm, stored: &MaterialForm) {
    form.specific_gravity_text
        .clone_from(&stored.specific_gravity_text);
    form.default_axis = stored.default_axis;
}

/// The open dialog takes over the page's current record of the saved material it shows. The
/// color fields follow it unless the user changed them here.
fn adopt_stored(ctx: &Ctx) {
    let Some(name) =
        with_open(|open| open.saved_origin().map(|origin| origin.record.name.clone())).flatten()
    else {
        return;
    };
    let Some(current) = ctx.state.borrow().custom_record(&name).cloned() else {
        return;
    };
    let color_index = with_open_mut(|open| {
        let origin = open.origin.as_ref()?;
        if *origin == current {
            return None;
        }
        let before = prefill(Some(&origin.record)).form;
        let after = prefill(Some(&current.record)).form;
        open.origin = Some(current.clone());
        for form in [&mut open.form, &mut open.opened] {
            take_undrawn(form, &after);
        }
        let untouched = open.form.color_index == before.color_index
            && open.form.color_recipe_json == before.color_recipe_json
            && open.form.body_bands == before.body_bands
            && open.form.body_rays == before.body_rays;
        if !untouched {
            return None;
        }
        for form in [&mut open.form, &mut open.opened] {
            form.color_index = after.color_index;
            form.color_recipe_json.clone_from(&after.color_recipe_json);
            form.body_bands.clone_from(&after.body_bands);
            form.body_rays.clone_from(&after.body_rays);
        }
        open.kept_color = KeptColorFields::of(&open.form, KeptFrom::Saved);
        Some(after.color_index)
    })
    .flatten();
    if let (Some(index), Some(ui)) = (color_index, ctx.ui.upgrade()) {
        ui.global::<MaterialEditorModel>().set_color_index(index);
    }
}

/// Reads the controls of `model` (and the Per-Axis Curves controls of `curves_model`) into a
/// `MaterialForm`, starting from the form the dialog already holds.
///
/// The sections the browser dialog does not draw (the default crystal axis, the inclusion
/// families, the play-of-color structure, the gem data and the specific gravity) keep what the
/// opening prefill gave them.
fn read_form(
    model: &MaterialEditorModel<'_>,
    curves_model: &PerAxisCurvesModel<'_>,
    open: &Open,
) -> MaterialForm {
    let mut form = open.form.clone();
    form.name = model.get_name_text().to_string();
    form.refractive_index = model.get_refractive_index();
    form.dispersion = model.get_dispersion();
    form.birefringence = model.get_birefringence();
    form.color_index = model.get_color_index();
    form.crystal_system_index = model.get_crystal_system_index();
    form.optical_character_index = model.get_optical_character_index();
    form.biaxial_delta_beta_alpha = model.get_biaxial_delta();
    let (model_json, _) = dispersion::state_of(model);
    form.dispersion_model_json = model_json.unwrap_or_default();
    form.curves = curves_keep(
        curves::read_form(curves_model),
        open.source_record()
            .and_then(|record| record.per_axis_dispersion_json.as_deref()),
        optical_character_from_index(form.optical_character_index)
            .unwrap_or(OpticalCharacter::Isotropic),
    );
    form
}

/// Whether the dialog opened as `session` is still the open one and its controls still hold
/// `submitted`.
fn is_draft(ctx: &Ctx, session: &Rc<()>, submitted: &MaterialForm) -> bool {
    let Some(ui) = ctx.ui.upgrade() else {
        return false;
    };
    let model = ui.global::<MaterialEditorModel>();
    let curves_model = ui.global::<PerAxisCurvesModel>();
    with_open(|open| {
        Rc::ptr_eq(&open.session, session) && read_form(&model, &curves_model, open) == *submitted
    })
    .unwrap_or(false)
}

/// Claims the open dialog for one write; `None` while it has none or one is running.
fn begin_write(ctx: &Ctx) -> Option<Rc<()>> {
    let session = with_open_mut(|open| {
        if open.saving {
            return None;
        }
        open.saving = true;
        Some(Rc::clone(&open.session))
    })
    .flatten()?;
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<MaterialEditorModel>().set_saving(true);
    }
    Some(session)
}

/// The write claimed by [`begin_write`] finished.
fn end_write(ctx: &Ctx, session: &Rc<()>) {
    let same = with_open_mut(|open| {
        let same = Rc::ptr_eq(&open.session, session);
        if same {
            open.saving = false;
        }
        same
    })
    .unwrap_or(false);
    if same && let Some(ui) = ctx.ui.upgrade() {
        ui.global::<MaterialEditorModel>().set_saving(false);
    }
}

/// `committed` was saved from `submitted` while the dialog opened as `session` went on being
/// edited: the dialog stays open on the saved material.
fn keep_open(session: &Rc<()>, committed: &StoredCustomMaterial, mut submitted: MaterialForm) {
    let stored = prefill(Some(&committed.record)).form;
    let _ = with_open_mut(|open| {
        if Rc::ptr_eq(&open.session, session) {
            take_undrawn(&mut open.form, &stored);
            take_undrawn(&mut submitted, &stored);
            open.origin = Some(committed.clone());
            open.saved = true;
            open.opened = submitted;
        }
    });
}

/// What the dialog opened on `listed` is filled from, and whether it is in the library.
fn origin_of(ctx: &Ctx, listed: &str) -> (Option<StoredCustomMaterial>, bool) {
    if let Some(stored) = ctx.state.borrow().custom_record(listed).cloned() {
        return (Some(stored), true);
    }
    // The open document's own material opens as a copy: the library holds none of its data.
    let carried = carried_origin(&ctx.state.borrow(), listed);
    match carried {
        Ok(Some(copy)) => return (Some(copy), false),
        Ok(None) => {}
        Err(sentence) => {
            show_message(ctx, MessageKind::Warning, &sentence);
            return (None, false);
        }
    }
    let source = match zoned_built_in(listed) {
        Ok(source) => source,
        Err(sentence) => {
            show_message(ctx, MessageKind::Warning, &sentence);
            None
        }
    };
    let origin = source.map(|source| StoredCustomMaterial {
        version: STORED_CUSTOM_MATERIAL_VERSION,
        record: source.record,
        pattern_json: None,
        zoning_json: Some(source.zoning_json),
        zoning_relative: false,
        updated_ms: 0.0,
    });
    (origin, false)
}

/// What a copy of the open document's own material `listed` starts from, under its own name
/// or a free one; `None` for every other name.
///
/// # Errors
///
/// The sentence for a material that cannot be copied whole.
fn carried_origin(app: &WebApp, listed: &str) -> Result<Option<StoredCustomMaterial>, String> {
    let Some(open) = app.design.as_ref() else {
        return Ok(None);
    };
    let Some(embedded) = open.embedded_named(Some(listed)) else {
        return Ok(None);
    };
    let name = carried_copy_name(&embedded.native_name, |name| {
        app.custom_records
            .iter()
            .any(|stored| stored.record.name.eq_ignore_ascii_case(name))
    });
    let width = stone_width_mm(open.session.design.girdle_diameter_mm);
    let carried = carried_material(&name, &embedded.snapshot, width)?;
    let (pattern_json, zoning) = (
        carried.pattern.map(|(text, _)| text),
        carried.zoning.map(|(text, relative, _)| (text, relative)),
    );
    let zoning_relative = zoning.as_ref().is_some_and(|(_, relative)| *relative);
    Ok(Some(StoredCustomMaterial {
        version: STORED_CUSTOM_MATERIAL_VERSION,
        record: carried.record,
        pattern_json,
        zoning_json: zoning.map(|(text, _)| text),
        zoning_relative,
        updated_ms: 0.0,
    }))
}

/// "New/Edit Material..." in the Stone tab's Material Menu: opens the dialog on the design's
/// material ([`origin_of`]).
fn open(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    // The design's own material: the list stands on "Custom RI..." while that question is open.
    let listed = ctx
        .state
        .borrow()
        .design
        .as_ref()
        .and_then(|design| design.session.design.material.name.clone())
        .unwrap_or_default();
    let (origin, saved) = origin_of(ctx, &listed);
    let record = origin.as_ref().map(|origin| &origin.record);
    let mut form = prefill(record).form;
    if record.is_some() && !saved {
        // A built-in's color is its zones: no swatch stands for it.
        form.color_index = CUSTOM_KEEP_COLOR_INDEX;
    }
    let model = ui.global::<MaterialEditorModel>();
    let curves_model = ui.global::<PerAxisCurvesModel>();
    model.set_template_options(push::strings(template_labels()));
    model.set_templates_note(TEMPLATES_NOTE.into());
    model.set_template_index(0);
    model.set_confirm_open(false);
    model.set_picker_open(false);
    model.set_saving(false);
    push::push_form(&model, &form);
    dispersion::push_prefill(&model, &mut form);
    curves::push_prefill(&curves_model, &model, record);
    let kept_color = KeptColorFields::of(&form, KeptFrom::Saved);
    push::push_checks(
        &model,
        &form,
        record.filter(|_| saved),
        ui.global::<ColorPatternModel>().get_open(),
        kept_color.as_ref().map(|kept| kept.from),
    );
    let mut kept = KindTexts::default();
    kept.refilled(0, dispersion::kind_of(&model));
    for (curve, kind) in curves::shown_kinds(&curves_model).into_iter().enumerate() {
        kept.refilled(curve + 1, kind);
    }
    RUNTIME.with(|rt| {
        *rt.borrow_mut() = Some(Open {
            session: Rc::new(()),
            opened: form.clone(),
            form,
            origin,
            saved,
            listed,
            confirm: Confirm::None,
            saving: false,
            kept,
            left_at: [Vec::new(), Vec::new()],
            kept_color,
        });
    });
    model.set_open(true);
    pattern::push_section(ctx);
}

/// Closes the dialog and forgets its state (the picker's solve is cancelled).
fn close_dialog(ctx: &Ctx) {
    color::close();
    RUNTIME.with(|rt| *rt.borrow_mut() = None);
    if let Some(ui) = ctx.ui.upgrade() {
        let model = ui.global::<MaterialEditorModel>();
        model.set_open(false);
        model.set_confirm_open(false);
        model.set_picker_open(false);
        model.set_saving(false);
    }
    pattern::push_section(ctx);
}

/// Cancel, the close button, Escape or a backdrop click: asks Discard Changes? when the form
/// differs from the state the dialog opened on, else closes.
fn request_close(ctx: &Ctx) {
    let dirty =
        with_open(|open| EditorBaseline::of(&open.opened).is_dirty(&open.form)).unwrap_or(false);
    if !dirty {
        close_dialog(ctx);
        return;
    }
    let _ = with_open_mut(|open| open.confirm = Confirm::Discard);
    push_confirm(ctx);
}

/// Any field was edited: re-reads the form from the controls and refreshes the checks, the
/// Per-Axis Curves view and the Color Pattern buttons.
fn edited(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<MaterialEditorModel>();
    let curves_model = ui.global::<PerAxisCurvesModel>();
    let read = with_open(|open| {
        let saved = open.saved_origin().map(|origin| origin.record.clone());
        let kept = open.kept_color.as_ref().map(|kept| kept.from);
        (read_form(&model, &curves_model, open), saved, kept)
    });
    let Some((form, saved, kept)) = read else {
        return;
    };
    push::push_checks(
        &model,
        &form,
        saved.as_ref(),
        ui.global::<ColorPatternModel>().get_open(),
        kept,
    );
    curves::refresh(&curves_model, model.get_optical_character_index());
    let _ = with_open_mut(|open| open.form = form);
    pattern::push_renamed(ctx);
}

/// A preset template was picked: `apply_template` fills the optics fields, the Refractive
/// Index Curve and Per-Axis Curves sections go back to the Simple mode (a template proposes a
/// refractive index and a dispersion number, not a coefficient fit) and the form is pushed
/// back to the controls. Custom changes nothing and leaves both sections in their mode.
fn template_chosen(ctx: &Ctx, index: i32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<MaterialEditorModel>();
    let curves_model = ui.global::<PerAxisCurvesModel>();
    let pushed = with_open_mut(|open| {
        let found = apply_template(usize::try_from(index).unwrap_or(usize::MAX), &mut open.form);
        if found {
            // A template replaces both sections' Simple values, even when the numbers match.
            for left_at in &mut open.left_at {
                left_at.clear();
            }
            // A template brings its own color: the rows of an earlier pick go.
            let color_index = open.form.color_index;
            let _ = pick_swatch(&mut open.form, color_index, open.kept_color.as_ref());
        }
        (found, open.form.clone())
    });
    model.set_template_index(index);
    if let Some((found, form)) = pushed {
        if found {
            dispersion::reset_to_simple(&model);
            curves::reset_to_simple(&curves_model);
        }
        push::push_form(&model, &form);
        edited(ctx);
    }
}

/// A body-color swatch was picked. A preset replaces the rows an earlier pick stored; "Keep"
/// puts the kept color back whole, and without one the swatch stays where it was.
fn color_chosen(ctx: &Ctx, index: i32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let shown = with_open_mut(|open| {
        let _ = pick_swatch(&mut open.form, index, open.kept_color.as_ref());
        open.form.color_index
    });
    let Some(shown) = shown else {
        return;
    };
    ui.global::<MaterialEditorModel>().set_color_index(shown);
    edited(ctx);
}

/// Shows the confirmation card of the current confirmation state, or hides it.
fn push_confirm(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<MaterialEditorModel>();
    let card = with_open(|open| match &open.confirm {
        Confirm::None => None,
        Confirm::Delete { name } => Some((
            DELETE_TITLE.to_string(),
            delete_text(name),
            "Delete".to_string(),
            String::new(),
        )),
        Confirm::Overwrite { resolved, .. } => Some((
            OVERWRITE_TITLE.to_string(),
            overwrite_text(&resolved.record.name),
            "Overwrite".to_string(),
            String::new(),
        )),
        Confirm::Discard => Some((
            DISCARD_TITLE.to_string(),
            DISCARD_TEXT.to_string(),
            String::new(),
            "Discard".to_string(),
        )),
    })
    .flatten();
    match card {
        Some((heading, message, primary, secondary)) => {
            model.set_confirm_heading(heading.into());
            model.set_confirm_message(message.into());
            model.set_confirm_primary_label(primary.into());
            model.set_confirm_secondary_label(secondary.into());
            model.set_confirm_open(true);
        }
        None => model.set_confirm_open(false),
    }
}

/// Save (`apply` false) or Save & Apply (`apply` true): resolves the form and asks Overwrite
/// first when a stored custom material of that name exists, else writes at once.
fn request_save(ctx: &Ctx, apply: bool) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<MaterialEditorModel>();
    let curves_model = ui.global::<PerAxisCurvesModel>();
    if !model.get_can_save() {
        return;
    }
    let read = with_open(|open| {
        (!open.saving).then(|| {
            let source = open.source_record().cloned();
            (read_form(&model, &curves_model, open), source)
        })
    })
    .flatten();
    let Some((form, source)) = read else {
        return;
    };
    let _ = with_open_mut(|open| open.form = form.clone());
    let saving = without_unusable_gravity(&form);
    let resolved = match resolve_material_save(&saving, source.as_ref()) {
        Ok(resolved) => resolved,
        Err(sentence) => {
            let text = save_failed_text(form.name.trim(), &sentence);
            show_message(ctx, MessageKind::Error, &text);
            return;
        }
    };
    let exists = ctx
        .state
        .borrow()
        .custom_record(&resolved.record.name)
        .is_some();
    if exists {
        let _ = with_open_mut(|open| {
            open.confirm = Confirm::Overwrite {
                resolved: Box::new(resolved),
                apply,
            };
        });
        push_confirm(ctx);
    } else {
        save::write(ctx, resolved, apply);
    }
}

/// Delete: offered only for the stored custom material the dialog opened on under its own
/// name. Asks Delete Material first.
fn request_delete(ctx: &Ctx) {
    let name = with_open(|open| {
        open.saved_origin()
            .filter(|origin| !open.saving && open.names(&origin.record.name))
            .map(|origin| origin.record.name.clone())
    })
    .flatten();
    let Some(name) = name else {
        return;
    };
    let _ = with_open_mut(|open| open.confirm = Confirm::Delete { name });
    push_confirm(ctx);
}

/// The confirmation card's primary button: Delete, Overwrite, or (never shown on Discard) none.
fn confirm_primary(ctx: &Ctx) {
    let confirm = with_open_mut(|open| std::mem::replace(&mut open.confirm, Confirm::None));
    match confirm {
        Some(Confirm::Delete { name }) => {
            push_confirm(ctx);
            save::delete_material(ctx, &name);
        }
        Some(Confirm::Overwrite { resolved, apply }) => {
            push_confirm(ctx);
            save::write(ctx, *resolved, apply);
        }
        Some(Confirm::Discard) => close_dialog(ctx),
        None | Some(Confirm::None) => push_confirm(ctx),
    }
}

/// The confirmation card's secondary button: Discard, the only secondary action.
fn confirm_secondary(ctx: &Ctx) {
    let discard = with_open(|open| matches!(open.confirm, Confirm::Discard)).unwrap_or(false);
    if discard {
        close_dialog(ctx);
    }
}

/// The confirmation card's Cancel: back to the dialog, nothing changes.
fn confirm_cancel(ctx: &Ctx) {
    let _ = with_open_mut(|open| open.confirm = Confirm::None);
    push_confirm(ctx);
}

/// Registers the Gem Material Editor's callbacks.
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<MaterialEditorModel>();
    let c = ctx.clone();
    model.on_open_for_selection(move || open(&c));
    let c = ctx.clone();
    model.on_close_requested(move || request_close(&c));
    let c = ctx.clone();
    model.on_template_chosen(move |index| template_chosen(&c, index));
    let c = ctx.clone();
    model.on_edited(move || edited(&c));
    let c = ctx.clone();
    model.on_color_chosen(move |index| color_chosen(&c, index));
    let c = ctx.clone();
    model.on_save(move || request_save(&c, false));
    let c = ctx.clone();
    model.on_save_apply(move || request_save(&c, true));
    let c = ctx.clone();
    model.on_delete_requested(move || request_delete(&c));
    let c = ctx.clone();
    model.on_confirm_primary(move || confirm_primary(&c));
    let c = ctx.clone();
    model.on_confirm_secondary(move || confirm_secondary(&c));
    let c = ctx.clone();
    model.on_confirm_cancel(move || confirm_cancel(&c));
    dispersion::wire(ui, ctx);
    curves::wire(ui, ctx);
    color::wire(ui, ctx);
    pattern::wire(ui, ctx);
}
