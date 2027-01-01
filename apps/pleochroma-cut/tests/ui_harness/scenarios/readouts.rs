//! Scenarios: the readouts of the Paths cards and the pages of the Help window.
//!
//! - the path page of a `PathsWindow`: actions only with a selected path, the angles-only badge,
//!   the pair of rock maps inside a 380 px pane;
//! - the status strip's activity chips share its room, and a chip keeps its button while its
//!   activity runs;
//! - the Help window: a search covers the page, and `PageDown` scrolls the hits.
//!
//! Not reachable from the harness: the compare strip's sideways scroll (its pane is at least 616
//! px wide in the Compare window, whose minimum is 640 px, and 640 px in the Retarget dialog under
//! the main window's 720 px minimum; the floor applies below 328 px). Its source pin stays in
//! `tests/slint_popup_place_rules.rs`.

use super::{
    Scenario,
    drag_gestures::{press_at, release_at},
    editor::{Card, show_edit_tab, template_design},
    existing_install,
    secondary_windows::wait_open,
};
use crate::support::{
    Ctx, ElementHandle, SecondaryWindow, WindowView,
    app::{pump, wait_until},
    driving::stroke_for,
};
use pleochroma_cut::{
    ActivityItem, ActivityModel, EditorModel, HelpModel, HelpWindow, PathsCard, PathsModel,
    PathsWindow,
    harness_effects::judges::strip::{Span, strip_problems},
    harness_routes::control::Control, harness_support,
};
use slint::{
    ComponentHandle, Image, LogicalPosition, LogicalSize, Model, ModelRc, Rgba8Pixel,
    SharedPixelBuffer, VecModel,
    platform::{Key, WindowEvent},
};
use std::{cell::Cell, rc::Rc, time::Duration};
use uiprobe::{AccessibleRole, view::geometry::Rect};

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "activity_chip_keeps_its_button",
            seed: existing_install,
            run: activity_chip_keeps_its_button,
        },
        Scenario {
            name: "help_keys_scroll_the_search_hits",
            seed: existing_install,
            run: help_keys_scroll_the_search_hits,
        },
        Scenario {
            name: "help_reopens_with_the_manual_already_built",
            seed: existing_install,
            run: help_reopens_with_the_manual_already_built,
        },
        Scenario {
            name: "path_page_gates_actions_and_shows_angles_only",
            seed: existing_install,
            run: path_page_gates_actions,
        },
        Scenario {
            name: "paths_gallery_builds_only_the_cards_in_view",
            seed: existing_install,
            run: paths_gallery_builds_only_the_cards_in_view,
        },
        Scenario {
            name: "status_strip_chips_share_the_room",
            seed: existing_install,
            run: status_strip_chips_share_the_room,
        },
    ]
}

/// A Paths window of its own, filled by `fill`, shown at 1100 x 760 with its grid built.
/// `None`: the finding is made.
fn shown_paths_window(
    ctx: &mut Ctx<'_>,
    fill: impl FnOnce(&PathsModel<'_>),
) -> Option<PathsWindow> {
    let Ok(window) = PathsWindow::new() else {
        ctx.expect(false, "paths-window", "the Paths window could not be made");
        return None;
    };
    fill(&window.global::<PathsModel>());
    let shown = window.show();
    if !ctx.expect(
        shown.is_ok(),
        "paths-window-shown",
        format!("the Paths window was not shown: {shown:?}"),
    ) {
        return None;
    }
    window
        .window()
        .set_size(slint::LogicalSize::new(1100.0, 760.0));
    crate::support::app::pump(500);
    pleochroma_cut::gui::harness_rebuild_paths_grid(&window.global::<PathsModel>());
    crate::support::app::pump(400);
    Some(window)
}

/// A path page of an angles-only card shows the "Angles only" badge and
/// its actions; with no selected path the actions are gone. Driven in a `PathsWindow` of its own
/// filled with one injected card.
fn path_page_gates_actions(ctx: &mut Ctx<'_>) {
    let card = PathsCard {
        title: "Test Path".into(),
        angles_only: true,
        ..PathsCard::default()
    };
    let Some(window) = shown_paths_window(ctx, move |model| {
        model.set_cards(ModelRc::new(VecModel::from(vec![card])));
        model.set_has_result(true);
        model.set_has_sensing(true);
        model.set_gallery_open(true);
        model.set_window_advanced(true);
        model.set_detail_open(true);
        model.set_selected(0);
    }) else {
        return;
    };
    let model = window.global::<PathsModel>();
    let applies = |window: &PathsWindow| {
        WindowView::of("PathsWindow", window)
            .labels()
            .iter()
            .any(|l| l.starts_with("Apply Test Path"))
    };
    // Any action of the path page: none may be mounted without a selected path.
    let any_action = |window: &PathsWindow| {
        WindowView::of("PathsWindow", window)
            .labels()
            .iter()
            .any(|l| l.starts_with("Apply") || l.starts_with("Compare") || l.starts_with("Preview"))
    };
    ctx.expect(
        applies(&window),
        "path-actions-with-a-path",
        "the path page of a selected path offers no Apply action",
    );
    ctx.expect(
        WindowView::of("PathsWindow", &window).has("Angles only"),
        "path-angles-only-badge",
        "the path page of an angles-only card shows no Angles only badge",
    );
    check_narrow_rock_maps(ctx, &window);
    model.set_selected(-1);
    crate::support::app::pump(400);
    ctx.expect(
        !any_action(&window),
        "path-actions-without-a-path",
        "the path page still offers an Apply, Compare or Preview action with no selected path",
    );
    let _ = window.hide();
}

/// The path page has one pair of real image inputs on the selected rock layer.
fn check_narrow_rock_maps(ctx: &mut Ctx<'_>, window: &PathsWindow) {
    let model = window.global::<PathsModel>();
    let map_image = |shade| {
        let grid = [
            Rgba8Pixel { r: shade, g: shade, b: shade, a: 255 },
            Rgba8Pixel { r: 12, g: 12, b: 12, a: 255 },
        ];
        let mut pixels = SharedPixelBuffer::<Rgba8Pixel>::new(2, 1);
        pixels.make_mut_slice().copy_from_slice(&grid);
        Image::from_rgba8(pixels)
    };
    model.set_map_base_label("Your design".into());
    model.set_map_path_label("Test Path".into());
    model.set_map_base_static(map_image(220));
    model.set_map_path_static(map_image(180));
    model.set_map_layer(0);
    model.set_detail_maps_open(true);

    window.window().set_size(LogicalSize::new(380.0, 760.0));
    pump(400);
    let view = WindowView::of("PathsWindow", window);
    let Some(body) = view.root.query_descendants().match_id("PathDetail::body").find_first() else {
        ctx.expect(false, "rock-map-scroll-body", "the Path Detail scroll body is missing");
        return;
    };
    let clip = map_rect(&body);
    let maps = bring_rock_maps_into_view(window, &view, clip);
    let bounds = Rect::new(0.0, 0.0, view.size.0, view.size.1);
    ctx.expect(
        (bounds.w - 380.0).abs() <= 0.5 && maps.is_some_and(|[left, right]| {
            !left.is_empty() && !right.is_empty()
                && (left.y - right.y).abs() <= 0.5
                && (right.x - left.right() - 8.0).abs() <= 0.5
                && [left, right].into_iter().all(|map| {
                    clip.contains(&map, 0.5) && bounds.contains(&map, 0.5)
                })
        }),
        "rock-map-pair-fits-a-narrow-pane",
        format!("window {bounds:?}, Path Detail clip {clip:?}, Static When Rocked maps {maps:?}"),
    );
}

/// Uses the real scroll body's wheel path if the pair is below the clipped part of the detail.
fn bring_rock_maps_into_view(window: &PathsWindow, view: &WindowView, clip: Rect) -> Option<[Rect; 2]> {
    let map = |label| {
        Control::named(label).role(AccessibleRole::Image).inside_component("PatternMapPair")
            .find_all(view).first().map(map_rect)
    };
    let maps = || {
        Some([
            map("Your design, Static When Rocked")?,
            map("Test Path, Static When Rocked")?,
        ])
    };
    let (x, y) = clip.center();
    let position = LogicalPosition::new(x, y);
    for _ in 0..8 {
        if let Some(pair) = maps()
            && pair[0].y >= clip.y - 0.5 && pair[0].bottom() <= clip.bottom() + 0.5
        {
            return Some(pair);
        }
        let window = window.window();
        window.dispatch_event(WindowEvent::PointerMoved { position });
        window.dispatch_event(WindowEvent::PointerScrolled {
            position,
            delta_x: 0.0,
            delta_y: -120.0,
        });
        pump(200);
    }
    maps()
}

fn map_rect(element: &ElementHandle) -> Rect {
    let origin = element.absolute_position();
    let size = element.size();
    Rect::new(origin.x, origin.y, size.width, size.height)
}

/// The Paths gallery is a virtualized list. Forty cards fill a
/// `PathsWindow`; fewer card elements exist than cards (the gallery does not mount every card),
/// and the first card's very long title and sentence are cut to the card (the title is as wide as
/// the card at most, the sentence at most three lines tall) while the card's accessible
/// description still carries the whole sentence.
fn paths_gallery_builds_only_the_cards_in_view(ctx: &mut Ctx<'_>) {
    const CARDS: usize = 40;
    let long_title = format!("Long Title {}", "stretching across the card ".repeat(12));
    let long_sentence = format!("Long sentence {}", "that goes on and on and on ".repeat(30));
    let cards: Vec<PathsCard> = (0..CARDS)
        .map(|i| {
            let (title, sentence) = if i == 0 {
                (long_title.clone(), long_sentence.clone())
            } else {
                (
                    format!("Gallery Path {i:02}"),
                    "A short sentence.".to_owned(),
                )
            };
            PathsCard {
                id: i32::try_from(i).unwrap_or(0),
                title: title.into(),
                sentence: sentence.into(),
                ..PathsCard::default()
            }
        })
        .collect();
    let Some(window) = shown_paths_window(ctx, move |model| {
        model.set_cards(ModelRc::new(VecModel::from(cards)));
        model.set_has_result(true);
        model.set_has_sensing(true);
        model.set_gallery_open(true);
        model.set_window_advanced(true);
        model.set_detail_open(false);
    }) else {
        return;
    };
    let view = WindowView::of("PathsWindow", &window);
    let built = view
        .elements()
        .into_iter()
        .filter(|e| {
            e.accessible_role() == Some(AccessibleRole::ListItem)
                && e.accessible_label().is_some_and(|l| l.starts_with("Path "))
        })
        .count();
    ctx.expect(
        built > 0 && built < CARDS,
        "gallery-builds-only-the-cards-in-view",
        format!(
            "{built} of {CARDS} card elements exist; a virtualized gallery builds some, not all"
        ),
    );
    let first = view
        .by_label(&format!("Path {long_title}"))
        .into_iter()
        .next();
    let Some(first) = first else {
        ctx.expect(
            false,
            "long-card-built",
            "the card with the long title is not in view",
        );
        let _ = window.hide();
        return;
    };
    let card_width = first.size().width;
    let title_width = view
        .by_label(&long_title)
        .into_iter()
        .map(|e| e.size().width)
        .fold(0.0_f32, f32::max);
    ctx.expect(
        title_width > 0.0 && title_width <= card_width + 0.5,
        "long-title-is-elided",
        format!("the long title is {title_width} px wide on a {card_width} px card: it is not cut"),
    );
    let sentence_height = view
        .by_label(&long_sentence)
        .into_iter()
        .map(|e| e.size().height)
        .fold(0.0_f32, f32::max);
    ctx.expect(
        sentence_height > 0.0 && sentence_height <= (3.0_f32 * 12.0).mul_add(1.35, 1.0),
        "long-sentence-is-elided",
        format!("the long sentence is {sentence_height} px tall: it is not held to three lines"),
    );
    ctx.expect(
        first
            .accessible_description()
            .is_some_and(|d| d.contains(long_sentence.as_str())),
        "card-description-carries-the-full-sentence",
        "the card's accessible description does not carry the whole sentence",
    );
    let _ = window.hide();
}

/// Three activity chips on a 900 px window share the status strip's room: all three are on the
/// strip and its Details button stays on it.
fn status_strip_chips_share_the_room(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    ctx.wait_for("the first solve ends", Duration::from_secs(30), || {
        !ui.global::<EditorModel>().get_solve_running()
    });
    ctx.app.set_size(900, 700);
    crate::support::app::pump(300);
    let activities = ui.global::<ActivityModel>();
    if !ctx.wait_for(
        "no activity of the app is running",
        Duration::from_secs(30),
        || activities.get_activities().row_count() == 0,
    ) {
        return;
    }
    let items: Vec<ActivityItem> = (0..3)
        .map(|i| ActivityItem {
            id: 9000 + i,
            kind: "solve".into(),
            label: format!("A rather long activity label number {i}").into(),
            progress: -1.0,
            cancellable: false,
            started_ms: 0,
        })
        .collect();
    activities.set_activities(ModelRc::new(VecModel::from(items)));
    crate::support::app::pump(400);
    // Chips and button are read from one view, inside the strip.
    let view = ctx.app.main_view();
    let strip = view
        .root
        .query_descendants()
        .match_inherits("EditorStatusStrip")
        .find_first();
    let chips: Vec<Span> = strip.as_ref().map_or_else(Vec::new, |strip| {
        strip
            .query_descendants()
            .match_inherits("ActivityChip")
            .find_all()
            .iter()
            .filter(|chip| chip.size().width > 0.0)
            .map(span_of)
            .collect()
    });
    let details = strip.as_ref().and_then(|strip| {
        strip
            .query_descendants()
            .find_all()
            .iter()
            .find(|e| {
                e.accessible_role() == Some(AccessibleRole::Button)
                    && e.accessible_label().as_deref() == Some("Details")
                    && e.size().width > 0.0
            })
            .map(span_of)
    });
    for (check, text) in strip_problems(strip.as_ref().map(span_of), &chips, details, 3) {
        ctx.expect(false, check, text);
    }
    activities.set_activities(ModelRc::new(VecModel::default()));
    crate::support::app::pump(100);
}

/// The left and right edge of `element`.
fn span_of(element: &ElementHandle) -> Span {
    let left = element.absolute_position().x;
    Span {
        left,
        right: left + element.size().width,
    }
}

/// In the wired window, with an activity of the external bridge: the chip's Cancel keeps the
/// keyboard while the clock and the progress move, and a press that spans a progress step still
/// cancels.
fn activity_chip_keeps_its_button(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<ActivityModel>();
    if !ctx.wait_for("nothing else runs", Duration::from_secs(60), || {
        !model.get_busy() && !ui.global::<EditorModel>().get_solve_running()
    }) {
        return;
    }
    let cancels = Rc::new(Cell::new(0));
    model.on_external_cancel({
        let cancels = Rc::clone(&cancels);
        move |_| cancels.set(cancels.get() + 1)
    });
    let id = model.invoke_start_external("test".into(), "Test Activity".into(), true);
    pump(300);
    let held = model.get_activities();
    let on_cancel = || {
        harness_support::focus_path(ui.window())
            .iter()
            .any(|name| name == "ActivityChip")
    };
    let reached = (0..600).any(|_| {
        ctx.press("Tab");
        pump(0);
        on_cancel()
    });
    if !ctx.expect(reached, "chip-cancel-by-tab", "Tab never reaches the chip's Cancel") {
        return;
    }
    pump(1100);
    model.invoke_progress_external(id, 0.5);
    pump(100);
    ctx.expect(
        model.get_activities() == held && on_cancel(),
        "chip-keeps-the-keyboard",
        "the clock or a progress step built the chip again",
    );
    ctx.press("Space");
    pump(0);
    ctx.expect(cancels.get() == 1, "chip-cancel-by-key", "Space did not cancel");
    let cross = ctx
        .app
        .main_view()
        .by_label("Cancel Test Activity")
        .into_iter()
        .find(|e| e.size().width > 0.0);
    let Some(cross) = cross else {
        ctx.expect(false, "chip-cancel-shown", "the chip has no Cancel");
        return;
    };
    let (origin, size) = (cross.absolute_position(), cross.size());
    let (x, y) = (origin.x + size.width / 2.0, origin.y + size.height / 2.0);
    press_at(&ui, x, y);
    model.invoke_progress_external(id, 0.6);
    pump(100);
    release_at(&ui, x, y);
    ctx.expect(
        cancels.get() == 2,
        "chip-cancel-by-press",
        "a press across a progress step did not cancel",
    );
    model.invoke_finish_external(id);
    pump(100);
    ctx.expect(
        model.get_activities() == held && model.get_activities().iter().all(|row| row.id != id),
        "chip-row-goes",
        "the finished activity's row did not leave the same list",
    );
}

/// Reopening the Help window after the manual is already built still
/// mounts the page blocks, both from a hidden window and after the host was dropped.
fn help_reopens_with_the_manual_already_built(ctx: &mut Ctx<'_>) {
    let open_and_wait = |ctx: &mut Ctx<'_>| -> bool {
        ctx.press("F1");
        let opened = wait_open(SecondaryWindow::Help, true, 10);
        ctx.expect(opened, "help-opens-f1", "F1 did not open the Help window");
        let Some(window) = harness_support::help_window().filter(|_| opened) else {
            return false;
        };
        let model = window.global::<HelpModel>();
        let loads = ctx.wait_for("the help manual loads", Duration::from_secs(60), || {
            model.get_blocks().row_count() > 0
        });
        loads
            && ctx.wait_for(
                "the help page's jump lands",
                Duration::from_secs(60),
                || !model.get_scroll_pending(),
            )
    };
    let heading_shows = |ctx: &mut Ctx<'_>, check: &str| {
        let Some(window) = harness_support::help_window() else {
            return;
        };
        pump(100);
        let model = window.global::<HelpModel>();
        let blocks = model.get_blocks();
        let view = WindowView::of("HelpWindow", &window);
        let drawn = (0..blocks.row_count())
            .filter_map(|i| blocks.row_data(i))
            .filter(|b| b.kind == 1 && b.level >= 2 && !b.plain.is_empty())
            .map(|b| b.plain.to_string())
            .any(|text| {
                view.by_label(&text).into_iter().any(|e| {
                    e.accessible_role() == Some(AccessibleRole::Text)
                        && e.size().height > 0.0
                        && e.absolute_position().x >= 260.0
                })
            });
        ctx.expect(
            drawn,
            check,
            "the help page mounted no visible heading after reopening",
        );
    };
    if !open_and_wait(ctx) {
        return;
    }
    // Hidden and opened again on the same host.
    if let Some(window) = harness_support::help_window() {
        window.global::<HelpModel>().invoke_close_window();
    }
    pump(100);
    if !open_and_wait(ctx) {
        return;
    }
    heading_shows(ctx, "help-reopens-hidden-page-mounts");
    // Closed for good, so the next open creates a fresh host while the manual stays built.
    pleochroma_cut::gui::help::close_help_window();
    pump(100);
    if !open_and_wait(ctx) {
        return;
    }
    heading_shows(ctx, "help-reopens-fresh-host-page-mounts");
}

/// While a search shows results, `PageDown` moves the results, not the
/// page hidden under them. The last hit moves up the window instead of staying where it
/// was. A search covers the page (a heading of the page is visible
/// before the search and not while it shows results).
fn help_keys_scroll_the_search_hits(ctx: &mut Ctx<'_>) {
    let Some(window) = open_help_on_a_settled_page(ctx) else {
        return;
    };
    let (heading, scrolled) = scroll_the_help_page(ctx, &window);
    if !page_down_moves_the_hits(ctx, &window, heading.as_deref()) {
        return;
    }
    let model = window.global::<HelpModel>();
    // The page's text wraps anew while it is covered; the reading place stays.
    window.window().set_size(LogicalSize::new(1000.0, 420.0));
    crate::support::app::pump(300);
    window.window().set_size(LogicalSize::new(640.0, 420.0));
    crate::support::app::pump(300);
    model.set_search_text("".into());
    model.invoke_search("".into());
    crate::support::app::pump(500);
    let restored = heading.as_deref().and_then(|t| heading_top(&window, t));
    ctx.expect(
        scrolled.zip(restored).is_some_and(|(a, b)| (a - b).abs() <= 1.0),
        "help-page-scroll-survives-a-search",
        format!("the page heading was at {scrolled:?} before the search and at {restored:?} after clearing it"),
    );
}

/// Opens Help in a 640 by 420 window and waits until the manual is built and the page's jump has
/// landed at that size; `None` when a step fails.
fn open_help_on_a_settled_page(ctx: &mut Ctx<'_>) -> Option<HelpWindow> {
    ctx.press("F1");
    if !ctx.expect(
        wait_open(SecondaryWindow::Help, true, 10),
        "help-opens-f1",
        "F1 did not open the Help window",
    ) {
        return None;
    }
    let window = harness_support::help_window()?;
    window.window().set_size(LogicalSize::new(640.0, 420.0));
    let model = window.global::<HelpModel>();
    crate::support::app::pump(300);
    // The manual is built off the UI thread at the first open; wait until its page is up.
    if !ctx.wait_for("the help manual loads", Duration::from_secs(60), || {
        model.get_blocks().row_count() > 0
    }) {
        return None;
    }
    crate::support::app::pump(100);
    // The page opens at the section for what the main window shows; wait for its jump and pick
    // a heading that is actually on screen.
    if !ctx.wait_for(
        "the help page's jump lands",
        Duration::from_secs(60),
        || !model.get_scroll_pending(),
    ) {
        return None;
    }
    crate::support::app::pump(100);
    // With the manual already built, the page jumped before the resize above; its text rewraps
    // at 640 px, moving the heading down. Ask for the same section again at the final size.
    model.set_scroll_pending(true);
    if !ctx.wait_for(
        "the help page's jump lands at the window size",
        Duration::from_secs(60),
        || !model.get_scroll_pending(),
    ) {
        return None;
    }
    crate::support::app::pump(100);
    Some(window)
}

/// The page heading labelled `text`, if it is on screen. The chapter list repeats section titles
/// as text in the left panel; the page's headings are Text elements right of that 240 px list.
fn heading_on_page(window: &HelpWindow, text: &str) -> Option<crate::support::ElementHandle> {
    WindowView::of("HelpWindow", window)
        .by_label(text)
        .into_iter()
        .find(|e| {
            e.accessible_role() == Some(AccessibleRole::Text)
                && e.size().height > 0.0
                && e.absolute_position().x >= 260.0
        })
}

/// Where the page heading labelled `text` stands, if it is on screen.
fn heading_top(window: &HelpWindow, text: &str) -> Option<f32> {
    heading_on_page(window, text).map(|e| e.absolute_position().y)
}

/// The page lists a heading and scrolls under the wheel. Returns that heading and where it
/// stood after the scroll.
fn scroll_the_help_page(ctx: &mut Ctx<'_>, window: &HelpWindow) -> (Option<String>, Option<f32>) {
    let blocks = window.global::<HelpModel>().get_blocks();
    let heading = (0..blocks.row_count())
        .filter_map(|i| blocks.row_data(i))
        .filter(|b| b.kind == 1 && b.level >= 2 && !b.plain.is_empty())
        .map(|b| b.plain.to_string())
        .find(|text| heading_on_page(window, text).is_some());
    let heading_before = heading.is_some();
    ctx.expect(
        heading_before,
        "help-page-block-listed",
        "the help page lists no visible heading before a search".to_owned(),
    );
    // Scroll the page first: its position must survive a search.
    // The wheel goes up (towards the chapter top): the heading at the top of the jumped-to
    // section then moves down and stays visible, so its place can be read again after the search.
    let page_top = |text: &str| heading_top(window, text);
    let unscrolled = heading.as_deref().and_then(page_top);
    if let Some(at) = heading.as_deref().and_then(|t| heading_on_page(window, t)) {
        let (origin, size) = (at.absolute_position(), at.size());
        let on =
            slint::LogicalPosition::new(origin.x + size.width / 2.0, origin.y + size.height / 2.0);
        window
            .window()
            .dispatch_event(WindowEvent::PointerMoved { position: on });
        window
            .window()
            .dispatch_event(WindowEvent::PointerScrolled {
                position: on,
                delta_x: 0.0,
                delta_y: 120.0,
            });
        crate::support::app::pump(300);
    }
    let scrolled = heading.as_deref().and_then(page_top);
    ctx.expect(
        unscrolled.zip(scrolled).is_some_and(|(a, b)| b > a + 0.5),
        "help-page-scrolls",
        format!("the help page did not scroll under the wheel (heading at {unscrolled:?}, then {scrolled:?}); precondition of the scroll-position check"),
    );
    (heading, scrolled)
}

/// With search results covering the page, its blocks are hidden and `PageDown` moves the hits.
/// `false` when the search gives too few hits or none is showing.
fn page_down_moves_the_hits(ctx: &mut Ctx<'_>, window: &HelpWindow, heading: Option<&str>) -> bool {
    let model = window.global::<HelpModel>();
    model.set_search_text("facet".into());
    model.invoke_search("facet".into());
    let found = wait_until(Duration::from_secs(30), || {
        model.get_searching() && model.get_hits().row_count() >= 6
    });
    if !ctx.expect(
        found,
        "help-search-hits",
        "searching the manual for \"facet\" gave fewer than 6 hits",
    ) {
        return false;
    }
    crate::support::app::pump(300);
    ctx.expect(
        heading.is_none_or(|text| heading_on_page(window, text).is_none()),
        "search-hides-the-page",
        format!("the page heading {heading:?} is still visible while search results show"),
    );
    let hits = model.get_hits();
    let view = WindowView::of("HelpWindow", window);
    let top_of_label = |view: &WindowView, label: &str| {
        view.by_label(label)
            .into_iter()
            .find(|e| e.accessible_role() == Some(AccessibleRole::Button) && e.size().height > 0.0)
            .map(|e| e.absolute_position().y)
    };
    // Only the result cards inside the 420 px window are in the accessibility tree: take the last
    // one showing, which PageDown moves up.
    let hit_label = |at: usize| {
        hits.row_data(at).map(|hit| {
            if hit.section.is_empty() {
                hit.chapter.to_string()
            } else {
                format!("{}, {}", hit.chapter, hit.section)
            }
        })
    };
    let visible = (0..hits.row_count()).rev().find_map(|at| {
        let label = hit_label(at)?;
        top_of_label(&view, &label).map(|y| (label, y))
    });
    let Some((label, before)) = visible else {
        ctx.expect(
            false,
            "help-last-hit-found",
            "no search hit is showing in the results",
        );
        return false;
    };
    let top_of = |view: &WindowView| top_of_label(view, &label);
    for _ in 0..2 {
        stroke_for(window.window(), Key::PageDown, 120);
    }
    let after_view = WindowView::of("HelpWindow", window);
    let after = top_of(&after_view);
    let any_hit_showing = (0..hits.row_count())
        .filter_map(hit_label)
        .any(|hit| top_of_label(&after_view, &hit).is_some());
    // Two PageDowns move the results up by about two window-heights: the hit near the bottom
    // either moved up and is still showing, or has scrolled out above the top; either way the
    // list moved rather than staying still, and other hits are showing.
    ctx.expect(
        after.is_none_or(|y| y < before) && any_hit_showing,
        "help-keys-scroll-the-hits",
        format!(
            "PageDown with search results showing left the last hit at {before} and now \
             {after:?}; another hit is showing: {any_hit_showing}"
        ),
    );
    true
}
