//! Effects changed in a job's view reach the job, and its material stays.

use super::{job_from, lit_context};
use crate::gui::{
    render_jobs::view::{
        capture::capture_update,
        load::{apply_to_context, look_from_job},
        session::HdrState,
    },
    view_modes::EditViewMode,
};
use std::sync::Mutex;

#[test]
fn the_effects_of_a_job_view_reach_the_job() {
    let (job, _) = job_from(lit_context("Sapphire", 1.1));
    let look = look_from_job(&job, 7);
    let mut ctx = lit_context("Ruby", 2.2);
    assert!(apply_to_context(&mut ctx, 7, &job, &look));
    ctx.switches.girdle_frosted = true;
    ctx.edge_rounding_radius = 0.03;
    let new = capture_update(
        &Mutex::new(ctx),
        &job,
        HdrState::Studio,
        EditViewMode::PathTraced,
        1024,
    )
    .expect("the view captures");

    assert!(!job.scene.girdle_frosted);
    assert!(new.scene.girdle_frosted);
    assert!((new.scene.material.edge_rounding_radius - 0.03).abs() < 1e-6);
    assert_eq!(new.scene.material.name, job.scene.material.name);
    assert_eq!(new.design.material, "Sapphire");
    assert_eq!(new.scene.fluorescence, job.scene.fluorescence);
}
