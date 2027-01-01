//! Scenarios: the popover "How the Figures Are Measured".
//!
//! It describes the figures of the card that opened it. The view card is fed values unlike
//! those of any real design, built by the production rule (`figure_readout`, `pleo_light`,
//! `figure_notes`); the editor card shows what the app itself rates for a real design. One
//! scenario takes everything from real results of a library design's picture. Every text is
//! read from the elements of the popover alone, and every expected sentence is written here.

use super::{
    Scenario,
    aset_figures::{open_live_card, set_interface},
    editor::{Card, show_edit_tab, template_design},
    existing_install,
    live_figures_caption::{dark_map, library_view, set_head, wait_caption},
    main_window::select_render_view,
    secondary_windows::wait_open,
};
use crate::support::{
    Ctx, SecondaryWindow,
    app::{DEFAULT_SIZE, pump, settle},
    driving,
};
use pleochroma::color::metrics::{ActiveEnergy, HeadLadder, LightBudget};
use pleochroma_cut::{
    BaselineModel, EditorModel, HelpModel, MainWindow, PleoLightState,
    ViewportModel,
    gui::{
        help::{close_help_window, manual, topics},
        light_rows::{figure_notes, pleo_light},
    },
    harness_routes::control::Control,
    harness_support,
};
use pleochroma_editor::rating::{FigureReadout, MeasuredView, figure_readout};
use slint::{ComponentHandle, Model};
use std::time::Duration;

mod fire_rows;
mod small_windows;

const HELP_LABEL: &str = "How these figures are measured";
/// The "?" beside a Deep Solve result in Details.
const DEEP_HELP: &str = "Help: Open the manual page on Deep Solve";
const MANUAL_LINK: &str = "Open in the Manual";
const HEADING: &str = "Where the light goes";
const COMPARISON: &str = "For comparison";
/// A window height at which the popover shows everything without scrolling.
const TALL: u32 = 2800;
/// How long one evaluation may take in a debug build.
const WAIT: Duration = Duration::from_secs(60);
const LISTS: &str = "The figures add up those lists.";
const TRAY: &str = "The tray is not rated: on white paper and on black velvet a stone has the \
                    same figures. Glare is counted in full, whatever the Surface Glare control \
                    shows in the picture.";
const CLEAR: &str = "The figures describe the cut as a clear stone: body color and inclusions \
                     are not part of them.";
const WHITE_PAPER: &str = "In this light 100 % is a sheet of white paper lying where the tray is.";
const VIEW_CAPTION: &str = "Under Light Tent, no head shadow, shown as Ruby";
const EDITOR_CAPTION: &str = "Under the grading tray, head shadow 16\u{b0}";
/// The row of the fed view's ladder.
const VIEW_SKIES: &str =
    "Other skies: even 61 % \u{b7} fading 55 % \u{b7} brightest at 45\u{b0} 48 %";
/// The three rows of [`full_view`] after [`VIEW_SKIES`].
const VIEW_FIRE_AND_ROCK: [&str; 3] = [
    "Rock difference 97",
    "Fire not judged 83 %",
    "Mean color spread 7.25\u{b0}",
];
/// The terms and their definitions.
const DEFINITIONS: [(&str, &str); 12] = [
    (
        "Brilliance",
        "Light that went through the stone and comes from a lit direction your head does not \
         hide.",
    ),
    ("Glare", "Light the first surface reflects to you."),
    (
        "Head shadow",
        "Light that would reach you if your head were not in the way.",
    ),
    (
        "Leak",
        "Light that goes through the stone and out of the pavilion.",
    ),
    (
        "Dark sky",
        "Light that leaves through the crown toward the dark half of the room. The reflection \
         off a pavilion facet you see directly, at a steep tilt, counts here too: a setting \
         covers that side of the stone, so it is dark.",
    ),
    (
        "Windowing",
        "Spots where at least half the light leaks: see-through.",
    ),
    (
        "Extinction",
        "Spots where less light than middle gray comes through the stone, and that are not \
         windows.",
    ),
    (
        "Fire",
        "Light that comes back able to show a spectral color under a small lamp.",
    ),
    (
        "Scintillation",
        "How much a spot of the face changes between bright and dark when the stone rocks by \
         3\u{b0}.",
    ),
    (
        "Contrast",
        "How strongly neighboring spots differ in lightness, 0 to 100. A checkerboard of light \
         and dark spots would read 100. This is this program's own measure, not an AGS or GIA \
         figure; high means a finely broken-up pattern, not a better grade.",
    ),
    (
        "Zones",
        "Where the strongest light of each spot of the face comes from. Red, Green and Blue \
         are heights above the plane across your line of sight.",
    ),
    (
        "Dark",
        "Leak (the strongest light of the spot leaves through the pavilion or comes from below \
         that plane; ASET's leakage) plus Lost (a spot whose light is not followed to an \
         exit). Lost is not an ASET zone. The card shows the split.",
    ),
];
/// The zone diagram's label that also starts with a term.
const DIAGRAM_DARK: &str = "Dark: below that plane";

fn scenario(name: &'static str, run: fn(&mut Ctx<'_>)) -> Scenario {
    Scenario {
        name,
        seed: existing_install,
        run,
    }
}

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        scenario(
            "figures_help_says_what_the_opening_card_is_scored_under",
            opening_card,
        ),
        scenario("figures_help_has_no_old_statement", no_old_statement),
        scenario("figures_help_defines_every_row_of_the_card", definitions),
        scenario("figures_help_says_the_tray_is_not_rated", tray),
        scenario(
            "figures_help_says_the_figures_describe_a_clear_stone",
            clear_stone,
        ),
        scenario("other_skies_is_advanced_only", advanced_only),
        scenario(
            "the_fire_and_rock_rows_are_advanced_only",
            fire_rows::advanced_only,
        ),
        scenario("definitions_follow_the_opener", follow_the_opener),
        scenario("figures_help_follows_a_real_view_result", real_view),
        scenario(
            "figures_help_is_reachable_to_its_last_row",
            small_windows::reachable,
        ),
        scenario(
            "a_click_on_the_popover_copies_no_figures",
            small_windows::click_stays,
        ),
        scenario("figures_help_opens_its_manual_section", opens_the_manual),
        scenario(
            "the_question_mark_of_deep_solve_opens_the_manual",
            deep_solve_help,
        ),
    ]
}

/// What the view card is fed.
struct View {
    caption: &'static str,
    light_note: &'static str,
    no_light: bool,
    readout: FigureReadout,
}

/// A lit view under the Light Tent: 40 % brilliance and the other skies 61, 55 and 48.
fn lit_view() -> View {
    view_with(MeasuredView::default())
}

/// [`lit_view`] with Fire and the rock measured: the rows [`VIEW_FIRE_AND_ROCK`].
fn full_view() -> View {
    view_with(MeasuredView {
        rock_difference: Some(97.0),
        fire_unpaired_pct: Some(83.0),
        fire_spread_deg: Some(7.25),
        ..MeasuredView::default()
    })
}

/// The view of [`lit_view`] with the Fire and rock values of `extra`.
fn view_with(extra: MeasuredView<'_>) -> View {
    let active = ActiveEnergy {
        brilliance_pct: 40.0,
        glare_pct: 5.0,
        brightness_pct: 45.0,
        head_shadow_pct: 0.0,
        unresolved_pct: 0.0,
        samples: 1,
        unresolved_bounds_error: false,
    };
    let budget = LightBudget {
        brilliance_pct: 40.0,
        glare_pct: 5.0,
        head_shadow_pct: 20.0,
        leak_pct: 35.0,
        dark_sky_pct: 0.0,
        unresolved_pct: 0.0,
        samples: 1,
    };
    let ladder = HeadLadder {
        brilliance: [50.0, 47.0, 44.0, 40.0, 33.0],
        glare: [4.0; 5],
        sky_brightness: [61.0, 55.0, 48.0],
    };
    View {
        caption: VIEW_CAPTION,
        light_note: WHITE_PAPER,
        no_light: false,
        readout: figure_readout(&MeasuredView {
            active: Some(&active),
            budget: Some(&budget),
            ladder: Some(&ladder),
            fire_unpaired_pct: extra.fire_unpaired_pct,
            fire_spread_deg: extra.fire_spread_deg,
            rock_difference: extra.rock_difference,
            ..MeasuredView::default()
        }),
    }
}

/// A view whose lighting gives white paper no light.
fn dark_view() -> View {
    View {
        caption: "",
        light_note: "",
        no_light: true,
        readout: FigureReadout::default(),
    }
}

/// Shows a library picture's card with `view`, again until a late push of the app no longer
/// replaces it.
fn feed(ui: &MainWindow, view: &View) {
    let viewport = ui.global::<ViewportModel>();
    let wanted = pleo_light(&view.readout.light);
    for _ in 0..10 {
        viewport.set_view_owner(2);
        viewport.set_shows_editor_design(false);
        viewport.set_figures_no_light(view.no_light);
        viewport.set_figures_caption(view.caption.into());
        viewport.set_figures_light_note(view.light_note.into());
        viewport.set_figures_light(pleo_light(&view.readout.light));
        viewport.set_figures_comparison(figure_notes(&view.readout.comparison));
        pump(250);
        settle(300);
        if viewport.get_figures_caption().as_str() == view.caption
            && viewport.get_figures_light().state == wanted.state
            && viewport.get_figures_comparison().row_count() == view.readout.comparison.len()
        {
            return;
        }
    }
}

/// Every accessible label inside the popover; empty without one.
fn labels(ctx: &Ctx<'_>) -> Vec<String> {
    let view = ctx.app.main_view();
    let Some(popover) = view
        .root
        .query_descendants()
        .match_inherits("FiguresHelp")
        .find_first()
    else {
        return Vec::new();
    };
    popover
        .query_descendants()
        .find_all()
        .iter()
        .filter_map(|element| element.accessible_label().map(|label| label.to_string()))
        .collect()
}

fn has(labels: &[String], wanted: &str) -> bool {
    labels.iter().any(|label| label == wanted)
}

/// Expects (or expects not) `wanted` among the popover's labels.
fn expect_text(ctx: &mut Ctx<'_>, wanted: &str, shown: bool, check: &str) {
    let said = has(&labels(ctx), wanted);
    ctx.expect(
        said == shown,
        check,
        format!("the popover: {wanted:?} shown {said}, wanted {shown}"),
    );
}

/// The paragraph that names the opening card's caption.
fn this_card(caption: &str) -> String {
    format!("{LISTS} This card: {caption}.")
}

/// Opens the popover with a card's `?` button, or through its flag when no card shows one.
fn open_popover(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let viewport = ui.global::<ViewportModel>();
    if !viewport.get_figures_help_open() {
        // A card without figures has no "?" button: then the flag opens the popover.
        if ctx.app.main_view().has(HELP_LABEL) {
            let pressed = driving::press(ctx.app, Control::named(HELP_LABEL));
            let open = viewport.get_figures_help_open();
            if let Err(why) = pressed.map(|credit| credit.judge(open)) {
                ctx.expect(false, "help-popover", why);
            }
        }
        if !viewport.get_figures_help_open() {
            viewport.set_figures_help_open(true);
        }
    }
    pump(300);
    let found = !labels(ctx).is_empty();
    ctx.expect(found, "help-popover", "no figures popover is showing");
}

/// The view card of a library picture in a tall window, fed [`lit_view`], its popover open.
fn opened_view(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    if !open_live_card(ctx) {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    ctx.app.set_size(DEFAULT_SIZE.0, TALL);
    pump(200);
    feed(&ui, &lit_view());
    open_popover(ctx, &ui);
    feed(&ui, &lit_view());
    Some(ui)
}

/// Hands the picture to the editor's design and waits for its card's own figures.
fn show_editor(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    select_render_view(ctx.app, 1);
    let viewport = ui.global::<ViewportModel>();
    viewport.set_view_owner(1);
    viewport.set_shows_editor_design(true);
    pump(300);
    let baseline = ui.global::<BaselineModel>();
    let measured = ctx.wait_for("the editor card's figures", WAIT, || {
        baseline.get_card_light().state == PleoLightState::Budget
            && baseline.get_card_comparison().row_count() == 4
            && baseline.get_card_subtitle().as_str() == EDITOR_CAPTION
    });
    pump(300);
    measured
}

/// The row the editor card holds for the popover.
fn editor_skies(ui: &MainWindow) -> String {
    editor_row(ui, 0)
}

/// Row `at` of those the editor card holds for the popover; empty without one.
fn editor_row(ui: &MainWindow, at: usize) -> String {
    ui.global::<BaselineModel>()
        .get_card_comparison()
        .row_data(at)
        .map_or_else(String::new, |row| row.text.to_string())
}

/// Each card's popover names its own caption, and only the view under another light says
/// where the white paper lies.
fn opening_card(ctx: &mut Ctx<'_>) {
    let Some(ui) = opened_view(ctx) else {
        return;
    };
    expect_text(ctx, &this_card(VIEW_CAPTION), true, "help-view-caption");
    expect_text(ctx, WHITE_PAPER, true, "help-view-paper");
    if !show_editor(ctx, &ui) {
        return;
    }
    open_popover(ctx, &ui);
    expect_text(ctx, &this_card(EDITOR_CAPTION), true, "help-editor-caption");
    expect_text(ctx, &this_card(VIEW_CAPTION), false, "help-editor-swapped");
    expect_text(ctx, WHITE_PAPER, false, "help-editor-paper");
}

fn no_old_statement(ctx: &mut Ctx<'_>) {
    if opened_view(ctx).is_none() {
        return;
    }
    let shown = labels(ctx);
    ctx.expect(
        shown.len() > 20,
        "help-old-floor",
        format!("only {} labels in the popover", shown.len()),
    );
    for needle in [
        "18 \u{d7} 18",
        "900 rays",
        "five eye",
        "current lighting",
        "10 bounces",
        "girdle plane",
        "every ray the same weight",
    ] {
        let found = shown.iter().find(|label| label.contains(needle));
        ctx.expect(
            found.is_none(),
            "help-old-statement",
            format!("{needle:?} in {found:?}"),
        );
    }
}

/// One readable definition of each term, in its final words.
fn definitions(ctx: &mut Ctx<'_>) {
    if opened_view(ctx).is_none() {
        return;
    }
    let shown = labels(ctx);
    for (term, body) in DEFINITIONS {
        let start = format!("{term}: ");
        let full = format!("{start}{body}");
        let defined = shown
            .iter()
            .filter(|label| label.starts_with(&start) && *label != DIAGRAM_DARK)
            .count();
        ctx.expect(
            defined == 1 && has(&shown, &full),
            "help-definition",
            format!(
                "{term}: {defined} definitions, the wanted one {}",
                has(&shown, &full)
            ),
        );
    }
}

fn tray(ctx: &mut Ctx<'_>) {
    if opened_view(ctx).is_some() {
        expect_text(ctx, TRAY, true, "help-tray");
    }
}

fn clear_stone(ctx: &mut Ctx<'_>) {
    if opened_view(ctx).is_some() {
        expect_text(ctx, CLEAR, true, "help-clear-stone");
    }
}

/// The budget shows in both interfaces, the comparison in Advanced and while it has a row.
fn advanced_only(ctx: &mut Ctx<'_>) {
    let Some(ui) = opened_view(ctx) else {
        return;
    };
    expect_text(ctx, HEADING, true, "help-budget-advanced");
    expect_text(ctx, COMPARISON, true, "help-comparison-advanced");
    expect_text(ctx, VIEW_SKIES, true, "help-skies-advanced");

    set_interface(ctx, true);
    feed(&ui, &lit_view());
    open_popover(ctx, &ui);
    feed(&ui, &lit_view());
    expect_text(ctx, HEADING, true, "help-budget-simple");
    expect_text(ctx, COMPARISON, false, "help-comparison-simple");
    expect_text(ctx, VIEW_SKIES, false, "help-skies-simple");

    set_interface(ctx, false);
    let mut without = lit_view();
    without.readout.comparison.clear();
    feed(&ui, &without);
    open_popover(ctx, &ui);
    feed(&ui, &without);
    expect_text(ctx, COMPARISON, false, "help-comparison-empty");
}

/// Nothing of the view card stays in the popover: not for the editor card, not for a view
/// without light, not after closing and opening again.
fn follow_the_opener(ctx: &mut Ctx<'_>) {
    let Some(ui) = opened_view(ctx) else {
        return;
    };
    expect_text(ctx, "Brilliance 40.0 %", true, "opener-view-budget");
    expect_text(ctx, VIEW_SKIES, true, "opener-view-skies");

    if !show_editor(ctx, &ui) {
        return;
    }
    open_popover(ctx, &ui);
    let own = editor_skies(&ui);
    ctx.expect(
        own.starts_with("Other skies: even ") && own != VIEW_SKIES,
        "opener-editor-row",
        format!("the editor card's row is {own:?}"),
    );
    expect_text(ctx, &own, true, "opener-editor-skies");
    expect_text(ctx, VIEW_SKIES, false, "opener-stale-skies");
    expect_text(ctx, "Brilliance 40.0 %", false, "opener-stale-budget");

    select_render_view(ctx.app, 0);
    feed(&ui, &dark_view());
    open_popover(ctx, &ui);
    feed(&ui, &dark_view());
    expect_dark(ctx, "switched");
    ui.global::<ViewportModel>().set_figures_help_open(false);
    pump(200);
    open_popover(ctx, &ui);
    feed(&ui, &dark_view());
    expect_dark(ctx, "reopened");
}

/// What the popover of a view without light says: no caption, no budget, no comparison.
fn expect_dark(ctx: &mut Ctx<'_>, state: &str) {
    let shown = labels(ctx);
    let left_over = shown.iter().find(|label| {
        label.contains("This card")
            || *label == HEADING
            || *label == COMPARISON
            || *label == WHITE_PAPER
            || label.starts_with("Other skies")
    });
    let said = has(&shown, LISTS);
    ctx.expect(
        said && left_over.is_none(),
        "opener-dark",
        format!("{state}: the plain sentence {said}, left over {left_over:?}"),
    );
}

/// Everything from the view's own results, pushed by the app.
fn real_view(ctx: &mut Ctx<'_>) {
    let Some(ui) = library_view(ctx) else {
        return;
    };
    let viewport = ui.global::<ViewportModel>();
    ctx.app.set_size(DEFAULT_SIZE.0, TALL);
    pump(200);
    // `LightingPreset::ALL` positions of the Light Tent and the Grading tray.
    viewport.invoke_lighting_changed(0);
    set_head(&ui, 16.0);
    let tent = "Under Light Tent, head shadow 16\u{b0}";
    if !wait_caption(ctx, &ui, tent) {
        return;
    }
    open_popover(ctx, &ui);
    expect_text(ctx, &this_card(tent), true, "real-tent-caption");
    expect_text(ctx, WHITE_PAPER, true, "real-tent-paper");

    viewport.invoke_lighting_changed(1);
    if !wait_caption(ctx, &ui, EDITOR_CAPTION) {
        return;
    }
    pump(300);
    expect_text(ctx, WHITE_PAPER, false, "real-tray-paper");
    expect_text(ctx, HEADING, true, "real-tray-budget");
    let row = viewport
        .get_figures_comparison()
        .row_data(0)
        .map_or_else(String::new, |row| row.text.to_string());
    ctx.expect(
        row.starts_with("Other skies: even "),
        "real-tray-row",
        format!("the view's comparison row is {row:?}"),
    );
    expect_text(ctx, &row, true, "real-tray-skies");
    fire_rows::expect_view_rows(ctx, &ui);

    let Some(map) = dark_map(ctx) else {
        return;
    };
    crate::support::choose_hdr_map(&ui, &map);
    if ctx.wait_for("the view has no light", WAIT, || {
        viewport.get_figures_no_light()
    }) {
        pump(300);
        expect_dark(ctx, "a map without light");
    }
    ui.global::<ViewportModel>().invoke_env_map_clear();
}

/// The "?" beside a Deep Solve result in Details opens the chapter of Deep Solve, in the
/// smallest window.
fn deep_solve_help(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.wait_for("the new design's first solve ends", WAIT, || {
        !editor.get_solve_running()
    });
    ctx.app.set_size(720, 480);
    // A preview frame of the first solve rewrites the editor's lines; let it pass.
    pump(1500);
    editor.set_deep_solve_status("The verified solve agrees with every tier.".into());
    pump(300);
    let details = driving::press(ctx.app, Control::named("Details"));
    pump(300);
    let listed = ctx.app.main_view().has(DEEP_HELP);
    let details = details.map(|credit| credit.judge(listed));
    let help = driving::press(ctx.app, Control::named(DEEP_HELP));
    let opened = help.is_ok() && wait_open(SecondaryWindow::Help, true, 10);
    let help = help.map(|credit| credit.judge(opened));
    ctx.expect(
        opened,
        "deep-help-window",
        format!("Details: {details:?}, \"?\": {help:?}, no help window"),
    );
    if !opened {
        return;
    }
    // The manual is built on a worker at its first open.
    let shown = ctx.wait_for("the manual's page", WAIT, || {
        harness_support::help_window()
            .is_some_and(|window| window.global::<HelpModel>().get_blocks().row_count() > 0)
    });
    if let Some(window) = harness_support::help_window().filter(|_| shown) {
        let model = window.global::<HelpModel>();
        let section = usize::try_from(model.get_scroll_section()).unwrap_or(0);
        let title = model.get_chapter_title();
        let wanted = topics::resolve(topics::DEEP_SOLVE);
        let found = wanted.is_some_and(|target| {
            target.exact
                && target.section == section
                && manual::chapters()
                    .get(target.chapter)
                    .is_some_and(|chapter| chapter.label == title.as_str())
        });
        ctx.expect(
            found,
            "deep-help-section",
            format!("section {section} of {title:?}, wanted {wanted:?}"),
        );
    }
    close_help_window();
    ctx.press("Escape");
}

/// "Open in the Manual" scrolls the help window to the section of the popover's own title,
/// below the top of its chapter. A topic id that no heading carries leaves the window at the
/// top with a line saying so.
fn opens_the_manual(ctx: &mut Ctx<'_>) {
    if opened_view(ctx).is_none() {
        return;
    }
    let link = driving::press(ctx.app, Control::named(MANUAL_LINK));
    let opened = link.is_ok() && wait_open(SecondaryWindow::Help, true, 10);
    let link = link.map(|credit| credit.judge(opened));
    ctx.expect(
        opened,
        "help-manual-window",
        format!("the link opened no help window: {link:?}"),
    );
    if !opened {
        return;
    }
    // The manual is built on a worker at its first open.
    let shown = ctx.wait_for("the manual's page", WAIT, || {
        harness_support::help_window()
            .is_some_and(|window| window.global::<HelpModel>().get_blocks().row_count() > 0)
    });
    if let Some(window) = harness_support::help_window().filter(|_| shown) {
        let model = window.global::<HelpModel>();
        let section = usize::try_from(model.get_scroll_section()).unwrap_or(0);
        let chapter = manual::chapters()
            .iter()
            .find(|chapter| chapter.label == model.get_chapter_title().as_str());
        let title = chapter
            .and_then(|chapter| chapter.parsed.sections.get(section))
            .map(|section| section.title.as_str());
        let status = model.get_status();
        ctx.expect(
            chapter.is_some_and(|chapter| chapter.stem == "32-how-the-figures-are-measured")
                && section == 0
                && title == Some("32. How the Figures Are Measured")
                && status.is_empty(),
            "help-manual-section",
            format!("section {section} titled {title:?}, status {status:?}"),
        );
    }
    close_help_window();
}
