//! A metadata dialog owns its original record and a private draft until a checked save succeeds.

use crate::gui::messages::MessageKind;
use super::target::{CommittedDetail, local_revision};
use crate::{
    EditorModel, LibraryModel, MainWindow, MetadataDraft, MetadataField,
    bridge::library::source::LibrarySource,
    gui::{
        background::Lost,
        library::{
            local::{refuse_row_action, refresh_after_library_change},
            own_writes,
            row_write::{self, LIBRARY_REPLACED, OutOfDate, RowRevision},
        },
        show_toast, vault_desk,
        vault_write::VaultIdentity,
    },
};
use anyhow::{Context, Result, bail, ensure};
use pleochroma_editor::loading::eval_number;
use pleochroma_vault::{
    db::sqlite::{Database, OwnWrites},
    model::{
        facets::parse_facets_count,
        metadata_patch::{FieldEdit, MetadataPatch},
    },
};
use rusqlite::{Connection, types::Value};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex, PoisonError},
};

/// The columns the dialog edits, with their declared types and the dialog's label of each, as a
/// message names the field.
const FIELDS: [(&str, &str, &str); 8] = [
    ("designer_info", "TEXT", "Designer"),
    ("shape", "TEXT", "Shape"),
    ("facets_count", "TEXT", "Facet Count"),
    ("lw_ratio", "REAL", "L/W Ratio"),
    ("hw_ratio", "REAL", "H/W Ratio"),
    ("cw_ratio", "REAL", "C/W Ratio"),
    ("pw_ratio", "REAL", "P/W Ratio"),
    ("volume", "REAL", "Volume"),
];

struct DraftOrigin {
    target: CommittedDetail,
    vault: Arc<VaultIdentity>,
    row: RowRevision,
    fields: [Value; FIELDS.len()],
}

impl DraftOrigin {
    fn capture(db: &Database, target: CommittedDetail) -> Result<Self> {
        let writer = row_write::bind(db)?;
        writer.read(db, |conn| {
            let id = target.request.entry_id;
            let row = RowRevision::read(conn, id)?.context(OutOfDate::Gone)?;
            if target.revision != local_revision(row.updated_at).as_str()
                || target.url != row.url.as_str()
            {
                bail!(OutOfDate::Changed);
            }
            let fields = conn.query_row(
                "SELECT designer_info, shape, facets_count, lw_ratio, hw_ratio, cw_ratio, pw_ratio, volume
                 FROM diagram_details WHERE entry_id = ?1",
                [id],
                |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?]),
            )?;
            Ok(Self { target, vault: writer.identity(), row, fields })
        })
    }

    fn seed_dialog(&self, ui: &MainWindow) {
        let model = ui.global::<LibraryModel>();
        let mut detail = model.get_current_detail();
        detail.title = self.row.title.as_str().into();
        detail.designer = exact_text(&self.fields[0]).into();
        detail.shape = exact_text(&self.fields[1]).into();
        detail.facets = exact_text(&self.fields[2]).into();
        detail.lw_ratio = exact_text(&self.fields[3]).into();
        detail.hw_ratio = exact_text(&self.fields[4]).into();
        detail.cw_ratio = exact_text(&self.fields[5]).into();
        detail.pw_ratio = exact_text(&self.fields[6]).into();
        detail.volume = exact_text(&self.fields[7]).into();
        model.set_metadata_editor_seed(detail);
        let mut shapes = vec![SharedString::from("Unclassified")];
        shapes.extend(model.get_shape_picker_options().iter());
        let selected = if self.fields[1] == Value::Null {
            0
        } else {
            model
                .get_shape_picker_current_index()
                .checked_add(1)
                .filter(|index| *index > 0)
                .unwrap_or(-1)
        };
        model.set_metadata_editor_shapes(ModelRc::new(VecModel::from(shapes)));
        model.set_metadata_editor_shape_index(selected);
    }
}

fn exact_text(value: &Value) -> String {
    match value {
        Value::Text(value) => value.clone(),
        Value::Integer(value) => value.to_string(),
        Value::Real(value) => value.to_string(),
        Value::Null | Value::Blob(_) => String::new(),
    }
}

/// What a typed text does with a stored text: the seeded text keeps it, a blank one clears it.
fn text_edit(original: &Value, raw: &str) -> FieldEdit<String> {
    if raw == exact_text(original) {
        return FieldEdit::Keep;
    }
    let raw = raw.trim();
    if raw.is_empty() {
        FieldEdit::Clear
    } else {
        FieldEdit::Set(raw.to_owned())
    }
}

/// [`text_edit`] for a number, which must be finite and positive.
fn number_edit(original: &Value, raw: &str, label: &str) -> Result<FieldEdit<f64>> {
    Ok(match text_edit(original, raw) {
        FieldEdit::Keep => FieldEdit::Keep,
        FieldEdit::Clear => FieldEdit::Clear,
        FieldEdit::Set(text) => {
            let value = eval_number(&text, None)
                .ok()
                .filter(|value| value.is_finite() && *value > 0.0)
                .with_context(|| format!("{label}: enter a positive number."))?;
            FieldEdit::Set(value)
        }
    })
}

/// Why `typed` cannot be saved in `field`; `None` when it can. `stored` is the text the dialog
/// opened with: an untouched field is always fine.
fn field_problem(field: MetadataField, typed: &str, stored: &str) -> Option<String> {
    if typed == stored {
        return None;
    }
    // The column of a number field in [`FIELDS`].
    let at = match field {
        MetadataField::Title => {
            return typed
                .trim()
                .is_empty()
                .then(|| "Enter a title.".to_owned());
        }
        MetadataField::Designer | MetadataField::Shape => return None,
        MetadataField::Facets => return facets_problem(typed),
        MetadataField::LwRatio => 3,
        MetadataField::HwRatio => 4,
        MetadataField::CwRatio => 5,
        MetadataField::PwRatio => 6,
        MetadataField::Volume => 7,
    };
    number_edit(&Value::Text(stored.to_owned()), typed, FIELDS[at].2)
        .err()
        .map(|error| error.to_string())
}

/// A blank facet count clears it; any other text needs a facet number. A girdle part that is
/// no number (`45+R`) is fine.
fn facets_problem(typed: &str) -> Option<String> {
    let text = typed.trim();
    if text.is_empty() {
        return None;
    }
    let (facets, girdle) = parse_facets_count(Some(text));
    let readable = facets.is_some_and(|n| n >= 0) && girdle.is_none_or(|n| n >= 0);
    (!readable).then(|| "Facet Count: enter a number, for example 57 or 57+8.".to_owned())
}

/// The first reason a field of `typed` cannot be saved over `original`, the title first.
fn first_problem(original: &DraftOrigin, typed: &MetadataDraft) -> Option<String> {
    let stored = |at: usize| exact_text(&original.fields[at]);
    [
        (
            MetadataField::Title,
            &typed.title,
            original.row.title.clone(),
        ),
        (MetadataField::Designer, &typed.designer, stored(0)),
        (MetadataField::Shape, &typed.shape, stored(1)),
        (MetadataField::Facets, &typed.facets, stored(2)),
        (MetadataField::LwRatio, &typed.lw_ratio, stored(3)),
        (MetadataField::HwRatio, &typed.hw_ratio, stored(4)),
        (MetadataField::CwRatio, &typed.cw_ratio, stored(5)),
        (MetadataField::PwRatio, &typed.pw_ratio, stored(6)),
        (MetadataField::Volume, &typed.volume, stored(7)),
    ]
    .into_iter()
    .find_map(|(field, text, stored)| field_problem(field, text, &stored))
}

/// The patch of the dialog's texts over the row `original` was opened on; the texts are read
/// in the order of [`FIELDS`].
fn build_patch(original: &DraftOrigin, typed: &MetadataDraft) -> Result<MetadataPatch> {
    if let Some(problem) = first_problem(original, typed) {
        bail!(problem);
    }
    let raw = typed.title.as_str();
    let trimmed = raw.trim();
    let title = (raw != original.row.title && trimmed != original.row.title)
        .then(|| trimmed.to_owned());
    let number = |index: usize, raw: &str| number_edit(&original.fields[index], raw, FIELDS[index].2);
    Ok(MetadataPatch {
        title,
        designer_info: text_edit(&original.fields[0], &typed.designer),
        shape: text_edit(&original.fields[1], &typed.shape),
        facets_count: text_edit(&original.fields[2], &typed.facets),
        lw_ratio: number(3, &typed.lw_ratio)?,
        hw_ratio: number(4, &typed.hw_ratio)?,
        cw_ratio: number(5, &typed.cw_ratio)?,
        pw_ratio: number(6, &typed.pw_ratio)?,
        volume: number(7, &typed.volume)?,
        ..MetadataPatch::default()
    })
}

/// Writes `patch` over the row `row`, inside the guards of a checked edit; `None` when the
/// patch names nothing.
fn apply_patch(
    conn: &Connection,
    row: &RowRevision,
    patch: &MetadataPatch,
) -> Result<Option<RowRevision>> {
    row_write::check_entry_schema(conn)?;
    let mut columns = vec![("entry_id", "INTEGER")];
    columns.extend(FIELDS.map(|(column, affinity, _)| (column, affinity)));
    columns.extend([
        ("designer", "TEXT"),
        ("source_citation", "TEXT"),
        ("facets", "INTEGER"),
        ("girdle_facets", "INTEGER"),
    ]);
    row_write::check_columns(conn, "diagram_details", &columns)?;
    row.require(conn)?;
    let changed = Database::apply_metadata_patch(conn, row.id, patch)?;
    if changed.is_empty() {
        return Ok(None);
    }
    RowRevision::read(conn, row.id)
}

/// What the dialog does with its draft once a checked write answers.
#[derive(Debug, PartialEq, Eq)]
enum DraftOutcome {
    /// The write was acknowledged: the draft is spent.
    Close,
    /// The write was refused (conflict, schema, I/O): the dialog stays open with the typed text
    /// so nothing the cutter entered is discarded.
    KeepOpen,
}

const fn draft_outcome<T>(result: &std::result::Result<T, String>) -> DraftOutcome {
    if result.is_ok() {
        DraftOutcome::Close
    } else {
        DraftOutcome::KeepOpen
    }
}

#[derive(Clone)]
struct MetadataContext {
    db: Arc<Mutex<Database>>,
    source: Arc<Mutex<LibrarySource>>,
}

/// Writes the dialog's `patch` over the row `draft` was opened on, and records it as this
/// window's own write: metadata never changes the design the row holds.
fn write_patch(
    db: &Database,
    draft: &DraftOrigin,
    patch: MetadataPatch,
) -> Result<Option<RowRevision>> {
    let mut writer = row_write::bind(db)?;
    ensure!(writer.identity() == draft.vault, LIBRARY_REPLACED);
    let written = writer.write(db, move |conn| apply_patch(conn, &draft.row, &patch))?;
    if let Some(after) = &written {
        own_writes::note(db, &draft.row, after);
    }
    Ok(written)
}

pub fn setup_save_metadata_callback(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
) {
    let context = MetadataContext {
        db: Arc::clone(db),
        source: Arc::clone(source),
    };
    let origin = Rc::new(RefCell::new(None));
    wire_metadata_open(ui, context.clone(), Rc::clone(&origin), read_metadata_draft);
    ui.global::<LibraryModel>()
        .on_metadata_problem(|field, typed, stored| {
            field_problem(field, &typed, &stored)
                .unwrap_or_default()
                .into()
        });
    let weak = ui.as_weak();
    ui.global::<LibraryModel>()
        .on_save_metadata(move |typed| {
            let Some(ui) = weak.upgrade() else { return };
            let model = ui.global::<LibraryModel>();
            if !model.get_metadata_editor_open() || model.get_metadata_editor_busy() {
                return;
            }
            if let Some(draft) = origin.borrow().as_ref() {
                context.submit(&ui, Arc::clone(draft), &typed);
            }
        });
}

type DraftSlot = Rc<RefCell<Option<Arc<DraftOrigin>>>>;

/// Takes the committed detail when Edit metadata is pressed and hands its read to the desk.
fn wire_metadata_open(
    ui: &MainWindow,
    context: MetadataContext,
    origin: DraftSlot,
    read: impl Fn(&MainWindow, MetadataContext, DraftSlot, CommittedDetail) + 'static,
) {
    let weak = ui.as_weak();
    ui.global::<LibraryModel>()
        .on_open_metadata_editor(move || {
            let Some(ui) = weak.upgrade() else { return };
            let model = ui.global::<LibraryModel>();
            if model.get_metadata_editor_open()
                || model.get_metadata_editor_opening()
                || context.is_remote()
            {
                return;
            }
            let Some(target) = CommittedDetail::capture(&ui) else {
                return;
            };
            if let Err(error) = vault_desk::expected_identity() {
                show_toast(&ui, &format!("Could not open metadata: {error}"), MessageKind::Error);
                return;
            }
            model.set_metadata_editor_opening(true);
            read(&ui, context.clone(), Rc::clone(&origin), target);
        });
}

fn read_metadata_draft(
    ui: &MainWindow,
    context: MetadataContext,
    origin: DraftSlot,
    target: CommittedDetail,
) {
    let asked = target.clone();
    vault_desk::write(
        ui,
        move |vault| vault.write(|db| DraftOrigin::capture(db, target)),
        move |ui: &MainWindow, answer| land_draft(ui, &context, &origin, &asked, answer),
    );
}

/// Opens the dialog on the row that was read, while it is still the design on screen.
fn land_draft(
    ui: &MainWindow,
    context: &MetadataContext,
    origin: &RefCell<Option<Arc<DraftOrigin>>>,
    asked: &CommittedDetail,
    answer: Result<Result<DraftOrigin>, Lost>,
) {
    let model = ui.global::<LibraryModel>();
    model.set_metadata_editor_opening(false);
    let draft = match answer {
        Ok(Ok(draft)) => draft,
        Ok(Err(error)) => {
            if error.is::<OutOfDate>() {
                if asked.is_current(ui) {
                    refuse_row_action(
                        ui,
                        &context.db,
                        &context.source,
                        asked.request.source_epoch(),
                        asked.request.entry_id,
                        "The metadata could not be read",
                        &error,
                    );
                }
            } else {
                show_toast(ui, &error.to_string(), MessageKind::Error);
            }
            return;
        }
        Err(lost) => {
            show_toast(
                ui,
                &lost.sentence("The metadata could not be read"),
                MessageKind::Error,
            );
            return;
        }
    };
    if vault_desk::expected_identity().ok().as_ref() != Some(&draft.vault) {
        show_toast(ui, LIBRARY_REPLACED, MessageKind::Error);
        return;
    }
    if !draft.target.is_current(ui) {
        return;
    }
    draft.seed_dialog(ui);
    origin.replace(Some(Arc::new(draft)));
    model.set_metadata_editor_open(true);
}

/// Ends the busy state, closes the dialog after a write that was acknowledged and says how it
/// went. Gives the written row back.
fn show_save(
    ui: &MainWindow,
    answer: std::result::Result<std::result::Result<(Option<RowRevision>, OwnWrites), String>, Lost>,
) -> Option<(RowRevision, OwnWrites)> {
    let model = ui.global::<LibraryModel>();
    model.set_metadata_editor_busy(false);
    let result = match answer {
        Ok(result) => result.map_err(|error| format!("Metadata update failed: {error}")),
        Err(lost) => Err(lost.sentence("The metadata could not be saved")),
    };
    if draft_outcome(&result) == DraftOutcome::Close {
        model.set_metadata_editor_open(false);
    }
    match result {
        Ok((Some(row), journal)) => {
            show_toast(ui, "Metadata updated.", MessageKind::Success);
            Some((row, journal))
        }
        Ok((None, _)) => None,
        Err(message) => {
            show_toast(ui, &message, MessageKind::Error);
            None
        }
    }
}

impl MetadataContext {
    fn is_remote(&self) -> bool {
        self.source
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_remote()
    }

    fn submit(&self, ui: &MainWindow, draft: Arc<DraftOrigin>, typed: &MetadataDraft) {
        if self.is_remote() || !draft.target.is_current(ui) {
            show_toast(
                ui,
                "The selected design changed. Reopen the metadata editor to save to the current design.",
                MessageKind::Error,
            );
            return;
        }
        let patch = match build_patch(&draft, typed) {
            Ok(patch) => patch,
            Err(error) => {
                show_toast(ui, &error.to_string(), MessageKind::Error);
                return;
            }
        };
        ui.global::<LibraryModel>().set_metadata_editor_busy(true);
        let context = self.clone();
        let job_draft = Arc::clone(&draft);
        let pending = crate::gui::editor::native_io::pending_catalogue_edit(draft.row.id, &draft.vault);
        vault_desk::write(
            ui,
            move |vault| {
                vault.write(|db| {
                    write_patch(db, &job_draft, patch)
                        .map(|row| (row, db.own_writes()))
                        .map_err(|error| error.to_string())
                })
            },
            move |ui: &MainWindow, answer| {
                context.finish(ui, &draft, answer);
                drop(pending);
            },
        );
    }

    fn finish(
        &self,
        ui: &MainWindow,
        draft: &DraftOrigin,
        answer: std::result::Result<
            std::result::Result<(Option<RowRevision>, OwnWrites), String>,
            Lost,
        >,
    ) {
        let Some((row, journal)) = show_save(ui, answer) else {
            return;
        };
        if crate::gui::editor::native_io::rebind_catalogue_edit(
            &journal,
            &draft.row,
            &row,
            &draft.vault,
        ) {
            ui.global::<EditorModel>().set_is_dirty(true);
        }
        if draft.target.is_current(ui) && !self.is_remote() {
            // The window's own selection handler owns the detail loader, so the reload goes
            // through it.
            if let Ok(id) = i32::try_from(row.id) {
                ui.global::<LibraryModel>().invoke_select_diagram(id);
            }
        }
        refresh_after_library_change(ui, &self.db, &self.source);
    }
}

#[cfg(test)]
mod tests;
