//! Reach the two web actions in the selected design's own menu and judge each receipt.

use super::{launch, open_design_actions, wait_design_detail};
use crate::{
    scenarios::coverage::{
        overlay_states::{Base, deny},
        overlays,
        reach_presses::{end_step, helpers::report_unasked_captures},
    },
    support::{
        Ctx, driving, effects::Credit, reach,
        smoke::{self, DenyMatch, DenyRule},
        waits::WORKER,
    },
};
use pleochroma_cut::{
    LibraryModel,
    harness_routes::control::Control,
    harness_support::captures::{CaptureKind, CaptureScope},
};
use slint::ComponentHandle;

pub(super) const STATE: &str = "Header, Design Actions Menu, design with a web page";
const MENU: &str = "Design Actions Menu";
const WEB_PAGE: &str = "https://example.invalid/harness-design";

/// The menu's rows that the plain menu state already presses.
const DENY_MENU_REST: &[DenyRule] = &[
    deny(
        DenyMatch::Contains,
        "build this design",
        "pressed by the plain Design Actions Menu state",
    ),
    deny(
        DenyMatch::Contains,
        "gem cut studio",
        "pressed by the plain Design Actions Menu state",
    ),
    deny(
        DenyMatch::Contains,
        "delete this design",
        "pressed by the plain Design Actions Menu state",
    ),
];

#[derive(Clone, Copy)]
enum WebAction {
    Open,
    Copy,
}

impl WebAction {
    const fn label(self) -> &'static str {
        match self {
            Self::Open => "Open on the Web",
            Self::Copy => "Copy Link",
        }
    }

    fn matches(self, copies: &[String], opens: &[String]) -> bool {
        match self {
            Self::Open => copies.is_empty() && opens == [WEB_PAGE],
            Self::Copy => copies == [WEB_PAGE] && opens.is_empty(),
        }
    }
}

pub(super) fn run(ctx: &mut Ctx<'_>) {
    report_unasked_captures(ctx, "before the Design Actions menu web-page state");
    let completed: usize = [WebAction::Open, WebAction::Copy]
        .into_iter()
        .map(|action| usize::from(press_web_action(ctx, action)))
        .sum();
    ctx.expect(
        completed == 2,
        "coverage-reach",
        format!("{STATE}: {completed} of 2 web actions produced their own exact receipt"),
    );
    end_step(ctx, STATE);
}

fn press_web_action(ctx: &mut Ctx<'_>, action: WebAction) -> bool {
    let label = format!("{STATE}: {}", action.label());
    if !launch(ctx, Base::Library, &label) {
        return false;
    }
    let outcome = press_in_menu(ctx, action, &label);
    let proved = match outcome {
        Ok(()) => true,
        Err(why) => ctx.expect(false, "coverage-reach", format!("{label}: {why}")),
    };
    ctx.check_health(&label) && proved
}

fn press_in_menu(ctx: &mut Ctx<'_>, action: WebAction, label: &str) -> Result<(), String> {
    wait_design_detail(ctx.app)?;
    let library = ctx.app.ui().global::<LibraryModel>();
    let mut detail = library.get_current_detail();
    detail.url = WEB_PAGE.into();
    detail.is_local = false;
    library.set_current_detail(detail);
    open_design_actions(ctx.app)?;

    let whole = ctx.app.main_view();
    let window = ctx.app.ui().window();
    let menu = driving::top_menu_scope(&whole, window, MENU)?;
    let common = smoke::deny_rules(smoke::COMMON_DENY);
    let mut enabled: Vec<_> = menu
        .controls()
        .into_iter()
        .filter(|control| {
            control.enabled
                && uiprobe::view::is_clickable_role(control.role)
                && smoke::engine_presses(control)
                && !overlays::left_alone(&common, control)
                && !overlays::left_alone(DENY_MENU_REST, control)
        })
        .map(|control| control.label)
        .collect();
    enabled.sort_unstable();
    if enabled != [WebAction::Copy.label(), WebAction::Open.label()] {
        return Err(format!("the native popup has {} eligible controls instead of the two expected web actions", enabled.len()));
    }
    let matches = Control::named(action.label()).find_all(&menu);
    let [item] = matches.as_slice() else {
        return Err("the expected web control is absent or ambiguous in its native popup".into());
    };
    if driving::center(window, item, whole.size).is_none() {
        return Err("the expected web control has no reachable point in its native popup".into());
    }

    report_unasked_captures(ctx, &format!("{label}, before the press"));
    if !ctx.check_health(&format!("{label}, before the press")) {
        return Err("the Design Actions Menu did not open cleanly".into());
    }
    let capture = CaptureScope::enter(label, CaptureKind::Checked);
    let credit = Credit::pressed(&whole.root, item);
    item.invoke_accessible_default_action();
    let checked = check_receipt(ctx, &capture.scope(), action);
    credit.judge(checked.is_ok());
    checked
}

fn check_receipt(
    ctx: &Ctx<'_>,
    capture: &CaptureScope,
    action: WebAction,
) -> Result<(), String> {
    let mut copies = Vec::new();
    let mut opens = Vec::new();
    let arrived = reach("the menu choice closes and its action finishes", WORKER, || {
        let receipts = capture.take();
        copies.extend(receipts.copies);
        opens.extend(receipts.opens);
        receipts.pending == 0
            && (!copies.is_empty() || !opens.is_empty())
            && driving::top_menu_scope(&ctx.app.main_view(), ctx.app.ui().window(), MENU).is_err()
    });
    let count = || format!("{} copy and {} opener receipt(s)", copies.len(), opens.len());
    arrived.map_err(|why| format!("{why}, {}", count()))?;
    if action.matches(&copies, &opens) {
        Ok(())
    } else {
        Err(format!("expected the action's single exact URL, received {}", count()))
    }
}
