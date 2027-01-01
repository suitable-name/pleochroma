//! The opt-in screenshot path gates the real run and keeps only finished PNGs.

use super::{item_of, screens, spoken_item};

fn parts_in_order(mut code: &str, parts: &[&str]) -> bool {
    parts.iter().all(|part| {
        if let Some((_, rest)) = code.split_once(part) {
            code = rest;
            true
        } else {
            false
        }
    })
}

#[test]
fn verification_selects_exact_shots_before_starting_the_runner() {
    let files = screens();
    let main = item_of(&files, "main.rs", "fn main(");
    let gate = [
        "canonical_registry(SHOTS, &look_shots::LOOK_SHOTS)", "registry.iter()",
        "Verification::from_args(Target::Screens, &registered)", "set_default_estimator(",
        "run_screens(Config::from_env(verification), &registry)",
    ];
    let ungated = "canonical_registry(SHOTS, &look_shots::LOOK_SHOTS); registry.iter(); \
        set_default_estimator(); run_screens(Config::from_env(verification), &registry); \
        Verification::from_args(Target::Screens, &registered)";
    assert!(!parts_in_order(ungated, &gate));
    assert!(parts_in_order(&main, &gate), "{main}");
    let selected = item_of(&files, "main.rs", "fn selected_shots");
    let selection = [
        "config.verification.is_some()", "registry", "else if config.look",
        "&look_shots::LOOK_SHOTS", "SHOTS", "proof.includes(name)",
    ];
    assert!(parts_in_order(&selected, &selection), "{selected}");
    let run = item_of(&files, "main.rs", "fn run_screens(");
    assert!(parts_in_order(&run, &[
        "proof.dir()", "Jobs::Serial", "report_dir(", "selected_shots(&config, registry)", "register(",
    ]), "{run}");
}

#[test]
fn verification_receipts_require_a_clean_run_and_a_published_png() {
    let files = screens();
    let register = spoken_item(&files, "main.rs", "fn register(");
    assert!(parts_in_order(&register, &[
        "run_scenario(", "verification shot was skipped", "verification shot was not captured",
        "end == ScenarioEnd::Passed", "write_shot(",
    ]), "{register}");
    let write = item_of(&files, "main.rs", "fn write_shot(");
    assert!(parts_in_order(&write, &["publish_verification_png(", "shot.save_png(stage)", "proof.passed(name)"]), "{write}");
    let run = item_of(&files, "main.rs", "fn run_screens(");
    let completion = ["run_to_report().is_empty()", "teardown_ok.get()", "scrub_report(", "status == ExitCode::SUCCESS", "proof.finish()"];
    assert!(!parts_in_order("proof.finish(); status == ExitCode::SUCCESS", &completion[3..]));
    assert!(parts_in_order(&run, &completion), "{run}");
}
