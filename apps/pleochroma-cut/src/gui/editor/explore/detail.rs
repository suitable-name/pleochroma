//! The detail page of one path (Advanced): its figures, regions, maps and sheet changes.
//!
//! The page is filled at once from what is at hand (the stored figures: the Figures groups, the
//! region bars). What needs the stone is made on one worker thread, off the UI thread, for the
//! page on screen (the newest request wins): the rows of the sheet (two solves), the two rock
//! maps of the path and, once per result, of the base design (a rock stack each, under the
//! grading tray), and, when the "Tilt Average Range" is wider than the run's range, the tilt
//! profile to 90 degrees of the path and, once, of the base. Until the profile arrives its group
//! reads "Measuring...". Each part comes back through the event loop as soon as it is made and the
//! page is filled again.

use super::{
    rows::{region_bar, sheet_row},
    state::{Asks, DetailCache, MapPair, Next, StoredRun, with_panel},
    view::{DetailData, push_detail},
};
use crate::{
    MainWindow,
    gui::{
        latest_worker::{LatestWorker, Turn},
        thread_start::refusal_sentence,
    },
};
use pleochroma::{
    color::metrics::{
        PatternRequest, TiltWindow, evaluate_pattern_stack_finished,
        evaluate_tilt_window_finished_threaded,
    },
    optics::materials::GemMaterial,
};
use pleochroma_cut_core::{AlignedMasts, Design, explore::SensedStone};
use pleochroma_editor::explore_view::{
    FigureInputs, SheetChangeRowView, figure_groups, region_bars, step_rows,
    text::{counter_text, path_title},
    visible_indices,
};
use slint::{ComponentHandle, Image};
use std::{
    cell::OnceCell,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// The edge of a map, in pixels (4 px per cell at grid 64).
pub(super) const MAP_EDGE: u32 = 256;

/// The path a card shows, within the shown run.
#[derive(Debug, Clone)]
pub(super) struct Selected {
    /// The shown run.
    pub run: Arc<StoredRun>,
    /// The index into `run.result.paths`.
    pub path_index: usize,
    /// The card's place among the shown cards.
    pub card: usize,
    /// How many cards show.
    pub count: usize,
}

/// The path of card `card` of the shown level.
#[must_use]
pub(super) fn path_for_card(card: i32) -> Option<Selected> {
    with_panel(|panel| {
        let level = panel.level()?;
        let visible = visible_indices(&level.run.result, &level.dismissed);
        let card = usize::try_from(card).ok()?;
        let path_index = *visible.get(card)?;
        Some(Selected {
            run: Arc::clone(&level.run),
            path_index,
            card,
            count: visible.len(),
        })
    })
}

/// The path of the selected card.
#[must_use]
pub(super) fn selected() -> Option<Selected> {
    let card = with_panel(|panel| panel.level().map_or(-1, |level| level.selected));
    path_for_card(card)
}

/// The title of the path of `selected`.
#[must_use]
pub(super) fn title_of(selected: &Selected) -> String {
    let path = &selected.run.result.paths[selected.path_index];
    path_title(&path.chain, path.family)
}

/// What the worker is asked for.
pub(super) struct DetailJob {
    run: Arc<StoredRun>,
    path_id: u32,
    path_design: Design,
    /// The parts asked for; each is tracked on its own.
    asks: Asks,
}

/// One part of the answer.
pub(super) enum Part {
    /// The rows of "What changes on the sheet".
    Sheet(Vec<SheetChangeRowView>),
    /// The path's rock maps.
    Maps(MapPair),
    /// The base design's rock maps.
    BaseMaps(MapPair),
    /// The path's tilt profile to 90 degrees.
    Wide(TiltWindow),
    /// The base design's tilt profile to 90 degrees.
    BaseWide(TiltWindow),
    /// These parts could not be made.
    Failed(Asks),
}

/// The solved stone of `design`, `None` when it does not solve.
fn stone_of(design: &Design) -> Option<SensedStone> {
    let solved = design.solve().ok()?;
    let masts = AlignedMasts::try_new(design, &solved).ok()?;
    let planes = design.planes_from_aligned(&masts);
    Some(SensedStone::of(design, masts.as_slice(), &planes))
}

/// The stone of `design`, solved once per cell.
fn solved_once<'a>(
    cell: &'a OnceCell<Option<SensedStone>>,
    design: &Design,
) -> Option<&'a SensedStone> {
    cell.get_or_init(|| stone_of(design)).as_ref()
}

/// The rock maps of `stone`.
fn maps_for(stone: &SensedStone, material: &GemMaterial, flag: &AtomicBool) -> Option<MapPair> {
    let stack = evaluate_pattern_stack_finished(
        stone.finished(),
        material,
        &PatternRequest::rock(),
        None,
        &|| flag.load(Ordering::Relaxed),
    )?;
    MapPair::paint(&stack)
}

/// The tilt profile of `stone` to 90 degrees.
fn wide_for(stone: &SensedStone, material: &GemMaterial, flag: &AtomicBool) -> Option<TiltWindow> {
    evaluate_tilt_window_finished_threaded(stone.finished(), material, None, 90, flag)
}

/// Posts `part`, or that `asked` could not be made; a replaced job is not a failure.
fn deliver(part: Option<Part>, asked: u8, superseded: &dyn Fn() -> bool, post: &dyn Fn(Part)) {
    match part {
        Some(part) => post(part),
        None if !superseded() => post(Part::Failed(Asks::none().with(asked))),
        None => {}
    }
}

/// The worker's whole job, part by part. It stops before the next part once it is replaced.
fn work(
    job: &DetailJob,
    superseded: &dyn Fn() -> bool,
    flag: &AtomicBool,
    post: &dyn Fn(Part),
) {
    let material = &*job.run.material;
    let asks = job.asks;
    let (path_stone, base_stone) = (OnceCell::new(), OnceCell::new());
    if asks.has(Asks::PATH) {
        if superseded() {
            return;
        }
        post(Part::Sheet(pleochroma_editor::explore_view::sheet_change_rows(
            &job.run.design,
            &job.path_design,
        )));
        if superseded() {
            return;
        }
        let maps = solved_once(&path_stone, &job.path_design)
            .and_then(|stone| maps_for(stone, material, flag));
        deliver(maps.map(Part::Maps), Asks::PATH, superseded, post);
    }
    if asks.has(Asks::BASE_MAPS) {
        if superseded() {
            return;
        }
        let maps = solved_once(&base_stone, &job.run.design)
            .and_then(|stone| maps_for(stone, material, flag));
        deliver(maps.map(Part::BaseMaps), Asks::BASE_MAPS, superseded, post);
    }
    if asks.has(Asks::PATH_WIDE) {
        if superseded() {
            return;
        }
        let wide = solved_once(&path_stone, &job.path_design)
            .and_then(|stone| wide_for(stone, material, flag));
        deliver(wide.map(Part::Wide), Asks::PATH_WIDE, superseded, post);
    }
    if asks.has(Asks::BASE_WIDE) {
        if superseded() {
            return;
        }
        let wide = solved_once(&base_stone, &job.run.design)
            .and_then(|stone| wide_for(stone, material, flag));
        deliver(wide.map(Part::BaseWide), Asks::BASE_WIDE, superseded, post);
    }
}

/// The one worker of the detail pages; its thread starts with the first request.
fn detail_worker(ui: &MainWindow) -> LatestWorker<DetailJob> {
    let (answers, deaths) = (ui.as_weak(), ui.as_weak());
    LatestWorker::new(
        "paths-detail",
        |job: &DetailJob| (job.run.id, job.path_id),
        move |job: DetailJob, turn: &Turn| {
            let (run_id, path_id) = (job.run.id, job.path_id);
            let post = |part: Part| {
                let _ = answers
                    .upgrade_in_event_loop(move |ui| land(&ui, run_id, path_id, part));
            };
            work(&job, &|| turn.superseded(), turn.flag(), &post);
        },
        move |(run_id, path_id): (u64, u32), _why: &str| {
            let _ = deaths.upgrade_in_event_loop(move |ui| land_died(&ui, run_id, path_id));
        },
    )
}

/// Hands `job` to the worker. A refused start is kept as the page's note.
fn submit(ui: &MainWindow, job: DetailJob) {
    let (run_id, path_id, asks) = (job.run.id, job.path_id, job.asks);
    let refused = with_panel(|panel| {
        panel
            .detail_worker
            .get_or_insert_with(|| detail_worker(ui))
            .submit(job)
            .err()
    });
    if let Some(refused) = refused {
        // A worker that never ran must not leave its parts marked as asked, or the page would
        // read "Measuring..." for good.
        let why = refusal_sentence("This page could not be measured", &refused.error);
        with_panel(|panel| panel.detail.lose(run_id, path_id, asks, &why));
    }
}

/// The line of a page whose parts did not come back.
const PAGE_LOST_NOTE: &str = "This page could not be measured. Close it and open it again to retry.";

/// The note of a tilt average whose wide trace did not run or did not finish.
const WIDE_LOST_NOTE: &str = "Not measured. Close this page and open it again to retry.";

/// Parts that did not come: they are asked again by the next fill, and the page is shown
/// without them.
fn land_failed(ui: &MainWindow, run_id: u64, path_id: u32, asks: Asks) {
    land(ui, run_id, path_id, Part::Failed(asks));
}

/// The worker panicked on the job of `path_id`: what had not arrived is lost.
fn land_died(ui: &MainWindow, run_id: u64, path_id: u32) {
    let waiting = with_panel(|panel| {
        if panel.detail.run_id == run_id {
            panel.detail.waiting_for(path_id)
        } else {
            Asks::none()
        }
    });
    land_failed(ui, run_id, path_id, waiting);
}

/// Keeps one part for the session of the result; `false` for a part of another run.
fn keep(cache: &mut DetailCache, run_id: u64, path_id: u32, part: Part) -> bool {
    if cache.run_id != run_id {
        return false;
    }
    match part {
        Part::Sheet(rows) => cache.paths.entry(path_id).or_default().sheet = rows,
        Part::Maps(maps) => {
            cache.paths.entry(path_id).or_default().maps = Some(maps);
            cache.arrived(path_id, Asks::PATH);
        }
        Part::BaseMaps(maps) => {
            cache.base_maps = Some(maps);
            cache.arrived(path_id, Asks::BASE_MAPS);
        }
        Part::Wide(wide) => {
            cache.paths.entry(path_id).or_default().wide = Some(Arc::new(wide));
            cache.arrived(path_id, Asks::PATH_WIDE);
        }
        Part::BaseWide(wide) => {
            cache.base_wide = Some(Arc::new(wide));
            cache.arrived(path_id, Asks::BASE_WIDE);
        }
        Part::Failed(asks) => return cache.lose(run_id, path_id, asks, PAGE_LOST_NOTE),
    }
    true
}

/// A part of the worker's answer: kept, and shown when a page is open. The page is shown
/// again without asking, so a part that failed is not tried in a loop.
pub(super) fn land(ui: &MainWindow, run_id: u64, path_id: u32, part: Part) {
    let kept = with_panel(|panel| keep(&mut panel.detail, run_id, path_id, part));
    if kept && with_panel(|panel| panel.detail_open) {
        show(ui);
    }
}

/// Starts what the page of `selected` still needs, once.
fn ask(ui: &MainWindow, selected: &Selected, display_wide: bool) {
    let path = &selected.run.result.paths[selected.path_index];
    let next = with_panel(|panel| {
        if panel.detail.run_id != selected.run.id {
            panel.reset_detail(DetailCache::for_run(selected.run.id));
        }
        panel.detail.next(path.id.0, display_wide)
    });
    match next {
        Next::Idle => with_panel(|panel| panel.cancel_detail()),
        Next::Keep => {}
        Next::Ask(asks) => submit(
            ui,
            DetailJob {
                run: Arc::clone(&selected.run),
                path_id: path.id.0,
                path_design: path.design.clone(),
                asks,
            },
        ),
    }
}

/// The two pairs of maps in the order of the model: base static, path static, base reflection,
/// path reflection.
fn maps_of(base: Option<&MapPair>, path: Option<&MapPair>, high_contrast: bool) -> [Image; 4] {
    let images = |maps: Option<&MapPair>| {
        maps.map_or_else(
            || [Image::default(), Image::default()],
            |maps| maps.images(high_contrast),
        )
    };
    let [base_static, base_reflection] = images(base);
    let [path_static, path_reflection] = images(path);
    [base_static, path_static, base_reflection, path_reflection]
}

/// Fills the page for the selected card, and asks for what it still needs.
pub(super) fn fill(ui: &MainWindow) {
    let Some(selected) = selected() else {
        return;
    };
    let display_wide = display_is_wide(&selected);
    ask(ui, &selected, display_wide);
    show(ui);
}

/// Shows the open page again in the palette asked for, asking for nothing; nothing without an
/// open page.
pub(super) fn show_open(ui: &MainWindow, high_contrast: bool) {
    if with_panel(|panel| panel.page_shown()) {
        show_in(ui, high_contrast);
    }
}

/// Whether the display range of the "Tilt Average Range" is wider than the run's.
fn display_is_wide(selected: &Selected) -> bool {
    let display = u16::from(crate::gui::preferences::display_tilt_window_deg());
    display > selected.run.result.tilt_rating_range_deg
}

/// Shows the page for the selected card from what is kept, asking for nothing.
fn show(ui: &MainWindow) {
    show_in(ui, crate::gui::preferences::high_contrast_enabled());
}

/// [`show`] in the palette asked for.
fn show_in(ui: &MainWindow, high_contrast: bool) {
    let Some(selected) = selected() else {
        return;
    };
    let result = &selected.run.result;
    let path = &result.paths[selected.path_index];
    let display = u16::from(crate::gui::preferences::display_tilt_window_deg());
    let (wide_lost, note, extra, base_maps, base_wide) = with_panel(|panel| {
        let valid = panel.detail.run_id == selected.run.id;
        (
            valid && panel.detail.wide_lost(path.id.0),
            if valid {
                panel.detail.lost_note(path.id.0).to_owned()
            } else {
                String::new()
            },
            valid
                .then(|| panel.detail.paths.get(&path.id.0).cloned())
                .flatten(),
            valid.then(|| panel.detail.base_maps.clone()).flatten(),
            valid.then(|| panel.detail.base_wide.clone()).flatten(),
        )
    });
    let inputs = FigureInputs {
        base: &result.base.figures,
        path: &path.figures,
        display_range_deg: display,
        base_wide: base_wide.as_deref(),
        path_wide: extra.as_ref().and_then(|extra| extra.wide.as_deref()),
    };
    let mut groups = figure_groups(&inputs);
    // A wide trace that will not come must not leave its group reading "Measuring...".
    if wide_lost {
        for group in groups.iter_mut().filter(|group| group.measuring) {
            group.measuring = false;
            WIDE_LOST_NOTE.clone_into(&mut group.note);
        }
    }
    let regions = region_bars(&result.base.figures, &path.figures);
    let sheet = extra
        .as_ref()
        .map_or_else(Vec::new, |extra| extra.sheet.clone());
    let data = DetailData {
        counter: counter_text(selected.card + 1, selected.count),
        has_previous: selected.card > 0,
        has_next: selected.card + 1 < selected.count,
        groups,
        regions: regions.iter().map(region_bar).collect(),
        sheet: sheet.iter().map(sheet_row).collect(),
        steps: step_rows(result, path),
        maps: maps_of(
            base_maps.as_ref(),
            extra.as_ref().and_then(|extra| extra.maps.as_ref()),
            high_contrast,
        ),
        path_label: title_of(&selected),
        note,
    };
    push_detail(ui, &data);
}

#[cfg(test)]
mod tests;
