//! The presses of a reach piece and the end of a step: a press names the effect that is waited
//! for or the sentence the app must refuse it with, and nothing else counts.

use crate::support::{Ctx, HarnessApp, driving, effects::Credit, reach, waits::WORKER};
use pleochroma_cut::{harness_routes::control::Control, harness_support};
use std::time::Duration;

/// Presses `control` and waits for `effect`. A missing control or effect is a finding.
pub(in super::super) fn press_for(
    ctx: &mut Ctx<'_>,
    what: &str,
    control: Control<'_>,
    effect: &str,
    seen: impl FnMut(&HarnessApp) -> bool,
) -> bool {
    let credit = driving::press(ctx.app, control);
    judged(ctx, what, credit, effect, WORKER, seen)
}

/// Judges the press that gave `credit` by the effect it was made for.
pub(in super::super) fn judged(
    ctx: &mut Ctx<'_>,
    what: &str,
    credit: Result<Credit, String>,
    effect: &str,
    limit: Duration,
    mut seen: impl FnMut(&HarnessApp) -> bool,
) -> bool {
    let credit = match credit {
        Ok(credit) => credit,
        Err(why) => return ctx.expect(false, "coverage-reach", format!("{what}: {why}")),
    };
    let waited = reach(effect, limit, || seen(ctx.app));
    credit.judge(waited.is_ok());
    match waited {
        Ok(()) => true,
        Err(why) => ctx.expect(false, "coverage-reach", format!("{what}: {why}")),
    }
}

/// Presses `control` in a state where the app must say no with `sentence` of `kind`.
pub(in super::super) fn press_refused(
    ctx: &mut Ctx<'_>,
    what: &str,
    control: Control<'_>,
    kind: &str,
    sentence: &str,
) -> bool {
    let mark = harness_support::message_mark();
    let credit = match driving::press(ctx.app, control) {
        Ok(credit) => credit,
        Err(why) => return ctx.expect(false, "coverage-reach", format!("{what}: {why}")),
    };
    let told = ctx.expect_message(mark, kind, sentence);
    credit.judge(told);
    told
}

/// Presses `control` and waits for a captured copy that contains `text`.
pub(super) fn press_copies(
    ctx: &mut Ctx<'_>,
    what: &str,
    control: Control<'_>,
    text: &str,
) -> Option<String> {
    copies_within(ctx, what, control, text, WORKER)
}

/// [`press_copies`] with the wait as a parameter. The copy it saw, if one came.
pub(in super::super) fn copies_within(
    ctx: &mut Ctx<'_>,
    what: &str,
    control: Control<'_>,
    text: &str,
    limit: Duration,
) -> Option<String> {
    copied_by(ctx, what, control, text, limit, driving::press)
}

/// Reads the copy of a real pointer press, retaining every receipt until it has been checked.
pub(super) fn pointer_copy(
    ctx: &mut Ctx<'_>,
    what: &str,
    control: Control<'_>,
    text: &str,
) -> Option<String> {
    copied_by(ctx, what, control, text, WORKER, driving::pointer_press)
}

fn copied_by(
    ctx: &mut Ctx<'_>,
    what: &str,
    control: Control<'_>,
    text: &str,
    limit: Duration,
    press: impl FnOnce(&HarnessApp, Control<'_>) -> Result<Credit, String>,
) -> Option<String> {
    let label = format!("{what}: {}", control.label());
    report_unasked_captures(ctx, &format!("{label}, before the press"));
    let credit = match press(ctx.app, control) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "coverage-reach", format!("{label}: {why}"));
            return None;
        }
    };
    let mut copies = Vec::new();
    let asked = reach("the press copies the text", limit, || {
        copies.extend(harness_support::take_clipboard_writes());
        !copies.is_empty()
    });
    let matching = matches!(copies.as_slice(), [copy] if copy.contains(text));
    let reason = asked.err().unwrap_or_else(|| format!("received {} copy receipt(s) for the expected text", copies.len()));
    let accepted = ctx.expect(matching, "coverage-reach", format!("{label}: {reason}"));
    credit.judge(accepted);
    report_unasked_captures(ctx, &label);
    if accepted { copies.pop() } else { None }
}

/// Presses `control` and waits for an opened target that contains `target`.
pub(super) fn press_opens(
    ctx: &mut Ctx<'_>,
    what: &str,
    control: Control<'_>,
    target: &str,
) -> bool {
    opens_within(ctx, what, control, target, WORKER)
}

/// [`press_opens`] with the wait as a parameter.
pub(in super::super) fn opens_within(
    ctx: &mut Ctx<'_>,
    what: &str,
    control: Control<'_>,
    target: &str,
    limit: Duration,
) -> bool {
    let label = format!("{what}: {}", control.label());
    report_unasked_captures(ctx, &format!("{label}, before the press"));
    let credit = match driving::press(ctx.app, control) {
        Ok(credit) => credit,
        Err(why) => return ctx.expect(false, "coverage-reach", format!("{label}: {why}")),
    };
    let mut opened = Vec::new();
    let asked = reach("the press opens the target", limit, || {
        opened.extend(harness_support::take_opened());
        !opened.is_empty()
    });
    let matching = matches!(opened.as_slice(), [only] if only.contains(target));
    let reason = asked.err().unwrap_or_else(|| format!("received {} opener receipt(s) for the expected target", opened.len()));
    let accepted = ctx.expect(matching, "coverage-reach", format!("{label}: {reason}"));
    credit.judge(accepted);
    report_unasked_captures(ctx, &label);
    accepted
}

pub(in super::super) fn check_shortcuts_copy(
    ctx: &mut Ctx<'_>,
    owner: &str,
    parent: &harness_support::captures::CaptureScope,
) {
    let Some(pass) = parent.claim_smoke_pass() else {
        ctx.expect(false, "state-evidence", format!("{owner}: expected one actual smoke pass"));
        return;
    };
    let mut copies = Vec::new();
    let mut opened = Vec::new();
    let arrived = ctx.wait_for("the Shortcuts Markdown is copied", WORKER, || {
        let receipts = pass.take();
        copies.extend(receipts.copies);
        opened.extend(receipts.opens);
        !copies.is_empty() && receipts.pending == 0
    });
    let complete = matches!(copies.as_slice(), [text] if text.starts_with("## Global\n")
        && text.lines().filter(|line| line.starts_with("## ")).eq([
            "## Global", "## The Tier Table", "## The Picture", "## Angle Fields", "## Cutting Mode",
        ])
        && text.contains("Ctrl+Shift+S"));
    ctx.expect(
        arrived && complete && opened.is_empty(),
        "state-evidence",
        format!(
            "{owner}: {} copy receipt(s) and {} opener receipt(s), expected only one complete Shortcuts table",
            copies.len(), opened.len(),
        ),
    );
}


/// Ends a step: unused picker answers go; a copy or an opened target nobody asked for is a
/// finding; then the health check. Neither finding repeats the text.
pub(in super::super) fn end_step(ctx: &mut Ctx<'_>, label: &str) {
    harness_support::clear_picker_answers();
    report_unasked_captures(ctx, label);
    ctx.check_health(label);
}

pub(super) fn report_unasked_captures(ctx: &mut Ctx<'_>, label: &str) {
    harness_support::captures::require_claims();
    let copied = harness_support::take_clipboard_writes();
    let characters: usize = copied.iter().map(|text| text.chars().count()).sum();
    ctx.expect(
        copied.is_empty(),
        "coverage-reach",
        format!("{label}: a press copied {characters} characters that nobody asked for"),
    );
    let opened = harness_support::take_opened();
    ctx.expect(
        opened.is_empty(),
        "coverage-reach",
        format!("{label}: a press opened a target that nobody asked for"),
    );
}
