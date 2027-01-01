//! Pushing the panel's state into `PathsModel`.
//!
//! `PathsModel` has two instances, the main window's and the pop-out window's. Each `push_*`
//! makes one part of the view as plain data once and writes it to both instances, so the two
//! stay in step: what both windows show comes from the panel. [`push_all`] writes every part.
//! What one window has (the form, the mode, where the gallery is) stays in its instance. A list
//! keeps its model and only its rows change.

use super::{
    deps, pictures,
    rows::{figure_group, step_row, weakness_row},
    shown::{RunRows, SenseRows, keep_inner},
    state::{PageState, PanelState, StoredRun, with_panel},
};
use crate::{
    MainWindow, PathsBaseTile, PathsCard, PathsFigureGroup, PathsModel, PathsRegionBar,
    PathsSection, PathsSheetRow, PathsStepRow, PathsTriedRow, PathsWeaknessRow, PathsWindow,
    gui::{
        editor::stone_preview::{self, PreviewStatus},
        model_sync::{push_rows, sync_rows},
        window_local::window_local,
    },
};
use pleochroma_cut_core::explore::SenseResult;
use pleochroma_editor::explore_view::{
    BaseKind, BaseRows, FigureGroupView, FormValues, OwnCounts, RunForm, StepRowView,
    Switch, Switches, WeaknessRowView, breadcrumb_text, estimate_text, form::TILT_RATING_HINT,
    form_from_values, is_stale, own_counts, size_details, size_hints,
    text::{
        INSPECTOR_RUNNING_TEXT, LOOK_NOTE_TEXT, NO_WEAKNESS_TEXT, PICTURES_FOOTER_TEXT,
        SERVER_FALLBACK_TEXT, STALE_STONE_TEXT, STALE_TEXT, path_title, stage_text,
    },
    visible_indices, weakness_rows, without_links,
};
use pleochroma_editor::{HistoryDesignId, stone_preview::PreviewOwner};
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel};
use std::sync::Arc;

window_local! {
    /// The pop-out window, created on the first "Pop Out".
    static WINDOW: Option<PathsWindow>, holds: Option::is_some;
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
    WINDOW.with(|window| window.as_ref().map(PathsWindow::clone_strong))
}

/// Keeps the pop-out window.
pub(super) fn store_window(window: &PathsWindow) {
    WINDOW.set(Some(window.clone_strong()));
}

/// Lets go of the pop-out window.
pub(super) fn release_window() {
    drop(WINDOW.take());
}

/// Runs `f` on the main window's `PathsModel` and on the pop-out window's, when there is one.
pub(super) fn each_model(ui: &MainWindow, f: impl Fn(&PathsModel<'_>)) {
    f(&ui.global::<PathsModel>());
    if let Some(window) = window() {
        f(&window.global::<PathsModel>());
    }
}

/// The texts that never change while the app runs. Called once for each instance of the model.
pub(super) fn push_fixed_texts(model: &PathsModel<'_>) {
    let details: Vec<SharedString> = size_details().into_iter().map(SharedString::from).collect();
    model.set_size_details(ModelRc::new(VecModel::from(details)));
    let hints: Vec<SharedString> = size_hints().into_iter().map(SharedString::from).collect();
    model.set_size_hints(ModelRc::new(VecModel::from(hints)));
    model.set_tilt_rating_hint(TILT_RATING_HINT.into());
    model.set_inspector_running_text(INSPECTOR_RUNNING_TEXT.into());
    model.set_look_note(LOOK_NOTE_TEXT.into());
    model.set_footer_text(PICTURES_FOOTER_TEXT.into());
}

/// The form a `PathsModel` holds.
#[must_use]
pub(super) fn read_form(model: &PathsModel<'_>) -> FormValues {
    FormValues {
        size: model.get_size(),
        tilt_rating: model.get_tilt_rating(),
        switches: Switches::ALL_ON
            .with(Switch::AddFacets, model.get_add_facets())
            .with(Switch::RemoveOrMerge, model.get_remove_or_merge())
            .with(
                Switch::ChangeTableAndCrown,
                model.get_change_table_and_crown(),
            )
            .with(Switch::KeepOutline, model.get_keep_outline())
            .with(Switch::KeepMeetPoints, model.get_keep_meet_points()),
        block: model.get_block(),
        max_paths: model.get_max_paths(),
        seeds_text: model.get_seeds_text().to_string(),
        refine_text: model.get_refine_text().to_string(),
        steps_text: model.get_steps_text().to_string(),
        seed_text: model.get_seed_text().to_string(),
    }
}

/// The run card's on states: a sensing alone, a run under way, and a cancel asked for.
struct RunFlags {
    looking: bool,
    running: bool,
    cancelling: bool,
}

/// The run's state.
struct RunPart {
    flags: RunFlags,
    stage_text: String,
    done: i32,
    total: i32,
    /// Cancel is offered.
    can_stop: bool,
    status: String,
    fallback_text: String,
}

/// What the app sees of the base design.
#[derive(Default)]
struct BasePart {
    has_sensing: bool,
    weaknesses: Vec<PathsWeaknessRow>,
    no_weakness_text: String,
    has_base: bool,
    tile: PathsBaseTile,
    /// Which stone the rows describe, when it is not the one in the picture.
    sensing_note: String,
}

/// What the base of the shown level is called, and whether the level is out of date.
struct BaseFacts {
    stale: bool,
    /// Why Apply and Explore Further cannot be used; empty when they can.
    refusal: &'static str,
    column: &'static str,
    name: &'static str,
    map_label: &'static str,
    hover_label: String,
}

impl BaseFacts {
    fn of(kind: BaseKind, stale: bool) -> Self {
        Self {
            stale,
            refusal: if stale { STALE_TEXT } else { "" },
            column: kind.column(),
            name: kind.name(),
            map_label: kind.label(),
            hover_label: kind.hover_label(),
        }
    }
}

/// The switches of the shown result.
struct ResultFlags {
    stopped_early: bool,
    can_refresh_pictures: bool,
}

/// The shown result.
struct ResultPart {
    has_result: bool,
    flags: ResultFlags,
    cards: Vec<PathsCard>,
    notice: String,
    tried_line: String,
    tried_rows: Vec<PathsTriedRow>,
    held_back: String,
    held_back_link: String,
    summary: String,
    scored_on: String,
    rated_tilt: String,
    dismissed_count: i32,
    breadcrumb: String,
    base: BaseFacts,
}

/// The selected and the previewed path, and whether the page is open.
struct SelectionPart {
    detail_open: bool,
    selected: i32,
    previewed: i32,
    preview_shown: bool,
    preview_label: String,
}

/// The lines of the form that are computed.
struct FormPart {
    estimate_text: String,
    hidden_in_use: bool,
    changes_summary: String,
    run_summary: String,
    run_card_summary: String,
    own: OwnCounts,
}

/// The base sensing the weakness rows and the tile come from: the run in flight's, else the open
/// design's.
fn sense_of(panel: &PanelState) -> Option<Arc<SenseResult>> {
    panel
        .run_base
        .as_ref()
        .or_else(|| panel.sense.as_ref().map(|stored| &stored.base))
        .map(|base| Arc::clone(&base.sense))
}

/// The run's part of the view.
fn run_part(panel: &PanelState) -> RunPart {
    let running = panel.busy();
    let on_server = panel.server.scoring_on_server && !panel.server.fell_back;
    let cancelling = running && panel.in_flight.cancelling;
    RunPart {
        flags: RunFlags {
            looking: panel.in_flight.looking,
            running,
            cancelling,
        },
        stage_text: panel
            .progress
            .as_event()
            .map_or_else(String::new, |event| stage_text(&event, on_server)),
        done: i32::try_from(panel.progress.done).unwrap_or(i32::MAX),
        total: i32::try_from(panel.progress.total).unwrap_or(i32::MAX),
        can_stop: running && panel.cancel.is_some() && !panel.in_flight.cancelling,
        status: panel.status_text(),
        fallback_text: if panel.server.fell_back && running {
            SERVER_FALLBACK_TEXT.to_owned()
        } else {
            String::new()
        },
    }
}

/// The weakness rows of a look, and the line that stands for none.
pub(super) fn look_rows(sense: &SenseResult) -> (Vec<WeaknessRowView>, String) {
    let rows = weakness_rows(&sense.weaknesses);
    let none = if rows.is_empty() {
        NO_WEAKNESS_TEXT.to_owned()
    } else {
        String::new()
    };
    (rows, none)
}

/// Brings the kept rows of the shown level up to date; `false` without a level.
fn keep_run_rows(panel: &mut PanelState, kind: BaseKind) -> bool {
    let Some(level) = panel.levels.last() else {
        return false;
    };
    let title = kind.tile_title(&level.from);
    panel.run_rows = Some(RunRows::of(panel.run_rows.take(), level, &title));
    true
}

/// Brings the kept rows of the look `sense` up to date.
fn keep_sense_rows(panel: &mut PanelState, sense: &Arc<SenseResult>) {
    panel.sense_rows = Some(SenseRows::of(panel.sense_rows.take(), sense));
}

/// The base part of a shown result: its tile, and the rows of the stone they are true of.
fn result_base(panel: &mut PanelState, kind: BaseKind) -> BasePart {
    // Only the look kept for the open design: beside a shown result, the look of a run in flight
    // is that of the path the run goes on from.
    let look = panel
        .sense
        .as_ref()
        .map(|stored| Arc::clone(&stored.base.sense));
    let has_look = look.is_some();
    if let (BaseRows::OfLook, Some(sense)) = (kind.rows(has_look), &look) {
        keep_sense_rows(panel, sense);
    }
    let Some(rows) = panel.run_rows.as_ref() else {
        return BasePart::default();
    };
    let mut sensing_note = String::new();
    let of_level = || rows.view.no_weakness_text.clone();
    let shown = match (kind.rows(has_look), has_look) {
        (BaseRows::OfLevel, _) => Some((rows.weaknesses.clone(), of_level())),
        (BaseRows::OfLevelWithoutLinks, _) => {
            if let Some(level) = panel.level() {
                sensing_note = format!("Of the path before: {}.", level.from);
            }
            let unlinked = without_links(&rows.view.weaknesses);
            Some((unlinked.iter().map(weakness_row).collect(), of_level()))
        }
        (BaseRows::OfLook, true) => panel
            .sense_rows
            .as_ref()
            .map(|look| (look.weaknesses.clone(), look.no_weakness_text.clone())),
        (BaseRows::OfLook, false) | (BaseRows::Missing, _) => None,
    };
    let has_sensing = shown.is_some();
    let (weaknesses, no_weakness_text) = shown.unwrap_or_default();
    BasePart {
        has_sensing,
        weaknesses,
        no_weakness_text,
        has_base: true,
        tile: rows.tile.clone(),
        sensing_note,
    }
}

/// The base part: from the shown result, else from a sensing.
fn base_part(panel: &mut PanelState, kind: BaseKind) -> BasePart {
    if keep_run_rows(panel, kind) {
        return result_base(panel, kind);
    }
    let Some(sense) = sense_of(panel) else {
        return BasePart::default();
    };
    keep_sense_rows(panel, &sense);
    panel.sense_rows.as_ref().map_or_else(BasePart::default, |look| BasePart {
        has_sensing: true,
        weaknesses: look.weaknesses.clone(),
        no_weakness_text: look.no_weakness_text.clone(),
        has_base: true,
        tile: look.tile.clone(),
        sensing_note: String::new(),
    })
}

/// The place of the previewed path among the shown cards, and whether it is drawn now.
pub(super) fn previewed_of(
    current: Option<&(PreviewOwner, PreviewStatus)>,
    run: &StoredRun,
    visible: &[usize],
) -> (i32, bool) {
    let nothing = || (-1, false);
    let Some((PreviewOwner::Path { run: key, path }, status)) = current else {
        return nothing();
    };
    if *key != run.id {
        return nothing();
    }
    let found = visible.iter().position(|&index| {
        run.result
            .paths
            .get(index)
            .is_some_and(|shown| shown.id == *path)
    });
    found.map_or_else(nothing, |card_index| {
        (
            i32::try_from(card_index).unwrap_or(-1),
            *status == PreviewStatus::Shown,
        )
    })
}

/// What the base of the shown level is called and whether the level is out of date, beside the
/// kind of rows it takes.
fn base_state(panel: &PanelState, open: Option<&HistoryDesignId>) -> (BaseKind, BaseFacts) {
    let stale = is_stale(&panel.levels, open);
    // A material edited since the run leaves the design's identity as it was.
    let other_stone = !stale && panel.stone_changed;
    let mut kind = BaseKind::of(&panel.levels, open);
    if other_stone && kind == BaseKind::Open {
        kind = BaseKind::AtTheRun;
    }
    let mut base = BaseFacts::of(kind, stale || other_stone);
    if other_stone {
        base.refusal = STALE_STONE_TEXT;
    }
    (kind, base)
}

/// The result's part of the view.
fn result_part(panel: &mut PanelState, open: Option<&HistoryDesignId>) -> ResultPart {
    let (kind, base) = base_state(panel, open);
    keep_run_rows(panel, kind);
    let (Some(level), Some(rows)) = (panel.levels.last(), panel.run_rows.as_ref()) else {
        return ResultPart {
            has_result: false,
            flags: ResultFlags {
                stopped_early: false,
                can_refresh_pictures: false,
            },
            cards: Vec::new(),
            notice: String::new(),
            tried_line: String::new(),
            tried_rows: Vec::new(),
            held_back: String::new(),
            held_back_link: String::new(),
            summary: String::new(),
            scored_on: String::new(),
            rated_tilt: String::new(),
            dismissed_count: 0,
            breadcrumb: String::new(),
            base,
        };
    };
    let result = &level.run.result;
    let view = &rows.view;
    let visible = visible_indices(result, &level.dismissed);
    ResultPart {
        has_result: true,
        flags: ResultFlags {
            stopped_early: view.stopped_early,
            can_refresh_pictures: panel.can_refresh_pictures,
        },
        // A clone keeps the badge and chip models, so an unchanged card stays equal.
        cards: visible
            .iter()
            .filter_map(|&index| rows.cards.get(index).cloned())
            .collect(),
        notice: view.notice.clone(),
        tried_line: view.tried_line.clone(),
        tried_rows: rows.tried.clone(),
        held_back: view.held_back.clone(),
        held_back_link: view.held_back_link.clone(),
        summary: view.summary.clone(),
        scored_on: view.scored_on.clone(),
        rated_tilt: view.rated_tilt.clone(),
        dismissed_count: i32::try_from(result.paths.len() - visible.len()).unwrap_or(0),
        breadcrumb: breadcrumb_text(&panel.levels),
        base,
    }
}

fn preview_label(shown: bool, title: &str) -> String {
    if shown {
        format!("Preview: {title}")
    } else {
        String::new()
    }
}

/// The selection's part of the view.
fn selection_part(
    panel: &mut PanelState,
    current: Option<&(PreviewOwner, PreviewStatus)>,
    open: Option<&HistoryDesignId>,
) -> SelectionPart {
    let (kind, _) = base_state(panel, open);
    keep_run_rows(panel, kind);
    let detail_open = panel.page_shown();
    let (Some(level), true) = (panel.levels.last(), panel.run_rows.is_some()) else {
        return SelectionPart {
            detail_open: false,
            selected: -1,
            previewed: -1,
            preview_shown: false,
            preview_label: String::new(),
        };
    };
    let visible = visible_indices(&level.run.result, &level.dismissed);
    let (previewed, preview_shown) = previewed_of(current, &level.run, &visible);
    let label = usize::try_from(previewed)
        .ok()
        .filter(|_| preview_shown)
        .and_then(|card| visible.get(card))
        .and_then(|&index| level.run.result.paths.get(index))
        .map_or_else(String::new, |path| {
            preview_label(preview_shown, &path_title(&path.chain, path.family))
        });
    SelectionPart {
        detail_open,
        selected: level.selected,
        previewed,
        preview_shown,
        preview_label: label,
    }
}

/// The computed lines of the form.
fn form_part(panel: &PanelState, size: i32, form: Option<&RunForm>) -> FormPart {
    FormPart {
        own: own_counts(size),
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
        run_card_summary: form.map_or_else(String::new, RunForm::run_card_summary),
    }
}

/// Writes the run's part.
fn apply_run(model: &PathsModel<'_>, run: &RunPart) {
    model.set_looking(run.flags.looking);
    model.set_running(run.flags.running);
    model.set_stage_text(run.stage_text.as_str().into());
    model.set_done(run.done);
    model.set_total(run.total);
    model.set_can_stop(run.can_stop);
    model.set_cancelling(run.flags.cancelling);
    model.set_status(run.status.as_str().into());
    model.set_fallback_text(run.fallback_text.as_str().into());
}

/// Writes the base part.
fn apply_base(model: &PathsModel<'_>, base: &BasePart) {
    model.set_has_sensing(base.has_sensing);
    push_rows(&model.get_weaknesses(), base.weaknesses.clone(), |new| {
        model.set_weaknesses(new);
    });
    model.set_no_weakness_text(base.no_weakness_text.as_str().into());
    model.set_has_base(base.has_base);
    model.set_base_tile(base.tile.clone());
    model.set_sensing_note(base.sensing_note.as_str().into());
}

/// Writes the result's part.
fn apply_result(model: &PathsModel<'_>, result: &ResultPart) {
    model.set_has_result(result.has_result);
    sync_rows(
        &model.get_cards(),
        result.cards.clone(),
        |row| row.id,
        |new| model.set_cards(new),
    );
    model.set_notice(result.notice.as_str().into());
    model.set_tried_line(result.tried_line.as_str().into());
    push_rows(&model.get_tried_rows(), result.tried_rows.clone(), |new| {
        model.set_tried_rows(new);
    });
    model.set_held_back(result.held_back.as_str().into());
    model.set_held_back_link(result.held_back_link.as_str().into());
    model.set_stopped_early(result.flags.stopped_early);
    model.set_summary(result.summary.as_str().into());
    model.set_scored_on(result.scored_on.as_str().into());
    model.set_rated_tilt(result.rated_tilt.as_str().into());
    model.set_dismissed_count(result.dismissed_count);
    model.set_breadcrumb(result.breadcrumb.as_str().into());
    model.set_can_refresh_pictures(result.flags.can_refresh_pictures);
    model.set_stale(result.base.stale);
    model.set_refusal(result.base.refusal.into());
    model.set_base_column(result.base.column.into());
    model.set_base_name(result.base.name.into());
    model.set_map_base_label(result.base.map_label.into());
    model.set_hover_label(result.base.hover_label.as_str().into());
}

/// Writes the form's computed lines.
fn apply_form(model: &PathsModel<'_>, form: &FormPart) {
    model.set_estimate_text(form.estimate_text.as_str().into());
    model.set_hidden_in_use(form.hidden_in_use);
    model.set_changes_summary(form.changes_summary.as_str().into());
    model.set_run_summary(form.run_summary.as_str().into());
    model.set_run_card_summary(form.run_card_summary.as_str().into());
    model.set_own_seeds(form.own.seeds.as_str().into());
    model.set_own_refine(form.own.refine.as_str().into());
    model.set_own_steps(form.own.steps.as_str().into());
}

/// Writes what is open on the gallery and its page.
fn apply_page(model: &PathsModel<'_>, page: PageState) {
    model.set_map_layer(page.map_layer);
    model.set_detail_steps_open(page.is_open(PathsSection::Steps));
    model.set_detail_figures_open(page.is_open(PathsSection::Figures));
    model.set_detail_regions_open(page.is_open(PathsSection::Regions));
    model.set_detail_maps_open(page.is_open(PathsSection::Maps));
    model.set_detail_sheet_open(page.is_open(PathsSection::Sheet));
    model.set_tried_open(page.is_open(PathsSection::Tried));
}

/// Writes the selection, the preview and what is open on the page.
fn apply_selection(model: &PathsModel<'_>, selection: &SelectionPart, page: PageState) {
    model.set_selected(selection.selected);
    model.set_previewed(selection.previewed);
    model.set_preview_shown(selection.preview_shown);
    model.set_preview_label(selection.preview_label.as_str().into());
    model.set_detail_open(selection.detail_open);
    apply_page(model, page);
}

/// The open design's identity, read before the panel is borrowed.
fn open_design_id() -> Option<HistoryDesignId> {
    deps().map(|deps| deps.watch.now())
}

/// Shows the run line, its buttons and the status.
pub(super) fn push_run(ui: &MainWindow) {
    let run = with_panel(|panel| run_part(panel));
    each_model(ui, |model| apply_run(model, &run));
}

/// Shows the computed lines of the form.
pub(super) fn push_form(ui: &MainWindow) {
    let values = read_form(&ui.global::<PathsModel>());
    let form = form_from_values(&values).ok();
    let part = with_panel(|panel| form_part(panel, values.size, form.as_ref()));
    each_model(ui, |model| apply_form(model, &part));
}

/// Shows what the app sees of the base design.
pub(super) fn push_base(ui: &MainWindow) {
    let open = open_design_id();
    let base = with_panel(|panel| {
        let (kind, _) = base_state(panel, open.as_ref());
        base_part(panel, kind)
    });
    each_model(ui, |model| apply_base(model, &base));
}

/// Shows the cards and the lines of the result.
pub(super) fn push_result(ui: &MainWindow) {
    let open = open_design_id();
    let result = with_panel(|panel| result_part(panel, open.as_ref()));
    each_model(ui, |model| apply_result(model, &result));
}

/// Shows the selected and the previewed path and what is open on the page.
pub(super) fn push_selection(ui: &MainWindow) {
    // Read before the panel is borrowed.
    let current = stone_preview::current(ui);
    let open = open_design_id();
    let (selection, page) = with_panel(|panel| {
        let selection = selection_part(panel, current.as_ref(), open.as_ref());
        (selection, panel.page)
    });
    each_model(ui, |model| apply_selection(model, &selection, page));
}

/// Shows the panel's state in both instances of `PathsModel`, and the pictures with it.
pub(super) fn push_all(ui: &MainWindow) {
    push_run(ui);
    push_base(ui);
    push_result(ui);
    push_form(ui);
    push_selection(ui);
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
        push_rows(&model.get_card_pictures(), cards.clone(), |new| {
            model.set_card_pictures(new);
        });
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
    pub groups: Vec<FigureGroupView>,
    /// The By region bars.
    pub regions: Vec<PathsRegionBar>,
    /// The sheet rows.
    pub sheet: Vec<PathsSheetRow>,
    /// The Steps section: one row per step of the path.
    pub steps: Vec<StepRowView>,
    /// The four maps: base static, path static, base reflection, path reflection.
    pub maps: [Image; 4],
    /// The pair's right-hand caption.
    pub path_label: String,
    /// What could not be measured, empty when everything came.
    pub note: String,
}

/// Writes the detail page to both instances.
pub(super) fn push_detail(ui: &MainWindow, data: &DetailData) {
    each_model(ui, |model| {
        model.set_detail_counter(data.counter.as_str().into());
        model.set_detail_has_previous(data.has_previous);
        model.set_detail_has_next(data.has_next);
        // Built per instance, so that each window keeps models of its own.
        let shown = model.get_detail_groups();
        let mut groups: Vec<PathsFigureGroup> = data.groups.iter().map(figure_group).collect();
        keep_inner(&shown, &mut groups, |group| &mut group.rows);
        push_rows(&shown, groups, |new| model.set_detail_groups(new));
        push_rows(&model.get_detail_regions(), data.regions.clone(), |new| {
            model.set_detail_regions(new);
        });
        push_rows(&model.get_detail_sheet(), data.sheet.clone(), |new| {
            model.set_detail_sheet(new);
        });
        let shown = model.get_detail_steps();
        let mut steps: Vec<PathsStepRow> = data.steps.iter().map(step_row).collect();
        keep_inner(&shown, &mut steps, |step| &mut step.chips);
        push_rows(&shown, steps, |new| model.set_detail_steps(new));
        model.set_map_base_static(data.maps[0].clone());
        model.set_map_path_static(data.maps[1].clone());
        model.set_map_base_reflection(data.maps[2].clone());
        model.set_map_path_reflection(data.maps[3].clone());
        model.set_map_path_label(data.path_label.as_str().into());
        model.set_detail_note(data.note.as_str().into());
    });
}

#[cfg(test)]
mod tests;
