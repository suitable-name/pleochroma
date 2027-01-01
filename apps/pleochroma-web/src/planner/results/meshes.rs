//! The `RoughJob::DesignMeshes` job for the designs of the shown layouts.
//!
//! A mesh is drawn only for the design the layouts were planned with. The job carries the
//! design files (a cached measurement holds the convex hull the planner fits, which has no
//! carved recess), and a design an opened saved plan found changed or gone, or one replaced
//! since the layouts were planned or opened, is left out, so its stones are drawn as boxes
//! and never as another stone.

use super::ShownPlan;
use crate::{
    RoughPlanModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    planner::{mailbox, view, with_state},
    storage::library as store,
};
use pleochroma_cut_core::rough_plan::saved::staleness::DesignStatus;
use pleochroma_editor::rough_planner::results::effective_id;
use pleochroma_web_core::{
    library_record::LibraryEntry,
    solve::rough::{DesignSource, RoughAnswer, RoughJob},
};
use slint::ComponentHandle;
use std::collections::BTreeSet;

/// The designs of the shown layouts that may be drawn: in the library, not deleted or
/// changed since a saved plan, and at the revision the layouts were planned or opened with.
fn wanted_designs(plan: &ShownPlan, entries: &[LibraryEntry]) -> Vec<(i64, LibraryEntry)> {
    // The layouts name designs by the plan's own ids; the meshes are those of the library
    // entries the designs were found as.
    let ids: BTreeSet<i64> = plan
        .layouts
        .iter()
        .flat_map(|layout| layout.stones.iter().map(|stone| stone.entry_id))
        .filter(|id| !matches!(plan.statuses.get(id), Some(DesignStatus::Changed)))
        .filter_map(|id| effective_id(&plan.statuses, id))
        .collect();
    ids.into_iter()
        .filter_map(|id| {
            let entry = entries.iter().find(|entry| entry.item.id == id)?;
            plan.revisions
                .get(&id)
                .is_none_or(|(design_id, updated_ms)| {
                    *design_id == entry.design_id && *updated_ms == entry.updated_ms
                })
                .then(|| (id, entry.clone()))
        })
        .collect()
}

/// Sends `RoughJob::DesignMeshes` for the designs the shown layouts use. A design that may
/// not be drawn, or whose files cannot be read, is left out of the job, so the result scene
/// draws its stones as boxes.
pub(in crate::planner) fn request_design_meshes(ctx: &Ctx) {
    let entries = crate::library::listing().0;
    let (wanted, epoch) = with_state(|state| {
        state.mesh_epoch = state.mesh_epoch.wrapping_add(1);
        let wanted = state
            .shown
            .as_ref()
            .map_or_else(Vec::new, |plan| wanted_designs(plan, &entries));
        (wanted, state.mesh_epoch)
    });
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if wanted.is_empty() {
        view::design_meshes_ready(ctx, epoch, Vec::new());
        return;
    }
    ui.global::<RoughPlanModel>().set_view_busy(true);
    let ctx = ctx.clone();
    crate::platform::spawn_local(async move {
        let mut designs: Vec<(i64, DesignSource)> = Vec::new();
        for (id, entry) in wanted {
            match store::get_files(&entry.design_id).await {
                Ok(Some(files)) => designs.push((id, DesignSource::Files(files))),
                Ok(None) => {}
                Err(error) => show_message(
                    &ctx,
                    MessageKind::Error,
                    &format!(
                        "The design \"{}\" could not be read, so its stones are drawn as boxes: {}",
                        entry.item.title,
                        error.user_text()
                    ),
                ),
            }
            if with_state(|state| state.mesh_epoch != epoch) {
                return;
            }
        }
        if designs.is_empty() {
            view::design_meshes_ready(&ctx, epoch, Vec::new());
            return;
        }
        mailbox::send(
            &ctx,
            RoughJob::DesignMeshes { designs },
            None,
            move |ctx, answer| match answer {
                Ok(RoughAnswer::Meshes(list)) => {
                    view::design_meshes_ready(ctx, epoch, list);
                }
                Ok(_) | Err(_) => view::design_meshes_failed(ctx, epoch),
            },
        );
    });
}
