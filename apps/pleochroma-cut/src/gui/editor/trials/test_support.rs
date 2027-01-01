//! What the tests of Trials and of the Tune view share: the standard brilliant, a direct score
//! to compare with, a custom material's library row and the wait for a worker.

use crate::gui::background::{JobPoll, PolledJob};
use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec, ScheduleMeta};
use pleochroma_editor::{
    material_lookup::StoneMaterial,
    sweep::{RowMetrics, ScoreOutcome, SweepOptions, score_design},
};
use pleochroma_vault::db::sqlite::{CustomMaterialParams, Database};
use std::{
    sync::{Mutex, atomic::AtomicBool},
    time::{Duration, Instant},
};

/// How long a test waits for a worker before it fails.
const WORKER_LIMIT: Duration = Duration::from_secs(120);

/// The standard round brilliant with tier IDs, its material unset.
#[must_use]
pub(in crate::gui::editor) fn brilliant() -> Design {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.ensure_tier_ids();
    design
}

/// Runs `action` while the window's trials are in use, as by a callback that pumped the event
/// loop.
pub(in crate::gui::editor) fn while_in_use(action: impl FnOnce()) {
    super::with_hub(|_hub| action()).expect("the trials are free");
}

/// The figures of `design` in `material`, scored by one worker without a tilt average; panics
/// with the reason for a design that gives no stone.
#[must_use]
pub(in crate::gui::editor) fn score(design: &Design, material: &StoneMaterial) -> RowMetrics {
    let options = SweepOptions {
        tilt_average: false,
        workers: 1,
    };
    let outcome = score_design(design, None, material, &options, &AtomicBool::new(false))
        .expect("not cancelled");
    match outcome {
        ScoreOutcome::Scored(scored) => scored.metrics,
        ScoreOutcome::NoStone(reason) => panic!("the design scores: {reason}"),
    }
}

/// The library row of a custom material called `name` of `refractive_index`.
#[must_use]
pub(in crate::gui::editor) const fn material_row(
    name: &str,
    refractive_index: f32,
) -> CustomMaterialParams<'_> {
    CustomMaterialParams {
        name,
        refractive_index,
        dispersion: 0.013,
        birefringence: 0.0,
        absorption_rgb: [0.0; 3],
        crystal_system: None,
        optical_character: None,
        biaxial_delta_beta_alpha: None,
        per_axis_dispersion_json: None,
        specific_gravity: None,
        color_recipe_json: None,
        dispersion_model_json: None,
        absorption_bands_json: None,
        c_axis_tilt_deg: None,
        c_axis_azimuth_deg: None,
        c_axis_second_azimuth_deg: None,
        inclusion_families_json: None,
        structure_json: None,
        gem_data_json: None,
    }
}

/// Saves the custom material `name` of `refractive_index` into the library `db`.
pub(in crate::gui::editor) fn save_material(
    db: &Mutex<Database>,
    name: &str,
    refractive_index: f32,
) {
    db.lock()
        .expect("the vault is free")
        .save_custom_material(&material_row(name, refractive_index))
        .expect("the material saves");
}

/// The value of `job`, waited for at most 120 seconds; panics when the worker died or did not
/// end.
pub(in crate::gui::editor) fn finished<T>(job: &mut PolledJob<T>) -> T {
    finished_within(job, WORKER_LIMIT)
}

/// [`finished`] with the limit of the wait.
fn finished_within<T>(job: &mut PolledJob<T>, limit: Duration) -> T {
    let started = Instant::now();
    loop {
        match job.poll() {
            JobPoll::Finished(value) => return value,
            JobPoll::Died(reason) => panic!("{reason}"),
            JobPoll::Running { .. } => {
                assert!(started.elapsed() < limit, "the worker did not end");
                std::thread::yield_now();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    #[test]
    #[should_panic(expected = "the worker did not end")]
    fn a_worker_that_never_ends_fails_the_wait() {
        let mut job = PolledJob::start("trials-pattern", 1, |control| {
            while !control.cancelled() {
                std::thread::yield_now();
            }
        })
        .expect("starts");
        finished_within(&mut job, Duration::ZERO);
    }

    #[test]
    fn the_wait_gives_the_value_or_the_reason_of_a_death() {
        let mut job = PolledJob::start("trials-pattern", 1, |_| 7_u32).expect("starts");
        assert_eq!(finished(&mut job), 7);

        let mut job = PolledJob::start("trials-pattern", 1, |_| -> u32 { panic!("degenerate") })
            .expect("starts");
        let payload = catch_unwind(AssertUnwindSafe(|| finished(&mut job)))
            .expect_err("a dead worker fails the wait");
        let reason = payload
            .downcast_ref::<String>()
            .expect("the panic carries its text");
        assert!(reason.contains("degenerate"), "{reason}");
    }
}
