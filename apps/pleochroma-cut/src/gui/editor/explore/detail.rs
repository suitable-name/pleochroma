//! The detail page of one path (Advanced): its figures, regions, maps and sheet changes.
//!
//! The page is filled at once from what is at hand (the stored figures: the Figures groups, the
//! region bars). What needs the stone is made once per shown path on a worker thread, off the UI
//! thread: the rows of the sheet (two solves), the two rock maps of the path and, once per result,
//! of the base design (a rock stack each, under the grading tray), and, when the "Tilt Average
//! Range" is wider than the run's range, the tilt profile to 90 degrees of the path and, once, of
//! the base. Until the profile arrives its group reads "Measuring…". The values come back through
//! the event loop and the page is filled again.

use super::{
    rows::{figure_group, region_bar, sheet_row, step_row},
    state::{DetailCache, PathExtra, StoredRun, visible_indices, with_panel},
    view::{DetailData, push_detail},
};
use crate::{MainWindow, PathsModel, bridge::pixel_buffer::rgba_image};
use pleochroma::{
    color::metrics::{
        PatternRequest, TiltWindow, evaluate_pattern_stack_finished,
        evaluate_tilt_window_finished_threaded,
    },
    optics::materials::GemMaterial,
    renderer::{PatternLayer, pattern_map_rgba},
};
use pleochroma_cut_core::{Design, explore::SensedStone, optimize::canonical_environment};
use pleochroma_editor::explore_view::{
    FigureInputs, SheetChangeRowView, figure_groups, region_bars, step_rows,
    text::{counter_text, path_title},
};
use slint::{ComponentHandle, Image, ModelRc, SharedPixelBuffer, VecModel};
use std::{
    sync::{Arc, atomic::AtomicBool},
    thread,
};

/// The edge of a map, in pixels (blueprint 2.7: 4 px per cell at grid 64).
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

/// What a worker is asked for.
#[expect(
    clippy::struct_excessive_bools,
    reason = "four independent asks of one job: base maps, base profile, path profile, contrast"
)]
struct DetailJob {
    run: Arc<StoredRun>,
    path_id: u32,
    path_design: Design,
    base_maps: bool,
    base_wide: bool,
    path_wide: bool,
    high_contrast: bool,
}

/// What a worker returns.
struct DetailOut {
    run_key: u64,
    path_id: u32,
    sheet: Vec<SheetChangeRowView>,
    maps: Option<[Vec<u8>; 2]>,
    wide: Option<TiltWindow>,
    base_maps: Option<[Vec<u8>; 2]>,
    base_wide: Option<TiltWindow>,
}

/// The image of a map's RGBA bytes; an empty image for a map that is not there.
fn map_image(rgba: Option<&Vec<u8>>) -> Image {
    let Some(rgba) = rgba else {
        return Image::default();
    };
    if rgba.len() != (MAP_EDGE * MAP_EDGE * 4) as usize {
        return Image::default();
    }
    rgba_image(SharedPixelBuffer::clone_from_slice(
        rgba, MAP_EDGE, MAP_EDGE,
    ))
}

/// The maps of one stone and its wide profile; `None` parts for what was not asked for or failed.
fn measure(
    design: &Design,
    material: &GemMaterial,
    want_maps: bool,
    want_wide: bool,
    high_contrast: bool,
) -> (Option<[Vec<u8>; 2]>, Option<TiltWindow>) {
    let Ok(solved) = design.solve() else {
        return (None, None);
    };
    let planes = design.planes_from_solved(&solved);
    let stone = SensedStone::of(design, &solved, &planes);
    let maps = want_maps
        .then(|| {
            let stack = evaluate_pattern_stack_finished(
                stone.finished(),
                material,
                canonical_environment(),
                &PatternRequest::rock(),
                None,
                &|| false,
            )?;
            let map = |layer| pattern_map_rgba(&stack, layer, MAP_EDGE, high_contrast);
            Some([
                map(PatternLayer::StaticWhenRocked),
                map(PatternLayer::ViewerReflection),
            ])
        })
        .flatten();
    let never = AtomicBool::new(false);
    let wide = want_wide
        .then(|| {
            evaluate_tilt_window_finished_threaded(
                stone.finished(),
                material,
                canonical_environment(),
                None,
                90,
                &never,
            )
        })
        .flatten();
    (maps, wide)
}

/// The worker's whole job.
fn work(job: &DetailJob) -> DetailOut {
    let material = &*job.run.material;
    let sheet =
        pleochroma_editor::explore_view::sheet_change_rows(&job.run.design, &job.path_design);
    let (maps, wide) = measure(
        &job.path_design,
        material,
        true,
        job.path_wide,
        job.high_contrast,
    );
    let (base_maps, base_wide) = if job.base_maps || job.base_wide {
        measure(
            &job.run.design,
            material,
            job.base_maps,
            job.base_wide,
            job.high_contrast,
        )
    } else {
        (None, None)
    };
    DetailOut {
        run_key: job.run.key,
        path_id: job.path_id,
        sheet,
        maps,
        wide,
        base_maps,
        base_wide,
    }
}

/// Starts the worker of `job`; the answer lands in [`land`].
fn spawn(ui: &MainWindow, job: DetailJob) {
    let ui_weak = ui.as_weak();
    let started = thread::Builder::new()
        .name("paths-detail".to_owned())
        .spawn(move || {
            let out = work(&job);
            let _ = ui_weak.upgrade_in_event_loop(move |ui| land(&ui, out));
        });
    if started.is_err() {
        tracing::warn!("The detail of a path could not be started.");
    }
}

/// The worker's answer: kept for the session of the result, and shown when its page is open.
fn land(ui: &MainWindow, out: DetailOut) {
    let kept = with_panel(|panel| {
        if panel.detail.run_key != out.run_key {
            return false;
        }
        panel.detail.paths.insert(
            out.path_id,
            PathExtra {
                sheet: out.sheet,
                maps: out.maps.unwrap_or_default(),
                wide: out.wide.map(Arc::new),
            },
        );
        if out.base_maps.is_some() {
            panel.detail.base_maps = out.base_maps;
        }
        if out.base_wide.is_some() {
            panel.detail.base_wide = out.base_wide.map(Arc::new);
        }
        true
    });
    if kept && ui.global::<PathsModel>().get_detail_open() {
        fill(ui);
    }
}

/// Starts what the page of `selected` still needs, once.
fn ask(ui: &MainWindow, selected: &Selected, display_wide: bool) {
    let path = &selected.run.result.paths[selected.path_index];
    let job = with_panel(|panel| {
        if panel.detail.run_key != selected.run.key {
            panel.detail = DetailCache {
                run_key: selected.run.key,
                ..DetailCache::default()
            };
        }
        if !panel.detail.asked.insert(path.id.0) {
            return None;
        }
        Some(DetailJob {
            run: Arc::clone(&selected.run),
            path_id: path.id.0,
            path_design: path.design.clone(),
            base_maps: panel.detail.base_maps.is_none(),
            base_wide: display_wide && panel.detail.base_wide.is_none(),
            path_wide: display_wide,
            high_contrast: crate::gui::preferences::high_contrast_enabled(),
        })
    });
    if let Some(job) = job {
        spawn(ui, job);
    }
}

/// The two pairs of maps in the order of the model: base static, path static, base reflection,
/// path reflection.
fn maps_of(base: Option<&[Vec<u8>; 2]>, path: Option<&[Vec<u8>; 2]>) -> [Image; 4] {
    let pick = |maps: Option<&[Vec<u8>; 2]>, layer: usize| {
        map_image(
            maps.and_then(|maps| maps.get(layer))
                .filter(|rgba| !rgba.is_empty()),
        )
    };
    [pick(base, 0), pick(path, 0), pick(base, 1), pick(path, 1)]
}

/// Fills the page for the selected card, and asks for what it still needs.
pub(super) fn fill(ui: &MainWindow) {
    let Some(selected) = selected() else {
        return;
    };
    let result = &selected.run.result;
    let path = &result.paths[selected.path_index];
    let display = u16::from(crate::gui::preferences::display_tilt_window_deg());
    let display_wide = display > result.tilt_rating_range_deg;
    ask(ui, &selected, display_wide);
    let (extra, base_maps, base_wide) = with_panel(|panel| {
        let valid = panel.detail.run_key == selected.run.key;
        (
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
    let groups = figure_groups(&inputs);
    let regions = region_bars(&result.base.figures, &path.figures);
    let sheet = extra
        .as_ref()
        .map_or_else(Vec::new, |extra| extra.sheet.clone());
    let data = DetailData {
        counter: counter_text(selected.card + 1, selected.count),
        has_previous: selected.card > 0,
        has_next: selected.card + 1 < selected.count,
        groups: ModelRc::new(VecModel::from(
            groups.iter().map(figure_group).collect::<Vec<_>>(),
        )),
        regions: ModelRc::new(VecModel::from(
            regions.iter().map(region_bar).collect::<Vec<_>>(),
        )),
        sheet: ModelRc::new(VecModel::from(
            sheet.iter().map(sheet_row).collect::<Vec<_>>(),
        )),
        steps: ModelRc::new(VecModel::from(
            step_rows(result, path)
                .iter()
                .map(step_row)
                .collect::<Vec<_>>(),
        )),
        maps: maps_of(base_maps.as_ref(), extra.as_ref().map(|extra| &extra.maps)),
        path_label: title_of(&selected),
    };
    push_detail(ui, &data);
}
