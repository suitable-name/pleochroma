//! Pushing the panel's state into `PathsModel`.
//!
//! `PathsModel` has two instances, the main window's and the pop-out window's. [`build`] makes the
//! whole view as plain data once, and [`push_all`] writes it to both instances, so the two stay in
//! step. The in-out properties the components write themselves (the form, the selection, the
//! folds) are not part of the view; [`mirror_inputs`] copies them from the instance that was used
//! to the other one.

use super::{
    pictures,
    rows::{base_only_result, base_tile, card, model_of, tried_row, weakness_row},
    state::{
        FormValues, PanelState, breadcrumb_text, form_from_values, stage_code, visible_indices,
        with_panel,
    },
};
use crate::{
    EditorModel, MainWindow, PathsBaseTile, PathsCard, PathsFigureGroup, PathsModel,
    PathsRegionBar, PathsSheetRow, PathsStepRow, PathsTriedRow, PathsWeaknessRow, PathsWindow,
};
use pleochroma_cut_core::explore::{ExploreResult, SenseResult};
use pleochroma_editor::explore_view::{
    ResultView, RunForm, estimate_text, result_view,
    text::{NO_WEAKNESS_TEXT, SERVER_FALLBACK_TEXT, stage_text},
    weakness_rows,
};
use slint::{ComponentHandle, Image, ModelRc, VecModel};
use std::{cell::RefCell, sync::Arc};

thread_local! {
    /// The pop-out window, created on the first "Pop Out".
    static WINDOW: RefCell<Option<PathsWindow>> = const { RefCell::new(None) };
}

/// Which instance of `PathsModel` a callback came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Side {
    /// The main window's.
    Main,
    /// The pop-out window's.
    Window,
}

/// The pop-out window, when it exists.
#[must_use]
pub(super) fn window() -> Option<PathsWindow> {
    WINDOW.with(|cell| cell.borrow().as_ref().map(PathsWindow::clone_strong))
}

/// Keeps the pop-out window.
pub(super) fn store_window(window: &PathsWindow) {
    WINDOW.with(|cell| *cell.borrow_mut() = Some(window.clone_strong()));
}

/// Lets go of the pop-out window.
pub(super) fn release_window() {
    WINDOW.with(|cell| *cell.borrow_mut() = None);
}

/// Runs `f` on the main window's `PathsModel` and on the pop-out window's, when there is one.
pub(super) fn each_model(ui: &MainWindow, f: impl Fn(&PathsModel<'_>)) {
    f(&ui.global::<PathsModel>());
    if let Some(window) = window() {
        f(&window.global::<PathsModel>());
    }
}

/// The form a `PathsModel` holds.
#[must_use]
pub(super) fn read_form(model: &PathsModel<'_>) -> FormValues {
    FormValues {
        size: model.get_size(),
        tilt_rating: model.get_tilt_rating(),
        add_facets: model.get_add_facets(),
        remove_or_merge: model.get_remove_or_merge(),
        change_table_and_crown: model.get_change_table_and_crown(),
        keep_outline: model.get_keep_outline(),
        keep_meet_points: model.get_keep_meet_points(),
        block: model.get_block(),
        max_paths: model.get_max_paths(),
        seeds_text: model.get_seeds_text().to_string(),
        refine_text: model.get_refine_text().to_string(),
        steps_text: model.get_steps_text().to_string(),
        seed_text: model.get_seed_text().to_string(),
    }
}

/// Writes `form` to a `PathsModel`'s form properties.
pub(super) fn write_form(model: &PathsModel<'_>, form: &FormValues) {
    model.set_size(form.size);
    model.set_tilt_rating(form.tilt_rating);
    model.set_add_facets(form.add_facets);
    model.set_remove_or_merge(form.remove_or_merge);
    model.set_change_table_and_crown(form.change_table_and_crown);
    model.set_keep_outline(form.keep_outline);
    model.set_keep_meet_points(form.keep_meet_points);
    model.set_block(form.block);
    model.set_max_paths(form.max_paths);
    model.set_seeds_text(form.seeds_text.as_str().into());
    model.set_refine_text(form.refine_text.as_str().into());
    model.set_steps_text(form.steps_text.as_str().into());
    model.set_seed_text(form.seed_text.as_str().into());
}

/// Copies what the components write (the form, the selection, the folds, the places) from the
/// instance `from` to the other one, so a callback of either window reads the same values.
pub(super) fn mirror_inputs(ui: &MainWindow, from: Side) {
    let Some(window) = window() else {
        return;
    };
    let main = ui.global::<PathsModel>();
    let other = window.global::<PathsModel>();
    match from {
        Side::Main => copy_inputs(&main, &other),
        Side::Window => copy_inputs(&other, &main),
    }
}

/// The copy of [`mirror_inputs`].
fn copy_inputs(from: &PathsModel<'_>, to: &PathsModel<'_>) {
    write_form(to, &read_form(from));
    to.set_active(from.get_active());
    to.set_changes_open(from.get_changes_open());
    to.set_run_card_open(from.get_run_card_open());
    to.set_tried_open(from.get_tried_open());
    to.set_selected(from.get_selected());
    to.set_detail_open(from.get_detail_open());
    to.set_map_layer(from.get_map_layer());
    to.set_detail_figures_open(from.get_detail_figures_open());
    to.set_detail_regions_open(from.get_detail_regions_open());
    to.set_detail_maps_open(from.get_detail_maps_open());
    to.set_detail_sheet_open(from.get_detail_sheet_open());
    to.set_detail_steps_open(from.get_detail_steps_open());
    to.set_gallery_open(from.get_gallery_open());
    to.set_preview_alone(from.get_preview_alone());
}

/// The whole view of the panel, as plain data.
pub(super) struct ViewData {
    run: RunPart,
    base: BasePart,
    result: ResultPart,
    form: FormPart,
}

/// The run's state.
#[expect(
    clippy::struct_excessive_bools,
    reason = "one flag per control of the run card, each written to its own property"
)]
struct RunPart {
    looking: bool,
    running: bool,
    stage: i32,
    stage_text: String,
    done: i32,
    total: i32,
    can_stop: bool,
    cancelling: bool,
    can_explore: bool,
    explore_hint: String,
    status: String,
    status_tone: i32,
    fallback_text: String,
}

/// What the app sees of the base design.
struct BasePart {
    has_sensing: bool,
    weaknesses: ModelRc<PathsWeaknessRow>,
    no_weakness_text: String,
    has_base: bool,
    tile: PathsBaseTile,
}

/// The shown result.
struct ResultPart {
    has_result: bool,
    cards: ModelRc<PathsCard>,
    notice: String,
    tried_line: String,
    tried_rows: ModelRc<PathsTriedRow>,
    held_back: String,
    held_back_link: String,
    stopped_early: bool,
    summary: String,
    scored_on: String,
    rated_tilt: String,
    dismissed_count: i32,
    breadcrumb: String,
    selected: i32,
    previewed: i32,
    previewed_title: String,
    can_refresh_pictures: bool,
}

/// The lines of the form that are computed.
struct FormPart {
    estimate_text: String,
    hidden_in_use: bool,
    changes_summary: String,
    run_summary: String,
    run_card_summary: String,
}

/// The summary line of the run card.
#[must_use]
pub(super) fn run_card_summary(form: &RunForm) -> String {
    format!(
        "{} paths \u{b7} {} seeds per move \u{b7} {} refine steps \u{b7} {} steps \u{b7} seed {}",
        form.max_paths, form.seeds_per_family, form.refine_evaluations, form.steps, form.seed
    )
}

/// Why "Explore Paths" may not be pressed now, empty when it may.
fn explore_hint(ui: &MainWindow, panel: &PanelState) -> String {
    let editor = ui.global::<EditorModel>();
    let busy = editor.get_busy_action();
    if panel.busy() {
        String::new()
    } else if !busy.is_empty() {
        format!("Disabled while {busy} is running.")
    } else if !editor.get_optimize_available() {
        "Open a design that solves first.".to_owned()
    } else {
        String::new()
    }
}

/// The base sensing the weakness rows and the tile come from: the run in flight's, else the open
/// design's.
fn sense_of(panel: &PanelState) -> Option<Arc<SenseResult>> {
    panel
        .run_base
        .clone()
        .or_else(|| panel.sense.as_ref().map(|stored| Arc::clone(&stored.sense)))
}

/// The run's part of the view.
fn run_part(ui: &MainWindow, panel: &PanelState) -> RunPart {
    let running = panel.busy();
    let on_server = panel.scoring_on_server && !panel.fell_back;
    let hint = explore_hint(ui, panel);
    RunPart {
        looking: panel.looking,
        running,
        stage: panel.progress.stage.map_or(0, stage_code),
        stage_text: panel
            .progress
            .as_event()
            .map_or_else(String::new, |event| stage_text(&event, on_server)),
        done: i32::try_from(panel.progress.done).unwrap_or(i32::MAX),
        total: i32::try_from(panel.progress.total).unwrap_or(i32::MAX),
        can_stop: running && panel.cancel.is_some() && !panel.cancelling,
        cancelling: running && panel.cancelling,
        can_explore: !running && hint.is_empty(),
        explore_hint: hint,
        status: panel.status.clone(),
        status_tone: panel.status_tone,
        fallback_text: if panel.fell_back && running {
            SERVER_FALLBACK_TEXT.to_owned()
        } else {
            String::new()
        },
    }
}

/// The base part: from the shown result, else from a sensing.
fn base_part(panel: &PanelState, result: Option<&ResultView>, range: u16) -> BasePart {
    if let Some(view) = result {
        return BasePart {
            has_sensing: true,
            weaknesses: model_of(&view.weaknesses, weakness_row),
            no_weakness_text: view.no_weakness_text.clone(),
            has_base: true,
            tile: base_tile(&view.base_tile),
        };
    }
    let Some(sense) = sense_of(panel) else {
        return BasePart {
            has_sensing: false,
            weaknesses: ModelRc::default(),
            no_weakness_text: String::new(),
            has_base: false,
            tile: PathsBaseTile::default(),
        };
    };
    let rows = weakness_rows(&sense.weaknesses);
    let shell = base_only_result(&sense, range);
    BasePart {
        has_sensing: true,
        no_weakness_text: if rows.is_empty() {
            NO_WEAKNESS_TEXT.to_owned()
        } else {
            String::new()
        },
        weaknesses: model_of(&rows, weakness_row),
        has_base: true,
        tile: base_tile(&pleochroma_editor::explore_view::base_tile(&shell)),
    }
}

/// The position of the previewed path among the cards, and its title.
fn previewed_of(
    panel: &PanelState,
    result: &ExploreResult,
    visible: &[usize],
    view: &ResultView,
) -> (i32, String) {
    let Some(id) = panel.previewed else {
        return (-1, String::new());
    };
    let found = visible
        .iter()
        .position(|&index| result.paths.get(index).is_some_and(|path| path.id == id));
    found.map_or_else(
        || (-1, String::new()),
        |card_index| {
            let title = view
                .cards
                .get(visible[card_index])
                .map_or_default(|card| card.title.clone());
            (i32::try_from(card_index).unwrap_or(-1), title)
        },
    )
}

/// The result's part of the view.
fn result_part(panel: &PanelState) -> (ResultPart, Option<ResultView>) {
    let Some(level) = panel.level() else {
        let empty = ResultPart {
            has_result: false,
            cards: ModelRc::default(),
            notice: String::new(),
            tried_line: String::new(),
            tried_rows: ModelRc::default(),
            held_back: String::new(),
            held_back_link: String::new(),
            stopped_early: false,
            summary: String::new(),
            scored_on: String::new(),
            rated_tilt: String::new(),
            dismissed_count: 0,
            breadcrumb: String::new(),
            selected: -1,
            previewed: -1,
            previewed_title: String::new(),
            can_refresh_pictures: false,
        };
        return (empty, None);
    };
    let result = &level.run.result;
    let view = result_view(result, level.run.size_label);
    let visible = visible_indices(result, &level.dismissed);
    let cards: Vec<PathsCard> = visible
        .iter()
        .filter_map(|&index| view.cards.get(index))
        .map(card)
        .collect();
    let (previewed, previewed_title) = previewed_of(panel, result, &visible, &view);
    let part = ResultPart {
        has_result: true,
        cards: ModelRc::new(VecModel::from(cards)),
        notice: view.notice.clone(),
        tried_line: view.tried_line.clone(),
        tried_rows: model_of(&view.tried_rows, tried_row),
        held_back: view.held_back.clone(),
        held_back_link: view.held_back_link.clone(),
        stopped_early: view.stopped_early,
        summary: view.summary.clone(),
        scored_on: view.scored_on.clone(),
        rated_tilt: view.rated_tilt.clone(),
        dismissed_count: i32::try_from(result.paths.len() - visible.len()).unwrap_or(0),
        breadcrumb: breadcrumb_text(&panel.levels),
        selected: level.selected,
        previewed,
        previewed_title,
        can_refresh_pictures: panel.can_refresh_pictures,
    };
    (part, Some(view))
}

/// The computed lines of the form.
fn form_part(panel: &PanelState, form: Option<&RunForm>) -> FormPart {
    FormPart {
        estimate_text: form.map_or_else(String::new, |form| {
            estimate_text(
                &form.priced_budget(),
                form.tilt_rating.degrees(),
                panel.rate,
            )
        }),
        hidden_in_use: form.is_some_and(RunForm::hidden_in_use),
        changes_summary: form.map_or_else(String::new, RunForm::changes_summary),
        run_summary: form.map_or_else(String::new, RunForm::run_summary),
        run_card_summary: form.map_or_else(String::new, run_card_summary),
    }
}

/// Makes the whole view from the panel's state and the main window's form.
#[must_use]
pub(super) fn build(ui: &MainWindow) -> ViewData {
    let values = read_form(&ui.global::<PathsModel>());
    let form = form_from_values(&values).ok();
    with_panel(|panel| {
        let (result, view) = result_part(panel);
        let range = form.as_ref().map_or(30, |form| form.tilt_rating.degrees());
        ViewData {
            run: run_part(ui, panel),
            base: base_part(panel, view.as_ref(), range),
            result,
            form: form_part(panel, form.as_ref()),
        }
    })
}

/// Writes the run's part.
fn apply_run(model: &PathsModel<'_>, run: &RunPart) {
    model.set_looking(run.looking);
    model.set_running(run.running);
    model.set_stage(run.stage);
    model.set_stage_text(run.stage_text.as_str().into());
    model.set_done(run.done);
    model.set_total(run.total);
    model.set_can_stop(run.can_stop);
    model.set_cancelling(run.cancelling);
    model.set_can_explore(run.can_explore);
    model.set_explore_hint(run.explore_hint.as_str().into());
    model.set_status(run.status.as_str().into());
    model.set_status_tone(run.status_tone);
    model.set_fallback_text(run.fallback_text.as_str().into());
}

/// Writes the base part.
fn apply_base(model: &PathsModel<'_>, base: &BasePart) {
    model.set_has_sensing(base.has_sensing);
    model.set_weaknesses(base.weaknesses.clone());
    model.set_no_weakness_text(base.no_weakness_text.as_str().into());
    model.set_has_base(base.has_base);
    model.set_base_tile(base.tile.clone());
}

/// Writes the result's part.
fn apply_result(model: &PathsModel<'_>, result: &ResultPart) {
    model.set_has_result(result.has_result);
    model.set_cards(result.cards.clone());
    model.set_notice(result.notice.as_str().into());
    model.set_tried_line(result.tried_line.as_str().into());
    model.set_tried_rows(result.tried_rows.clone());
    model.set_held_back(result.held_back.as_str().into());
    if !result.held_back_link.is_empty() {
        model.set_held_back_link(result.held_back_link.as_str().into());
    }
    model.set_stopped_early(result.stopped_early);
    model.set_summary(result.summary.as_str().into());
    model.set_scored_on(result.scored_on.as_str().into());
    model.set_rated_tilt(result.rated_tilt.as_str().into());
    model.set_dismissed_count(result.dismissed_count);
    model.set_breadcrumb(result.breadcrumb.as_str().into());
    model.set_selected(result.selected);
    model.set_previewed(result.previewed);
    model.set_previewed_title(result.previewed_title.as_str().into());
    model.set_can_refresh_pictures(result.can_refresh_pictures);
}

/// Writes the form's computed lines.
fn apply_form(model: &PathsModel<'_>, form: &FormPart) {
    model.set_estimate_text(form.estimate_text.as_str().into());
    model.set_hidden_in_use(form.hidden_in_use);
    model.set_changes_summary(form.changes_summary.as_str().into());
    model.set_run_summary(form.run_summary.as_str().into());
    model.set_run_card_summary(form.run_card_summary.as_str().into());
}

/// Writes the whole view to one instance.
fn apply(model: &PathsModel<'_>, data: &ViewData) {
    apply_run(model, &data.run);
    apply_base(model, &data.base);
    apply_result(model, &data.result);
    apply_form(model, &data.form);
}

/// Shows the panel's state in both instances of `PathsModel`, and the pictures with it.
pub(super) fn push_all(ui: &MainWindow) {
    let data = build(ui);
    each_model(ui, |model| apply(model, &data));
    push_pictures(ui);
    let advanced = ui.global::<crate::GuideModel>().invoke_shows_advanced();
    if let Some(window) = window() {
        window.global::<PathsModel>().set_window_advanced(advanced);
    }
}

/// The ids of the paths the cards show, in the order shown.
fn shown_ids() -> Vec<u32> {
    with_panel(|panel| {
        panel.level().map_or_else(Vec::new, |level| {
            visible_indices(&level.run.result, &level.dismissed)
                .into_iter()
                .filter_map(|index| level.run.result.paths.get(index))
                .map(|path| path.id.0)
                .collect()
        })
    })
}

/// Shows the pictures in both instances.
pub(super) fn push_pictures(ui: &MainWindow) {
    let order = shown_ids();
    let (base, cards) = pictures::models(&order);
    each_model(ui, |model| {
        model.set_base_pictures(base.clone());
        model.set_card_pictures(ModelRc::new(VecModel::from(cards.clone())));
    });
}

/// What the detail page shows for one path.
pub(super) struct DetailData {
    /// "2 of 8".
    pub counter: String,
    /// "‹" works.
    pub has_previous: bool,
    /// "›" works.
    pub has_next: bool,
    /// The Figures section.
    pub groups: ModelRc<PathsFigureGroup>,
    /// The By region bars.
    pub regions: ModelRc<PathsRegionBar>,
    /// The sheet rows.
    pub sheet: ModelRc<PathsSheetRow>,
    /// The Steps section: one row per step of the path.
    pub steps: ModelRc<PathsStepRow>,
    /// The four maps: base static, path static, base reflection, path reflection.
    pub maps: [Image; 4],
    /// The pair's right-hand caption.
    pub path_label: String,
}

/// Writes the detail page to both instances.
pub(super) fn push_detail(ui: &MainWindow, data: &DetailData) {
    each_model(ui, |model| {
        model.set_detail_counter(data.counter.as_str().into());
        model.set_detail_has_previous(data.has_previous);
        model.set_detail_has_next(data.has_next);
        model.set_detail_groups(data.groups.clone());
        model.set_detail_regions(data.regions.clone());
        model.set_detail_sheet(data.sheet.clone());
        model.set_detail_steps(data.steps.clone());
        model.set_map_base_static(data.maps[0].clone());
        model.set_map_path_static(data.maps[1].clone());
        model.set_map_base_reflection(data.maps[2].clone());
        model.set_map_path_reflection(data.maps[3].clone());
        model.set_map_path_label(data.path_label.as_str().into());
    });
}
