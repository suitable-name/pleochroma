//! Pushing the Paths view's state into `PathsModel`.
//!
//! [`push_all`] rebuilds the view from the runtime state and the form `PathsModel` holds. The rows,
//! cards, weaknesses and tiles come from `pleochroma_editor::explore_view`; this module maps them
//! onto the Slint structs of `paths_model.slint` and computes the form's derived lines. The
//! gallery's stand-in pictures and the detail page's data come from [`super::gallery`] and
//! [`super::detail`]; the gallery's grid rows are rebuilt at the end for the column count the
//! gallery last reported. `can_refresh_pictures` is set when the 3D view's light differs from
//! the run's picture light (`super::traced::light_differs`).

use super::{
    detail, gallery,
    state::{Runtime, end_preview, read_form, with_rt},
    traced,
};
use crate::{
    PathsBadge, PathsBaseTile, PathsCard, PathsChip, PathsModel,
    PathsPictures, PathsTriedRow, PathsWeaknessRow, app::Ctx,
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::explore::{ExploreResult, PathId};
use pleochroma_editor::explore_view::{
    BadgeView, BaseKind, BaseTileView, CardView, ChipView, OwnCounts, ResultView, RunForm,
    TriedRowView, WeaknessRowView, base_only_result, base_tile, breadcrumb_text, estimate_text,
    form_from_values, is_stale, own_counts, result_view, stage_text,
    text::{BASE_TILE_TITLE, NO_WEAKNESS_TEXT},
    visible_indices, weakness_rows,
};
use pleochroma_web_core::{
    jobs::Lane,
    paths_gate::{self, explore_refusal},
    scene::SceneSpec,
};
use slint::{ComponentHandle as _, Image, ModelRc, SharedString, VecModel};

/// The "Save as Variant..." item's tooltip while no design is open (the item is switched off).
const SAVE_VARIANT_NO_DESIGN_HINT: &str = "Open a design to save a path as a variant.";

/// The whole view of the Paths panel, as plain data.
struct ViewData {
    run: RunPart,
    base: BasePart,
    result: ResultPart,
    form: FormPart,
    detail: Option<detail::DetailData>,
    can_save_variant: bool,
    save_variant_hint: String,
}

/// The run's state.
struct RunPart {
    /// Which activity the run lane is in, as the model's three switches read.
    activity: RunActivity,
    progress: f32,
    stage_text: String,
    status: String,
    status_tone: i32,
    can_stop: bool,
    can_explore: bool,
    explore_hint: String,
}

/// The run lane's activity flags: looking, running, or cancelling.
struct RunActivity {
    looking: bool,
    running: bool,
    cancelling: bool,
}

/// What the app sees of the base design.
struct BasePart {
    has_sensing: bool,
    weaknesses: Vec<PathsWeaknessRow>,
    no_weakness_text: String,
    has_base: bool,
    tile: PathsBaseTile,
    pictures: PathsPictures,
}

/// The shown result.
struct ResultPart {
    has_result: bool,
    cards: Vec<PathsCard>,
    pictures: Vec<PathsPictures>,
    notice: String,
    tried_line: String,
    tried_rows: Vec<PathsTriedRow>,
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
    base: BaseFacts,
}

/// What the base of the shown level is called, and whether the level is out of date.
struct BaseFacts {
    stale: bool,
    column: &'static str,
    name: &'static str,
    map_label: &'static str,
    hover_label: String,
}

impl BaseFacts {
    fn of(kind: BaseKind, stale: bool) -> Self {
        Self {
            stale,
            column: kind.column(),
            name: kind.name(),
            map_label: kind.label(),
            hover_label: kind.hover_label(),
        }
    }
}

/// The lines of the form that are computed.
struct FormPart {
    estimate_text: String,
    hidden_in_use: bool,
    changes_summary: String,
    run_summary: String,
    run_card_summary: String,
}

/// Rebuilds `PathsModel` from the runtime state and the form it holds.
pub(super) fn push_all(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let live_light = traced::live_light(ctx);
    let model = ui.global::<PathsModel>();
    let values = read_form(&model);
    let form = form_from_values(&values).ok();
    let detail_open = model.get_detail_open();
    let (custom, open_id) = match ctx.state.try_borrow() {
        Ok(app) => (
            app.custom_materials.clone(),
            app.design
                .as_ref()
                .map_or_else(String::new, |design| design.metadata.id.clone()),
        ),
        Err(_) => (Vec::new(), String::new()),
    };
    let rateable = can_rate(ctx);
    let data = with_rt(|rt| {
        sync_generation(ctx, rt);
        build(
            rateable,
            rt,
            form.as_ref(),
            detail_open,
            &custom,
            &open_id,
            live_light.as_ref(),
        )
    });
    apply(&model, &data);
    apply_own(&model, &own_counts(values.size));
    gallery::rebuild_grid(&model, model.get_grid_cols());
    detail::start_maps(ctx, detail_open);
}

/// Notices that the design moved on: clears the preview and drops a sensing result of an older
/// generation. The shown result stays; applying a stale one is refused by the gallery.
fn sync_generation(ctx: &Ctx, rt: &mut Runtime) {
    let Ok(app) = ctx.state.try_borrow() else {
        return;
    };
    let now = app.generation();
    rt.open_design = app
        .design
        .as_ref()
        .map(|design| design.session.current_design_id());
    if rt.generation == now {
        return;
    }
    rt.generation = now;
    let ended = end_preview(rt);
    if ended {
        crate::views::end_candidate(ctx);
    }
    if rt
        .sense
        .as_ref()
        .is_some_and(|(generation, _)| Some(*generation) != now)
    {
        rt.sense = None;
    }
}

/// Whether a design with a flat tier is open, or the page's state is held at this moment.
pub(super) fn can_rate(ctx: &Ctx) -> bool {
    paths_gate::can_rate(ctx.state.try_borrow().ok().map(|app| {
        app.design
            .as_ref()
            .map_or(0, |design| design.session.design.tiers.len())
    }))
}

/// Why "Explore Paths" may not be pressed now, empty when it may: another holding job on the
/// analysis Worker (the Angle Sweep or Tilt Performance sweep), else no design with a tier.
fn explore_hint(rt: &Runtime, can_rate: bool) -> String {
    let holder = crate::workers::existing().and_then(|pool| pool.job_holder(Lane::Analysis));
    super::traced::note_holder(holder);
    explore_refusal(rt.busy(), holder, can_rate)
}

/// Makes the whole view from the runtime state and the form.
fn build(
    can_rate: bool,
    rt: &mut Runtime,
    form: Option<&RunForm>,
    detail_open: bool,
    custom: &[GemMaterial],
    open_id: &str,
    live_light: Option<&SceneSpec>,
) -> ViewData {
    let (result, view) = result_part(rt, custom, live_light);
    let base = base_part(rt, view.as_ref());
    detail::ensure(rt, detail_open);
    // "Save as Variant..." works whenever a design is open: the browser library keeps a variant
    // without the design having an entry of its own.
    let can_save_variant = !open_id.is_empty();
    let save_variant_hint = if can_save_variant {
        // The menu words the hint of an entry it can choose itself.
        String::new()
    } else {
        SAVE_VARIANT_NO_DESIGN_HINT.to_owned()
    };
    ViewData {
        run: run_part(rt, can_rate),
        base,
        result,
        form: form_part(rt, form),
        detail: rt.detail.clone(),
        can_save_variant,
        save_variant_hint,
    }
}

/// The run's part of the view.
fn run_part(rt: &Runtime, can_rate: bool) -> RunPart {
    let busy = rt.busy();
    let hint = explore_hint(rt, can_rate);
    let stage_line = if busy {
        if rt.stage_text.is_empty() {
            rt.progress
                .as_event()
                .map_or_else(String::new, |event| stage_text(&event, false))
        } else {
            rt.stage_text.clone()
        }
    } else {
        String::new()
    };
    RunPart {
        activity: RunActivity {
            looking: rt.looking,
            running: busy,
            cancelling: busy && rt.cancelling,
        },
        progress: if busy {
            rt.fraction.clamp(0.0, 1.0)
        } else {
            0.0
        },
        stage_text: stage_line,
        status: rt.status.clone(),
        status_tone: rt.status_tone,
        can_stop: busy && !rt.cancelling,
        can_explore: !busy && hint.is_empty(),
        explore_hint: hint,
    }
}

/// The base part: from the shown result, else from a sensing.
fn base_part(rt: &Runtime, result: Option<&ResultView>) -> BasePart {
    let pictures = rt
        .pictures
        .as_ref()
        .map_or_else(empty_picture, |set| set.base.clone());
    if let Some(view) = result {
        return BasePart {
            has_sensing: true,
            weaknesses: view.weaknesses.iter().map(weakness_row).collect(),
            no_weakness_text: view.no_weakness_text.clone(),
            has_base: true,
            tile: base_tile_of(&view.base_tile),
            pictures,
        };
    }
    let Some((_, sense)) = &rt.sense else {
        return BasePart {
            has_sensing: false,
            weaknesses: Vec::new(),
            no_weakness_text: String::new(),
            has_base: false,
            tile: PathsBaseTile::default(),
            pictures,
        };
    };
    let rows = weakness_rows(&sense.weaknesses);
    let shell = base_only_result(sense);
    BasePart {
        has_sensing: true,
        no_weakness_text: if rows.is_empty() {
            NO_WEAKNESS_TEXT.to_owned()
        } else {
            String::new()
        },
        weaknesses: rows.iter().map(weakness_row).collect(),
        has_base: true,
        tile: base_tile_of(&base_tile(&shell, BASE_TILE_TITLE)),
        pictures,
    }
}

/// The position of the previewed path among the shown cards and its title, or `-1` and empty
/// when no path is previewed or the previewed one is not shown.
fn previewed_of(
    previewed: Option<PathId>,
    result: &ExploreResult,
    visible: &[usize],
    view: &ResultView,
) -> (i32, String) {
    let Some(id) = previewed else {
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
fn result_part(
    rt: &mut Runtime,
    custom: &[GemMaterial],
    live_light: Option<&SceneSpec>,
) -> (ResultPart, Option<ResultView>) {
    gallery::ensure_pictures(rt, custom);
    let kind = BaseKind::of(&rt.levels, rt.open_design.as_ref());
    let base = BaseFacts::of(kind, is_stale(&rt.levels, rt.open_design.as_ref()));
    let Some(level) = rt.levels.last() else {
        return (
            ResultPart {
                has_result: false,
                cards: Vec::new(),
                pictures: Vec::new(),
                notice: String::new(),
                tried_line: String::new(),
                tried_rows: Vec::new(),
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
                base,
            },
            None,
        );
    };
    let result = &level.run.result;
    level.run.check_parts();
    let view = result_view(result, level.run.size_label, &kind.tile_title(&level.from));
    let visible = visible_indices(result, &level.dismissed);
    let cards: Vec<PathsCard> = visible
        .iter()
        .filter_map(|&index| view.cards.get(index))
        .map(card)
        .collect();
    let pictures: Vec<PathsPictures> = visible
        .iter()
        .map(|&index| {
            rt.pictures
                .as_ref()
                .filter(|set| set.run_id == level.run.id)
                .and_then(|set| set.cards.get(index).cloned())
                .unwrap_or_else(empty_picture)
        })
        .collect();
    let (previewed, previewed_title) = previewed_of(rt.previewed, result, &visible, &view);
    let dismissed_count = result.paths.len().saturating_sub(visible.len());
    let part = ResultPart {
        has_result: true,
        cards,
        pictures,
        notice: view.notice.clone(),
        tried_line: view.tried_line.clone(),
        tried_rows: view.tried_rows.iter().map(tried_row).collect(),
        held_back: view.held_back.clone(),
        held_back_link: view.held_back_link.clone(),
        stopped_early: view.stopped_early,
        summary: view.summary.clone(),
        scored_on: view.scored_on.clone(),
        rated_tilt: view.rated_tilt.clone(),
        dismissed_count: i32::try_from(dismissed_count).unwrap_or(i32::MAX),
        breadcrumb: breadcrumb_text(&rt.levels),
        selected: level.selected,
        previewed,
        previewed_title,
        can_refresh_pictures: traced::light_differs(&level.run, live_light)
            || rt
                .pictures
                .as_ref()
                .is_some_and(|set| set.run_id == level.run.id && set.render_failed),
        base,
    };
    (part, Some(view))
}

/// The computed lines of the form.
fn form_part(rt: &Runtime, form: Option<&RunForm>) -> FormPart {
    FormPart {
        estimate_text: form.map_or_else(String::new, |form| {
            estimate_text(&form.priced_budget(), form.tilt_rating.degrees(), rt.rate)
        }),
        hidden_in_use: form.is_some_and(RunForm::hidden_in_use),
        changes_summary: form.map_or_else(String::new, RunForm::changes_summary),
        run_summary: form.map_or_else(String::new, RunForm::run_summary),
        run_card_summary: form.map_or_else(String::new, RunForm::run_card_summary),
    }
}

/// Writes the whole view to `model`.
fn apply(model: &PathsModel<'_>, data: &ViewData) {
    apply_run(model, &data.run);
    apply_base(model, &data.base);
    apply_result(model, &data.result);
    apply_form(model, &data.form);
    apply_detail(model, data.detail.as_ref());
    model.set_can_save_variant(data.can_save_variant);
    model.set_save_variant_hint(data.save_variant_hint.as_str().into());
}

/// Writes the run's part.
fn apply_run(model: &PathsModel<'_>, run: &RunPart) {
    model.set_looking(run.activity.looking);
    model.set_running(run.activity.running);
    model.set_cancelling(run.activity.cancelling);
    model.set_progress(run.progress);
    model.set_stage_text(run.stage_text.as_str().into());
    model.set_status(run.status.as_str().into());
    model.set_status_tone(run.status_tone);
    model.set_can_stop(run.can_stop);
    model.set_can_explore(run.can_explore);
    model.set_explore_hint(run.explore_hint.as_str().into());
}

/// Writes the base part.
fn apply_base(model: &PathsModel<'_>, base: &BasePart) {
    model.set_has_sensing(base.has_sensing);
    model.set_weaknesses(model_of(base.weaknesses.clone()));
    model.set_no_weakness_text(base.no_weakness_text.as_str().into());
    model.set_has_base(base.has_base);
    model.set_base_tile(base.tile.clone());
    model.set_base_pictures(base.pictures.clone());
}

/// Writes the result's part.
fn apply_result(model: &PathsModel<'_>, result: &ResultPart) {
    model.set_has_result(result.has_result);
    model.set_cards(model_of(result.cards.clone()));
    model.set_card_pictures(model_of(result.pictures.clone()));
    model.set_notice(result.notice.as_str().into());
    model.set_tried_line(result.tried_line.as_str().into());
    model.set_tried_rows(model_of(result.tried_rows.clone()));
    model.set_held_back(result.held_back.as_str().into());
    model.set_held_back_link(result.held_back_link.as_str().into());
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
    model.set_stale(result.base.stale);
    model.set_base_column(result.base.column.into());
    model.set_base_name(result.base.name.into());
    model.set_map_base_label(result.base.map_label.into());
    model.set_hover_label(result.base.hover_label.as_str().into());
}

/// Writes the detail page's data (`None` leaves every list empty, the maps empty and the
/// right-hand map caption blank).
fn apply_detail(model: &PathsModel<'_>, detail: Option<&detail::DetailData>) {
    model.set_detail_counter(detail.map_or("", |detail| detail.counter.as_str()).into());
    model.set_detail_has_previous(detail.is_some_and(|detail| detail.has_previous));
    model.set_detail_has_next(detail.is_some_and(|detail| detail.has_next));
    model.set_detail_groups(detail.map_or_else(|| model_of(Vec::new()), |d| d.groups.clone()));
    model.set_detail_regions(detail.map_or_else(|| model_of(Vec::new()), |d| d.regions.clone()));
    model.set_detail_sheet(detail.map_or_else(|| model_of(Vec::new()), |d| d.sheet.clone()));
    model.set_detail_steps(detail.map_or_else(|| model_of(Vec::new()), |d| d.steps.clone()));
    let empty = Image::default();
    model.set_map_base_static(detail.map_or_else(|| empty.clone(), |d| d.maps[0].clone()));
    model.set_map_path_static(detail.map_or_else(|| empty.clone(), |d| d.maps[1].clone()));
    model.set_map_base_reflection(detail.map_or_else(|| empty.clone(), |d| d.maps[2].clone()));
    model.set_map_path_reflection(detail.map_or(empty, |d| d.maps[3].clone()));
    model.set_map_path_label(detail.map_or("", |d| d.path_label.as_str()).into());
}

/// Writes the form's computed lines.
fn apply_form(model: &PathsModel<'_>, form: &FormPart) {
    model.set_estimate_text(form.estimate_text.as_str().into());
    model.set_hidden_in_use(form.hidden_in_use);
    model.set_changes_summary(form.changes_summary.as_str().into());
    model.set_run_summary(form.run_summary.as_str().into());
    model.set_run_card_summary(form.run_card_summary.as_str().into());
}

/// Writes the size's own numbers, the placeholders of the run card's empty fields.
fn apply_own(model: &PathsModel<'_>, own: &OwnCounts) {
    model.set_own_seeds(own.seeds.as_str().into());
    model.set_own_refine(own.refine.as_str().into());
    model.set_own_steps(own.steps.as_str().into());
}

/// A Slint model from `items`.
pub(super) fn model_of<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

/// The arrow of a chip: 1 when the value went up, -1 when it went down, 0 for "same" and for the
/// tile of the base design, which has no change.
fn direction_of(change: &str) -> i32 {
    match change.chars().next() {
        Some('+') => 1,
        Some('\u{2212}' | '-') => -1,
        _ => 0,
    }
}

/// A count as the model's `int`.
fn count(value: u32) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

/// One chip.
pub(super) fn chip(view: &ChipView) -> PathsChip {
    PathsChip {
        label: SharedString::from(view.label.as_str()),
        value: SharedString::from(view.value.as_str()),
        change: SharedString::from(view.change.as_str()),
        text: SharedString::from(view.text.as_str()),
        tone: view.tone.code(),
        direction: direction_of(&view.change),
        tooltip: SharedString::from(view.tooltip.as_str()),
    }
}

/// One badge.
fn badge(view: &BadgeView) -> PathsBadge {
    PathsBadge {
        text: SharedString::from(view.text.as_str()),
        tone: view.tone.code(),
        tooltip: SharedString::from(view.tooltip.as_str()),
    }
}

/// One path card.
fn card(view: &CardView) -> PathsCard {
    PathsCard {
        id: count(view.id),
        title: SharedString::from(view.title.as_str()),
        addresses: SharedString::from(view.addresses.as_str()),
        sentence: SharedString::from(view.sentence.as_str()),
        status_line: SharedString::from(view.status_line.as_str()),
        badges: model_of(view.badges.iter().map(badge).collect()),
        chips: model_of(view.chips.iter().map(chip).collect()),
        angles_only: view.angles_only,
        has_warning: view.has_warning,
        rocked_axis: count(view.rocked_axis),
        rocked_tilt_deg: view.rocked_tilt_deg,
        steps: count(view.steps),
    }
}

/// The "Your design now" tile.
fn base_tile_of(view: &BaseTileView) -> PathsBaseTile {
    PathsBaseTile {
        title: SharedString::from(view.title.as_str()),
        chips: model_of(view.chips.iter().map(chip).collect()),
        rocked_axis: count(view.rocked_axis),
        rocked_tilt_deg: view.rocked_tilt_deg,
    }
}

/// One row of "What the app sees".
fn weakness_row(view: &WeaknessRowView) -> PathsWeaknessRow {
    PathsWeaknessRow {
        code: SharedString::from(view.code.as_str()),
        sentence: SharedString::from(view.sentence.as_str()),
        tooltip: SharedString::from(view.tooltip.as_str()),
        severity: view.severity,
        reported_only: view.reported_only,
        link: SharedString::from(view.link.as_str()),
        layer: view.layer.code(),
    }
}

/// A card's pictures when none could be drawn: empty images and no tag.
fn empty_picture() -> PathsPictures {
    PathsPictures {
        face: Image::default(),
        rocked: Image::default(),
        base_rocked: Image::default(),
        tag: SharedString::new(),
    }
}

/// One row of the Advanced what-was-tried fold.
fn tried_row(view: &TriedRowView) -> PathsTriedRow {
    PathsTriedRow {
        family: SharedString::from(view.family.as_str()),
        tried: view.tried,
        text: SharedString::from(view.text.as_str()),
    }
}
