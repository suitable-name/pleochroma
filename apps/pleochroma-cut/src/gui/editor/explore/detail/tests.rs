//! Tests of the detail page: its parts as they land, its worker's turn and its palette.

use super::{
    super::{
        staged::{PathsBench, result, stored_run},
        state::{Asks, DetailCache, MapPair, with_panel},
        view,
    },
    DetailJob, PAGE_LOST_NOTE, Part, WIDE_LOST_NOTE, land, land_died, land_failed, show, show_open,
    work,
};
use crate::{PathsFigureGroup, PathsModel, gui::window_local, harness_support::refuse_next_thread};
use pleochroma::{
    color::metrics::{CellState, PatternCell, PatternPose, PatternStack, TiltWindow},
    optics::materials::GemMaterial,
};
use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec, ScheduleMeta};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::explore_view::{SheetChangeRowView, SheetChangeTag};
use slint::{ComponentHandle, Image, Model, Rgba8Pixel};
use std::{
    cell::{Cell, RefCell},
    sync::{Arc, atomic::AtomicBool},
};

/// A filled pixel inside the first cell of a map.
const PIXEL: usize = 64 * 256 + 40;

/// One changed tier of the sheet.
fn row() -> SheetChangeRowView {
    SheetChangeRowView {
        tag: SheetChangeTag::Changed,
        order: 3,
        code: "P4".to_owned(),
        name: "Pavilion".to_owned(),
        from: "40.75\u{b0} 0".to_owned(),
        to: "41.00\u{b0} 0".to_owned(),
        meets: "Meet P1".to_owned(),
    }
}

/// Lands the sheet and the two maps of path `path_id`, both maps filled with `byte` and its half.
fn answer(bench: &PathsBench, run_id: u64, path_id: u32, byte: u8) {
    land(&bench.ui, run_id, path_id, Part::Sheet(vec![row()]));
    land(&bench.ui, run_id, path_id, Part::Maps(MapPair::flat(byte)));
}

fn profile() -> TiltWindow {
    TiltWindow {
        max_tilt_deg: 90,
        axes: Vec::new(),
    }
}

fn pixel(image: &Image) -> Rgba8Pixel {
    image.to_rgba8().expect("a map").as_slice()[PIXEL]
}

/// The first byte of the path's static map as kept.
fn kept_byte(path_id: u32) -> u8 {
    with_panel(|panel| {
        let maps = panel.detail.paths[&path_id].maps.as_ref().expect("maps");
        maps.images(false)[0].to_rgba8().expect("a map").as_slice()[0].r
    })
}

/// The sheet rows and the path map's width in the main window's and the pop-out's model.
fn shown_in_both(bench: &PathsBench) -> [(usize, u32); 2] {
    let window = view::window().expect("the Paths window exists");
    [
        bench.ui.global::<PathsModel>(),
        window.global::<PathsModel>(),
    ]
    .map(|model| {
        (
            model.get_detail_sheet().row_count(),
            model.get_map_path_static().size().width,
        )
    })
}

#[test]
fn a_refused_run_and_a_refused_page_say_why() {
    on_ui_thread(|| {
        let bench = PathsBench::new();
        bench.show(1, false);
        let model = bench.ui.global::<PathsModel>();
        let note = || model.get_detail_note().to_string();

        let page = refuse_next_thread("paths-detail");
        model.invoke_open_detail(0);
        assert!(page.reached());
        assert!(note().starts_with(
            "This page could not be measured: the worker thread could not be created ("
        ));

        let run = with_panel(|panel| panel.detail.run_id);
        land_failed(&bench.ui, run, 1, Asks::none().with(Asks::PATH));
        assert_eq!(note(), PAGE_LOST_NOTE);

        let _ = with_panel(|panel| panel.detail.plan(1, true));
        land(&bench.ui, run, 1, Part::Sheet(vec![row()]));
        land_failed(&bench.ui, run, 1, Asks::none().with(Asks::PATH));
        assert_eq!(note(), PAGE_LOST_NOTE);

        let _ = with_panel(|panel| panel.detail.plan(1, true));
        show(&bench.ui);
        assert_eq!(note(), "");
    });
}

#[test]
fn an_answer_for_the_page_shows_while_the_panel_says_it_is_open() {
    on_ui_thread(|| {
        let bench = PathsBench::new();
        bench.show(2, false);
        bench.quietly(|ui| ui.global::<PathsModel>().invoke_pop_out());
        let window = view::window().expect("Pop Out made the window");
        let other = window.global::<PathsModel>();
        bench.quietly(|_| other.invoke_open_detail(0));
        let run = with_panel(|panel| panel.detail.run_id);

        answer(&bench, run, 1, 255);
        assert_eq!(shown_in_both(&bench), [(1, 256), (1, 256)]);

        bench.quietly(|_| other.invoke_close_detail());
        let before = shown_in_both(&bench);
        answer(&bench, run, 2, 255);
        assert_eq!(shown_in_both(&bench), before);
        assert_eq!(kept_byte(2), 255);

        answer(&bench, run + 1, 1, 7);
        assert_eq!(kept_byte(1), 255);
        assert_eq!(shown_in_both(&bench), before);
    });
}

/// The group of the tilt average to 90 degrees, which the default display range shows.
fn wide_group(model: &PathsModel<'_>) -> PathsFigureGroup {
    model
        .get_detail_groups()
        .iter()
        .find(|group| group.title == "Tilt average to \u{b1}90\u{b0}")
        .expect("the wide group")
}

#[test]
fn a_late_part_of_another_run_or_page_changes_nothing() {
    on_ui_thread(|| {
        let bench = PathsBench::new();
        bench.show(2, false);
        let model = bench.ui.global::<PathsModel>();
        bench.quietly(|_| model.invoke_open_detail(0));
        let run = with_panel(|panel| panel.detail.run_id);
        // Landing asks for nothing: no start of the page's worker is tried.
        let no_ask = refuse_next_thread("paths-detail");

        land(&bench.ui, run, 1, Part::Sheet(vec![row()]));
        assert_eq!(model.get_detail_sheet().row_count(), 1);
        land(&bench.ui, run, 1, Part::Maps(MapPair::flat(200)));
        assert_eq!(model.get_map_path_static().size().width, 256);
        land(&bench.ui, run, 1, Part::BaseMaps(MapPair::flat(100)));
        assert_eq!(model.get_map_base_static().size().width, 256);
        land(&bench.ui, run, 1, Part::Wide(profile()));
        land(&bench.ui, run, 1, Part::BaseWide(profile()));
        assert!(with_panel(|panel| {
            panel.detail.paths[&1].wide.is_some() && panel.detail.base_wide.is_some()
        }));

        let shown = pixel(&model.get_map_path_static());
        land(&bench.ui, run, 2, Part::Maps(MapPair::flat(9)));
        assert_eq!(kept_byte(2), 9);
        assert_eq!(pixel(&model.get_map_path_static()), shown);
        land(&bench.ui, run + 1, 1, Part::Maps(MapPair::flat(7)));
        assert_eq!(kept_byte(1), 200);
        land_failed(&bench.ui, run, 1, Asks::none().with(Asks::PATH_WIDE));
        assert!(with_panel(|panel| panel.detail.wide_lost(1)));
        assert!(!no_ask.reached());
        let _ = no_ask.withdraw();

        let _ = with_panel(|panel| {
            panel.detail = DetailCache::for_run(run);
            panel.detail.next(1, true)
        });
        land(&bench.ui, run, 1, Part::Sheet(vec![row()]));
        assert!(wide_group(&model).measuring);
        land_failed(&bench.ui, run, 1, Asks::none().with(Asks::PATH_WIDE));
        assert_eq!(wide_group(&model).note.as_str(), WIDE_LOST_NOTE);
        land_died(&bench.ui, run, 1);
        assert_eq!(model.get_detail_sheet().row_count(), 1);
        assert_eq!(model.get_detail_note().as_str(), PAGE_LOST_NOTE);
    });
}

#[test]
fn one_worker_serves_the_newest_page() {
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let run = Arc::new(stored_run(
        1,
        "Standard",
        result(),
        Arc::new(design.clone()),
        Arc::new(GemMaterial::diamond()),
        None,
        None,
    ));
    let job = |asks| DetailJob {
        run: Arc::clone(&run),
        path_id: 1,
        path_design: design.clone(),
        asks,
    };
    let noted = RefCell::new(Vec::new());
    let replaced = Cell::new(false);
    let flag = AtomicBool::new(false);
    let note = |part: Part, replace: bool| {
        noted.borrow_mut().push(match part {
            Part::Sheet(_) => "sheet",
            Part::Maps(_) => "maps",
            Part::BaseMaps(_) => "base maps",
            Part::Wide(_) => "wide",
            Part::BaseWide(_) => "base wide",
            Part::Failed(_) => "failed",
        });
        replaced.set(replace);
    };

    let all = Asks::none()
        .with(Asks::PATH)
        .with(Asks::PATH_WIDE)
        .with(Asks::BASE_MAPS)
        .with(Asks::BASE_WIDE);
    work(&job(all), &|| replaced.get(), &flag, &|part| note(part, true));
    assert_eq!(noted.take(), ["sheet"]);

    replaced.set(false);
    work(
        &job(Asks::none().with(Asks::PATH)),
        &|| replaced.get(),
        &flag,
        &|part| note(part, false),
    );
    assert_eq!(noted.take(), ["sheet", "maps"]);

    // A trace that gives nothing while the job is still wanted is a failed part.
    let stopped = AtomicBool::new(true);
    work(
        &job(Asks::none().with(Asks::PATH)),
        &|| replaced.get(),
        &stopped,
        &|part| note(part, false),
    );
    assert_eq!(noted.take(), ["sheet", "failed"]);
}

/// A 2 by 2 stack whose cells are lit alike in both poses.
fn stack() -> PatternStack {
    let cell = PatternCell {
        state: CellState::Lit,
        zone: [0.0; 3],
        exit: None,
        path: None,
    };
    let pose = PatternPose {
        cells: vec![cell; 4],
    };
    PatternStack {
        grid: 2,
        region: vec![1; 4],
        poses: vec![pose.clone(), pose],
    }
}

#[test]
fn the_maps_of_a_page_change_their_colors_together() {
    on_ui_thread(|| {
        let bench = PathsBench::new();
        bench.show(2, false);
        let model = bench.ui.global::<PathsModel>();
        bench.quietly(|_| model.invoke_open_detail(0));
        let run = with_panel(|panel| panel.detail.run_id);
        let maps = MapPair::paint(&stack()).expect("the stack fits its grid");
        let normal = pixel(&maps.images(false)[0]);
        let high = pixel(&maps.images(true)[0]);
        assert_ne!(normal, high);
        land(&bench.ui, run, 1, Part::BaseMaps(maps.clone()));
        land(&bench.ui, run, 1, Part::Maps(maps));
        show_open(&bench.ui, false);
        let both = || {
            [
                pixel(&model.get_map_base_static()),
                pixel(&model.get_map_path_static()),
            ]
        };
        assert_eq!(both(), [normal; 2]);

        let fault = refuse_next_thread("paths-detail");
        show_open(&bench.ui, true);
        assert_eq!(both(), [high; 2]);
        show_open(&bench.ui, false);
        assert_eq!(both(), [normal; 2]);

        model.invoke_close_detail();
        show_open(&bench.ui, true);
        assert_eq!(both(), [normal; 2]);
        window_local::release_all();
        show_open(&bench.ui, true);
        assert_eq!(both(), [normal; 2]);
        assert!(!fault.reached());
        let _ = fault.withdraw();
    });
}
