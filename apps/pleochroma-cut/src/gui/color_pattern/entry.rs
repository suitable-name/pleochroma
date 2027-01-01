//! The material dialog's Color Pattern section: Add Pattern, Edit Pattern and Remove Pattern.

use crate::gui::messages::MessageKind;
use super::{
    context::{RebuiltMaterial, publish_material, stored_material},
    present,
    session::{Deps, HostSlot},
    store,
    wiring::{Opening, StoredForSession, open_session, read_for_session},
};
use crate::{
    EditorModel, MainWindow, ViewportModel, Zoning,
    bridge::render_thread::RenderContext,
    gui::{
        background::Lost,
        editor::native_io::ask_write_confirm,
        optics::{
            crystal_optics::gem_material_from_row,
            custom_materials::{
                self,
                transaction::{
                    DraftRevision, DraftWitness, remove_saved_pattern, write_saved_pattern,
                },
            },
            draft_session::DraftSession,
        },
        render::stone_width::shown_width,
        rough_colour::{material_zones::tell_zone_problems, store::StoredZoning},
        show_toast, vault_desk,
    },
};
use pleochroma::optics::materials::{GemMaterial, variants::TensorRank};
use pleochroma_cut_core::material::{
    absorption_bands_from_json,
    pattern::{ColorPattern, allowed_rank},
};
use pleochroma_editor::{
    color_pattern::{
        records::{pattern_from_zones, uniform_pattern_from_bands},
        section::{NEEDS_COLOR_SENTENCE, SAVE_FIRST_SENTENCE, SectionButton},
        stone::takes_two_colors,
    },
    lch_color::shown_stone_width_mm,
};
use pleochroma_vault::{db::sqlite::Database, model::material::CustomMaterialRow};
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
};

const REOPEN_SENTENCE: &str = "Reopen the material editor before changing its pattern";
const CHANGED_SENTENCE: &str = "The material editor changed. Reopen its color pattern.";

/// The box a material port answers through, on the window thread.
pub(super) type PatternAnswer = Box<dyn FnOnce(&MainWindow, Result<bool, String>)>;

/// The port that stores a pattern with the material: it answers at once for a refusal, else
/// when the library has written. The box is dropped unanswered when the main window is gone.
pub(super) type MaterialPatternApply = dyn Fn(&ColorPattern, PatternAnswer);

/// Pattern operations in the material dialog belong to its saved source.
fn selected_name(ui: &MainWindow) -> Option<String> {
    let model = ui.global::<ViewportModel>();
    // While a save or delete runs the drafts are away, so the pattern buttons do nothing.
    (model.get_material_editor_open()
        && !model.get_material_saving()
        && model.get_material_name_matches_source()
        && model.get_material_draft_error().is_empty())
    .then(|| model.get_material_draft_source().to_string())
}

/// The width of the stone on the picture in millimeters (the default width when it is not set).
pub(super) fn stone_width_mm(render_ctx: &Mutex<RenderContext>) -> f64 {
    shown_stone_width_mm(shown_width(render_ctx))
}

/// A message of the material dialog's section, which is part of the main window.
fn tell_dialog(ui: &MainWindow, text: &str, kind: MessageKind) {
    show_toast(ui, text, kind);
}

/// Everything the editor needs from the library, read in one job.
struct StoredForOpening {
    draft: DraftRevision,
    row: CustomMaterialRow,
    pattern: ColorPattern,
    import_note: Option<String>,
    stored: StoredForSession,
}

/// A second draft on the revision the material dialog displayed (`held`).
fn held_draft(
    db: &Database,
    held: Option<&DraftWitness>,
    name: &str,
) -> Result<DraftRevision, String> {
    let held = held.ok_or_else(|| REOPEN_SENTENCE.to_owned())?;
    DraftRevision::capture_like(db, name, held).map_err(|error| format!("{error:#}"))
}

/// What the editor opens on for `name`, or the sentence for why it cannot open.
fn read_for_opening(
    db: &Database,
    held: Option<&DraftWitness>,
    name: &str,
    adding: bool,
    width: f64,
) -> Result<StoredForOpening, String> {
    let draft = held_draft(db, held, name)?;
    let button = if adding {
        SectionButton::Add
    } else {
        SectionButton::Edit
    };
    let section = present::read_section(db, name);
    // A button the section does not offer refuses too: a stored pattern is never seeded over.
    if let Some(sentence) = present::refusal(&section, name, button) {
        return Err(sentence.to_owned());
    }
    let present::StoredSection {
        row,
        pattern,
        zoning,
    } = section;
    let row = row.ok_or_else(|| SAVE_FIRST_SENTENCE.to_owned())?;
    let (pattern, import_note) = if adding {
        (seeded_pattern(&row, width)?, None)
    } else {
        stored_pattern(pattern, zoning, width)?
    };
    let stored = read_for_session(db, &row.name);
    Ok(StoredForOpening {
        draft,
        row,
        pattern,
        import_note,
        stored,
    })
}

/// The uniform pattern "Add Pattern" starts from: the material's own color.
fn seeded_pattern(row: &CustomMaterialRow, width: f64) -> Result<ColorPattern, String> {
    let bands = row
        .absorption_bands_json
        .as_deref()
        .and_then(absorption_bands_from_json)
        .filter(|bands| !bands.is_empty())
        .ok_or_else(|| NEEDS_COLOR_SENTENCE.to_owned())?;
    Ok(uniform_pattern_from_bands(bands, width))
}

/// The pattern "Edit Pattern" opens, with where it came from when it was not stored as one.
fn stored_pattern(
    pattern: Option<Result<ColorPattern, String>>,
    zoning: Option<StoredZoning>,
    width: f64,
) -> Result<(ColorPattern, Option<String>), String> {
    if let Some(pattern) = pattern {
        return Ok((pattern?, None));
    }
    let Some(stored) = zoning else {
        return Err("This material has no pattern to edit.".to_owned());
    };
    Ok((
        pattern_from_zones(&stored.zoning, stored.relative_to_stone, width),
        Some("This material stores these zones without a color pattern.".to_owned()),
    ))
}

/// What the landing of a stored pattern needs to know of it.
struct PatternWrite {
    name: String,
    original: DraftWitness,
    bands_json: Option<String>,
}

/// What the job that stores a pattern takes to the library.
struct PatternJob {
    draft: DraftRevision,
    name: String,
    records: store::PatternRecords,
}

/// What the job brings back: the draft, and the material and the section as they read after
/// the write.
type Written = (
    DraftRevision,
    Result<(Option<RebuiltMaterial>, present::StoredSection), String>,
);

fn take_draft(cell: &RefCell<Option<DraftRevision>>) -> Result<DraftRevision, String> {
    cell.borrow_mut()
        .take()
        .ok_or_else(|| CHANGED_SENTENCE.to_owned())
}

fn put_back(cell: &RefCell<Option<DraftRevision>>, draft: DraftRevision) {
    *cell.borrow_mut() = Some(draft);
}

/// The rows `pattern` is stored as, or why the material `name` does not take it.
fn checked_records(
    ui: &MainWindow,
    render_ctx: &Mutex<RenderContext>,
    name: &str,
    pattern: &ColorPattern,
    (host, host_rank): (&GemMaterial, TensorRank),
) -> Result<store::PatternRecords, String> {
    if selected_name(ui).is_none_or(|selected| !selected.eq_ignore_ascii_case(name)) {
        return Err(CHANGED_SENTENCE.to_owned());
    }
    store::ensure_host_accepts(name, pattern, host, host_rank)
        .map_err(|error| format!("{error:#}"))?;
    records_now(render_ctx, name, pattern).map(|(records, _)| records)
}

/// The rows `pattern` is stored as at the stone width of now, and that width.
fn records_now(
    render_ctx: &Mutex<RenderContext>,
    name: &str,
    pattern: &ColorPattern,
) -> Result<(store::PatternRecords, f64), String> {
    let width = stone_width_mm(render_ctx);
    store::pattern_records(name, pattern, width)
        .map(|records| (records, width))
        .map_err(|error| format!("{error:#}"))
}

fn material_apply(
    ui: &MainWindow,
    deps: &Deps,
    draft: DraftRevision,
    (name, host, host_rank): (String, GemMaterial, TensorRank),
) -> Rc<MaterialPatternApply> {
    let deps = deps.clone();
    let ui = ui.as_weak();
    let cell = Rc::new(RefCell::new(Some(draft)));
    Rc::new(move |pattern: &ColorPattern, answer: PatternAnswer| {
        let Some(ui) = ui.upgrade() else {
            return;
        };
        let checked = checked_records(&ui, &deps.render_ctx, &name, pattern, (&host, host_rank))
            .and_then(|records| Ok((records, take_draft(&cell)?)));
        let (records, draft) = match checked {
            Ok(checked) => checked,
            Err(sentence) => {
                answer(&ui, Err(sentence));
                return;
            }
        };
        let job = PatternJob {
            draft,
            name: name.clone(),
            records,
        };
        write_over_desk(&ui, &deps, &cell, job, answer);
    })
}

/// Stores the pattern off the window thread and answers when it is done.
fn write_over_desk(
    ui: &MainWindow,
    deps: &Deps,
    cell: &Rc<RefCell<Option<DraftRevision>>>,
    job: PatternJob,
    answer: PatternAnswer,
) {
    let PatternJob {
        mut draft,
        name,
        records,
    } = job;
    let asked = PatternWrite {
        name: name.clone(),
        original: draft.witness(),
        bands_json: records.bands_json.clone(),
    };
    let deps = deps.clone();
    let cell = Rc::clone(cell);
    vault_desk::write(
        ui,
        move |vault| {
            vault.write(|db| {
                let store::PatternRecords {
                    pattern,
                    zoning,
                    bands_json,
                } = records;
                let written =
                    write_saved_pattern(&mut draft, db, pattern, zoning, bands_json.as_deref())
                        .map(|()| {
                            let material = stored_material(db, &name);
                            (material, present::read_section(db, &name))
                        })
                        .map_err(|error| format!("{error:#}"));
                (draft, written)
            })
        },
        move |ui, landed| {
            let outcome = land_pattern_write(ui, &deps, &cell, &asked, landed);
            answer(ui, outcome);
        },
    );
}

/// Takes a stored pattern into the open dialog and the render. A loss took the draft with it.
fn land_pattern_write(
    ui: &MainWindow,
    deps: &Deps,
    cell: &RefCell<Option<DraftRevision>>,
    asked: &PatternWrite,
    landed: Result<Written, Lost>,
) -> Result<bool, String> {
    let (draft, written) =
        landed.map_err(|lost| lost.sentence("The color pattern could not be saved"))?;
    let (material, section) = match written {
        Ok(read) => read,
        Err(error) => {
            put_back(cell, draft);
            return Err(error);
        }
    };
    custom_materials::accept_pattern_revision(
        ui,
        &deps.drafts,
        &asked.original,
        &draft,
        Some(asked.bands_json.as_deref().unwrap_or("")),
    );
    put_back(cell, draft);
    if let Some(material) = material {
        publish_material(&deps.render_ctx, material);
        ui.global::<EditorModel>().invoke_resync_render_material();
        tell_zone_problems(ui, &deps.render_ctx);
    }
    crate::gui::material_reference::materials_changed();
    refresh_open_dialog(ui, &deps.render_ctx, &asked.name, &section);
    Ok(true)
}

/// Refreshes the pattern panel of the material dialog after a write of `name`. A dialog that was
/// closed meanwhile is left as it is: it reads the library when it opens.
fn refresh_open_dialog(
    ui: &MainWindow,
    render_ctx: &Mutex<RenderContext>,
    name: &str,
    section: &present::StoredSection,
) {
    if ui.global::<ViewportModel>().get_material_editor_open() {
        custom_materials::refresh_draft_pattern(ui, name, section, render_ctx);
    }
}

/// Opens the editor for the dialog's selected material: the library is read first.
fn open_for_selected(ui: &MainWindow, deps: &Deps, adding: bool) {
    let zoning = ui.global::<Zoning>();
    if zoning.get_pattern_opening() {
        return;
    }
    let Some(name) = selected_name(ui) else {
        return;
    };
    let width = stone_width_mm(&deps.render_ctx);
    let held = custom_materials::pattern_witness(&deps.drafts, &name);
    zoning.set_pattern_opening(true);
    let asked = name.clone();
    let deps = deps.clone();
    vault_desk::write(
        ui,
        // A write job: capturing a draft binds a write connection.
        move |vault| {
            vault.write(|db| read_for_opening(db, held.as_ref(), &asked, adding, width))
        },
        move |ui, answer| {
            ui.global::<Zoning>().set_pattern_opening(false);
            land_opening(ui, &deps, &name, width, answer);
        },
    );
}

/// Opens the editor on what the library answered, unless another material is selected.
fn land_opening(
    ui: &MainWindow,
    deps: &Deps,
    name: &str,
    width: f64,
    answer: Result<Result<StoredForOpening, String>, Lost>,
) {
    let found = match answer {
        Ok(Ok(found)) => found,
        Ok(Err(sentence)) => {
            tell_dialog(ui, &sentence, MessageKind::Warning);
            return;
        }
        Err(lost) => {
            let text = lost.sentence("The color pattern could not be opened");
            tell_dialog(ui, &text, MessageKind::Error);
            return;
        }
    };
    if selected_name(ui).is_none_or(|selected| !selected.eq_ignore_ascii_case(name)) {
        return;
    }
    let StoredForOpening {
        draft,
        row,
        pattern,
        import_note,
        stored,
    } = found;
    let material = gem_material_from_row(&row);
    let allowed = takes_two_colors(&material);
    let base_material = RenderContext::lock(&deps.render_ctx)
        .custom_materials
        .iter()
        .find(|candidate| candidate.name.eq_ignore_ascii_case(name))
        .cloned()
        .unwrap_or(material);
    let host_rank = allowed_rank(&base_material, allowed);
    let apply = material_apply(
        ui,
        deps,
        draft,
        (row.name.clone(), base_material.clone(), host_rank),
    );
    let opening = Opening {
        material_name: row.name,
        stone_apply: None,
        still_there: None,
        material_apply: Some(apply),
        targets_design: false,
        pattern,
        note: import_note,
        stone_width_mm: width,
        base_material,
        two_colors_allowed: allowed,
        own: None,
        stored,
    };
    open_session(ui, deps, opening);
}

/// Why a removal is not asked about.
#[derive(Debug)]
enum NoRemoval {
    /// The section does not offer it.
    Refused(&'static str),
    /// The draft could not be taken.
    Failed(String),
}

fn read_for_removal(
    db: &Database,
    held: Option<&DraftWitness>,
    name: &str,
) -> Result<DraftRevision, NoRemoval> {
    let section = present::read_section(db, name);
    if let Some(sentence) = present::refusal(&section, name, SectionButton::Remove) {
        return Err(NoRemoval::Refused(sentence));
    }
    held_draft(db, held, name).map_err(NoRemoval::Failed)
}

/// "Remove Pattern": reads what the question needs, then asks.
fn ask_removal(ui: &MainWindow, deps: &Deps) {
    let zoning = ui.global::<Zoning>();
    if zoning.get_pattern_opening() {
        return;
    }
    let Some(name) = selected_name(ui) else {
        return;
    };
    let held = custom_materials::pattern_witness(&deps.drafts, &name);
    zoning.set_pattern_opening(true);
    let asked = name.clone();
    let deps = deps.clone();
    vault_desk::write(
        ui,
        move |vault| vault.write(|db| read_for_removal(db, held.as_ref(), &asked)),
        move |ui, answer| {
            ui.global::<Zoning>().set_pattern_opening(false);
            land_removal(ui, &deps, name, answer);
        },
    );
}

fn land_removal(
    ui: &MainWindow,
    deps: &Deps,
    name: String,
    answer: Result<Result<DraftRevision, NoRemoval>, Lost>,
) {
    let draft = match answer {
        Ok(Ok(draft)) => draft,
        Ok(Err(NoRemoval::Refused(sentence))) => {
            tell_dialog(ui, sentence, MessageKind::Warning);
            return;
        }
        Ok(Err(NoRemoval::Failed(error))) => {
            tell_dialog(ui, &error, MessageKind::Error);
            return;
        }
        Err(lost) => {
            let text = lost.sentence("The color pattern could not be removed");
            tell_dialog(ui, &text, MessageKind::Error);
            return;
        }
    };
    if selected_name(ui).is_none_or(|selected| !selected.eq_ignore_ascii_case(&name)) {
        return;
    }
    let message =
        format!("Remove the color pattern of '{name}'? The material keeps its base color.");
    let deps = deps.clone();
    ask_write_confirm(
        ui,
        "Remove Color Pattern",
        message,
        "Remove",
        None,
        move |ui| remove_confirmed(ui, &deps, name, draft),
    );
}

/// What the removal job brings back: the draft, the band column it wrote, and the material and
/// the section as they read after the write.
type Removed = (
    DraftRevision,
    Result<(Option<String>, Option<RebuiltMaterial>, present::StoredSection), String>,
);

/// Removes the stored pattern of `name` after the cutter confirmed.
fn remove_confirmed(ui: &MainWindow, deps: &Deps, name: String, mut draft: DraftRevision) {
    if selected_name(ui).is_none_or(|selected| !selected.eq_ignore_ascii_case(&name)) {
        tell_dialog(ui, CHANGED_SENTENCE, MessageKind::Error);
        return;
    }
    let original = draft.witness();
    let asked = name.clone();
    let deps = deps.clone();
    ui.global::<Zoning>().set_pattern_opening(true);
    vault_desk::write(
        ui,
        move |vault| {
            vault.write(|db| {
                let removed = remove_saved_pattern(&mut draft, db)
                    .map(|column| {
                        let material = stored_material(db, &asked);
                        (column, material, present::read_section(db, &asked))
                    })
                    .map_err(|error| format!("{error:#}"));
                (draft, removed)
            })
        },
        move |ui, landed| {
            ui.global::<Zoning>().set_pattern_opening(false);
            land_removed(ui, &deps, &name, &original, landed);
        },
    );
}

fn land_removed(
    ui: &MainWindow,
    deps: &Deps,
    name: &str,
    original: &DraftWitness,
    landed: Result<Removed, Lost>,
) {
    let (draft, removed) = match landed {
        Ok(landed) => landed,
        Err(lost) => {
            let text = lost.sentence("The color pattern could not be removed");
            tell_dialog(ui, &text, MessageKind::Error);
            return;
        }
    };
    let (column, material, section) = match removed {
        Ok(removed) => removed,
        Err(error) => {
            tell_dialog(ui, &error, MessageKind::Error);
            return;
        }
    };
    // The open dialog takes the base color over, so its next Save does not write the old rows.
    custom_materials::accept_pattern_revision(
        ui,
        &deps.drafts,
        original,
        &draft,
        column.as_deref(),
    );
    if let Some(material) = material {
        publish_material(&deps.render_ctx, material);
        ui.global::<EditorModel>().invoke_resync_render_material();
        tell_zone_problems(ui, &deps.render_ctx);
    }
    crate::gui::material_reference::materials_changed();
    refresh_open_dialog(ui, &deps.render_ctx, name, &section);
    tell_dialog(
        ui,
        &format!("Removed the color pattern of '{name}'."),
        MessageKind::Success,
    );
}

/// Wires the section's three buttons and remembers the vault and render context the editor saves
/// into.
pub fn setup_pattern_callbacks(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    db: &Arc<Mutex<Database>>,
    drafts: &DraftSession,
) {
    let deps = Deps {
        db: Arc::clone(db),
        render_ctx: Arc::clone(render_ctx),
        drafts: drafts.clone(),
    };
    // The stone's Color Pattern button (`open_stone_pattern`) opens the editor with these too.
    HostSlot::of(drafts).set_handles(deps.handles());
    let zoning = ui.global::<Zoning>();
    let weak = ui.as_weak();
    let add_deps = deps.clone();
    zoning.on_add_pattern(move || {
        if let Some(ui) = weak.upgrade() {
            open_for_selected(&ui, &add_deps, true);
        }
    });
    let weak = ui.as_weak();
    let edit_deps = deps.clone();
    zoning.on_edit_pattern(move || {
        if let Some(ui) = weak.upgrade() {
            open_for_selected(&ui, &edit_deps, false);
        }
    });
    let weak = ui.as_weak();
    zoning.on_remove_pattern(move || {
        if let Some(ui) = weak.upgrade() {
            ask_removal(&ui, &deps);
        }
    });
}

#[cfg(test)]
mod tests;
