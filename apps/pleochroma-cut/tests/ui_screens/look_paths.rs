//! The Paths view with written rows, for the look run.
//!
//! The figures are synthetic, formatted like the live view. These pictures are for the eye and
//! are never published.
//!
//! The view data of a result is written to `PathsModel` the way the desktop glue writes it
//! (`gui::editor::explore`), without pictures (the cards show their frames). The glue pushes its
//! own state to the model when the mode changes and when an edit lands, so each picture opens the
//! mode first, writes the data after it, and writes it again until it has stayed.

use crate::{
    explore_shots::{inspector_view, optimize_tab},
    kit::Sc,
    support::app::pump,
};
use pleochroma_cut::{
    PathsAlone, PathsBadge, PathsBaseTile, PathsCard, PathsChip, PathsFigureGroup,
    PathsFigureRow, PathsModel, PathsPictures, PathsRegionBar, PathsRegionSplit, PathsSheetRow,
    PathsStepRow, PathsTriedRow, PathsWeaknessRow,
};
use pleochroma_cut_test_support::screens_gate::feed_until_held;
use pleochroma_editor::{
    explore_view::{
        Direction, FigureSpec,
        text::{RATED_TILT_LINE, rated_tilt_caption, tilt_average_caption},
    },
    figure_change::{
        BRILLIANCE_NOISE_POINTS, PATTERN_NOISE_POINTS, TILT_NOISE_POINTS, WINDOWING_NOISE_POINTS,
    },
    live_deltas::DeltaTone,
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use uiprobe::screenshot::Shot;

/// How often a shot writes its data again while the glue answers with its own state.
const WRITES: u32 = 10;

// ---------------------------------------------------------------------------------------------
// The data
// ---------------------------------------------------------------------------------------------

/// A model of `items`.
fn rows<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

/// The measurements shared by the synthetic tiles, detail groups and steps.
#[derive(Clone, Copy)]
struct LookFigures {
    reflection: f32,
    brilliance: f32,
    rated_tilt: Option<f32>,
    center_static: f32,
}

const RATED_RANGE: u16 = 30;
const BASE: LookFigures = LookFigures {
    reflection: 27.0,
    brilliance: 84.9,
    rated_tilt: Some(71.2),
    center_static: 11.0,
};
const CULET_STEPS: [LookFigures; 3] = [
    LookFigures {
        reflection: 13.0,
        brilliance: 86.8,
        rated_tilt: Some(72.1),
        center_static: 25.0,
    },
    LookFigures {
        reflection: 8.0,
        brilliance: 84.1,
        rated_tilt: Some(73.1),
        center_static: 35.0,
    },
    LookFigures {
        reflection: 6.0,
        brilliance: 84.1,
        rated_tilt: Some(71.6),
        center_static: 41.0,
    },
];
const CULET: LookFigures = CULET_STEPS[2];
const DEEPER: LookFigures = LookFigures {
    reflection: 19.0,
    brilliance: 85.3,
    rated_tilt: Some(69.8),
    center_static: BASE.center_static,
};
const SPLIT: LookFigures = LookFigures {
    brilliance: 83.7,
    rated_tilt: None,
    ..BASE
};

impl LookFigures {
    fn reflection(self, path: Self) -> FigureSpec {
        pattern_percent("Center reflection", self.reflection, path.reflection)
    }

    fn brilliance(self, path: Self) -> FigureSpec {
        FigureSpec::new(
            "Brilliance",
            f64::from(self.brilliance),
            f64::from(path.brilliance),
            Direction::HigherBetter,
            BRILLIANCE_NOISE_POINTS,
        )
    }

    fn rated(self, path: Self, label: &str) -> Option<FigureSpec> {
        self.rated_tilt.zip(path.rated_tilt).map(|(before, after)| {
            FigureSpec::new(
                label,
                f64::from(before),
                f64::from(after),
                Direction::HigherBetter,
                TILT_NOISE_POINTS,
            )
        })
    }

    fn static_area(self, path: Self) -> FigureSpec {
        pattern_percent("Center static", self.center_static, path.center_static)
    }
}

fn pattern_percent(label: &str, before: f32, after: f32) -> FigureSpec {
    FigureSpec::new(
        label,
        f64::from(before),
        f64::from(after),
        Direction::LowerBetter,
        PATTERN_NOISE_POINTS,
    )
    .with_decimals(0)
    .with_suffix(" %")
}

/// Map the formatted change to the arrow used by the desktop Slint model.
fn chip(spec: &FigureSpec, with_change: bool) -> PathsChip {
    let value = spec.value_text(spec.path);
    if !with_change {
        return PathsChip {
            text: format!("{} {value}", spec.label).into(),
            tone: DeltaTone::Same.code(),
            ..Default::default()
        };
    }
    let change = spec.change_text();
    let direction = match change.chars().next() {
        Some('+') => 1,
        Some('\u{2212}' | '-') => -1,
        _ => 0,
    };
    PathsChip {
        text: format!("{} {value} {change}", spec.label).into(),
        tone: spec.tone().code(),
        direction,
        tooltip: spec.tooltip().into(),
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
fn weakness(sentence: &str, link: &str, layer: i32, reported: bool) -> PathsWeaknessRow {
    PathsWeaknessRow {
        sentence: sentence.into(),
        tooltip: format!("Center observer share {:.1} %\nFace share 10.4 %", BASE.reflection)
            .into(),
        reported_only: reported,
        link: link.into(),
        layer,
    }
}

/// One path card.
fn card(
    id: i32,
    title: &str,
    addressed_weakness: &str,
    sentence: &str,
    badges: Vec<PathsBadge>,
    chips: Vec<PathsChip>,
) -> PathsCard {
    PathsCard {
        id,
        title: title.into(),
        addresses: format!("Addresses: {addressed_weakness}").into(),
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
fn figure(spec: &FigureSpec) -> PathsFigureRow {
    let row = spec.to_row();
    PathsFigureRow {
        label: row.label.into(),
        base: row.base.into(),
        path: row.path.into(),
        change: row.change.into(),
        tone: row.tone.code(),
        tooltip: row.tooltip.into(),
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
            "About a quarter of the center mirrors the viewer, so it goes dark when you look straight down.",
            "Show in Path-Traced",
            1,
            false,
        ),
        weakness(
            "The center returns light from one direction only. It is bright, but there is little contrast between its facets.",
            "",
            0,
            false,
        ),
        weakness(
            "The center is darker than the rim because the light travels furthest there.",
            "",
            0,
            false,
        ),
        weakness("Depth is 68 % of the width.", "", 0, true),
    ]));
}

/// A finished result of three paths, with the base tile and the footer lines.
fn fill_result(model: &PathsModel<'_>) {
    fill_sensing(model);
    model.set_has_base(true);
    model.set_has_result(true);
    let rated_title = rated_tilt_caption(RATED_RANGE);
    let base_specs = [
        Some(BASE.reflection(BASE)),
        Some(BASE.brilliance(BASE)),
        BASE.rated(BASE, &rated_title),
        Some(BASE.static_area(BASE)),
    ];
    model.set_base_tile(PathsBaseTile {
        title: "Your design now".into(),
        chips: rows(
            base_specs
                .iter()
                .flatten()
                .map(|spec| chip(spec, false))
                .collect(),
        ),
        rocked_tilt_deg: -10,
    });
    let mut cards = vec![
        card(
            0,
            "Culet facets",
            "viewer's reflection in the center",
            "Adds 5 culet facets at 38.0\u{b0}: the viewer's reflection in the center shrinks, and more of the center stays static.",
            vec![
                badge("Meet-point", 1),
                badge("Girdle level", 0),
                badge("+5 facets", 0),
            ],
            path_chips(
                CULET,
                BASE.reflection(CULET),
                &rated_title,
                Some(BASE.static_area(CULET)),
            ),
        ),
        card(
            1,
            "Deeper pavilion",
            "viewer's reflection in the center",
            "Deepens the pavilion by 3 %: the viewer's reflection in the center shrinks.",
            vec![badge("Meet-point", 1), badge("Same facets", 0)],
            path_chips(DEEPER, BASE.reflection(DEEPER), &rated_title, None),
        ),
        card(
            2,
            "Pavilion split, 2 teeth",
            "one-note center",
            "Splits the five mains into ten, 2 teeth apart: the center returns light from more directions.",
            vec![
                badge("2 tiers without a meet point", 2),
                badge("+5 facets", 0),
            ],
            path_chips(
                SPLIT,
                FigureSpec::new(
                    "Center light mix",
                    42.0,
                    63.0,
                    Direction::HigherBetter,
                    PATTERN_NOISE_POINTS,
                )
                .with_decimals(0),
                &rated_title,
                None,
            ),
        ),
    ];
    cards[0].steps = 3;
    model.set_card_pictures(rows(vec![PathsPictures::default(); cards.len()]));
    model.set_cards(rows(cards));
    model.set_summary("3 paths · Standard run · figures under the grading tray".into());
    model.set_rated_tilt(rated_title.into());
    // The total is the sum of its parts, so the written line never contradicts itself.
    let (uncut, sensitive, others, shown) = (31_u32, 9_u32, 166_u32, 3_u32);
    let tried = uncut + sensitive + others + shown;
    model.set_tried_line(
        format!(
            "11 move types, {tried} designs tried: {uncut} could not be cut to meet points, {sensitive} too sensitive to cutting error, {others} other designs without a path, {shown} shown."
        )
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

fn path_chips(
    path: LookFigures,
    target: FigureSpec,
    rated_title: &str,
    cost: Option<FigureSpec>,
) -> Vec<PathsChip> {
    [
        Some(target),
        Some(BASE.brilliance(path)),
        BASE.rated(path, rated_title),
        cost.filter(|spec| spec.tone() == DeltaTone::Worse),
    ]
    .iter()
    .flatten()
    .map(|spec| chip(spec, true))
    .collect()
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
                figure(&BASE.brilliance(CULET)),
                figure(&FigureSpec::new(
                    "Windowing",
                    3.1,
                    3.1,
                    Direction::LowerBetter,
                    WINDOWING_NOISE_POINTS,
                )),
            ]),
        },
        PathsFigureGroup {
            title: rated_tilt_caption(RATED_RANGE).into(),
            note: RATED_TILT_LINE.into(),
            measuring: false,
            rows: rows(BASE.rated(CULET, "Brilliance").iter().map(figure).collect()),
        },
        PathsFigureGroup {
            title: tilt_average_caption(90).into(),
            note: "Your Tilt Average Range in Preferences. Not used to rate the paths.".into(),
            measuring: true,
            rows: rows(Vec::new()),
        },
    ]));
    model.set_detail_regions(rows(vec![
        PathsRegionBar {
            region: "Center".into(),
            base: split(100.0 - BASE.reflection, BASE.reflection, 0.0),
            path: split(100.0 - CULET.reflection, CULET.reflection, 0.0),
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
        to: "38.00\u{b0} 0 16 32 48 64".into(),
        meets: "Meet P1, P2".into(),
    }]));
    let rated_title = rated_tilt_caption(RATED_RANGE);
    model.set_detail_steps(rows(vec![
        step(
            "Culet facets",
            1,
            step_chips(BASE, CULET_STEPS[0], &rated_title),
            false,
        ),
        step(
            "Smaller table",
            2,
            step_chips(CULET_STEPS[0], CULET_STEPS[1], &rated_title),
            false,
        ),
        step(
            "Pavilion angles",
            3,
            step_chips(CULET_STEPS[1], CULET, &rated_title),
            true,
        ),
    ]));
    model.set_map_path_label("Culet facets".into());
}

/// Compare each step with the preceding design, just as the real Steps section does.
fn step_chips(before: LookFigures, after: LookFigures, rated_title: &str) -> Vec<PathsChip> {
    let mut chips = vec![chip(&before.reflection(after), true)];
    let cost = [Some(before.brilliance(after)), before.rated(after, rated_title)]
        .into_iter()
        .flatten()
        .find(|spec| spec.tone() == DeltaTone::Worse);
    chips.extend(cost.as_ref().map(|spec| chip(spec, true)));
    chips
}

/// The gallery with the first path previewed.
fn fill_preview(model: &PathsModel<'_>) {
    fill_gallery(model);
    model.set_previewed(0);
    model.set_preview_shown(true);
    model.set_alone(PathsAlone::Preview);
    model.set_alone_text("Previewing: Culet facets".into());
}

/// Whether the model still holds a result.
fn holds_result(model: &PathsModel<'_>) -> bool {
    model
        .get_cards()
        .row_data(0)
        .is_some_and(|card| card.title.as_str() == "Culet facets")
}

/// Whether the written detail survived the app's model refresh.
fn holds_detail(model: &PathsModel<'_>) -> bool {
    holds_result(model) && model.get_detail_open() && model.get_detail_groups().row_count() == 3
}

/// Whether the model still holds a sensing result.
fn holds_sensing(model: &PathsModel<'_>) -> bool {
    model.get_weaknesses().row_count() > 0
}

/// Writes `fill` to the main window's model until `holds` says it has stayed.
///
/// # Errors
///
/// The written rows never stayed: the picture would show whatever the app held instead, so it is
/// refused.
fn feed(
    sc: &Sc<'_, '_>,
    fill: fn(&PathsModel<'_>),
    holds: fn(&PathsModel<'_>) -> bool,
) -> Result<(), String> {
    let ui = sc.ui();
    let model = ui.global::<PathsModel>();
    feed_until_held(WRITES, || {
        fill(&model);
        pump(300);
        holds(&model)
    })
}

/// Check the exact chip data that the Slint component uses for its label, color and arrow.
fn expect_chip(
    chips: &ModelRc<PathsChip>,
    index: usize,
    text: &str,
    tone: DeltaTone,
    direction: i32,
) -> Result<(), String> {
    let actual = chips
        .row_data(index)
        .ok_or_else(|| format!("Paths is missing chip {index}"))?;
    let label_matches = actual.text.as_str() == text;
    if !label_matches || actual.tone != tone.code() || actual.direction != direction {
        return Err(format!(
            "Paths chip {index}: label matches {label_matches}, expected {tone:?} and arrow {direction}, got tone {} and arrow {}",
            actual.tone, actual.direction
        ));
    }
    Ok(())
}

fn check_gallery_figures(model: &PathsModel<'_>) -> Result<(), String> {
    use DeltaTone::{Better, Same, Worse};

    let cards = model.get_cards();
    let culet = cards.row_data(0).ok_or("missing Culet facets card")?;
    let deeper = cards.row_data(1).ok_or("missing Deeper pavilion card")?;
    let split = cards.row_data(2).ok_or("missing Pavilion split card")?;
    expect_chip(&model.get_base_tile().chips, 1, "Brilliance 84.9", Same, 0)?;
    expect_chip(&culet.chips, 0, "Center reflection 6 % \u{2212}21", Better, -1)?;
    expect_chip(&culet.chips, 1, "Brilliance 84.1 same", Same, 0)?;
    expect_chip(&culet.chips, 2, "Rated tilt, to \u{b1}30\u{b0} 71.6 same", Same, 0)?;
    expect_chip(&culet.chips, 3, "Center static 41 % +30", Worse, 1)?;
    expect_chip(&deeper.chips, 1, "Brilliance 85.3 same", Same, 0)?;
    expect_chip(&deeper.chips, 2, "Rated tilt, to \u{b1}30\u{b0} 69.8 \u{2212}1.4", Worse, -1)?;
    expect_chip(&split.chips, 0, "Center light mix 63 +21", Better, 1)?;
    expect_chip(&split.chips, 1, "Brilliance 83.7 same", Same, 0)?;
    if split.chips.row_count() != 2 {
        return Err("Pavilion split should have no rated tilt chip".into());
    }
    Ok(())
}

fn check_detail_figures(model: &PathsModel<'_>) -> Result<(), String> {
    let groups = model.get_detail_groups();
    for (group_index, row_index, title, label, base, path) in [
        (0, 0, "Table up", "Brilliance", "84.9", "84.1"),
        (0, 1, "Table up", "Windowing", "3.1", "3.1"),
        (1, 0, "Rated tilt, to \u{b1}30\u{b0}", "Brilliance", "71.2", "71.6"),
    ] {
        let group = groups
            .row_data(group_index)
            .ok_or_else(|| format!("Paths is missing the {title:?} figure group"))?;
        let actual = group
            .rows
            .row_data(row_index)
            .ok_or_else(|| format!("Paths is missing the {label:?} row in {title:?}"))?;
        for (field, shown, expected) in [
            ("group title", group.title.as_str(), title),
            ("row label", actual.label.as_str(), label),
            ("baseline", actual.base.as_str(), base),
            ("path value", actual.path.as_str(), path),
            ("change", actual.change.as_str(), "same"),
        ] {
            if shown != expected {
                return Err(format!(
                    "Paths group {group_index}, row {row_index}: unexpected {field}"
                ));
            }
        }
        if actual.tone != DeltaTone::Same.code() {
            return Err(format!(
                "Paths group {group_index}, row {row_index}: expected unchanged tone, got {}",
                actual.tone
            ));
        }
    }

    let pending = groups.row_data(2).ok_or("Paths lost the pending tilt group")?;
    if pending.title.as_str() != "Tilt average to \u{b1}90\u{b0}"
        || !pending.measuring
        || pending.rows.row_count() != 0
    {
        return Err("The wide tilt average must be pending with no numeric rows".into());
    }
    Ok(())
}

fn check_step_figures(model: &PathsModel<'_>) -> Result<(), String> {
    use DeltaTone::{Better, Worse};

    let steps = model.get_detail_steps();
    let first = steps.row_data(0).ok_or("missing Culet facets step")?;
    let second = steps.row_data(1).ok_or("missing Smaller table step")?;
    let third = steps.row_data(2).ok_or("missing Pavilion angles step")?;
    expect_chip(&first.chips, 0, "Center reflection 13 % \u{2212}14", Better, -1)?;
    expect_chip(&second.chips, 0, "Center reflection 8 % \u{2212}5", Better, -1)?;
    expect_chip(&second.chips, 1, "Brilliance 84.1 \u{2212}2.7", Worse, -1)?;
    expect_chip(&third.chips, 0, "Center reflection 6 % \u{2212}2", Better, -1)?;
    expect_chip(&third.chips, 1, "Rated tilt, to \u{b1}30\u{b0} 71.6 \u{2212}1.5", Worse, -1)?;
    if first.chips.row_count() != 1 || second.chips.row_count() != 2 || third.chips.row_count() != 2 {
        return Err("Paths Steps must show only their target and an available worsening".into());
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// The pictures
// ---------------------------------------------------------------------------------------------

/// The Paths view of the small window with the written rows `fill`.
fn written_paths(
    sc: &Sc<'_, '_>,
    fill: fn(&PathsModel<'_>),
    holds: fn(&PathsModel<'_>) -> bool,
) -> Result<(), String> {
    optimize_tab(sc, true)?;
    sc.open_paths();
    feed(sc, fill, holds)
}

/// The weakness rows of a look, at 640 x 480.
///
/// # Errors
///
/// The state is not reached, or the capture fails.
pub fn sensed_640(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    written_paths(sc, fill_sensing, holds_sensing)?;
    sc.expand_inspector();
    inspector_view(sc, true)
}

/// The gallery of paths, at 640 x 480.
///
/// # Errors
///
/// The state is not reached, or the capture fails.
pub fn gallery_640(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    written_paths(sc, fill_gallery, holds_result)?;
    check_gallery_figures(&sc.ui().global::<PathsModel>())?;
    sc.snap_main()
}

/// The detail page of a path, at 640 x 480.
///
/// # Errors
///
/// The state is not reached, or the capture fails.
pub fn detail_640(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    written_paths(sc, fill_detail, holds_detail)?;
    let ui = sc.ui();
    let model = ui.global::<PathsModel>();
    check_detail_figures(&model)?;
    check_step_figures(&model)?;
    sc.snap_main()
}

/// The preview bar, at 640 x 480.
///
/// # Errors
///
/// The state is not reached, or the capture fails.
pub fn bar_640(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    written_paths(sc, fill_preview, holds_result)?;
    sc.snap_main()
}
