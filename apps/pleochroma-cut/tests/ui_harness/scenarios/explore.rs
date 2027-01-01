//! Scenario: Design Paths, driven through the controls and the model, never through a run.
//!
//! `paths_view_and_gallery` reaches the Paths view from the Optimize tab in the Advanced interface
//! (the segment "Paths") and in the Simple interface (the button "Explore Paths..." and the link
//! "‹ Back to Optimize"), answers the form's controls (run size, "Rate Tilt Over", the option rows),
//! then writes a result to `PathsModel` the way the desktop glue writes it and drives what the
//! controls do with it: the compact list, the gallery, the preview bar and "Back to Paths", the
//! detail page and "All Paths", "Close", and the pop-out window and "Dock".
//!
//! The window is made tall (and the inspector with it) before every lookup: the Paths view sits
//! under the tier table in the scrolling dock, and a control scrolled out of view is not in the
//! tree a lookup searches. The size sweeps run in the user's own layout. Every finding about a
//! missing control prints the state that decided it.
//!
//! No run starts. The glue answers every callback with its own (empty) state, which writes the cards
//! away again, so the result is written again after each press that reaches it; what is asserted is
//! what the components write themselves (the in-out properties and the labels that show), not what a
//! result would do on the Rust side.

use super::{
    Scenario,
    design_helpers::raise_inspector,
    editor::{Card, show_edit_tab, template_design},
    existing_install,
};
use crate::support::{
    Ctx, ElementHandle, SecondaryWindow, WindowView, app::pump, driving, effects::Credit,
};
use pleochroma_cut::{
    EditorModel, MainWindow, OptimizeModel, PathsAlone, PathsBadge, PathsBaseTile, PathsCard,
    PathsChip, PathsModel, PathsPictures, PathsWeaknessRow, PreferencesModel,
    gui::harness_show_paths_result, harness_routes::control::Control, harness_support,
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::time::Duration;

/// `EditorModel.inspector_tab` of the Optimize tab.
const OPTIMIZE_TAB: i32 = 2;
/// How often a result is written again while the glue answers with its own state.
const WRITES: usize = 10;
/// How many cards the dismiss-all step says were dismissed.
const DISMISSED_ALL: i32 = 2;

mod variant;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "paths_view_and_gallery",
            seed: existing_install,
            run: view_and_gallery,
        },
        Scenario {
            name: "a_path_menu_saves_a_variant_without_applying",
            seed: existing_install,
            run: variant::a_path_menu_saves_a_variant_without_applying,
        },
    ]
}

// ---------------------------------------------------------------------------------------------
// The data
// ---------------------------------------------------------------------------------------------

/// A model of `items`.
fn rows<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

/// A delta chip.
fn chip(text: &str, tone: i32) -> PathsChip {
    PathsChip {
        text: text.into(),
        tone,
        ..Default::default()
    }
}

/// One path card with a meet badge.
fn card(id: i32, title: &str) -> PathsCard {
    PathsCard {
        id,
        title: title.into(),
        addresses: "Addresses: viewer's reflection in the center".into(),
        sentence: "Adds 5 culet facets at 38.0°: the viewer's reflection in the center shrinks from 37 % to 6 %.".into(),
        status_line: "Cuts to meet points; the girdle stays level.".into(),
        badges: rows(vec![PathsBadge {
            text: "Meet-point".into(),
            tone: 1,
            tooltip: "Every depth is a point the cutter can cut to.".into(),
        }]),
        chips: rows(vec![
            chip("Center reflection 6 % −31", 1),
            chip("Brilliance 84.1 −0.8", 0),
        ]),
        rocked_tilt_deg: 10,
        ..Default::default()
    }
}

/// A result of two paths with a sensing result, the way the glue writes it.
fn write_result(model: &PathsModel<'_>) {
    model.set_has_sensing(true);
    model.set_weaknesses(rows(vec![PathsWeaknessRow {
        sentence: "About 37 % of the center mirrors the viewer, so it goes dark when you look straight down.".into(),
        tooltip: "Center observer share 37 %".into(),
        link: "Show in Path-Traced".into(),
        layer: 1,
        ..Default::default()
    }]));
    model.set_has_base(true);
    model.set_has_result(true);
    model.set_base_tile(PathsBaseTile {
        title: "Your design now".into(),
        chips: rows(vec![chip("Center reflection 37 %", 0)]),
        rocked_tilt_deg: -10,
    });
    model.set_cards(rows(vec![
        card(0, "Culet facets"),
        card(1, "Deeper pavilion"),
    ]));
    model.set_card_pictures(rows(vec![PathsPictures::default(); 2]));
    model.set_summary("2 paths · Standard run · figures under the grading tray".into());
    model.set_tried_line("11 move types, 214 designs tried.".into());
}

/// Writes the result until the cards have stayed. Returns whether they did.
fn feed(ui: &MainWindow) -> bool {
    let model = ui.global::<PathsModel>();
    for _ in 0..WRITES {
        write_result(&model);
        pump(250);
        if model.get_cards().row_count() == 2 {
            return true;
        }
    }
    false
}

// ---------------------------------------------------------------------------------------------
// Reaching the controls
// ---------------------------------------------------------------------------------------------

/// How many labels of the inspector a finding lists at most.
const LABELS_SHOWN: usize = 60;

/// The layout the scenario switches between: the user's laptop layout for the size sweeps, the tall
/// one for every lookup.
#[derive(Debug, Clone, Copy)]
struct Reach {
    /// `EditorModel.inspector_height` the app started with.
    inspector_height: f32,
}

impl Reach {
    /// Makes the window and the inspector tall so the whole Paths view is on screen.
    fn raise(ctx: &Ctx<'_>) {
        raise_inspector(ctx.app);
    }

    /// Sweeps the main window in the laptop layout (the started inspector height), then raises again.
    fn sweep(self, ctx: &mut Ctx<'_>, label: &str) {
        ctx.app
            .ui()
            .global::<EditorModel>()
            .set_inspector_height(self.inspector_height);
        ctx.sweep_main_at_sizes(label);
        Self::raise(ctx);
    }
}

/// The rectangle of an element as text, or that it is not in the tree.
fn rect_of(found: Option<ElementHandle>) -> String {
    found.map_or_else(
        || "not in the tree".to_owned(),
        |element| {
            let at = element.absolute_position();
            let size = element.size();
            format!(
                "at ({:.0}, {:.0}), {:.0}x{:.0}",
                at.x, at.y, size.width, size.height
            )
        },
    )
}

/// Where the dock's scroll area and the inspector sit in the window (the harness cannot read the
/// scroll offset itself).
fn dock_line(view: &WindowView) -> String {
    let dock = view
        .root
        .query_descendants()
        .match_id("EditorView::dock_scroll")
        .find_first();
    let inspector = view
        .root
        .query_descendants()
        .match_inherits("EditorInspector")
        .find_first();
    format!(
        "dock scroll area {} (its scroll offset cannot be read), inspector {}",
        rect_of(dock),
        rect_of(inspector)
    )
}

/// The labels the inspector shows, in document order.
fn inspector_labels(view: &WindowView) -> String {
    let Some(root) = view
        .root
        .query_descendants()
        .match_inherits("EditorInspector")
        .find_first()
    else {
        return "the inspector is not in the tree".to_owned();
    };
    let labels = WindowView::subtree("EditorInspector", root, view.size).labels();
    let total = labels.len();
    let shown: Vec<String> = labels.into_iter().take(LABELS_SHOWN).collect();
    format!("{total} label(s) in the inspector: {}", shown.join(" | "))
}

/// The window, the interface level and the inspector.
fn layout_line(ctx: &Ctx<'_>) -> String {
    let ui = ctx.app.ui();
    let editor = ui.global::<EditorModel>();
    let (width, height) = ctx.app.main_view().size;
    format!(
        "window {width:.0}x{height:.0}, Simple interface {}, inspector tab {} (Optimize is {OPTIMIZE_TAB}), collapsed {}, height {:.0}, solve running {}",
        ui.global::<PreferencesModel>().get_simple_mode(),
        editor.get_inspector_tab(),
        editor.get_inspector_collapsed(),
        editor.get_inspector_height(),
        editor.get_solve_running()
    )
}

/// What the Paths view and its gallery are doing.
fn paths_line(ui: &MainWindow) -> String {
    let model = ui.global::<PathsModel>();
    format!(
        "Paths: active {}, running {}, looking {}, result {}, {} card(s), gallery open {}, popped out {}, cover layout {}, gallery mode {}",
        model.get_active(),
        model.get_running(),
        model.get_looking(),
        model.get_has_result(),
        model.get_cards().row_count(),
        model.get_gallery_open(),
        model.get_popped_out(),
        model.get_cover_layout(),
        model.get_mode()
    )
}

/// The state that decides a lookup, for the text of a finding.
fn describe(ctx: &Ctx<'_>) -> String {
    let view = ctx.app.main_view();
    format!(
        "state: {}; {}; {}; {}",
        layout_line(ctx),
        paths_line(ctx.app.ui()),
        dock_line(&view),
        inspector_labels(&view)
    )
}

/// Records a finding `name` with `detail` and the state of the window when `condition` is false;
/// returns `condition`.
fn check(ctx: &mut Ctx<'_>, condition: bool, name: &str, detail: impl Into<String>) -> bool {
    if !condition {
        let text = format!("{}; {}", detail.into(), describe(ctx));
        ctx.expect(false, name, text);
    }
    condition
}

// ---------------------------------------------------------------------------------------------
// The steps
// ---------------------------------------------------------------------------------------------

/// Whether the main window shows a control or text labelled `label`.
fn shows(ctx: &Ctx<'_>, label: &str) -> bool {
    ctx.app.main_view().has(label)
}

/// Presses `label` and records a finding (with the state) when no such control is there.
fn press(ctx: &mut Ctx<'_>, label: &str) -> Option<Credit> {
    driving::press(ctx.app, Control::named(label))
        .inspect_err(|why| {
            let detail = format!("no control labeled {label:?} was found: {why}");
            check(ctx, false, "paths-control", detail);
        })
        .ok()
}

/// Presses `label`. A missing control of `FORM_LABELS` was reported by `check_form_controls`
/// and is not reported again.
fn press_known(ctx: &mut Ctx<'_>, label: &str) -> Option<Credit> {
    if shows(ctx, label) || !FORM_LABELS.contains(&label) {
        press(ctx, label)
    } else {
        None
    }
}

/// Switches the interface level through the preference the header's pill writes.
fn set_simple(ctx: &Ctx<'_>, simple: bool) {
    let preferences = ctx.app.ui().global::<PreferencesModel>();
    preferences.set_simple_mode(simple);
    preferences.invoke_simple_mode_changed(simple);
    pump(400);
}

/// A design in the editor, the Optimize tab showing, the editor idle, the window tall.
fn open_optimize(ctx: &mut Ctx<'_>) -> Option<Reach> {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.wait_for(
        "the new design's first solve ends",
        Duration::from_secs(30),
        || !editor.get_solve_running(),
    );
    editor.set_inspector_tab(OPTIMIZE_TAB);
    editor.set_inspector_collapsed(false);
    let reach = Reach {
        inspector_height: editor.get_inspector_height(),
    };
    Reach::raise(ctx);
    Some(reach)
}

/// The controls of the form the Paths view shows from the start.
const FORM_LABELS: [&str; 9] = [
    "Look at This Design",
    "Explore Paths",
    "Quick",
    "Standard",
    "Thorough",
    "Rate Tilt Over ±30°",
    "Rate Tilt Over ±90°, all tilts",
    "Add Facets",
    "Keep Meet Points",
];

/// One finding naming every control of the form the view does not show.
fn check_form_controls(ctx: &mut Ctx<'_>) {
    let view = ctx.app.main_view();
    let missing: Vec<String> = FORM_LABELS
        .iter()
        .filter(|label| !view.has(label))
        .map(|label| format!("{label:?}"))
        .collect();
    check(
        ctx,
        missing.is_empty(),
        "paths-view-control",
        format!(
            "the Paths view shows no control labeled {}",
            missing.join(", ")
        ),
    );
}

/// The run size, "Rate Tilt Over" and an option row of the form.
fn answer_form(ctx: &mut Ctx<'_>, model: &PathsModel<'_>) {
    // The run size.
    for (label, size) in [("Quick", 0), ("Thorough", 2), ("Standard", 1)] {
        if let Some(credit) = press_known(ctx, label) {
            credit.judge(check(
                ctx,
                model.get_size() == size,
                "paths-run-size",
                format!(
                    "pressing {label:?} left the run size at {}",
                    model.get_size()
                ),
            ));
        }
    }
    // "Rate Tilt Over".
    if let Some(credit) = press_known(ctx, "Rate Tilt Over ±90°, all tilts") {
        credit.judge(check(
            ctx,
            model.get_tilt_rating() == 1,
            "paths-tilt-90",
            "\"Rate Tilt Over ±90°\" did not set the rating to 1",
        ));
        // Only a rating of 1 lets the press of the other segment show a change.
        if model.get_tilt_rating() == 1
            && let Some(credit) = press_known(ctx, "Rate Tilt Over ±30°")
        {
            credit.judge(check(
                ctx,
                model.get_tilt_rating() == 0,
                "paths-tilt-30",
                "\"Rate Tilt Over ±30°\" did not set the rating back to 0",
            ));
        }
    }
    // An option row flips and flips back.
    let before = model.get_add_facets();
    if let Some(credit) = press_known(ctx, "Add Facets") {
        credit.judge(check(
            ctx,
            model.get_add_facets() != before,
            "paths-option-row",
            "the option row \"Add Facets\" did not flip",
        ));
        if let Some(back) = press(ctx, "Add Facets") {
            back.judge(model.get_add_facets() == before);
        }
    }
}

/// The segment "Paths" in the Advanced interface, then the form's controls.
fn advanced_form(ctx: &mut Ctx<'_>, reach: Reach) {
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<PathsModel>();
    check(
        ctx,
        !model.get_active(),
        "paths-starts-closed",
        "the Paths view is showing before anything asked for it",
    );
    let Some(segment) = press(ctx, "Paths") else {
        return;
    };
    pump(300);
    let active = check(
        ctx,
        model.get_active(),
        "paths-segment",
        "the segment \"Paths\" did not switch the Optimize tab to the Paths view",
    );
    segment.judge(active);
    check_form_controls(ctx);
    let back_link = shows(ctx, "Back to Optimize");
    check(
        ctx,
        !back_link,
        "paths-no-back-link",
        "the Advanced interface shows the link \"Back to Optimize\" (it has the segment)",
    );
    answer_form(ctx, &model);
    ctx.check_health("Paths view, Advanced");
    reach.sweep(ctx, "Optimize tab, Paths view, Advanced");
}

/// Writes the result and checks "Explore Again" shows with it.
fn result_in_list(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let fed = feed(ui);
    let cards = ui.global::<PathsModel>().get_cards().row_count();
    if !check(
        ctx,
        fed,
        "paths-result-written",
        format!(
            "the result written to PathsModel did not stay in place ({cards} of 2 card(s) after {WRITES} writes)"
        ),
    ) {
        return;
    }
    let again = shows(ctx, "Explore Again");
    check(
        ctx,
        again,
        "paths-explore-again",
        "the view shows no \"Explore Again\" after a result",
    );
}

/// The open gallery: its title, its mode and the size sweeps.
fn gallery_shown(ctx: &mut Ctx<'_>, ui: &MainWindow, reach: Reach) {
    let model = ui.global::<PathsModel>();
    feed(ui);
    let title = shows(ctx, "Design Paths Gallery");
    check(
        ctx,
        title,
        "paths-gallery-shown",
        "the gallery is open but shows no \"Design Paths Gallery\"",
    );
    check(
        ctx,
        model.get_mode() != 0,
        "paths-gallery-mode",
        "the open gallery reports mode 0 (not shown)",
    );
    ctx.check_health("Paths gallery");
    reach.sweep(ctx, "Design place, Paths gallery");
}

/// The preview bar: the viewport alone, "Back to Paths" puts the gallery back.
fn preview_bar(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let model = ui.global::<PathsModel>();
    feed(ui);
    model.set_previewed(0);
    model.set_alone(PathsAlone::Preview);
    model.set_alone_text("Previewing: Culet facets".into());
    pump(300);
    let bar = shows(ctx, "Back to Paths");
    if check(
        ctx,
        bar,
        "paths-preview-bar",
        "the preview bar shows no \"Back to Paths\"",
    ) && let Some(credit) = press(ctx, "Back to Paths")
    {
        credit.judge(check(
            ctx,
            model.get_alone() == PathsAlone::No,
            "paths-back-to-paths",
            "\"Back to Paths\" left the viewport alone under the bar",
        ));
    }
    model.set_previewed(-1);
    model.set_alone(PathsAlone::No);
}

/// The detail page (Advanced): "More about <title>" opens it, "All Paths" closes it.
fn detail_page(ctx: &mut Ctx<'_>, ui: &MainWindow, reach: Reach) {
    let model = ui.global::<PathsModel>();
    let _ = harness_show_paths_result(ui, 2, false);
    pump(300);
    let title = model.get_cards().row_data(0).map_or_default(|card| card.title);
    if let Some(credit) = press(ctx, &format!("More about {title}")) {
        credit.judge(check(
            ctx,
            model.get_detail_open(),
            "paths-detail-open",
            "\"More\" on a card did not open the detail page",
        ));
        pump(300);
        let page = shows(ctx, "Path Detail") || shows(ctx, "All Paths");
        check(
            ctx,
            page,
            "paths-detail-shown",
            "the detail page is open but shows neither \"Path Detail\" nor \"All Paths\"",
        );
        ctx.check_health("Paths detail page");
        reach.sweep(ctx, "Design place, Paths detail page");
        if let Some(credit) = press(ctx, "All Paths") {
            credit.judge(check(
                ctx,
                !model.get_detail_open(),
                "paths-detail-close",
                "\"All Paths\" left the detail page open",
            ));
        }
    }
    model.invoke_close_detail();
}

/// "Close" ends the gallery.
fn close_gallery(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let model = ui.global::<PathsModel>();
    feed(ui);
    if let Some(credit) = press(ctx, "Close") {
        credit.judge(check(
            ctx,
            !model.get_gallery_open(),
            "paths-gallery-close",
            "\"Close\" left the gallery open",
        ));
    }
    ctx.check_health("Paths gallery closed");
}

/// The list, the gallery, the preview bar, the detail page and "Close". The steps after the
/// gallery depend on it: when it does not open, that is reported once and they are left out.
fn gallery_pages(ctx: &mut Ctx<'_>, reach: Reach) {
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<PathsModel>();
    if !model.get_active() {
        pleochroma_cut::gui::harness_show_paths_view(&ui);
        pump(300);
    }
    result_in_list(ctx, &ui);
    if !super::explore_levels::press_gallery_link(ctx, &ui) {
        ctx.check_health("Paths gallery (not opened)");
        return;
    }
    gallery_shown(ctx, &ui, reach);
    preview_bar(ctx, &ui);
    detail_page(ctx, &ui, reach);
    close_gallery(ctx, &ui);
}

/// What the glue writes after every card was dismissed: a result, no card, a count.
fn write_all_dismissed(model: &PathsModel<'_>) {
    write_result(model);
    model.set_cards(rows(Vec::<PathsCard>::new()));
    model.set_card_pictures(rows(Vec::<PathsPictures>::new()));
    model.set_dismissed_count(DISMISSED_ALL);
}

/// With every card dismissed the inspector itself shows the way back,
/// "Show dismissed (n)"; pressing it reaches the glue (which answers with its own state, so the
/// count the test wrote is replaced) and the link is gone with the count.
fn dismiss_all_route(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let model = ui.global::<PathsModel>();
    if !model.get_active() {
        pleochroma_cut::gui::harness_show_paths_view(ui);
    }
    let link = format!("Show dismissed ({DISMISSED_ALL})");
    let mut shown = false;
    for _ in 0..WRITES {
        write_all_dismissed(&model);
        pump(250);
        shown = shows(ctx, &link);
        if shown {
            break;
        }
    }
    if !check(
        ctx,
        shown,
        "paths-dismiss-all-route",
        format!("with every card dismissed the inspector shows no {link:?}"),
    ) {
        return;
    }
    if let Some(credit) = press(ctx, &link) {
        pump(300);
        let restored = model.get_dismissed_count() != DISMISSED_ALL && !shows(ctx, &link);
        credit.judge(check(
            ctx,
            restored,
            "paths-dismiss-all-restore",
            format!(
                "pressing {link:?} did not reach the glue (the count is still the one written)"
            ),
        ));
    }
    ctx.check_health("Paths view after Show dismissed");
}

/// The pop-out window, through the callback the gallery's header calls, and its "Dock" button.
fn pop_out_and_dock(ctx: &mut Ctx<'_>, model: &PathsModel<'_>) {
    model.invoke_pop_out();
    pump(500);
    check(
        ctx,
        model.get_popped_out(),
        "paths-pop-out",
        "\"Pop Out\" did not mark the gallery as popped out",
    );
    let window = harness_support::paths_window();
    let holds_the_run = window.is_some_and(|window| {
        let popped = window.global::<PathsModel>();
        let cards = model.get_cards().row_count();
        cards > 0
            && popped.get_cards().row_count() == cards
            && popped.get_summary() == model.get_summary()
    });
    check(
        ctx,
        holds_the_run,
        "paths-pop-out-cards",
        "the pop-out window does not show the cards and the summary of the main window",
    );
    let dock = Control::named("Dock").in_window(SecondaryWindow::Paths);
    let credit = match driving::press(ctx.app, dock) {
        Ok(credit) => credit.drives("PathsModel.dock"),
        Err(why) => {
            ctx.expect(false, "paths-dock-button", why);
            return;
        }
    };
    pump(500);
    let docked = !model.get_popped_out() && model.get_gallery_open();
    check(
        ctx,
        docked,
        "paths-dock",
        "\"Dock\" did not bring the gallery back inline",
    );
    credit.judge(docked);
    model.invoke_close_gallery();
    pump(300);
    ctx.check_health("Paths window docked");
}

/// Simple: no segment; the button under Optimize opens the view, the link goes back.
fn simple_interface(ctx: &mut Ctx<'_>, ui: &MainWindow, reach: Reach) {
    let model = ui.global::<PathsModel>();
    ui.global::<OptimizeModel>().invoke_show_view(0);
    set_simple(ctx, true);
    Reach::raise(ctx);
    let button = shows(ctx, "Explore Paths...");
    check(
        ctx,
        button,
        "paths-simple-button",
        "the Simple interface's Optimize tab shows no \"Explore Paths...\" button",
    );
    // The segment must be absent from the tree, not merely inactive; a
    // visible but inactive "Paths" segment must fail the check.
    let segment = shows(ctx, "Paths");
    check(
        ctx,
        !segment && !model.get_active(),
        "paths-simple-no-segment",
        "the Simple interface shows the segment \"Paths\" (or the Paths view is active before the button)",
    );
    if button && let Some(credit) = press(ctx, "Explore Paths...") {
        credit.judge(check(
            ctx,
            model.get_active(),
            "paths-simple-open",
            "\"Explore Paths...\" did not open the Paths view",
        ));
        let back = shows(ctx, "Back to Optimize");
        check(
            ctx,
            back,
            "paths-simple-back-link",
            "the Paths view of the Simple interface shows no \"Back to Optimize\" link",
        );
        ctx.check_health("Paths view, Simple");
        reach.sweep(ctx, "Optimize tab, Paths view, Simple");
        if back && let Some(credit) = press(ctx, "Back to Optimize") {
            credit.judge(check(
                ctx,
                !model.get_active(),
                "paths-simple-back",
                "\"Back to Optimize\" left the Paths view open",
            ));
        }
    }
    set_simple(ctx, false);
    ctx.check_health("Paths, Advanced interface again");
}

/// The pop-out window and "Dock", and the Simple interface's way in and back.
fn window_and_simple(ctx: &mut Ctx<'_>, reach: Reach) {
    let ui = ctx.app.ui().clone_strong();
    pop_out_and_dock(ctx, &ui.global::<PathsModel>());
    simple_interface(ctx, &ui, reach);
}

/// The whole journey.
fn view_and_gallery(ctx: &mut Ctx<'_>) {
    let Some(reach) = open_optimize(ctx) else {
        return;
    };
    advanced_form(ctx, reach);
    gallery_pages(ctx, reach);
    let ui = ctx.app.ui().clone_strong();
    dismiss_all_route(ctx, &ui);
    window_and_simple(ctx, reach);
}
