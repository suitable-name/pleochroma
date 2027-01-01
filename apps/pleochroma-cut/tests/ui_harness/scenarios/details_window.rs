//! Scenarios: the Details window shows a long warning whole, in the app's own font, and Copy
//! Details puts on the clipboard what the window shows.

use super::{
    Scenario,
    editor::{Card, show_edit_tab, template_design},
    existing_install,
};
use crate::support::{
    Ctx,
    app::{pump, wait_until},
    driving,
};
use pleochroma_cut::{
    DeepSolveTierRow, EditorModel, harness_routes::control::Control, harness_support,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::time::Duration;
use uiprobe::AccessibleRole;

const WARNING: &str = "tier 5 (P2): facet is only the size of a square 0.41% of the stone's width \
                       across, below the 1.00% minimum";
/// Higher than one line of the warning's 10 px font.
const ONE_LINE: f32 = 18.0;

/// Three warnings for the copy.
const COPIED_WARNINGS: [&str; 3] = ["first warning", "second warning", "third warning"];
/// Texts of the window's body that are headings of the table or words of its buttons.
const NOT_COPIED: [&str; 11] = [
    "",
    "?",
    "TIER",
    "NAME",
    "BEFORE",
    "AFTER",
    "DELTA",
    "Pin",
    "Recompute",
    "Set Material",
    "No Thanks",
];

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_long_warning_is_whole_with_the_real_font",
            seed: existing_install,
            run: long_warning,
        },
        Scenario {
            name: "copy_details_copies_what_the_window_shows",
            seed: existing_install,
            run: copy_details_copies_what_the_window_shows,
        },
    ]
}

/// Fails when a warning or another text of the window's body is missing from the copy.
fn copy_details_copies_what_the_window_shows(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.wait_for(
        "the new design's first solve ends",
        Duration::from_secs(30),
        || !editor.get_solve_running(),
    );
    // A preview frame of the first solve rewrites the warning list; let it pass.
    pump(1500);
    fill_details(&editor);
    pump(100);
    let credit = match driving::press(ctx.app, Control::named("Details")) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "details-opens", why);
            return;
        }
    };
    pump(300);
    let shown = body_texts(ctx);
    credit.judge(shown.is_some());
    let Some(shown) = shown else {
        ctx.expect(false, "details-body", "Details has no body");
        return;
    };
    copy_and_compare(ctx, &shown);
    ctx.press("Escape");
    ctx.check_health("details window copied");
}

/// Fills every part of the Details window but the saved path.
fn fill_details(editor: &EditorModel<'_>) {
    editor.set_deep_solve_status("Deep Solve test line".into());
    editor.set_optimize_status("Optimize test line".into());
    editor.set_deep_solve_tier_rows(ModelRc::new(VecModel::from(vec![DeepSolveTierRow {
        tier_number: "#1".into(),
        name: "Culet".into(),
        before_mast: "1.0000".into(),
        after_mast: "1.0213".into(),
        delta: "+0.0213".into(),
    }])));
    let warnings: Vec<SharedString> = COPIED_WARNINGS.map(SharedString::from).to_vec();
    editor.set_manufacturability_warnings(ModelRc::new(VecModel::from(warnings)));
    editor.set_manufacturability_warning_tiers(ModelRc::new(VecModel::from(vec![0, -1, -1])));
    editor.set_preform_fit_warning("Rough fit test line".into());
}

/// The texts of the open window's body that the copy must hold, `None` without a body.
fn body_texts(ctx: &Ctx<'_>) -> Option<Vec<String>> {
    let body = ctx.app.main_view().find_id("EditorLogPopup::body").ok()?;
    let texts = body
        .query_descendants()
        .find_all()
        .into_iter()
        .filter(|element| element.accessible_role() == Some(AccessibleRole::Text))
        .filter_map(|element| element.accessible_label())
        .map(|label| label.to_string())
        .filter(|label| !NOT_COPIED.contains(&label.as_str()))
        .collect();
    Some(texts)
}

/// Presses "Copy Details" and expects one write that holds `shown` and every warning, and the
/// message that says so.
fn copy_and_compare(ctx: &mut Ctx<'_>, shown: &[String]) {
    let ui = ctx.app.ui().clone_strong();
    let _ = harness_support::take_clipboard_writes();
    let copied = driving::press(ctx.app, Control::named("Copy Details"));
    let mut writes: Vec<String> = Vec::new();
    wait_until(Duration::from_secs(10), || {
        writes.extend(harness_support::take_clipboard_writes());
        !writes.is_empty()
    });
    let why = copied.as_ref().err().cloned();
    let once = writes.len() == 1;
    ctx.expect(
        why.is_none() && once,
        "details-copy-once",
        format!("Copy Details ({why:?}) wrote {writes:?}"),
    );
    if let Ok(credit) = copied {
        credit.judge(once);
    }
    let text = writes.first().cloned().unwrap_or_default();
    let missing: Vec<&str> = shown
        .iter()
        .map(String::as_str)
        .chain(COPIED_WARNINGS)
        .filter(|wanted| !text.contains(*wanted))
        .collect();
    ctx.expect(
        shown.iter().any(|label| label == "Deep Solve test line") && missing.is_empty(),
        "details-copy-everything",
        format!("the copy {text:?} lacks {missing:?}; the window shows {shown:?}"),
    );
    ctx.wait_for("the copy is confirmed", Duration::from_secs(10), || {
        ui.get_toast_message() == "Details copied to the clipboard."
    });
}

/// Fails when the warning's text reaches beyond the window's body or stays on one line.
fn long_warning(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.wait_for(
        "the new design's first solve ends",
        Duration::from_secs(30),
        || !editor.get_solve_running(),
    );
    // A preview frame of the first solve rewrites the warning list; let it pass.
    pump(1500);
    editor.set_manufacturability_warnings(ModelRc::new(VecModel::from(vec![SharedString::from(
        WARNING,
    )])));
    editor.set_manufacturability_warning_tiers(ModelRc::new(VecModel::from(vec![0])));
    pump(100);
    let credit = match driving::press(ctx.app, Control::named("Details")) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "details-opens", why);
            return;
        }
    };
    pump(300);
    let view = ctx.app.main_view();
    credit.judge(view.find_id("EditorLogPopup::body").is_ok());
    let found = (
        view.find_id("EditorLogPopup::warn-text"),
        view.find_id("EditorLogPopup::body"),
    );
    let (Ok(text), Ok(body)) = found else {
        ctx.expect(false, "details-warning", "Details lists no warning");
        return;
    };
    let (left, width) = (text.absolute_position().x, text.size().width);
    let (body_left, body_width) = (body.absolute_position().x, body.size().width);
    let height = text.size().height;
    ctx.expect(
        left >= body_left - 0.5 && left + width <= body_left + body_width + 0.5,
        "details-warning-inside",
        format!("the warning spans {left} + {width}, the body {body_left} + {body_width}"),
    );
    ctx.expect(
        height > ONE_LINE,
        "details-warning-wraps",
        format!("the warning is {height} px high, so it did not wrap"),
    );
    ctx.press("Escape");
    ctx.check_health("details window with a long warning");
}
