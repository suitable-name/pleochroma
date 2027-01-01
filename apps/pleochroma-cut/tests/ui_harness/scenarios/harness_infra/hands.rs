//! Exercises the driving helpers against the real widgets.

use crate::{
    scenarios::{
        coverage::{overlay_states::{Base, Scope, state}, overlays::run_states},
        editor::{show_edit_tab, solved_template},
        main_window::select_top_tab_model,
    },
    support::{
        Ctx, SecondaryWindow, effects::Credit, pump,
        driving::{field_text, press, scroll_to, stroke, type_into},
        smoke::{DenyMatch, DenyRule, pleochroma_smoke},
    },
};
use pleochroma_cut::{
    EditorModel, GuideModel, ParametersModel, harness_routes::control::Control, harness_support,
};
use slint::{ComponentHandle, platform::Key};
use uiprobe::AccessibleRole;

const CHECK: &str = "harness-hands";
const NEW_DESIGN_ID: &str = "EmptyState::new-design-card";
const NEW_DESIGN: Control<'_> = Control::named("New Design")
    .id(NEW_DESIGN_ID)
    .role(AccessibleRole::Button);
const MATERIAL: Control<'_> = Control::named("Material")
    .role(AccessibleRole::Combobox)
    .inside_component("FollowCombo");
const MISSING: Control<'_> = Control::named("No Such Button");
const WIDTH: Control<'_> = Control::named("Girdle Width in Millimeters")
    .role(AccessibleRole::TextInput)
    .inside_component("StoneTab");

pub(super) fn the_hands_say_what_they_did_not_find(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    check_presses(ctx);
    check_search(ctx);
    check_stone_controls(ctx);
}

fn check_presses(ctx: &mut Ctx<'_>) {
    let pressed = press(ctx.app, NEW_DESIGN);
    let opened = new_dialog_open(ctx);
    check_action(ctx, pressed, opened, "New Design must open its gallery");
    close_new_dialog(ctx);
    check_button_is_not_a_field(ctx);

    let missing = refusal(press(ctx.app, MISSING));
    let closed = refusal(press(ctx.app, MISSING.in_window(SecondaryWindow::Help)));
    ctx.expect(
        missing.as_deref() == Some("no visible, enabled control \"No Such Button\"")
            && closed.as_deref() == Some("the Help window is not shown"),
        CHECK,
        format!("the missing control and closed window returned {missing:?} and {closed:?}"),
    );

    let mut fallback_ran = false;
    let (credit, report) = ctx.with_scratch_report(|inner| {
        inner.press_or_drive(MISSING, |_| fallback_ran = true)
    });
    let missing_credit = credit.is_none();
    if let Some(credit) = credit {
        credit.failed();
    }
    ctx.expect(
        missing_credit && fallback_ran && matches!(
            report.findings(),
            [finding] if finding.check == "control-missing"
                && finding.detail == "no visible, enabled control \"No Such Button\""
        ),
        CHECK,
        "an alternate path must run after one missing-control finding and carry no credit",
    );

    fallback_ran = false;
    let (credit, report) = ctx.with_scratch_report(|inner| {
        inner.press_or_drive(NEW_DESIGN, |_| fallback_ran = true)
    });
    let present = credit.is_some();
    let opened = new_dialog_open(ctx);
    if let Some(credit) = credit {
        credit.judge(opened);
    }
    ctx.expect(
        present && opened && report.is_empty() && !fallback_ran,
        CHECK,
        "an available control must open its gallery, return credit and bypass the alternate path",
    );
    close_new_dialog(ctx);
}

fn close_new_dialog(ctx: &Ctx<'_>) {
    if new_dialog_open(ctx) {
        stroke(ctx.app.ui().window(), Key::Escape);
    }
}

fn new_dialog_open(ctx: &Ctx<'_>) -> bool {
    ctx.app.ui().global::<EditorModel>().get_new_dialog_open()
}

fn check_button_is_not_a_field(ctx: &mut Ctx<'_>) {
    let nonfield = Control::element(NEW_DESIGN_ID);
    let resolved = nonfield.find_all(&ctx.app.main_view()).iter().any(|element| {
        let size = element.size();
        size.width > 0.0 && size.height > 0.0
            && element.accessible_role() == Some(AccessibleRole::Button)
            && element.accessible_label().is_some_and(|label| label.as_str() == NEW_DESIGN.label())
    });
    if !ctx.expect(resolved, CHECK, "the element id must resolve to the New Design button") {
        return;
    }
    let not_typed = refusal(type_into(ctx.app, nonfield, "zircon")).is_some();
    ctx.expect(
        not_typed && field_text(ctx.app, nonfield).is_none() && !new_dialog_open(ctx),
        CHECK,
        "an element id for a button must refuse typing and reading without pressing the button",
    );
}

fn check_search(ctx: &mut Ctx<'_>) {
    select_top_tab_model(ctx.app, 2);
    let search = Control::named("Search the Library");
    let missing = Control::named("No Such Field");
    let typed = type_into(ctx.app, search, "zircon");
    let read_back = field_text(ctx.app, search).as_deref() == Some("zircon");
    check_action(ctx, typed, read_back, "the library search must read back the typed name");
    let refused = refusal(type_into(ctx.app, missing, "zircon"));
    ctx.expect(
        refused.is_some() && field_text(ctx.app, missing).is_none(),
        CHECK,
        "typing or reading from a missing field must fail",
    );
}

fn check_stone_controls(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    ui.global::<ParametersModel>().invoke_show_panel(1);
    pump(200);

    let reached = scroll_to(ctx.app, "ParametersPanel", MATERIAL);
    let handle = MATERIAL.find_all(&ctx.app.main_view()).into_iter().find(|element| {
        let size = element.size();
        size.width > 0.0 && size.height > 0.0
    });
    if ctx.expect(
        reached.is_ok() && handle.is_some(),
        CHECK,
        format!("the Stone tab must expose its enabled Material combo box: {reached:?}"),
    ) && let Some(handle) = handle
    {
        let pressed = press(ctx.app, MATERIAL);
        let expanded = handle.accessible_expanded() == Some(true);
        check_action(ctx, pressed, expanded, "the Material combo box must open its list");
        stroke(ui.window(), Key::Escape);
        ctx.expect(handle.accessible_expanded() == Some(false), CHECK, "Escape must close the list");
    }

    let result = scroll_to(ctx.app, "ParametersPanel", WIDTH);
    if ctx.expect(
        result.is_ok() && field_text(ctx.app, WIDTH).is_some(),
        CHECK,
        format!("the scroll walk did not show the Stone tab's size field: {result:?}"),
    ) {
        let guide = ui.global::<GuideModel>();
        guide.set_open(true);
        pump(100);
        let inert = ctx.app.main_view().by_label(WIDTH.label()).iter()
            .any(|element| element.accessible_enabled() == Some(false));
        let refused = refusal(type_into(ctx.app, WIDTH, "8"));
        ctx.expect(
            inert && refused.is_some() && field_text(ctx.app, WIDTH).is_none(),
            CHECK,
            "the visible size field must refuse typing and reading while the guide locks it",
        );
        guide.set_open(false);
        pump(100);
    }
    let missing = scroll_to(ctx.app, "ParametersPanel", MISSING);
    ctx.expect(
        missing.as_ref().err().map(String::as_str) == Some("no visible, enabled control \"No Such Button\""),
        CHECK,
        format!("scrolling for an absent control returned {missing:?}"),
    );
}

fn check_action(ctx: &mut Ctx<'_>, result: Result<Credit, String>, seen: bool, action: &str) {
    match result {
        Ok(credit) => {
            credit.judge(seen);
            ctx.expect(seen, CHECK, action);
        }
        Err(why) => {
            ctx.expect(false, CHECK, format!("{action}: {why}"));
        }
    }
}

fn refusal(result: Result<Credit, String>) -> Option<String> {
    match result {
        Ok(credit) => {
            credit.failed();
            None
        }
        Err(why) => Some(why),
    }
}

pub(super) fn an_expected_message_is_waited_for_and_hidden(ctx: &mut Ctx<'_>) {
    let (mark, sentence) = open_missing(ctx, "message-check-missing.psdd");
    let found = ctx.expect_message(mark, "error", &sentence);
    let hidden = !ctx.app.ui().get_toast_visible();
    ctx.expect(found && hidden, CHECK, "the expected Open error must be found and hidden");
    let healthy = ctx.check_health("after the expected Open error");
    ctx.expect(healthy, CHECK, "the expected Open error must not fail the health check");

    let (mark, sentence) = open_missing(ctx, "message-check-wrong-kind.psdd");
    if !ctx.wait_for("Open reports the missing file", crate::support::waits::WORKER, || {
        harness_support::message_after(mark, "error", &sentence).is_some()
    }) {
        return;
    }
    let late = harness_support::message_mark();
    check_message_mismatch(ctx, late, "error", &sentence, "no messages arrived after the mark");
    check_message_mismatch(ctx, mark, "info", &sentence, &format!("received MainWindow error: {sentence}"));
    ctx.expect(
        ctx.app.ui().get_toast_visible(),
        CHECK,
        "an unmatched message must remain visible",
    );
    ctx.expect_message(mark, "error", &sentence);
}

fn open_missing(ctx: &Ctx<'_>, file: &str) -> (usize, String) {
    let path = ctx.scratch_file(file);
    let mark = harness_support::message_mark();
    let sentence = format!("Failed to read {}", path.display());
    harness_support::queue_picker_path(path);
    ctx.app.ui().global::<EditorModel>().invoke_open_native();
    (mark, sentence)
}

fn check_message_mismatch(ctx: &mut Ctx<'_>, mark: usize, kind: &str, sentence: &str, actual: &str) {
    let (found, report) = ctx.with_scratch_report(|inner| {
        inner.expect_message_within(mark, kind, sentence, std::time::Duration::from_secs(1))
    });
    ctx.expect(
        !found && matches!(
            report.findings(),
            [finding] if finding.check == "expected-message" && finding.detail.contains(actual)
        ),
        CHECK,
        format!("the message check must report {actual:?}: {:?}", report.findings()),
    );
}

pub(super) fn a_pass_whose_state_was_not_reached_ends_with_the_reason(ctx: &mut Ctx<'_>) {
    check_unreached(ctx, "the state \"x\" was not reached: no design", |inner| {
        inner.smoke_main("x", &mut |_| Err("no design".into())).activated
    });
    check_unreached(ctx, "the state \"HelpWindow x\" was not reached: no design", |inner| {
        inner.smoke_secondary(SecondaryWindow::Help, "x", &mut |_| Err("no design".into())).activated
    });
    check_unreached(ctx, "HelpWindow is not open after the scenario's prepare step", |inner| {
        inner.smoke_secondary(SecondaryWindow::Help, "x", &mut |_| Ok(())).activated
    });
    let no_menu = state("x", Base::Startup, Scope::Window, &[], |_| Err("no menu".into()));
    check_unreached(ctx, "the state \"x\" was not reached: no menu", |inner| {
        run_states(inner, &[no_menu])
    });
    let no_scope = state("x", Base::Startup, Scope::Component("MissingScope"), &[], |_| Ok(()));
    check_unreached(ctx, "the state \"x\" does not show MissingScope", |inner| {
        run_states(inner, &[no_scope])
    });

    let (stats, report) = ctx.with_scratch_report(|inner| {
        let mut smoke = pleochroma_smoke("x");
        smoke.extra_deny = vec![DenyRule::label(DenyMatch::Contains, "", "deny all for this check")];
        inner.smoke_main_with(&smoke, &mut |_| Ok(()))
    });
    let text = format!("the pass over \"x\" found {} control(s) and pressed 0", stats.enumerated);
    ctx.expect(
        stats.enumerated > 0 && stats.activated == 0
            && matches!(report.findings(), [finding] if finding.check == "empty-pass" && finding.detail == text),
        CHECK,
        format!("the denied pass must report only {text:?}: {:?}", report.findings()),
    );
}

fn check_unreached(
    ctx: &mut Ctx<'_>,
    reason: &str,
    run: impl FnOnce(&mut Ctx<'_>) -> usize,
) {
    let (activated, report) = ctx.with_scratch_report(run);
    ctx.expect(
        activated == 0
            && matches!(report.findings(), [finding] if finding.check == "launch" && finding.detail.contains(reason)),
        CHECK,
        format!("the pass must end without pressing a control and report only {reason:?}: {:?}", report.findings()),
    );
}
