//! The shots of Design Paths: the Paths view before and after "Look at This Design", the gallery,
//! the detail page, the Simple interface's way in, the pop-out window, the live layers of Optical
//! Diagnostics, the manual commands' window, the preview bar and the Optimize tab's "Lively" aim.
//!
//! At the wide size the four shots of a result (the gallery, the detail page, the preview bar and
//! the pop-out window) show a real Quick run: `paths_real` puts it on the bench. Every other shot
//! and every `_640` shot writes rows: the view data of a result is written to `PathsModel` the way
//! the desktop glue writes it (`gui::editor::explore`), with the words of the blueprint and no
//! pictures (the cards show their frames). The glue pushes its own state to the model when the mode
//! changes and when an edit lands, so each of those shots opens the mode first, writes the data
//! after it, and writes it again until it has stayed.
//!
//! Each shot comes in two sizes, 1440 x 900 and 640 x 480 (the `_640` file), as the blueprint's
//! section 6.7 says. At 640 x 480 the Design place shows one pane: a shot of the inspector scrolls
//! the side panel to the inspector's header and shows the whole window.

use crate::{
    kit::{Rect, SMALL_SIZE, Sc, click_first, rect_of, size_window, sized_shots},
    nav::FVS,
    paths_real,
    support::{ElementHandle, app::pump},
};
use pleochroma_cut::{
    EditorModel, OpticalModel, OptimizeModel, PathsBadge, PathsBaseTile, PathsCard, PathsChip,
    PathsFigureGroup, PathsFigureRow, PathsModel, PathsPictures, PathsRegionBar, PathsRegionSplit,
    PathsSheetRow, PathsStepRow, PathsTriedRow, PathsWeaknessRow, PathsWindow, PreferencesModel,
    ViewportModel,
};
use slint::{ComponentHandle, LogicalPosition, Model, ModelRc, VecModel, platform::WindowEvent};
use uiprobe::screenshot::Shot;

/// The wide window of these shots, logical pixels.
const WIDE: (u32, u32) = (1440, 900);
/// The place of "Lively" among the Optimize tab's aims (`optimize_view::LIVELY_PRESET_INDEX`).
const LIVELY_INDEX: i32 = 7;
/// How often a shot writes its data again while the glue answers with its own state.
const WRITES: usize = 10;
/// The least height of the inspector's visible part in a `_640` picture, logical pixels.
const MIN_INSPECTOR_PX: f32 = 150.0;
/// How far one wheel turn moves a scroll area, logical pixels.
const WHEEL_PX: f32 = 100.0;
/// How many wheel turns a search for a control may take in one scroll area.
const WHEEL_TURNS: usize = 40;
/// Room left above the inspector's header when the dock is scrolled to it, logical pixels.
const HEADER_ROOM: f32 = 8.0;
/// The scroll area of the Tiers tab's dock (`editor_view.slint`).
const DOCK_SCROLL: &str = "EditorView::dock_scroll";
/// The scroll area of the inspector's tab body (`editor_inspector.slint`).
const INSPECTOR_SCROLL: &str = "EditorInspector::inspector_scroll";
/// The Simple interface's button below the Optimize button.
const EXPLORE_BUTTON: &str = "Explore Paths…";
/// How long the manual command's first stone may take: the base analysis runs on a worker.
const OPEN_SECS: u64 = 120;

// ---------------------------------------------------------------------------------------------
// The data
// ---------------------------------------------------------------------------------------------

/// A model of `items`.
fn rows<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

/// A delta chip: `tone` 0 same, 1 better, 2 worse; `direction` 1 up, -1 down, 0 none.
fn chip(text: &str, tone: i32, direction: i32) -> PathsChip {
    PathsChip {
        text: text.into(),
        tone,
        direction,
        ..Default::default()
    }
}

/// A cuttability badge: `tone` 0 neutral, 1 good, 2 warning.
fn badge(text: &str, tone: i32) -> PathsBadge {
    PathsBadge {
        text: text.into(),
        tone,
        ..Default::default()
    }
}

/// One row of "What the app sees".
fn weakness(
    code: &str,
    sentence: &str,
    link: &str,
    layer: i32,
    reported: bool,
) -> PathsWeaknessRow {
    PathsWeaknessRow {
        code: code.into(),
        sentence: sentence.into(),
        tooltip: "Center observer share 26.5 %\nFace share 10.4 %".into(),
        severity: 0.6,
        reported_only: reported,
        link: link.into(),
        layer,
    }
}

/// One path card.
fn card(
    id: i32,
    title: &str,
    sentence: &str,
    badges: Vec<PathsBadge>,
    chips: Vec<PathsChip>,
) -> PathsCard {
    PathsCard {
        id,
        title: title.into(),
        addresses: "Addresses: viewer's reflection in the center".into(),
        sentence: sentence.into(),
        status_line: "Cuts to meet points; the girdle stays level.".into(),
        badges: rows(badges),
        chips: rows(chips),
        rocked_tilt_deg: 10,
        ..Default::default()
    }
}

/// One step of the detail page's Steps section.
fn step(phrase: &str, number: i32, chips: Vec<PathsChip>, last: bool) -> PathsStepRow {
    PathsStepRow {
        number,
        phrase: phrase.into(),
        chips: rows(chips),
        last,
    }
}

/// One row of a figures group.
fn figure(label: &str, base: &str, path: &str, change: &str, tone: i32) -> PathsFigureRow {
    PathsFigureRow {
        label: label.into(),
        base: base.into(),
        path: path.into(),
        change: change.into(),
        tone,
        ..Default::default()
    }
}

/// The three shares of one region bar.
const fn split(bright: f32, reflection: f32, dark: f32) -> PathsRegionSplit {
    PathsRegionSplit {
        bright,
        reflection,
        dark,
    }
}

/// The weakness rows: three fired, one reported only.
fn fill_sensing(model: &PathsModel<'_>) {
    model.set_has_sensing(true);
    model.set_weaknesses(rows(vec![
        weakness(
            "S1",
            "About a quarter of the center mirrors the viewer, so it goes dark when you look straight down.",
            "Show in Live Render",
            1,
            false,
        ),
        weakness(
            "S2",
            "The center returns light from one direction only. It is bright, but there is little contrast between its facets.",
            "",
            0,
            false,
        ),
        weakness(
            "S3",
            "The center is darker than the rim because the light travels furthest there.",
            "",
            0,
            false,
        ),
        weakness("S10", "Depth is 68 % of the width.", "", 0, true),
    ]));
}

/// A finished result of three paths, with the base tile and the footer lines.
fn fill_result(model: &PathsModel<'_>) {
    fill_sensing(model);
    model.set_has_base(true);
    model.set_has_result(true);
    model.set_base_tile(PathsBaseTile {
        title: "Your design now".into(),
        chips: rows(vec![
            chip("Center reflection 27 %", 0, 0),
            chip("Brilliance 84.9", 0, 0),
            chip("Rated tilt, to ±30° 71.2", 0, 0),
            chip("Center static 11 %", 0, 0),
        ]),
        rocked_axis: 0,
        rocked_tilt_deg: -10,
    });
    let mut cards = vec![
        card(
            0,
            "Culet facets",
            "Adds 5 culet facets at 38.0°: the viewer's reflection in the center shrinks from 27 % to 6 %; the center is static over 41 % instead of 11 %.",
            vec![
                badge("Meet-point", 1),
                badge("Girdle level", 0),
                badge("+5 facets", 0),
            ],
            vec![
                chip("Center reflection 6 % −21", 1, -1),
                chip("Brilliance 84.1 −0.8", 0, 0),
                chip("Rated tilt, to ±30° 71.6 +0.4", 0, 1),
                chip("Center static 41 % +30", 2, 1),
            ],
        ),
        card(
            1,
            "Deeper pavilion",
            "Deepens the pavilion by 3 %: the viewer's reflection in the center shrinks from 27 % to 19 %.",
            vec![badge("Meet-point", 1), badge("Same facets", 0)],
            vec![
                chip("Center reflection 19 % −8", 1, -1),
                chip("Brilliance 85.3 +0.4", 0, 1),
                chip("Rated tilt, to ±30° 69.8 −1.4", 2, -1),
            ],
        ),
        card(
            2,
            "Pavilion split, 2 teeth",
            "Splits the five mains into ten, 2 teeth apart: the center returns light from more directions.",
            vec![
                badge("2 tiers without a meet point", 2),
                badge("+5 facets", 0),
            ],
            vec![
                chip("Center light mix 63 +21", 1, 1),
                chip("Brilliance 83.7 −1.2", 2, -1),
            ],
        ),
    ];
    cards[0].steps = 3;
    model.set_card_pictures(rows(vec![PathsPictures::default(); cards.len()]));
    model.set_cards(rows(cards));
    model.set_summary("3 paths · Standard run · figures under the grading tray".into());
    model.set_rated_tilt("Rated tilt, to ±30°".into());
    model.set_tried_line(
        "11 move types, 214 designs tried: 31 could not be cut to meet points, 9 too sensitive to cutting error, 166 worse than your design, 3 shown."
            .into(),
    );
    model.set_tried_rows(rows(vec![
        PathsTriedRow {
            family: "Culet facets".into(),
            tried: true,
            text: "20 designs tried: 4 could not be cut to meet points, 1 shown".into(),
        },
        PathsTriedRow {
            family: "Girdle facets".into(),
            tried: false,
            text: "not tried, Keep the Outline is on".into(),
        },
    ]));
    model.set_selected(0);
}

/// The result with its gallery open.
fn fill_gallery(model: &PathsModel<'_>) {
    fill_result(model);
    model.set_gallery_open(true);
}

/// The gallery with the detail page of the first path.
fn fill_detail(model: &PathsModel<'_>) {
    fill_gallery(model);
    model.set_detail_open(true);
    model.set_detail_counter("1 of 3".into());
    model.set_detail_has_previous(false);
    model.set_detail_has_next(true);
    model.set_detail_groups(rows(vec![
        PathsFigureGroup {
            title: "Table up".into(),
            note: "".into(),
            measuring: false,
            rows: rows(vec![
                figure("Brilliance", "84.9", "84.1", "−0.8", 0),
                figure("Windowing", "3.1 %", "3.1 %", "same", 0),
            ]),
        },
        PathsFigureGroup {
            title: "Rated tilt, to ±30°".into(),
            note: "What this run rated the paths on.".into(),
            measuring: false,
            rows: rows(vec![figure("Brilliance", "71.2", "71.6", "+0.4", 0)]),
        },
        PathsFigureGroup {
            title: "Tilt average to ±90°".into(),
            note: "Your Tilt Average Range in Preferences. Not used to rate the paths.".into(),
            measuring: true,
            rows: rows(Vec::new()),
        },
    ]));
    model.set_detail_regions(rows(vec![
        PathsRegionBar {
            region: "Center".into(),
            base: split(73.5, 26.5, 0.0),
            path: split(94.0, 6.0, 0.0),
        },
        PathsRegionBar {
            region: "Rim".into(),
            base: split(84.5, 1.5, 14.0),
            path: split(84.3, 1.5, 14.2),
        },
    ]));
    model.set_detail_sheet(rows(vec![PathsSheetRow {
        tag: "New".into(),
        order: 1,
        code: "P4".into(),
        name: "Culet".into(),
        from: "".into(),
        to: "38.00° 0 16 32 48 64".into(),
        meets: "Meet P1, P2".into(),
    }]));
    model.set_detail_steps(rows(vec![
        step(
            "Culet facets",
            1,
            vec![chip("Center reflection 6 % −21", 1, -1)],
            false,
        ),
        step(
            "Smaller table",
            2,
            vec![chip("Brilliance 84.1 −0.8", 0, 0)],
            false,
        ),
        step(
            "Pavilion angles",
            3,
            vec![chip("Rated tilt, to ±30° 71.6 +0.4", 0, 1)],
            true,
        ),
    ]));
    model.set_map_path_label("Culet facets".into());
}

/// The gallery with the first path previewed.
fn fill_preview(model: &PathsModel<'_>) {
    fill_gallery(model);
    model.set_previewed(0);
    model.set_previewed_title("Culet facets".into());
    model.set_preview_alone(true);
}

/// Whether the model still holds a result.
fn holds_result(model: &PathsModel<'_>) -> bool {
    model.get_cards().row_count() > 0
}

/// Whether the model still holds a sensing result.
fn holds_sensing(model: &PathsModel<'_>) -> bool {
    model.get_weaknesses().row_count() > 0
}

// ---------------------------------------------------------------------------------------------
// Getting there
// ---------------------------------------------------------------------------------------------

/// Sizes the main window: 640 x 480 for the `_640` shots, 1440 x 900 otherwise.
fn size_main(sc: &Sc<'_, '_>, small: bool) {
    if small {
        sc.small();
    } else {
        size_window(sc.ctx.app.ui(), WIDE);
    }
}

/// The Optimize tab of the design `FVS`, in the window size of the shot.
fn optimize_tab(sc: &Sc<'_, '_>, small: bool) -> Result<(), String> {
    sc.open_in_editor(FVS)?;
    sc.set_inspector_tab(2);
    size_main(sc, small);
    pump(400);
    Ok(())
}

/// Opens the Paths view (the segment's work): the mode is written and the glue answers.
fn open_paths(sc: &Sc<'_, '_>) {
    let ui = sc.ui();
    let model = ui.global::<PathsModel>();
    model.set_active(true);
    model.invoke_mode_changed();
    pump(500);
}

/// Writes `fill` to the main window's model until `holds` says it has stayed.
fn feed(sc: &Sc<'_, '_>, fill: fn(&PathsModel<'_>), holds: fn(&PathsModel<'_>) -> bool) {
    let ui = sc.ui();
    let model = ui.global::<PathsModel>();
    for _ in 0..WRITES {
        fill(&model);
        pump(300);
        if holds(&model) {
            return;
        }
    }
}

/// The inspector, cropped out of the window.
fn inspector_shot(sc: &Sc<'_, '_>) -> Result<Shot, String> {
    let shot = sc.snap_main()?;
    Ok(rect_of(&sc.view(), "EditorInspector")?.crop(&shot))
}

/// The main window's size in logical pixels.
fn window_size(sc: &Sc<'_, '_>) -> (f32, f32) {
    let ui = sc.ui();
    let window = ui.window();
    let size = window.size().to_logical(window.scale_factor());
    (size.width, size.height)
}

/// The scroll area `id` of the main window.
fn area_by_id(sc: &Sc<'_, '_>, id: &str) -> Result<ElementHandle, String> {
    let view = sc.view();
    let found = view.root.query_descendants().match_id(id).find_first();
    found.ok_or_else(|| format!("the scroll area {id} is not on screen"))
}

/// Turns the mouse wheel by `dy` over `area` (negative: towards the end). The pointer is put on
/// the area's right edge, under the scroll bar, so that no control of the content takes the wheel.
fn wheel_over(sc: &Sc<'_, '_>, area: &ElementHandle, dy: f32) {
    let (width, height) = window_size(sc);
    let rect = Rect::of(area);
    let visible = rect.bottom().min(height) - rect.y;
    let at = LogicalPosition::new(rect.right().min(width) - 5.0, rect.y + visible / 2.0);
    let ui = sc.ui();
    let window = ui.window();
    window.dispatch_event(WindowEvent::PointerMoved { position: at });
    window.dispatch_event(WindowEvent::PointerScrolled {
        position: at,
        delta_x: 0.0,
        delta_y: dy,
    });
    pump(200);
}

/// Scrolls the dock of the Tiers tab until the inspector's header is at the top of its visible part.
fn inspector_to_top(sc: &Sc<'_, '_>) -> Result<(), String> {
    let dock = area_by_id(sc, DOCK_SCROLL)?;
    let mut last = f32::MAX;
    for _ in 0..8 {
        let top = rect_of(&sc.view(), "EditorInspector")?.y;
        let need = top - Rect::of(&dock).y - HEADER_ROOM;
        if need <= 1.0 || (last - top).abs() < 0.5 {
            break;
        }
        last = top;
        wheel_over(sc, &dock, -need);
    }
    Ok(())
}

/// The whole window with the inspector's first rows under the status strip (the `_640` picture).
///
/// A strip is never a picture: an inspector that shows less than [`MIN_INSPECTOR_PX`] is an error.
fn pane_shot(sc: &Sc<'_, '_>) -> Result<Shot, String> {
    inspector_to_top(sc)?;
    let inspector = rect_of(&sc.view(), "EditorInspector")?;
    let dock = Rect::of(&area_by_id(sc, DOCK_SCROLL)?);
    let (width, height) = window_size(sc);
    let top = inspector.y.max(dock.y);
    let visible = inspector.bottom().min(dock.bottom()).min(height) - top;
    if visible < MIN_INSPECTOR_PX {
        return Err(format!(
            "the inspector shows {visible:.0} px of the {width:.0} x {height:.0} window: its \
             header is at y {:.0} and it is {:.0} px high, the dock spans y {:.0} to {:.0}",
            inspector.y,
            inspector.h,
            dock.y,
            dock.bottom()
        ));
    }
    sc.snap_main()
}

/// The inspector's shot: the crop of the inspector at the wide size, the whole window with the
/// inspector's first rows at 640 x 480.
fn inspector_view(sc: &Sc<'_, '_>, small: bool) -> Result<Shot, String> {
    if small {
        pane_shot(sc)
    } else {
        inspector_shot(sc)
    }
}

/// Scrolls the inspector's body, then the dock, until a control labelled `label` is in the tree (a
/// control scrolled out of a `ScrollView` is not); whether it is.
fn show_label(sc: &Sc<'_, '_>, label: &str) -> bool {
    for id in [INSPECTOR_SCROLL, DOCK_SCROLL] {
        for _ in 0..WHEEL_TURNS {
            if sc.view().try_find(label).is_some() {
                return true;
            }
            let Ok(area) = area_by_id(sc, id) else {
                break;
            };
            wheel_over(sc, &area, -WHEEL_PX);
        }
    }
    sc.view().try_find(label).is_some()
}

/// Marks the gestures card ("IN THE VIEW") as seen, so that it is not on the picture.
///
/// The model's flag closes a card that was not touched; the callback also writes the settings of
/// the harness profile, a throw-away copy.
pub fn hide_gestures(sc: &Sc<'_, '_>) {
    let ui = sc.ui();
    let viewport = ui.global::<ViewportModel>();
    viewport.invoke_gestures_seen_set(true);
    viewport.set_gestures_seen(true);
    pump(300);
}

// ---------------------------------------------------------------------------------------------
// The shots
// ---------------------------------------------------------------------------------------------

/// `paths_1_idle.png`: the Paths view before the first look, in the Advanced interface.
fn idle_at(sc: &Sc<'_, '_>, small: bool) -> Result<Shot, String> {
    optimize_tab(sc, small)?;
    open_paths(sc);
    sc.expand_inspector();
    inspector_view(sc, small)
}

sized_shots!(
    "The Paths view before the first look.",
    paths_1_idle,
    paths_1_idle_640,
    idle_at
);

/// `paths_2_sensed.png`: the Paths view after "Look at This Design": three fired rows and one
/// reported-only row.
fn sensed_at(sc: &Sc<'_, '_>, small: bool) -> Result<Shot, String> {
    optimize_tab(sc, small)?;
    open_paths(sc);
    feed(sc, fill_sensing, holds_sensing);
    sc.expand_inspector();
    inspector_view(sc, small)
}

sized_shots!(
    "The Paths view after the look.",
    paths_2_sensed,
    paths_2_sensed_640,
    sensed_at
);

/// `paths_3_gallery.png`: the gallery over the 3D view's slot, with the compact list in the
/// inspector. Wide: a real run; 640: written rows.
fn gallery_at(sc: &mut Sc<'_, '_>, small: bool) -> Result<Shot, String> {
    if small {
        optimize_tab(sc, true)?;
        open_paths(sc);
        feed(sc, fill_gallery, holds_result);
    } else {
        paths_real::result(sc)?;
    }
    sc.snap_main()
}

sized_shots!(
    "The gallery of paths.",
    paths_3_gallery,
    paths_3_gallery_640,
    gallery_at
);

/// `paths_4_detail.png`: the detail page of the first path. Wide: a real run; 640: written rows.
fn detail_at(sc: &mut Sc<'_, '_>, small: bool) -> Result<Shot, String> {
    if small {
        optimize_tab(sc, true)?;
        open_paths(sc);
        feed(sc, fill_detail, holds_result);
    } else {
        paths_real::result(sc)?;
        paths_real::open_detail(sc)?;
    }
    sc.snap_main()
}

sized_shots!(
    "The detail page of a path.",
    paths_4_detail,
    paths_4_detail_640,
    detail_at
);

/// `paths_5_simple.png`: the Simple interface; "Explore Paths…" under the Optimize button opens the
/// Paths view with its link "‹ Back to Optimize".
fn simple_at(sc: &Sc<'_, '_>, small: bool) -> Result<Shot, String> {
    optimize_tab(sc, small)?;
    let ui = sc.ui();
    let preferences = ui.global::<PreferencesModel>();
    preferences.set_simple_mode(true);
    preferences.invoke_simple_mode_changed(true);
    pump(500);
    sc.expand_inspector();
    if small {
        inspector_to_top(sc)?;
    }
    if !show_label(sc, EXPLORE_BUTTON) || !click_first(&sc.view(), EXPLORE_BUTTON) {
        return Err(
            "the Simple interface's Optimize tab has no \"Explore Paths…\" button".to_owned(),
        );
    }
    pump(500);
    if !ui.global::<PathsModel>().get_active() {
        return Err("the button \"Explore Paths…\" did not open the Paths view".to_owned());
    }
    inspector_view(sc, small)
}

sized_shots!(
    "The Simple interface's way into the Paths view.",
    paths_5_simple,
    paths_5_simple_640,
    simple_at
);

/// The written-rows gallery in its own window of 640 x 480.
fn popout_rows(sc: &Sc<'_, '_>) -> Result<Shot, String> {
    let window = PathsWindow::new().map_err(|error| error.to_string())?;
    let model = window.global::<PathsModel>();
    fill_gallery(&model);
    model.set_window_advanced(true);
    window.show().map_err(|error| error.to_string())?;
    size_window(&window, SMALL_SIZE);
    let shot = sc.snap_window("PathsWindow", &window);
    let _ = window.hide();
    shot
}

/// `paths_6_popout.png`: the gallery in its own window. Wide: a real run; 640: written rows.
fn popout_at(sc: &mut Sc<'_, '_>, small: bool) -> Result<Shot, String> {
    if small {
        popout_rows(sc)
    } else {
        paths_real::result(sc)?;
        paths_real::popout(sc)
    }
}

sized_shots!(
    "The gallery in its own window.",
    paths_6_popout,
    paths_6_popout_640,
    popout_at
);

/// `paths_7_live_layers.png`: the Path-Traced picture with Optical Diagnostics open and the two rock
/// layers on (the layers draw once a look has landed; the panel's rows and caption show here).
fn live_layers_at(sc: &Sc<'_, '_>, small: bool) -> Result<Shot, String> {
    sc.open_in_editor(FVS)?;
    if small {
        sc.small_on_picture();
    } else {
        size_main(sc, false);
    }
    sc.set_view_mode(1);
    pump(600);
    let ui = sc.ui();
    let optical = ui.global::<OpticalModel>();
    optical.set_panel_open(true);
    optical.set_pattern_sensed(true);
    optical.set_pattern_ready(true);
    optical.set_viewer_reflection(true);
    optical.set_static_when_rocked(true);
    pump(600);
    hide_gestures(sc);
    sc.snap_main()
}

sized_shots!(
    "The rock layers of Optical Diagnostics.",
    paths_7_live_layers,
    paths_7_live_layers_640,
    live_layers_at
);

/// `paths_8_manual_commands.png`: the window of "Add Culet Facets" over the tier table.
///
/// The command builds the base analysis on a worker, which takes seconds: the shot waits (real
/// time) until the model holds the command's kind, or says what the app answered instead.
fn manual_commands_at(sc: &Sc<'_, '_>, small: bool) -> Result<Shot, String> {
    sc.open_in_editor(FVS)?;
    size_main(sc, small);
    sc.show_tiers();
    pump(400);
    hide_gestures(sc);
    sc.ctx.app.clear_notice();
    let ui = sc.ui();
    let editor = ui.global::<EditorModel>();
    editor.invoke_builder_palette(1, -1);
    let mut said = String::new();
    let _ = Sc::wait(OPEN_SECS, || {
        if editor.get_builder_kind() == 1 {
            return true;
        }
        if ui.get_toast_visible() {
            said = ui.get_toast_message().to_string();
            return true;
        }
        false
    });
    if editor.get_builder_kind() != 1 {
        return Err(if said.is_empty() {
            format!("\"Add Culet Facets\" opened no window within {OPEN_SECS} s and said nothing")
        } else {
            format!("\"Add Culet Facets\" opened no window; the app said: {said:?}")
        });
    }
    pump(800);
    sc.snap_main()
}

sized_shots!(
    "The manual commands' window.",
    paths_8_manual_commands,
    paths_8_manual_commands_640,
    manual_commands_at
);

/// `paths_9_preview_bar.png`: the viewport alone under the bar "Previewing: Culet facets". Wide: a
/// real run; 640: written rows.
fn preview_bar_at(sc: &mut Sc<'_, '_>, small: bool) -> Result<Shot, String> {
    if small {
        optimize_tab(sc, true)?;
        open_paths(sc);
        feed(sc, fill_preview, holds_result);
    } else {
        paths_real::result(sc)?;
        paths_real::start_preview(sc)?;
    }
    hide_gestures(sc);
    sc.snap_main()
}

sized_shots!(
    "The preview bar.",
    paths_9_preview_bar,
    paths_9_preview_bar_640,
    preview_bar_at
);

/// `optimize_lively.png`: the Optimize tab with the "Lively" aim picked.
fn lively_at(sc: &Sc<'_, '_>, small: bool) -> Result<Shot, String> {
    optimize_tab(sc, small)?;
    let ui = sc.ui();
    let optimize = ui.global::<OptimizeModel>();
    optimize.set_preset_index(LIVELY_INDEX);
    optimize.invoke_preset_changed(LIVELY_INDEX);
    pump(600);
    sc.expand_inspector();
    inspector_view(sc, small)
}

sized_shots!(
    "The Optimize tab with the Lively aim.",
    optimize_lively,
    optimize_lively_640,
    lively_at
);
