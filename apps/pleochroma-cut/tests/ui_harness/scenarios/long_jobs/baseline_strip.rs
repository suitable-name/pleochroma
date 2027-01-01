//! The baseline waits for the Tune sweep before scoring a newly solved design.

use super::super::{
    design_helpers::{open_tier_form, wait_for_tilt_fixture, wait_until_solved},
    dialogs,
};
use crate::support::{Ctx, reach, stays};
use pleochroma_cut::{
    BaselineModel, LongJobModel, MainWindow,
    gui::{
        harness_baseline_design_score, harness_baseline_has_masts, harness_baseline_reference_score,
        harness_design_revision,
    },
    harness_effects::judges::baseline::baseline_was_set,
    harness_support,
};
use pleochroma_editor::{long_jobs::LongJob, sweep::RowMetrics};
use slint::ComponentHandle;
use std::time::Duration;

type StripScore = (String, RowMetrics);

struct StripBaseline {
    revision: (u64, u64),
    reference: StripScore,
}

fn measured_strip_score(score: Option<(String, Option<RowMetrics>)>) -> Option<StripScore> {
    let (key, metrics) = score?;
    let metrics = metrics?;
    let measured = [
        metrics.brilliance_pct,
        metrics.windowing_pct,
        metrics.extinction_pct,
        metrics.fire_index,
        metrics.scintillation_pct,
    ]
    .into_iter()
    .all(f32::is_finite);
    (measured && !key.is_empty()).then_some((key, metrics))
}

fn set_settled_strip_baseline(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<StripBaseline> {
    let bound = Duration::from_secs(60);
    if !wait_until_solved(ctx) {
        return None;
    }
    let Some(revision) = harness_design_revision() else {
        ctx.expect(false, "strip-baseline", "the open template has no design revision");
        return None;
    };
    let baseline = ui.global::<BaselineModel>();
    let prior_label = baseline.get_label();
    baseline.invoke_set_baseline();
    let newly_set = || {
        let label = baseline.get_label();
        label != prior_label && baseline_was_set(label.as_str(), baseline.get_has_baseline())
    };
    if !ctx.wait_for("Set Baseline changes the held reference", bound, newly_set)
        || !wait_for_tilt_fixture(ctx, ui, bound)
    {
        return None;
    }
    let reference = measured_strip_score(harness_baseline_reference_score());
    let original = measured_strip_score(harness_baseline_design_score(revision.1));
    let same_key = reference
        .as_ref()
        .zip(original.as_ref())
        .is_some_and(|((reference_key, _), (design_key, _))| reference_key == design_key);
    ctx.expect(
        harness_design_revision() == Some(revision)
            && harness_baseline_has_masts(revision.1)
            && same_key
            && harness_support::running_jobs().is_empty(),
        "strip-baseline",
        format!("the same solved design and its held reference are measured under one key: {same_key}"),
    )
    .then_some(())?;
    Some(StripBaseline {
        revision,
        reference: reference?,
    })
}

pub(super) fn the_strip_does_not_score_beside_a_redrawn_sweep(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    let Some(original) = set_settled_strip_baseline(ctx, &ui) else {
        return;
    };
    let held = harness_support::hold_long_job(&ui, LongJob::TuneSweep);
    let tune_only = || harness_support::running_jobs() == [LongJob::TuneSweep.id()];
    if !ctx.expect(tune_only(), "strip-hold", "the Tune sweep is the only running job")
        || !ctx.expect(
            dialogs::nudge_first_tier(&ui),
            "strip-edit",
            "the tier nudge did not change the design while the sweep was held",
        )
    {
        return;
    }
    let revision = harness_design_revision();
    let Some(revision) = revision.filter(|&(epoch, generation)| {
        epoch == original.revision.0 && generation > original.revision.1
    }) else {
        ctx.expect(
            false,
            "strip-edit",
            format!("expected the same design after the nudge: {:?} -> {revision:?}", original.revision),
        );
        return;
    };

    let baseline = ui.global::<BaselineModel>();
    let owed = || {
        harness_design_revision() == Some(revision)
            && harness_baseline_has_masts(revision.1)
            && baseline.get_stale()
            && harness_baseline_design_score(revision.1).is_none()
            && tune_only()
    };
    if !wait_until_solved(ctx)
        || !ctx.wait_for("the strip owes figures for the new solve", Duration::from_secs(30), owed)
    {
        return;
    }
    // A worker that started and finished between samples would still advance this stamp.
    let activity = ui.global::<LongJobModel>();
    let held_stamp = activity.get_generation();
    let waited = stays("the strip waits", Duration::from_secs(2), || {
        tune_only()
            && activity.get_generation() == held_stamp
            && harness_design_revision() == Some(revision)
            && baseline.get_stale()
            && harness_baseline_design_score(revision.1).is_none()
    });
    ctx.expect(
        waited.is_ok(),
        "strip-waits",
        format!(
            "{waited:?}; jobs {:?}, activity {} (held {held_stamp})",
            harness_support::running_jobs(),
            activity.get_generation(),
        ),
    );
    drop(held);

    let edited_comparison = || {
        harness_design_revision() == Some(revision)
            && measured_strip_score(harness_baseline_design_score(revision.1))
                .is_some_and(|(key, _)| key == original.reference.0)
            && measured_strip_score(harness_baseline_reference_score()).as_ref() == Some(&original.reference)
            && baseline.get_card_compared()
            && !baseline.get_card_copy().is_empty()
            && !baseline.get_stale()
            && harness_support::running_jobs().is_empty()
    };
    let fresh = reach(
        "the edited design's measured comparison lands",
        Duration::from_secs(60),
        edited_comparison,
    );
    ctx.expect(
        fresh.is_ok(),
        "strip-after-sweep",
        format!(
            "{fresh:?}; revision {revision:?}, current {:?}, stale {}, jobs {:?}",
            harness_design_revision(),
            baseline.get_stale(),
            harness_support::running_jobs(),
        ),
    );
    ctx.check_health("the strip waits for the sweep");
}
