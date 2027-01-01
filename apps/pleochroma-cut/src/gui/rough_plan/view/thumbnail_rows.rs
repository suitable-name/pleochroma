//! The thumbnails of the result rows: which are asked for, and putting those that arrive into
//! the rows.

use super::{
    axis_view::colour_job_for,
    pictures::Picture,
    render::Pixels,
    thumbnails::{ThumbnailBatch, ThumbnailItem},
};
use crate::{RoughPlanModel, gui::rough_plan::host::Host};
use pleochroma_editor::rough_planner::results::stone_draws;
use slint::{ComponentHandle, Model};
use std::{rc::Rc, sync::Arc};

/// Starts the thumbnails of the layouts whose picture changed, or stops the running batch when
/// there is nothing to draw them of.
pub(super) fn start_thumbnails(host: &Rc<Host>) {
    let mut guard = host.session.borrow_mut();
    let session = &mut *guard;
    let wanted: Vec<Picture> = (0..session.run.shown.layouts.len())
        .filter_map(|index| Picture::of(session, index))
        .collect();
    let rough = session.view.rough_mesh.clone();
    let run = &session.run;
    let view = &mut session.view;
    let Some(runtime) = &view.runtime else {
        return;
    };
    match rough {
        Some(rough) if !wanted.is_empty() => {
            if let Some(generation) = view.thumbnails.want(&wanted) {
                // Each layout's index says where its picture goes.
                let items = view
                    .thumbnails
                    .due()
                    .filter_map(|index| {
                        let picture = wanted.get(index)?;
                        let layout = run.shown.layouts.get(index)?;
                        Some(ThumbnailItem {
                            index,
                            layout: picture.layout().clone(),
                            mesh_ids: stone_draws(layout, &run.shown.statuses),
                            colour: colour_job_for(&run.shown),
                        })
                    })
                    .collect();
                // A dead thumbnail thread must not leave the pictures due.
                if !runtime.thumbnails.start(ThumbnailBatch {
                    generation,
                    plan: view.plan,
                    rough: Arc::clone(&rough),
                    titles: run.shown.titles.clone(),
                    items,
                }) {
                    view.thumbnails.failed(generation);
                }
            }
        }
        _ => {
            runtime.thumbnails.cancel();
            view.thumbnails.clear();
        }
    }
}

/// A thumbnail arrives from its thread: put into the row of its rank, unless it belongs to an
/// older batch.
pub(super) fn thumbnail_ready(host: &Rc<Host>, generation: u64, index: usize, pixels: Pixels) {
    if !host
        .session
        .borrow_mut()
        .view
        .thumbnails
        .landed(generation, index)
    {
        return;
    }
    let model = host.window.global::<RoughPlanModel>();
    let results = model.get_results();
    if let Some(mut row) = results.row_data(index) {
        row.thumbnail = crate::bridge::pixel_buffer::rgba_image(pixels);
        row.has_thumbnail = true;
        results.set_row_data(index, row);
    }
}

/// The thumbnails of batch `generation` could not be drawn: they are no longer due, unless a
/// newer batch has taken over.
pub(super) fn thumbnails_failed(host: &Rc<Host>, generation: u64) {
    host.session
        .borrow_mut()
        .view
        .thumbnails
        .failed(generation);
}
