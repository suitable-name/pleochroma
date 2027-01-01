//! Runs one scenario and reports the effects of its body and shutdown.

use super::{
    Ctx, Finding, HarnessApp, Profile, Report, ScenarioEnd, SettingsSeed, effects, part, said,
};
use crate::{
    harness_effects::{ends::abort_sentence, panic_text},
    harness_privacy::safe_text,
    harness_support::{self, captures::{CaptureKind, CaptureScope}},
};
use std::panic::{AssertUnwindSafe, catch_unwind};

/// The settings and report context for a scenario.
pub struct ScenarioSetup<'a> {
    pub name: &'a str,
    pub seed: SettingsSeed,
    pub part: Option<(usize, usize)>,
    pub private_words: &'a [String],
}

/// Runs the scenario, ends its seams and closes its app before deciding its outcome.
pub fn run_scenario(
    report: &mut Report,
    profile: &Profile,
    app: &mut HarnessApp,
    setup: &ScenarioSetup<'_>,
    body: &mut dyn FnMut(&mut Ctx<'_>) -> Result<(), Finding>,
    failed: &mut dyn FnMut(&mut Ctx<'_>, &str),
) -> ScenarioEnd {
    let previous_part = part::current();
    let previous_name = effects::entered_scenario();
    part::set(setup.part);
    effects::enter_scenario(setup.name);
    report.set_context(setup.name);
    let before = report.len();
    let captures = CaptureScope::enter(setup.name, CaptureKind::Scenario);
    let mut ctx = Ctx::new(app, profile, report, setup.seed.clone());
    ctx.private_words = setup.private_words.to_vec();

    if let Some(finding) = run_body(&mut ctx, setup.name, body) {
        let detail = finding.detail.clone();
        ctx.report.add(finding);
        if ctx.app.is_open() {
            failed(&mut ctx, &detail);
        }
    }

    if ctx.app.is_open() {
        ctx.check_health("end of scenario");
    } else {
        ctx.check_process("end of scenario");
    }
    for what in harness_support::end_scenario() {
        ctx.report.add_simple("-", "fault-not-reached", format!("nobody reached {what}"));
    }

    ctx.app.shutdown();
    ctx.report_shutdown_problems("closing the app");
    super::leftovers::report_captures(&captures.scope(), ctx.report);
    for detail in effects::take_findings() {
        ctx.report.add_simple("-", "coverage", detail);
    }
    drop(captures);
    part::set(previous_part);
    effects::enter_scenario(&previous_name);

    let end = ScenarioEnd::of(ctx.report.len() - before, ctx.skipped.take());
    if let ScenarioEnd::Skipped(skip) = &end {
        let line = format!("skipped: {}: {skip}", setup.name);
        println!("{line}");
        ctx.report.note(line);
    }
    end
}

fn run_body(
    ctx: &mut Ctx<'_>,
    name: &str,
    body: &mut dyn FnMut(&mut Ctx<'_>) -> Result<(), Finding>,
) -> Option<Finding> {
    match catch_unwind(AssertUnwindSafe(|| body(ctx))) {
        Ok(result) => result.err(),
        Err(payload) => {
            let recorded = said::panics(&mut harness_support::take_expected_injected_panic)
                .iter()
                .map(|panic| panic.safe(&ctx.private_words))
                .collect::<Vec<_>>();
            let payload = safe_text(&ctx.private_words, &panic_text(&*payload), "a panic");
            let detail = abort_sentence(name, &recorded, &payload);
            Some(Finding::simple("scenario-panic", detail))
        }
    }
}
