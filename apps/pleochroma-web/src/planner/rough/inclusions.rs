//! The inclusions of the rough in the browser's Rough Planner: Add Inclusion (a mesh file or a
//! typed sphere, ellipsoid or box) and Remove. The work runs on the planner Worker as
//! `RoughJob::EditInclusion`, which reads the file, places the inclusion, checks it and adds or
//! removes it with `mesh_io`'s `add_inclusion` / `remove_inclusion`; the edit is one undo step.

use super::{
    super::{settle::settle_or_say, steps, with_state},
    MeshJob, begin_mesh_job, busy, end_mesh_job, mesh_progress_hook, resync,
    scan::{MAX_MESH_FILE_BYTES, check_file_size},
};
use crate::{AppWindow, RoughPlanModel, app::Ctx, io::picker, planner::mailbox};
use pleochroma_cut_core::rough_plan::{
    RoughBase, RoughModel,
    mesh_io::{
        InclusionKind, MeshUnit, centre_text, inclusion_row_text, parse_margin_mm, parse_placement,
    },
};
use pleochroma_web_core::solve::rough::{InclusionEdit, RoughAnswer, RoughJob};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

/// Shown when the rough changed while an inclusion was being read, added or removed.
const ROUGH_CHANGED_MESSAGE: &str =
    "The rough changed while the inclusion was being read. Do it again.";
/// The filter label of the inclusion mesh picker.
const INCLUSION_FILTER_LABEL: &str = "Mesh (OBJ, STL, PLY)";
/// The file extensions the inclusion mesh picker offers.
const MESH_EXTENSIONS: [&str; 3] = ["obj", "stl", "ply"];

/// Which edit a job makes: its failure prefix and success note.
#[derive(Clone, Copy)]
enum Failure {
    Add,
    Remove,
}

impl Failure {
    /// The start of the error line for a refusal.
    const fn prefix(self) -> &'static str {
        match self {
            Self::Add => "Inclusion not added:",
            Self::Remove => "Inclusion not removed:",
        }
    }

    /// The status note of a successful edit.
    const fn success(self) -> &'static str {
        match self {
            Self::Add => {
                "Inclusion added. Stones keep clear of it, and the weight and the yield count it \
                 as material."
            }
            Self::Remove => "Inclusion removed.",
        }
    }
}

/// Whether `base` is an imported mesh: the one rough whose inclusions are in its file's
/// coordinates and whose inclusion is always a mesh file.
const fn is_mesh_rough(base: &RoughBase) -> bool {
    matches!(base, RoughBase::Hull { .. })
}

/// The inclusions of the model as the window shows them: that every rough takes them, which
/// controls apply to this rough, the rough's centre and one line per inclusion.
pub(super) fn push(ui: &AppWindow) {
    let (rows, base) = with_state(|state| {
        let rough = &state.history.model;
        let rows: Vec<SharedString> = rough
            .inclusion_infos()
            .iter()
            .enumerate()
            .map(|(index, info)| inclusion_row_text(index, info.extents_mm, info.volume_mm3).into())
            .collect();
        (rows, rough.base)
    });
    let model = ui.global::<RoughPlanModel>();
    model.set_inclusions_possible(true);
    model.set_inclusion_placement_possible(!is_mesh_rough(&base));
    model.set_inclusion_rows(ModelRc::new(VecModel::from(rows)));
    model.set_inclusion_centre_text(centre_text(&base).into());
    super::super::run::push_limit_field(ui);
}

/// Refreshes only the rough's centre: what an empty position field means. The sizes of a block,
/// a cylinder or a pebble change it without the model being mirrored.
pub(super) fn push_centre(ui: &AppWindow) {
    let base = with_state(|state| state.history.model.base);
    ui.global::<RoughPlanModel>()
        .set_inclusion_centre_text(centre_text(&base).into());
}

/// The Add Inclusion button: adds an inclusion of the kind the window has chosen. A typed
/// shape is sent to the Worker at once; a mesh file is asked for with the file picker. The unit,
/// the margin and the position are the ones in the window now.
pub(super) fn add_inclusion(ctx: &Ctx) {
    if busy() || !settle_or_say(ctx) {
        return;
    }
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<RoughPlanModel>();
    model.set_error_text("".into());
    let before = with_state(|state| state.history.model.clone());
    let base = before.base;
    if let Err(error) = base.validate() {
        model.set_error_text(format!("Inclusion not added: {error}").into());
        return;
    }
    let margin_mm = match parse_margin_mm(model.get_inclusion_margin().as_str()) {
        Ok(margin_mm) => margin_mm,
        Err(message) => {
            model.set_error_text(message.into());
            return;
        }
    };
    // An imported mesh takes mesh files only, in its file's coordinates: no kind, no position.
    let (kind, placement) = if is_mesh_rough(&base) {
        (InclusionKind::MeshFile, [None; 3])
    } else {
        let placement = match parse_placement(
            model.get_inclusion_x_mm().as_str(),
            model.get_inclusion_y_mm().as_str(),
            model.get_inclusion_z_mm().as_str(),
        ) {
            Ok(placement) => placement,
            Err(message) => {
                model.set_error_text(message.into());
                return;
            }
        };
        (
            InclusionKind::from_index(model.get_inclusion_kind_index()),
            placement,
        )
    };
    if kind == InclusionKind::MeshFile {
        let unit = MeshUnit::from_index(model.get_mesh_unit_index());
        let c = ctx.clone();
        picker::pick_bytes(
            ctx,
            INCLUSION_FILTER_LABEL,
            &MESH_EXTENSIONS,
            move |picked| {
                let Some((_name, bytes)) = picked else {
                    return;
                };
                if let Some(message) = check_file_size(
                    u64::try_from(bytes.len()).unwrap_or(u64::MAX),
                    MAX_MESH_FILE_BYTES,
                ) {
                    if let Some(ui) = c.ui.upgrade() {
                        ui.global::<RoughPlanModel>()
                            .set_error_text(format!("Inclusion not added: {message}").into());
                    }
                    return;
                }
                let edit = InclusionEdit::AddMesh {
                    bytes,
                    unit,
                    placement,
                    margin_mm,
                };
                start_edit(&c, before, edit, "Reading the inclusion...", Failure::Add);
            },
        );
    } else {
        let sizes = [
            model.get_inclusion_size_x_mm().to_string(),
            model.get_inclusion_size_y_mm().to_string(),
            model.get_inclusion_size_z_mm().to_string(),
        ];
        let edit = InclusionEdit::AddPrimitive {
            kind: model.get_inclusion_kind_index(),
            sizes,
            placement,
            margin_mm,
        };
        start_edit(ctx, before, edit, "Adding the inclusion...", Failure::Add);
    }
}

/// The Remove button of inclusion row `row`: removes it on the planner Worker as one undo step.
pub(super) fn remove_inclusion(ctx: &Ctx, row: i32) {
    if busy() || !settle_or_say(ctx) {
        return;
    }
    let Ok(index) = usize::try_from(row) else {
        return;
    };
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    ui.global::<RoughPlanModel>().set_error_text("".into());
    let before = with_state(|state| state.history.model.clone());
    start_edit(
        ctx,
        before,
        InclusionEdit::Remove { index },
        "Removing the inclusion...",
        Failure::Remove,
    );
}

/// Sends one inclusion edit to the planner Worker; the busy line says what the Worker is doing
/// until its answer arrives.
fn start_edit(
    ctx: &Ctx,
    before: RoughModel,
    edit: InclusionEdit,
    busy_text: &str,
    failure: Failure,
) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let epoch = begin_mesh_job(&ui, MeshJob::Inclusion, busy_text);
    let hook = mesh_progress_hook(ctx, epoch);
    mailbox::send(
        ctx,
        RoughJob::EditInclusion {
            model: before.clone(),
            edit,
        },
        Some(hook),
        move |ctx, answer| {
            let Some(ui) = ctx.ui.upgrade() else {
                return;
            };
            if !end_mesh_job(&ui, epoch) {
                return;
            }
            let model = ui.global::<RoughPlanModel>();
            let result = match answer {
                Ok(RoughAnswer::InclusionEdited(result)) => result,
                Ok(_) => Err("The planner worker answered a different request.".to_string()),
                Err(error) => Err(error.to_string()),
            };
            finish(ctx, &ui, &model, &before, result, failure);
        },
    );
}

/// The UI-thread end of an inclusion job: installs the new base and inclusions as one undo step
/// when the model still has the ones the job started from, and says what happened.
fn finish(
    ctx: &Ctx,
    ui: &AppWindow,
    model: &RoughPlanModel<'_>,
    before: &RoughModel,
    result: Result<RoughModel, String>,
    failure: Failure,
) {
    let updated = match result {
        Ok(updated) => updated,
        Err(message) => {
            let prefix = failure.prefix();
            model.set_error_text(format!("{prefix} {message}").into());
            return;
        }
    };
    let unchanged = with_state(|state| {
        state.history.model.base == before.base
            && state.history.model.inclusions == before.inclusions
    });
    if !unchanged {
        model.set_error_text(ROUGH_CHANGED_MESSAGE.into());
        return;
    }
    with_state(|state| {
        state.history.model.base = updated.base;
        state.history.model.inclusions = updated.inclusions;
        state.history.commit();
    });
    model.set_status_text(failure.success().into());
    model.set_status_level(0);
    resync(ctx, ui, true);
    steps::push_steps(ui);
}
