//! Scenario: the figures card of the kit takes the keyboard.
//!
//! `figures_card_keyboard` shows the Edit card's figures card (which carries the "Keep as Trial"
//! action button and the `?` help button, the two controls that had no focus scope), opens it
//! from its folded one-line form, gives the keyboard focus to the picture, then presses Tab and
//! Space the way a keyboard user does. Each Tab moves the focus on and each Space presses
//! what has it. The action button must keep exactly one trial per press of Space and of Return,
//! and the help button must flip the figures popover exactly once per press. The window offers no
//! query for "has focus", so the focus is proved by what Space does: a control the Tab key never
//! reached would never react, and a control that reacted twice would flip back. Finally the
//! side panel's Trials view is shown with its own "Keep as Trial" kit button switched off
//! through the state the app reads (`TrialsModel.design_open`): it reports itself disabled,
//! refuses its accessibility action, and keeps one trial when it is pressed for an open design.

use super::{
    design_helpers::raise_inspector,
    Scenario,
    editor::{Card, show_edit_tab, template_design},
    existing_install,
    live_figures_caption::set_card_folded,
    main_window::{select_render_view, select_top_tab_model},
};
use crate::support::{
    Ctx, ElementHandle,
    app::{pump, wait_until},
    driving, reach, stays,
};
use pleochroma_cut::{
    BaselineModel, EditorModel, MainWindow, TrialsModel, VariantsModel, ViewportModel,
    gui::harness_show_baseline_cells,
    harness_effects::judges::one_button::{Candidate, press_problem, the_one_button},
};
use pleochroma_editor::{baseline_view::CellView, live_deltas::DeltaFigure};
use slint::{
    ComponentHandle, LogicalPosition, Model,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The action button's text.
const ACTION_LABEL: &str = "Keep as Trial";
/// The whole card's accessible label (the card is the copy button).
const CARD_LABEL: &str = "Copy the Figures";
/// Tab presses before the scenario gives up on reaching the card's buttons.
const MAX_TABS: usize = 300;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "figures_card_keyboard",
        seed: existing_install,
        run: figures_card_keyboard,
    }]
}

/// The Baseline cells the Edit card shows (five figures and Contrast).
fn cells() -> Vec<CellView> {
    let cell =
        |figure: DeltaFigure, name: &str, short: &str, value: &str, delta: &str| CellView {
            figure,
            short_label: short.to_owned(),
            text: format!("{value} {delta}"),
            tone: 0,
            tooltip: String::new(),
            name: name.to_owned(),
            value: value.to_owned(),
            delta: delta.to_owned(),
            flag: false,
        };
    vec![
        cell(
            DeltaFigure::Brilliance,
            "Brilliance",
            "Bril.",
            "62.1 %",
            "+1.8",
        ),
        cell(DeltaFigure::Fire, "Fire", "Fire", "0.42", "+0.01"),
        cell(
            DeltaFigure::Scintillation,
            "Scintillation",
            "Scint.",
            "61.2 %",
            "-0.4",
        ),
        cell(
            DeltaFigure::Windowing,
            "Windowing",
            "Wind.",
            "9.0 %",
            "-0.7",
        ),
        cell(
            DeltaFigure::Extinction,
            "Extinction",
            "Ext.",
            "28.9 %",
            "-1.1",
        ),
        cell(DeltaFigure::Contrast, "Contrast", "Contr.", "27.3", "+9"),
    ]
}

/// The number of trials the table holds.
fn trial_count(ui: &MainWindow) -> usize {
    ui.global::<TrialsModel>().get_rows().row_count()
}

/// The one button labelled `ACTION_LABEL` of the Trials view that has a size.
fn trials_keep_button(ctx: &Ctx<'_>) -> Result<ElementHandle, String> {
    let view = ctx.app.main_view();
    let labelled: Vec<ElementHandle> = view
        .root
        .query_descendants()
        .match_inherits("TrialsView")
        .find_all()
        .iter()
        .flat_map(|trials| trials.query_descendants().find_all())
        .filter(|element| {
            element
                .accessible_label()
                .is_some_and(|label| label.as_str() == ACTION_LABEL)
        })
        .collect();
    let candidates: Vec<Candidate> = labelled
        .iter()
        .map(|element| Candidate {
            is_button: element.accessible_role() == Some(AccessibleRole::Button),
            width: element.size().width,
            height: element.size().height,
            enabled: element.accessible_enabled(),
        })
        .collect();
    let at = the_one_button(&candidates)?;
    labelled
        .into_iter()
        .nth(at)
        .ok_or_else(|| format!("no element at place {at}"))
}

/// Gives the keyboard focus to the picture the way a pointer press on it does
/// (`viewport_focus.focus()` in `solid_viewport.slint`): a point below the figures card, inside
/// the picture. Tab then enters the viewport's overlays (the card's own buttons) instead of
/// walking the window's header and library controls, whose Space presses would switch the
/// interface mode and hide the very buttons this scenario checks.
fn focus_viewport(ctx: &Ctx<'_>) {
    let view = ctx.app.main_view();
    let Some(card) = view.by_label(CARD_LABEL).into_iter().next() else {
        return;
    };
    let origin = card.absolute_position();
    let size = card.size();
    let at = LogicalPosition::new(origin.x + 24.0, origin.y + size.height + 32.0);
    let window = ctx.app.ui().window();
    window.dispatch_event(WindowEvent::PointerMoved { position: at });
    window.dispatch_event(WindowEvent::PointerPressed {
        position: at,
        button: PointerEventButton::Left,
    });
    window.dispatch_event(WindowEvent::PointerReleased {
        position: at,
        button: PointerEventButton::Left,
    });
    pump(80);
}

/// Tab to the card's two buttons and press Space on each: the action button keeps exactly one
/// trial per Space and per Return, the ? button flips its popover once per press.
fn tab_to_card_buttons(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let viewport = ui.global::<ViewportModel>();
    viewport.set_figures_help_open(false);
    pump(200);
    focus_viewport(ctx);
    let trials_before = trial_count(ui);
    let mut kept = false;
    let mut helped = false;
    for _ in 0..MAX_TABS {
        driving::stroke(ui.window(), Key::Tab);
        let (trials, help) = (trial_count(ui), viewport.get_figures_help_open());
        driving::stroke(ui.window(), " ");
        // The Trials list lands on the editor's next tick: give the row a moment to appear.
        let pressed_action = wait_until(Duration::from_millis(500), || trial_count(ui) > trials);
        let pressed_help = viewport.get_figures_help_open() != help;
        if pressed_action && !kept {
            kept = true;
            ctx.expect(
                trial_count(ui) == trials_before + 1,
                "kit-keyboard-action-once",
                "Space on the action button kept more or fewer than one trial",
            );
            // Return on the same focused button acts the same, once.
            let before_return = trial_count(ui);
            driving::stroke(ui.window(), Key::Return);
            let returned = wait_until(Duration::from_millis(500), || {
                trial_count(ui) > before_return
            });
            ctx.expect(
                returned && trial_count(ui) == before_return + 1,
                "kit-keyboard-action-return-once",
                "Return on the action button kept more or fewer than one trial",
            );
        }
        if pressed_help && !helped {
            helped = true;
            ctx.expect(
                viewport.get_figures_help_open(),
                "kit-keyboard-help-once",
                "Space on the ? button flipped the popover an even number of times",
            );
            // The popover steals nothing from the card: a second Space closes it again, once.
            driving::stroke(ui.window(), " ");
            ctx.expect(
                !viewport.get_figures_help_open(),
                "kit-keyboard-help-twice",
                "a second Space on the ? button did not close the popover",
            );
        }
        if kept && helped {
            break;
        }
    }
    ctx.expect(
        kept,
        "kit-keyboard-action-reached",
        "Tab and Space never pressed the card's action button",
    );
    ctx.expect(
        helped,
        "kit-keyboard-help-reached",
        "Tab and Space never pressed the card's ? button",
    );
}

/// A disabled kit button refuses its action. The side panel's Trials view carries its own
/// "Keep as Trial" kit button, whose `enabled` follows `TrialsModel.design_open`. Folded, the
/// card's own action button is not mounted, so the button found is the kit one.
fn disabled_keep_button_refuses_action(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let viewport = ui.global::<ViewportModel>();
    viewport.set_figures_folded(true);
    press_the_trials_button(ctx, ui);
    viewport.set_figures_folded(false);
    pump(200);
}

/// Presses the Trials view's button switched off and then switched on.
fn press_the_trials_button(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    // A 768 px dock scrolls, so the Inspector below the tier table is clipped off screen and its
    // Trials view is not in the accessibility tree: read the kit button in a tall dock.
    raise_inspector(ctx.app);
    editor.set_inspector_tab(4);
    ui.global::<VariantsModel>().set_view(2);
    pump(400);
    let trials_model = ui.global::<TrialsModel>();
    let disabled_before = trial_count(ui);
    trials_model.set_design_open(false);
    pump(300);
    match trials_keep_button(ctx) {
        Ok(button) => {
            let enabled = button.accessible_enabled();
            button.invoke_accessible_default_action();
            // The judgement below reads the count; this only gives a wrong press time.
            stays("the number of trials", Duration::from_millis(500), || {
                trial_count(ui) == disabled_before
            })
            .ok();
            if let Some(why) = press_problem(enabled, false, disabled_before, trial_count(ui)) {
                ctx.expect(false, "kit-keyboard-disabled-refuses-action", why);
            }
        }
        Err(why) => {
            ctx.expect(false, "kit-keyboard-trials-button", why);
        }
    }
    trials_model.set_design_open(true);
    pump(300);
    match trials_keep_button(ctx) {
        Ok(button) => {
            let enabled = button.accessible_enabled();
            let before = trial_count(ui);
            button.invoke_accessible_default_action();
            reach("one more trial", Duration::from_secs(5), || {
                trial_count(ui) > before
            })
            .ok();
            if let Some(why) = press_problem(enabled, true, before, trial_count(ui)) {
                ctx.expect(false, "kit-keyboard-enabled-acts", why);
            }
        }
        Err(why) => {
            ctx.expect(false, "kit-keyboard-trials-button", why);
        }
    }
}

/// Tab to the card's two buttons and press Space on each.
fn figures_card_keyboard(ctx: &mut Ctx<'_>) {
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
    select_top_tab_model(ctx.app, 0);
    select_render_view(ctx.app, 1);
    let baseline = ui.global::<BaselineModel>();
    baseline.set_has_baseline(true);
    harness_show_baseline_cells(&ui, &cells());
    pump(300);
    // The Trials list is filled only while its view is on screen: show it so every Keep as
    // Trial shows up as a new row.
    editor.set_inspector_tab(4);
    ui.global::<VariantsModel>().set_view(2);
    pump(400);
    // Beside the side panel the picture is narrow, so the card starts folded to one line
    // without its action and ? buttons: its own fold button opens it (as in `aset_figures`).
    set_card_folded(ctx, false);
    ctx.expect(
        ctx.app.main_view().has(ACTION_LABEL),
        "kit-keyboard-action-shown",
        format!("the Edit figures card shows no {ACTION_LABEL:?} button"),
    );
    tab_to_card_buttons(ctx, &ui);
    disabled_keep_button_refuses_action(ctx, &ui);
    ctx.check_health("figures card pressed with the keyboard");
}
