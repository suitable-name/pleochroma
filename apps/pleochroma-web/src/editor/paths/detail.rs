//! The detail page of one path (Advanced): its figures, region bars, rock maps, sheet changes
//! and steps.
//!
//! [`open_detail`] selects the card and fills the page; [`close_detail`] goes back to the
//! grid. The page is kept in [`Runtime::detail`] for the selected path of the shown result
//! (keyed by the run and the path's id), so a push writes it without solving the two sheets
//! again. The data comes from `pleochroma_editor::explore_view`: `figure_groups` (the run's own
//! rated tilt as the display range, the browser has no Tilt Average Range preference),
//! `region_bars`, `sheet_change_rows` and `step_rows`.
//!
//! # Rock maps
//!
//! The Rock Maps section shows the desktop's two rock maps of the path and of the run's base
//! design (`apps/pleochroma-cut/src/gui/editor/explore/detail.rs`): "Static When Rocked" and
//! "Viewer's Reflection", traced as a pattern stack under the Grading tray at the editor's
//! `MAP_SIZE` (256 px, the desktop's `MAP_EDGE`), in the high-contrast palette when the theme
//! asks for it. They are pattern maps, not traced scene stills: each pair is a
//! `SolveRequest::MeasurePattern` job with maps on the figures Worker ([`crate::figures`]),
//! under `JobKey::PathsMap` for the path and `JobKey::PathsBaseMap` for the base design. The
//! base design's maps are traced once per run and the paths' once per path; both are kept in
//! [`MapCache`] for the shown run. A job that failed or gave no maps is asked again when the
//! page is opened or stepped ([`MapCache::retry_failed`]).

use super::{
    push::{self, chip, model_of},
    state::{Runtime, StoredRun, with_rt},
};
use crate::{
    PathsFigureGroup, PathsFigureRow, PathsModel, PathsRegionBar, PathsRegionSplit, PathsSheetRow,
    PathsStepRow, PreferencesModel, app::Ctx, render::rgba_image,
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::Design;
use pleochroma_editor::{
    compare_view::strip::MAP_SIZE,
    explore_view::{
        FigureGroupView, FigureInputs, FigureRowView, RegionBarView, RegionSplit,
        SheetChangeRowView, StepRowView, breakable_indices, figure_groups, region_bars,
        sheet_change_rows, step_rows,
        text::{counter_text, path_title},
        visible_indices,
    },
};
use pleochroma_web_core::{
    jobs::JobKey,
    solve::{
        MaterialSelectionData, PatternMapsData, PatternParams, SideMapsData, SolveRequest,
        SolveResponse,
    },
};
use slint::{ComponentHandle, Image, ModelRc, SharedString};
use std::{collections::BTreeMap, rc::Rc};

/// The path a card shows, within the shown run.
#[derive(Debug, Clone)]
pub(super) struct Selected {
    /// The shown run.
    pub run: Rc<StoredRun>,
    /// The index into `run.result.paths`.
    pub path_index: usize,
    /// The card's place among the shown cards.
    pub card: usize,
    /// How many cards show.
    pub count: usize,
}

/// The path of card `card` of the shown level.
pub(super) fn path_for_card(rt: &Runtime, card: i32) -> Option<Selected> {
    let level = rt.levels.last()?;
    let visible = visible_indices(&level.run.result, &level.dismissed);
    let card = usize::try_from(card).ok()?;
    let path_index = *visible.get(card)?;
    if path_index >= level.run.result.paths.len() {
        return None;
    }
    Some(Selected {
        run: Rc::clone(&level.run),
        path_index,
        card,
        count: visible.len(),
    })
}

/// The path of the selected card.
pub(super) fn selected(rt: &Runtime) -> Option<Selected> {
    let card = rt.levels.last().map_or(-1, |level| level.selected);
    path_for_card(rt, card)
}

/// The title of the path of `selected`.
pub(super) fn title_of(selected: &Selected) -> String {
    let path = &selected.run.result.paths[selected.path_index];
    path_title(&path.chain, path.family)
}

/// One row of a figure group.
fn figure_row(view: &FigureRowView) -> PathsFigureRow {
    PathsFigureRow {
        label: SharedString::from(view.label.as_str()),
        base: SharedString::from(view.base.as_str()),
        path: SharedString::from(view.path.as_str()),
        change: SharedString::from(view.change.as_str()),
        tone: view.tone.code(),
        tooltip: SharedString::from(view.tooltip.as_str()),
    }
}

/// One group of the Figures section.
fn figure_group(view: &FigureGroupView) -> PathsFigureGroup {
    PathsFigureGroup {
        title: SharedString::from(view.title.as_str()),
        note: SharedString::from(view.note.as_str()),
        measuring: view.measuring,
        rows: model_of(view.rows.iter().map(figure_row).collect()),
    }
}

/// The three shares of a region bar.
const fn region_split(split: &RegionSplit) -> PathsRegionSplit {
    PathsRegionSplit {
        bright: split.bright,
        reflection: split.reflection,
        dark: split.dark,
    }
}

/// One region's pair of bars.
fn region_bar(view: &RegionBarView) -> PathsRegionBar {
    PathsRegionBar {
        region: SharedString::from(view.region),
        base: region_split(&view.base),
        path: region_split(&view.path),
    }
}

/// One row of "What changes on the sheet".
fn sheet_row(view: &SheetChangeRowView) -> PathsSheetRow {
    PathsSheetRow {
        tag: SharedString::from(view.tag.label()),
        order: i32::try_from(view.order).unwrap_or(i32::MAX),
        code: SharedString::from(view.code.as_str()),
        name: SharedString::from(view.name.as_str()),
        from: SharedString::from(breakable_indices(&view.from)),
        to: SharedString::from(breakable_indices(&view.to)),
        meets: SharedString::from(view.meets.as_str()),
    }
}

/// One step of a path of several steps.
fn step_row(view: &StepRowView) -> PathsStepRow {
    PathsStepRow {
        number: i32::try_from(view.number).unwrap_or(i32::MAX),
        phrase: SharedString::from(view.phrase.as_str()),
        chips: model_of(view.chips.iter().map(chip).collect()),
        last: view.last,
    }
}

/// What the detail page shows for one path, as the model's structs.
#[derive(Clone)]
pub(super) struct DetailData {
    /// The run's number and the path id the page describes.
    pub key: (u64, u32),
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
    /// The four rock maps: base static, path static, base reflection, path reflection; an
    /// empty image leaves its frame.
    pub maps: [Image; 4],
    /// The path's title, the right-hand caption of the map pair.
    pub path_label: String,
}

/// One stone's two rock maps, ready to show: "Static When Rocked" and "Viewer's Reflection".
#[derive(Clone)]
struct RockMaps {
    static_map: Image,
    reflection_map: Image,
}

/// Where one rock-map pair's job stands.
#[derive(Clone, Default)]
enum MapState {
    /// Not asked yet for this run.
    #[default]
    Pending,
    /// The figures Worker has the job.
    Asking,
    /// The maps arrived.
    Ready(RockMaps),
    /// The job failed or the stone gave no maps: asked again when the page is opened or stepped.
    Failed,
}

/// The rock maps of the detail pages of the shown run: the base design's once per run and the
/// paths' by path id, with each pair's job state.
#[derive(Default)]
pub(super) struct MapCache {
    /// The run the maps belong to, by its number.
    run_id: u64,
    /// Whether [`Self::run_id`] names a run yet.
    has_run: bool,
    /// The base design's pair.
    base: MapState,
    /// The paths' pairs, by the path's id in the result.
    paths: BTreeMap<u32, MapState>,
}

impl MapCache {
    /// Keeps the cache for the run `run_id`: a new run starts every pair as pending.
    fn hold_run(&mut self, run_id: u64) {
        if self.has_run && self.run_id == run_id {
            return;
        }
        *self = Self {
            run_id,
            has_run: true,
            base: MapState::Pending,
            paths: BTreeMap::new(),
        };
    }

    /// Clears the failures: the next push asks for those pairs again.
    pub(super) fn retry_failed(&mut self) {
        if matches!(self.base, MapState::Failed) {
            self.base = MapState::Pending;
        }
        for state in self.paths.values_mut() {
            if matches!(state, MapState::Failed) {
                *state = MapState::Pending;
            }
        }
    }

    /// The four images of the detail page of path `path_id`: base static, path static, base
    /// reflection, path reflection.
    fn images(&self, path_id: u32) -> [Image; 4] {
        let base = Some(&self.base);
        let path = self.paths.get(&path_id);
        [
            map_image(base, false),
            map_image(path, false),
            map_image(base, true),
            map_image(path, true),
        ]
    }

    /// Files a finished job's `state` for the pair; `false` when it belongs to another run.
    fn finish(&mut self, run_id: u64, target: MapTarget, path_id: u32, state: MapState) -> bool {
        if !self.has_run || self.run_id != run_id {
            return false;
        }
        let slot = match target {
            MapTarget::Base => &mut self.base,
            MapTarget::Path => self.paths.entry(path_id).or_default(),
        };
        *slot = state;
        true
    }
}

/// Which stone a rock-map job traces.
#[derive(Clone, Copy, PartialEq, Eq)]
enum MapTarget {
    /// The run's base design.
    Base,
    /// The path's design.
    Path,
}

/// One rock-map pair the figures Worker is asked to trace.
struct MapJob {
    /// The figures lane key the job runs under.
    key: JobKey,
    /// Which stone the maps are of.
    target: MapTarget,
    /// The run the maps belong to, by its number.
    run_id: u64,
    /// The path of the detail page the job was asked for.
    path_id: u32,
    /// The design to trace.
    design: Design,
    /// The run's material selection.
    material: MaterialSelectionData,
}

/// The static or the reflection image of `state`; an empty image while the maps are not in.
fn map_image(state: Option<&MapState>, reflection: bool) -> Image {
    let Some(MapState::Ready(maps)) = state else {
        return Image::default();
    };
    if reflection {
        maps.reflection_map.clone()
    } else {
        maps.static_map.clone()
    }
}

/// The two maps of a [`PatternMapsData`] answer in the chosen palette as Slint images, each
/// `MAP_SIZE` pixels square; `None` when the bytes are not that size.
fn maps_from_data(data: PatternMapsData, high_contrast: bool) -> Option<RockMaps> {
    let PatternMapsData {
        standard,
        high_contrast: contrasted,
    } = data;
    let SideMapsData {
        static_map,
        reflection_map,
    } = if high_contrast { contrasted } else { standard };
    let expected = u64::from(MAP_SIZE) * u64::from(MAP_SIZE) * 4;
    let right_size = |bytes: &[u8]| u64::try_from(bytes.len()).ok() == Some(expected);
    if !right_size(&static_map) || !right_size(&reflection_map) {
        return None;
    }
    Some(RockMaps {
        static_map: rgba_image(MAP_SIZE, MAP_SIZE, &static_map),
        reflection_map: rgba_image(MAP_SIZE, MAP_SIZE, &reflection_map),
    })
}

/// The map jobs the selected path's detail page still needs: the base design's maps once per
/// run and the path's maps once per path, each marked as asked. Empty while the page is closed.
fn plan_maps(rt: &mut Runtime, open: bool) -> Vec<MapJob> {
    if !open {
        return Vec::new();
    }
    let Some(selected) = selected(rt) else {
        return Vec::new();
    };
    let run = &selected.run;
    let Some(path) = run.result.paths.get(selected.path_index) else {
        return Vec::new();
    };
    let path_id = path.id.0;
    rt.detail_maps.hold_run(run.id);
    let material = MaterialSelectionData::from(&run.design.material);
    let mut jobs = Vec::new();
    if matches!(rt.detail_maps.base, MapState::Pending) {
        rt.detail_maps.base = MapState::Asking;
        jobs.push(MapJob {
            key: JobKey::PathsBaseMap,
            target: MapTarget::Base,
            run_id: run.id,
            path_id,
            design: run.design.as_ref().clone(),
            material: material.clone(),
        });
    }
    let path_state = rt.detail_maps.paths.entry(path_id).or_default();
    if matches!(path_state, MapState::Pending) {
        *path_state = MapState::Asking;
        jobs.push(MapJob {
            key: JobKey::PathsMap(path_id),
            target: MapTarget::Path,
            run_id: run.id,
            path_id,
            design: path.design.clone(),
            material,
        });
    }
    jobs
}

/// Traces the selected path's missing rock maps on the figures Worker, when `open` and the
/// detail page is shown. Each pair is asked for once; a failed pair stays quiet until the page
/// is opened or stepped again ([`MapCache::retry_failed`]).
pub(super) fn start_maps(ctx: &Ctx, open: bool) {
    let jobs = with_rt(|rt| plan_maps(rt, open));
    if jobs.is_empty() {
        return;
    }
    let custom = ctx
        .state
        .try_borrow()
        .map_or_else(|_| Vec::new(), |app| app.custom_materials.clone());
    for job in jobs {
        submit_map(ctx, job, &custom);
    }
}

/// Submits one pair's `MeasurePattern` job on the figures Worker; its answer goes to
/// [`on_map_answer`].
fn submit_map(ctx: &Ctx, job: MapJob, custom: &[GemMaterial]) {
    let MapJob {
        key,
        target,
        run_id,
        path_id,
        design,
        material,
    } = job;
    let request = SolveRequest::MeasurePattern {
        params: PatternParams {
            baseline: None,
            material,
            maps: true,
        },
        custom_materials: custom.to_vec(),
    };
    crate::figures::submit(
        ctx,
        key,
        &design,
        request,
        Box::new(move |ctx: &Ctx, response: SolveResponse| {
            on_map_answer(ctx, target, run_id, path_id, response);
        }),
    );
}

/// A rock-map job's answer: the pair's images are kept for its run and the view is pushed.
fn on_map_answer(ctx: &Ctx, target: MapTarget, run_id: u64, path_id: u32, response: SolveResponse) {
    // Read when the answer lands: the palette that is on now.
    let high_contrast = ctx
        .ui
        .upgrade()
        .is_some_and(|ui| ui.global::<PreferencesModel>().get_high_contrast());
    let state = match response {
        SolveResponse::PatternMeasured(Some(data)) => data
            .maps
            .and_then(|maps| maps_from_data(maps, high_contrast))
            .map_or(MapState::Failed, MapState::Ready),
        _ => MapState::Failed,
    };
    let shown = with_rt(|rt| rt.detail_maps.finish(run_id, target, path_id, state));
    if shown {
        push::push_all(ctx);
    }
}

/// Keeps [`Runtime::detail`] current for the selected path when the detail page is open.
pub(super) fn ensure(rt: &mut Runtime, open: bool) {
    if !open {
        return;
    }
    let Some(selected) = selected(rt) else {
        rt.detail = None;
        return;
    };
    let result = &selected.run.result;
    let path = &result.paths[selected.path_index];
    let key = (selected.run.id, path.id.0);
    rt.detail_maps.hold_run(selected.run.id);
    let maps = rt.detail_maps.images(path.id.0);
    if let Some(detail) = rt.detail.as_mut().filter(|detail| detail.key == key) {
        detail.maps = maps;
        return;
    }
    let inputs = FigureInputs {
        base: &result.base.figures,
        path: &path.figures,
        // The browser has no Tilt Average Range preference: the run's own rated tilt is the
        // display range, so one "Rated tilt" group is shown.
        display_range_deg: result.tilt_rating_range_deg,
        base_wide: None,
        path_wide: None,
    };
    let groups = figure_groups(&inputs);
    let regions = region_bars(&result.base.figures, &path.figures);
    let sheet = sheet_change_rows(&selected.run.design, &path.design);
    let steps = step_rows(result, path);
    rt.detail = Some(DetailData {
        key,
        counter: counter_text(selected.card + 1, selected.count),
        has_previous: selected.card > 0,
        has_next: selected.card + 1 < selected.count,
        groups: model_of(groups.iter().map(figure_group).collect()),
        regions: model_of(regions.iter().map(region_bar).collect()),
        sheet: model_of(sheet.iter().map(sheet_row).collect()),
        steps: model_of(steps.iter().map(step_row).collect()),
        maps,
        path_label: title_of(&selected),
    });
}

/// "More": opens the page of the card at `card` in the shown result.
pub(super) fn open_detail(ctx: &Ctx, card: i32) {
    with_rt(|rt| {
        if let Some(level) = rt.levels.last_mut() {
            level.selected = card;
        }
        ensure(rt, true);
        rt.detail_maps.retry_failed();
    });
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<PathsModel>().set_detail_open(true);
    }
    push::push_all(ctx);
}

/// "‹ All Paths": the grid again (the view already cleared `detail_open`).
pub(super) fn close_detail(ctx: &Ctx) {
    push::push_all(ctx);
}
