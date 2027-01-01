//! Tests of the runs, the levels and what the open page does with them.

use super::*;
use crate::{
    PathsFigureGroup, PathsFigureRow, PathsModel, PathsSection, ViewportModel,
    bridge::render_thread::RenderContext,
    gui::model_sync::{push_rows, sync_rows},
    gui::editor::{
        compare::SideDesign,
        explore::{
            actions::{compare_sides, finished_is_news, store_result},
            apply::open_figures,
            current_sense,
            detail::{self, Selected},
            pictures::PictureLight,
            run::{Finished, Outcome},
            sense_run,
            shown::{RunRows, SenseRows, keep_inner},
            staged::PathsBench,
            state::{
                About, Asks, DetailCache, Landing, MapPair, Next, PageState, PanelState,
                SensedBase, Status, with_panel,
            },
            view::previewed_of,
        },
        stone_preview::PreviewStatus,
    },
};
use pleochroma::{
    color::metrics::{CellState, PatternCell, PatternPose, PatternStack},
    observation::{ObservationReason, ObservationStatus},
    optics::materials::GemMaterial,
    renderer::{PatternLayer, pattern_map_rgba},
};
use pleochroma_cut_core::explore::{ExploreResult, FinalistObservationBatch};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::{
    EditorSession, compare_view::origins::CURRENT_DESIGN_LABEL,
    explore_view::{
        RunProgress, selection_after_dismiss,
        text::{GONE_TEXT, RUN_FAILED_TEXT},
    },
    stone_preview::PreviewOwner,
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::{sync::Mutex, time::Duration};

/// A panel with a kept level (key 31), a measured rate and a run's base and light.
fn panel_after_a_run() -> PanelState {
    let ctx = Mutex::new(RenderContext::default());
    let mut panel = PanelState {
        rate: Some(5.0),
        run_base: Some(PathsBench::base()),
        run_light: Some(PictureLight::capture(&ctx)),
        ..PanelState::default()
    };
    let earlier = stored(31);
    panel.cache.insert(Arc::clone(&earlier));
    panel.levels.push(Level::new(earlier, "", origin()));
    panel
}

/// The end of a run whose base observation is `base`.
fn ended(base: ObservationStatus, stopped_early: bool) -> Outcome {
    let mut found = ExploreResult {
        stopped_early,
        ..result()
    };
    found.observations.base = base;
    Outcome::Finished(Box::new(Finished {
        result: found,
        material: GemMaterial::diamond(),
        elapsed: Duration::from_secs(2),
        gave_up: false,
        base: None,
    }))
}

/// The level, the rate and the cache are what they were.
fn assert_kept(panel: &PanelState) {
    assert!(!panel.busy());
    assert_eq!(panel.rate, Some(5.0));
    assert_eq!(panel.level().map(|level| level.run.key), Some(31));
    assert_eq!(panel.cache.get(31).map(|run| run.key), Some(31));
}

#[test]
fn each_end_of_a_run_lands_in_its_own_way() {
    const NO_HITS: &str = "Base observation unavailable (no samples hit the stone).";
    const UNSOLVED: &str = "The design does not solve yet, so it cannot be rated.";
    let about = origin();

    let mut panel = panel_after_a_run();
    let landing = panel.land(ended(ObservationStatus::Measured, false), &about);
    assert!(matches!(landing, Landing::Show(_)));
    assert!(panel.status.is_none());
    assert!(panel.run_light.is_some(), "the light is still there to store");
    assert_kept(&panel);

    let unmeasured = ObservationStatus::Unavailable(ObservationReason::NoHits);
    for (outcome, sentence) in [
        (ended(unmeasured, false), NO_HITS),
        (Outcome::PathGone, GONE_TEXT),
        (
            Outcome::Failed {
                problem: Some(UNSOLVED.to_owned()),
            },
            UNSOLVED,
        ),
        (Outcome::Failed { problem: None }, RUN_FAILED_TEXT),
    ] {
        let mut panel = panel_after_a_run();
        let landing = panel.land(outcome, &about);
        assert!(matches!(&landing, Landing::Problem(text) if text == sentence));
        assert_eq!(
            panel.status,
            Some(Status {
                text: sentence.to_owned(),
                about: About::Design(about.design.clone()),
            })
        );
        assert_eq!(panel.progress, RunProgress::default());
        assert!(panel.run_base.is_none() && panel.run_light.is_none());
        assert_kept(&panel);
    }

    let mut panel = PanelState::default();
    let mut outcome = ended(ObservationStatus::Measured, false);
    let base = PathsBench::base();
    if let Outcome::Finished(finished) = &mut outcome {
        finished.base = Some(base.clone());
    }
    let _ = panel.land(outcome, &about);
    assert!(
        panel
            .run_base
            .is_some_and(|held| Arc::ptr_eq(&held.sense, &base.sense))
    );
}

#[test]
fn a_cancel_before_the_base_is_no_problem() {
    let about = origin();
    let before = Some(Status {
        text: "t".to_owned(),
        about: About::Pictures,
    });

    let mut panel = panel_after_a_run();
    panel.status.clone_from(&before);
    let stopped = ObservationStatus::Cancelled(ObservationReason::CallerStopped);
    let landing = panel.land(ended(stopped, false), &about);
    assert!(matches!(landing, Landing::Cancelled));
    assert_eq!(panel.status, before);
    assert_eq!(panel.progress, RunProgress::default());
    assert!(panel.run_base.is_none());
    assert_kept(&panel);

    let unmeasured = ObservationStatus::Unavailable(ObservationReason::NoHits);
    let landing = panel.land(ended(unmeasured, false), &about);
    assert!(matches!(landing, Landing::Problem(_)));
    let landing = panel.land(ended(ObservationStatus::Measured, true), &about);
    assert!(matches!(landing, Landing::Show(_)));
}

/// One level with the paths 1 to 3 on the fresh design, on a panel with an open page.
fn open_panel(selected: i32) -> PanelState {
    let design = pleochroma_editor::EditorSession::fresh().design;
    let paths = (1..=3).map(|id| path(id, design.clone())).collect();
    let run = stored_run(
        1,
        "Standard",
        ExploreResult { paths, ..result() },
        Arc::new(design),
        Arc::new(GemMaterial::diamond()),
        None,
        None,
    );
    let mut level = Level::new(Arc::new(run), "", origin());
    level.selected = selected;
    PanelState {
        levels: vec![level],
        detail_open: true,
        ..PanelState::default()
    }
}

/// The answer of `page_follows` and whether the page is open afterwards.
fn follows(panel: &mut PanelState) -> (bool, bool) {
    let answer = panel.page_follows();
    (answer, panel.detail_open)
}

#[test]
fn the_page_follows_the_selection_or_closes() {
    let mut panel = open_panel(1);
    assert_eq!(follows(&mut panel), (true, true));

    panel.levels[0].selected = selection_after_dismiss(&[1, 2, 3], 1, 1);
    panel.levels[0].dismissed.insert(1);
    assert_eq!(follows(&mut panel), (true, true));
    assert_eq!(panel.levels[0].selected, 0);

    panel.levels[0].dismissed.extend([2, 3]);
    panel.levels[0].selected = -1;
    assert_eq!(follows(&mut panel), (false, false));

    assert_eq!(follows(&mut open_panel(-1)), (false, false));
    assert_eq!(follows(&mut open_panel(3)), (false, false));

    let mut closed = open_panel(0);
    closed.detail_open = false;
    assert_eq!(follows(&mut closed), (false, false));

    let mut empty = PanelState {
        detail_open: true,
        ..PanelState::default()
    };
    assert_eq!(follows(&mut empty), (false, false));
}

#[test]
fn a_card_is_previewed_only_while_it_holds_the_stone() {
    let design = EditorSession::fresh().design;
    let paths = (1..=3).map(|id| path(id, design.clone())).collect();
    let run = stored_run(
        5,
        "Standard",
        ExploreResult { paths, ..result() },
        Arc::new(design),
        Arc::new(GemMaterial::diamond()),
        None,
        None,
    );
    let owned = |run, id| PreviewOwner::Path {
        run,
        path: PathId(id),
    };
    let of = |current: Option<&(PreviewOwner, PreviewStatus)>, visible: &[usize]| {
        previewed_of(current, &run, visible)
    };
    let all = [0, 1, 2];
    let nothing = (-1, false);

    for (status, shown) in [
        (PreviewStatus::Shown, true),
        (PreviewStatus::OtherView, false),
        (PreviewStatus::Solving, false),
    ] {
        let current = (owned(run.id, 2), status);
        assert_eq!(of(Some(&current), &all), (1, shown));
    }
    let other_run = (owned(run.id + 1, 2), PreviewStatus::Shown);
    assert_eq!(of(Some(&other_run), &all), nothing);
    let trial = (PreviewOwner::Trial { number: 1 }, PreviewStatus::Shown);
    assert_eq!(of(Some(&trial), &all), nothing);
    let dismissed = (owned(run.id, 2), PreviewStatus::Shown);
    assert_eq!(of(Some(&dismissed), &[0, 2]), nothing);
    assert_eq!(of(None, &all), nothing);
}

#[test]
fn the_sections_start_open_and_the_tried_list_closed() {
    use PathsSection::{Figures, Maps, Regions, Sheet, Steps, Tried};
    let all = [Steps, Figures, Regions, Maps, Sheet, Tried];
    let open = |page: &PageState| all.map(|section| page.is_open(section));

    let mut page = PageState::default();
    assert_eq!(open(&page), [true, true, true, true, true, false]);
    assert_eq!(page.map_layer, 0);
    for (place, section) in all.into_iter().enumerate() {
        let before = open(&page);
        let mut expected = before;
        expected[place] = !expected[place];
        page.toggle(section);
        assert_eq!(open(&page), expected, "{section:?}");
        page.toggle(section);
        assert_eq!(open(&page), before, "{section:?}");
        page.set_open(section, true);
        let once = page;
        page.set_open(section, true);
        assert_eq!(page, once);
        assert!(page.is_open(section));
    }
}

#[test]
fn a_path_of_a_second_level_is_filed_against_the_open_design() {
    let level = |key: u64, brilliance: f32| {
        let mut measured = result();
        measured.base.figures.table_up.brilliance_pct = brilliance;
        let run = stored_run(
            key,
            "Standard",
            measured,
            Arc::new(EditorSession::fresh().design),
            Arc::new(GemMaterial::diamond()),
            None,
            None,
        );
        Level::new(Arc::new(run), "", origin())
    };
    let levels = [level(1, 70.0), level(2, 81.0)];
    let brilliance = |levels: &[_]| {
        open_figures(levels).map(|figures| figures.table_up.brilliance_pct)
    };

    assert_eq!(brilliance(&levels), Some(70.0));
    assert_eq!(brilliance(&levels[..1]), Some(70.0));
    assert_eq!(brilliance(&[]), None);
}

#[test]
fn compare_names_the_open_design_and_the_path() {
    let base = EditorSession::fresh().design;
    let mut moved = base.clone();
    moved.material.name = Some("Quartz".to_owned());
    let run = Arc::new(stored_run(
        2,
        "Standard",
        ExploreResult {
            paths: vec![path(1, moved)],
            ..result()
        },
        Arc::new(base),
        Arc::new(GemMaterial::diamond()),
        None,
        None,
    ));
    let selected = Selected {
        run,
        path_index: 0,
        card: 0,
        count: 1,
    };

    let [first, second] = compare_sides(&selected);

    assert!(matches!(first.design, SideDesign::Open));
    assert_eq!(first.label, CURRENT_DESIGN_LABEL);
    assert_eq!(first.label, "Current Design");
    assert_eq!(second.label, detail::title_of(&selected));
    let SideDesign::Fixed(design) = &second.design else {
        panic!("the path's side is a fixed design");
    };
    assert_eq!(design.material.name, Some("Quartz".to_owned()));
}

#[test]
fn an_edited_material_makes_the_result_stale() {
    let run = stored_run(
        1,
        "Standard",
        result(),
        Arc::new(EditorSession::fresh().design),
        Arc::new(GemMaterial::sapphire()),
        Some(4.0),
        None,
    );
    let sapphire = GemMaterial::sapphire();
    let banded = GemMaterial::sapphire().with_body_color_bands(&[[550.0, 60.0, 0.3]], 1.0);

    assert!(run.rates(&sapphire, Some(4.0)));
    assert!(!run.rates(&banded, Some(4.0)));
    assert!(!run.rates(&sapphire, Some(3.9)));
    assert!(!run.rates(&sapphire, None));
}

#[test]
fn a_stale_or_empty_stopped_result_does_not_tick_the_lesson() {
    let found = ExploreResult {
        paths: vec![path(1, EditorSession::fresh().design)],
        ..result()
    };
    let cut_short = ExploreResult {
        stopped_early: true,
        ..result()
    };

    assert!(finished_is_news(true, &found));
    assert!(!finished_is_news(false, &found));
    assert!(!finished_is_news(true, &cut_short));
    assert!(!finished_is_news(false, &cut_short));
}

#[test]
fn a_stopped_run_is_shown_and_not_kept() {
    let run = |key: u64, stopped_early: bool, batch: Option<FinalistObservationBatch>| {
        let mut measured = ExploreResult {
            stopped_early,
            ..result()
        };
        measured.observations.finalist_batches.extend(batch);
        Arc::new(stored_run(
            key,
            "Standard",
            measured,
            Arc::new(EditorSession::fresh().design),
            Arc::new(GemMaterial::diamond()),
            None,
            None,
        ))
    };
    let partial = FinalistObservationBatch {
        step: 1,
        scored_on: ScoredOn::ThisComputer,
        statuses: vec![
            ObservationStatus::Measured,
            ObservationStatus::Cancelled(ObservationReason::CallerStopped),
        ],
    };
    let mut panel = PanelState::default();
    let complete = run(7, false, None);
    let kept = |panel: &PanelState, run: &Arc<StoredRun>| {
        panel.cache.get(7).is_some_and(|held| Arc::ptr_eq(&held, run))
    };

    panel.keep_run(&complete);
    assert!(kept(&panel, &complete));
    panel.keep_run(&run(7, true, None));
    assert!(kept(&panel, &complete));
    panel.keep_run(&run(7, false, Some(partial)));
    assert!(kept(&panel, &complete));
    let second = run(7, false, None);
    panel.keep_run(&second);
    assert!(kept(&panel, &second));
    panel.keep_run(&run(8, true, None));
    assert!(panel.cache.get(8).is_none());
}

/// A level with the paths 1 to 3 on the fresh design.
fn three_paths() -> Level {
    let design = EditorSession::fresh().design;
    let paths = (1..=3).map(|id| path(id, design.clone())).collect();
    let run = stored_run(
        1,
        "Standard",
        ExploreResult { paths, ..result() },
        Arc::new(design),
        Arc::new(GemMaterial::diamond()),
        None,
        None,
    );
    Level::new(Arc::new(run), "", origin())
}

#[test]
fn the_rows_of_a_run_are_built_once() {
    let level = three_paths();
    let first = RunRows::of(None, &level, "Your design now");
    let cards = first.cards.clone();
    let held = RunRows::of(Some(first), &level, "Your design now");
    assert!(held.cards == cards, "the same models");
    let retitled = RunRows::of(Some(held), &level, "Your design at the run");
    assert_eq!(retitled.tile.title.as_str(), "Your design at the run");
    let cards = retitled.cards.clone();
    let rebuilt = RunRows::of(Some(retitled), &three_paths(), "Your design at the run");
    assert!(rebuilt.cards != cards, "another run has its own models");

    let sense = PathsBench::sense();
    let first = SenseRows::of(None, &sense);
    let chips = first.tile.chips.clone();
    let held = SenseRows::of(Some(first), &sense);
    assert_eq!(held.tile.chips, chips);
    let rebuilt = SenseRows::of(Some(held), &PathsBench::sense());
    assert_ne!(rebuilt.tile.chips, chips);
}

/// A figure group whose rows carry the path texts of `paths`.
fn figure_group_of(paths: [&str; 2]) -> PathsFigureGroup {
    let rows: Vec<PathsFigureRow> = paths
        .iter()
        .map(|path| PathsFigureRow {
            path: (*path).into(),
            ..PathsFigureRow::default()
        })
        .collect();
    PathsFigureGroup {
        rows: ModelRc::new(VecModel::from(rows)),
        ..PathsFigureGroup::default()
    }
}

#[test]
fn a_dismissed_card_leaves_the_others_untouched() {
    let rows = RunRows::of(None, &three_paths(), "Your design now").cards;
    let shown = ModelRc::new(VecModel::from(rows.clone()));
    let sync = |cards| sync_rows(&shown, cards, |card| card.id, |_| panic!("another model"));
    let two = sync(vec![rows[0].clone(), rows[2].clone()]);
    assert_eq!((two.removed, two.inserted, two.written), (1, 0, 0));
    let three = sync(rows.clone());
    assert_eq!((three.removed, three.inserted, three.written), (0, 1, 0));
    let same = sync(rows);
    assert_eq!((same.removed, same.inserted, same.written), (0, 0, 0));
    assert!(!two.refilled && !three.refilled && !same.refilled);

    let groups = ModelRc::new(VecModel::from(vec![
        figure_group_of(["a", "b"]),
        figure_group_of(["c", "d"]),
    ]));
    let kept = groups.row_data(0).expect("a group").rows;
    for second in ["e", "e"] {
        let mut next = vec![
            figure_group_of(["a", "b"]),
            figure_group_of(["c", second]),
        ];
        keep_inner(&groups, &mut next, |group| &mut group.rows);
        let sync = push_rows(&groups, next, |_| panic!("another model"));
        assert_eq!(sync.written, 0, "the inner list was changed in its place");
    }
    assert_eq!(groups.row_data(0).expect("a group").rows, kept);
    let rows = groups.row_data(1).expect("a group").rows;
    assert_eq!(rows.row_data(1).expect("a row").path.as_str(), "e");
}

#[test]
fn two_runs_of_one_request_are_two_runs() {
    let first = stored(7);
    let second = stored(7);
    assert_ne!(first.id, second.id);
    let mut cache = DetailCache::for_run(first.id);
    assert!(!cache.lose(second.id, 1, Asks::none().with(Asks::PATH), "why"));
    cache.arrived(1, Asks::PATH);
    assert_eq!(
        DetailCache::for_run(second.id).next(1, false),
        Next::Ask(Asks::none().with(Asks::PATH).with(Asks::BASE_MAPS))
    );
}

/// A 2 by 2 stack whose cells are lit alike in both poses.
fn lit_stack(region: usize) -> PatternStack {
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
        region: vec![1; region],
        poses: vec![pose.clone(), pose],
    }
}

#[test]
fn both_palettes_come_from_one_stack() {
    let stack = lit_stack(4);
    let pair = MapPair::paint(&stack).expect("the stack fits its grid");
    let layers = [PatternLayer::StaticWhenRocked, PatternLayer::ViewerReflection];
    for high_contrast in [false, true] {
        let images = pair.images(high_contrast);
        for (image, layer) in images.iter().zip(layers) {
            let buffer = image.to_rgba8().expect("a map");
            assert_eq!((buffer.width(), buffer.height()), (256, 256));
            let expected = pattern_map_rgba(&stack, layer, 256, high_contrast);
            assert!(buffer.as_bytes() == expected.as_slice(), "{high_contrast}");
        }
    }
    let static_map = |high_contrast| {
        let image = pair.images(high_contrast)[0].to_rgba8().expect("a map");
        image.as_bytes().to_vec()
    };
    assert!(static_map(false) != static_map(true));
    assert!(MapPair::paint(&lit_stack(3)).is_none());
}

#[test]
fn the_card_gets_the_measured_name() {
    on_ui_thread(|| {
        let bench = PathsBench::new();
        let generation = bench.state.borrow().current_generation();
        let sense = PathsBench::sense();
        let base = SensedBase {
            sense: Arc::clone(&sense),
            stone: "aa:bb:Spinel".to_owned(),
        };
        let model = bench.ui.global::<ViewportModel>();

        sense_run::store(&bench.ui, generation, base.clone());
        assert_eq!(model.get_center_stone().as_str(), "aa:bb:Spinel");
        assert_eq!(
            model.get_center_reflection_pct().to_bits(),
            sense.inputs.figures.pattern.center.observer_pct.to_bits()
        );
        assert!(current_sense().is_some_and(|held| Arc::ptr_eq(&held, &sense)));
        // Kept for another generation than the open design's: not the open design's look.
        sense_run::store(&bench.ui, generation + 1, base);
        assert!(current_sense().is_none());

        sense_run::drop_sense(&bench.ui);
        assert_eq!(model.get_center_stone().as_str(), "");
        assert_eq!(
            model.get_center_reflection_pct().to_bits(),
            (-1.0_f32).to_bits()
        );
    });
}

#[test]
fn the_run_shares_the_windows_catalog() {
    on_ui_thread(|| {
        let bench = PathsBench::new();
        let list = |materials| {
            RenderContext::lock(&bench.render_ctx).custom_materials = Arc::new(materials);
        };
        list(vec![GemMaterial::sapphire()]);
        let deps = crate::gui::editor::explore::deps().expect("the panel is wired");
        let (first, again) = (deps.custom_materials(), deps.custom_materials());
        let window = RenderContext::custom_catalog(&bench.render_ctx);
        assert!(Arc::ptr_eq(&first, &window) && Arc::ptr_eq(&again, &window));
        list(Vec::new());
        assert!(deps.custom_materials().is_empty());
        assert_eq!(first.len(), 1, "the first list keeps the old materials");
    });
}

#[test]
fn a_further_result_that_lands_closes_the_page_of_the_level_before() {
    on_ui_thread(|| {
        let bench = PathsBench::new();
        bench.show(2, false);
        let model = bench.ui.global::<PathsModel>();
        bench.quietly(|_| model.invoke_open_detail(0));

        let run = with_panel(|panel| Arc::clone(&panel.level().expect("a level").run));
        let first = run.result.paths[0].clone();
        let form = form_from_values(&defaults()).expect("the defaults read");
        let pending = PendingRun {
            design: Arc::new(first.design.clone()),
            gem: Arc::new(GemMaterial::diamond()),
            specific_gravity: None,
            config: form.config(),
            options: form.options(),
            size_label: form.size.label(),
            origin: with_panel(|panel| panel.level().expect("a level").origin.clone()),
            from_title: "Culet facets".to_owned(),
            first_level: false,
            further_from: Some(Box::new(first.clone())),
        };
        let further = ExploreResult {
            paths: vec![path(1, first.design)],
            ..result()
        };
        bench.quietly(|ui| store_result(ui, &pending, further, GemMaterial::diamond(), 1.0));

        assert_eq!(with_panel(|panel| panel.levels.len()), 2);
        assert_eq!(model.get_cards().row_count(), 1);
        assert_eq!(model.get_selected(), -1);
        assert!(!model.get_detail_open());
        assert!(!with_panel(|panel| panel.detail_open));

        bench.quietly(|_| model.invoke_select(0));
        assert_eq!(model.get_selected(), 0);
        assert!(!model.get_detail_open());
        assert!(!with_panel(|panel| panel.detail_open));
    });
}
