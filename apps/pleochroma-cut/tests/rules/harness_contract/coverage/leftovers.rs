//! The click pass must report messages as each restored state is opened.

use super::{body, compact, in_order, source, sources};

fn restore_hides_notice(code: &str) -> bool {
    code.contains("set_toast_visible(") || code.contains(".clear_notice(")
}

/// What is wrong with the way a direct restore records messages from relaunch and opening.
fn restore_problems(body: &str) -> Vec<&'static str> {
    let code = compact(body);
    let mut problems = Vec::new();
    let launched = ["relaunch(", "launch_base("]
        .iter()
        .filter_map(|form| code.find(form))
        .min();
    if code
        .find("leftovers.begin()")
        .is_none_or(|begin| launched.is_some_and(|at| begin >= at))
    {
        problems.push("does not begin");
    }
    let report = "self.leftovers.report(";
    let reported = if code.contains("letopened=") {
        in_order(&code, &[report, "letopened=", report, "opened?;"])
    } else {
        launched.is_some_and(|at| in_order(&code[at..], &[report, report]))
    };
    let field_visit = "overlays::touch_fields(";
    if !reported
        || (code.contains(field_visit) && !in_order(&code, &[report, report, field_visit, report]))
    {
        problems.push("does not report");
    }
    if restore_hides_notice(&code) {
        problems.push("hides a message");
    }
    problems
}

fn overlay_restores_with_reports(restore: &str, opens: &str, fields: &str) -> bool {
    let restore = compact(restore);
    let opens = compact(opens);
    let fields = compact(fields);
    let report = "self.leftovers.report(";
    in_order(&restore, &[
        "self.open_state()?;",
        "if!self.fields_done{",
        "self.touch_overlay_fields(deferred_key.as_deref())?;",
        "ifdeferred_key.is_some(){self.open_state()?;}",
    ]) && in_order(&opens, &[
        "self.leftovers.begin();",
        "letlaunched=launch_base(",
        report,
        "launched?;",
        "letopened=(self.state.open)(self.app)",
        report,
        "opened?;",
    ]) && in_order(&fields, &[
        "touch_fields_with_deferred(",
        "report_field_problems(",
        "letsettled=field_work_ended(",
        report,
        "settled}",
    ]) && [&restore, &opens, &fields].into_iter().all(|body| !restore_hides_notice(body))
}

pub(super) fn check() {
    for (sample, expected) in [
        (
            "{ self.leftovers.begin(); launch_base(a); self.leftovers\n    .report(a); \
             self.leftovers.report(b); }",
            &[][..],
        ),
        (
            "{ self.leftovers.begin(); launch_base(a); self.leftovers.report(a); \
             ui.set_toast_visible(false); self.leftovers.report(b); }",
            &["hides a message"][..],
        ),
        (
            "{ self.app.relaunch(p); self.leftovers.report(a); self.leftovers.report(b); }",
            &["does not begin"][..],
        ),
        (
            "{ self.leftovers.begin(); launch_base(a); self.leftovers.report(a); self.leftovers.report(b); \
             let opened = prepare(); opened?; }",
            &["does not report"][..],
        ),
    ] {
        assert_eq!(restore_problems(sample), expected, "{sample}");
    }

    for path in [
        "tests/ui_harness/scenarios/coverage/windows_reach.rs",
        "src/harness_kit/ctx.rs",
        "src/harness_kit/secondary.rs",
    ] {
        let code = body(&source(path), "fn restore(").expect("the restore of a host");
        assert_eq!(restore_problems(&code), [] as [&str; 0], "{path}");
    }
    let overlays = source("tests/ui_harness/scenarios/coverage/overlays.rs");
    let [restore, opens, fields] = ["fn restore(", "fn open_state(", "fn touch_overlay_fields("]
        .map(|item| body(&overlays, item).expect("the overlay restore phase"));
    assert!(overlay_restores_with_reports(&restore, &opens, &fields));
    assert!(!overlay_restores_with_reports(
        &restore.replacen("self.open_state()?", "", 1), &opens, &fields,
    ));
    assert!(!overlay_restores_with_reports(
        &restore, &opens.replace("self.leftovers.begin();", ""), &fields,
    ));
    assert!(!overlay_restores_with_reports(
        &restore, &opens, &fields.replace("let settled =", "self.app.clear_notice(); let settled ="),
    ));
    for file in sources("tests/ui_harness", "rs") {
        assert!(
            !file.code().contains("take_field_notice("),
            "{}",
            file.path()
        );
    }
}

