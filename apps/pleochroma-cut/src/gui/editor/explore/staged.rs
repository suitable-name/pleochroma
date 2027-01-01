//! Staged results for the unit tests and the UI harness: a result with paths and levels without
//! a run, which would take minutes.

use super::{
    actions, deps,
    pictures::PictureLight,
    state::{DetailCache, Level, StoredRun, next_run_id, with_panel},
    view,
};
use crate::MainWindow;
use pleochroma::{
    color::metrics::{PatternFigures, TiltMeans, TiltWindow},
    optics::materials::GemMaterial,
};
use pleochroma_cut_core::{
    CutMeets, Design,
    explore::{
        BaseSummary, EXPLORE_MODEL_VERSION, ExploreResult, Gated, GirdleState, MoveFamily,
        MoveParams, Path, PathFigures, PathId, ScoredOn, ShapeFigures, TableUpFigures,
        TriedSummary, WeaknessKind,
    },
};
use pleochroma_editor::{
    explore_view::text::family_title, material_lookup::design_stone_material,
};
use std::sync::{Arc, Mutex};

/// Figures of some stone; the numbers mean nothing.
pub(super) fn figures() -> PathFigures {
    PathFigures {
        table_up: TableUpFigures {
            brilliance_pct: 80.0,
            fire_index: 1.0,
            scintillation_pct: 50.0,
            windowing_pct: 5.0,
            extinction_pct: 5.0,
            doubling_arcmin: 0.0,
            aset: None,
            fire_and_scintillation_measured: true,
            measured: true,
        },
        pattern: PatternFigures::default(),
        pattern_second_grid: PatternFigures::default(),
        dark_pocket_pct: 0.0,
        small_tilt_windowing_pct: None,
        tilt: TiltWindow {
            max_tilt_deg: 30,
            axes: Vec::new(),
        },
        tilt_means: TiltMeans {
            brilliance: 70.0,
            windowing: 10.0,
            extinction: 10.0,
        },
        tilt_rating_range_deg: 30,
        shape: ShapeFigures {
            volumetric_yield: None,
            carat_weight: None,
            depth_pct: None,
            table_width_pct: None,
            crown_height_pct: None,
            pavilion_depth_pct: None,
            girdle_thickness_pct: None,
            facet_count: 40,
            tier_count: 8,
            smallest_facet_area_w2: None,
            smallest_facet_mm: None,
        },
    }
}

/// A result without paths.
pub(super) fn result() -> ExploreResult {
    ExploreResult {
        observations: pleochroma_cut_core::explore::ExploreObservations {
            base: pleochroma::observation::ObservationStatus::Measured,
            finalist_batches: Vec::new(),
        },
        base: BaseSummary {
            figures: figures(),
            floating: Vec::new(),
            girdle: GirdleState::None,
            tier_count: 8,
            facet_count: 40,
        },
        weaknesses: Vec::new(),
        paths: Vec::new(),
        tried: TriedSummary::default(),
        stopped_early: false,
        model_version: EXPLORE_MODEL_VERSION,
        tilt_rating_range_deg: 30,
        scored_on: ScoredOn::ThisComputer,
    }
}

/// The path `id` that ends in `design`.
pub(super) fn path(id: u32, design: Design) -> Path {
    let params = MoveParams::new(MoveFamily::Culet);
    Path {
        id: PathId(id),
        parent: None,
        family: MoveFamily::Culet,
        chain: vec![params.clone()],
        steps: Vec::new(),
        params,
        design,
        addresses: WeaknessKind::DarkPocket,
        figures: figures(),
        base_figures: figures(),
        gated: Gated {
            meets: CutMeets {
                tiers: Vec::new(),
                size: 1.0,
                place: Vec::new(),
            },
            floating: Vec::new(),
            girdle: GirdleState::Level,
            table_set_by_size: false,
            outline_changed: false,
            snapped: Vec::new(),
            shape: figures().shape,
            planes_hash: 0,
        },
        utility: 0.5,
        costs: Vec::new(),
    }
}

/// A stored run; every field of a run is filled here.
pub(super) fn stored_run(
    key: u64,
    size_label: &'static str,
    result: ExploreResult,
    design: Arc<Design>,
    material: Arc<GemMaterial>,
    specific_gravity: Option<f64>,
    light: Option<PictureLight>,
) -> StoredRun {
    StoredRun {
        id: next_run_id(),
        key,
        result: Arc::new(result),
        design,
        gem: Arc::clone(&material),
        material,
        specific_gravity,
        size_label,
        light: Mutex::new(light),
    }
}

/// Path `number` of a staged run on `design`: the first pavilion tier is steeper by half a
/// degree per number, and the brilliance figures are `base`'s raised by the number.
fn staged_path(number: u32, design: &Design, base: &PathFigures) -> Path {
    let mut design = design.clone();
    if let Some(tier) = design.tiers.iter_mut().find(|tier| tier.angle_deg < 0.0) {
        tier.angle_deg = f64::from(number).mul_add(-0.5, tier.angle_deg);
    }
    let raise = f32::from(u16::try_from(number).unwrap_or(u16::MAX));
    let mut staged = path(number, design);
    staged.base_figures = base.clone();
    staged.figures = base.clone();
    staged.figures.table_up.brilliance_pct += raise;
    staged.figures.tilt_means.brilliance += raise;
    staged
}

/// The run `key` on `design` with the paths 1 to `paths`, rated against `base`.
fn staged_run(
    key: u64,
    design: Arc<Design>,
    material: Arc<GemMaterial>,
    base: &PathFigures,
    paths: u32,
    specific_gravity: Option<f64>,
) -> StoredRun {
    let mut staged = result();
    staged.base.figures = base.clone();
    staged.paths = (1..=paths)
        .map(|number| staged_path(number, &design, base))
        .collect();
    stored_run(
        key,
        "Standard",
        staged,
        design,
        material,
        specific_gravity,
        None,
    )
}

/// Shows a staged result of `paths` paths on the open design, with `further` a second level that
/// goes on from path 1. `false`, with nothing changed, when the open design cannot carry one.
pub(in crate::gui) fn show(ui: &MainWindow, paths: u32, further: bool) -> bool {
    let Some(deps) = deps() else {
        return false;
    };
    let (Some((design, _)), Some(origin)) = (deps.open_design(), deps.origin()) else {
        return false;
    };
    if !design.tiers.iter().any(|tier| tier.angle_deg < 0.0) {
        return false;
    }
    let Ok(stone) = design_stone_material(&design, &deps.custom_materials()) else {
        return false;
    };
    let material = Arc::new(stone.rendered(0.0));
    let gravity = deps.gravity_of(&design);
    let first = staged_run(
        1,
        Arc::new(design),
        Arc::clone(&material),
        &figures(),
        paths,
        gravity,
    );
    let second = first
        .result
        .paths
        .first()
        .filter(|_| further)
        .map(|from| {
            staged_run(
                2,
                Arc::new(from.design.clone()),
                Arc::clone(&material),
                &from.figures,
                paths,
                gravity,
            )
        });
    with_panel(|panel| {
        panel.levels = vec![Level::new(Arc::new(first), "", origin.clone())];
        if let Some(second) = second {
            panel.levels.push(Level::new(
                Arc::new(second),
                family_title(MoveFamily::Culet),
                origin,
            ));
        }
        panel.reset_detail(DetailCache::default());
        panel.detail_open = false;
    });
    actions::start_pictures(ui);
    view::push_all(ui);
    true
}

/// Fills the shown result up to `count` paths by repeating its first path under new ids, and
/// shows it. A Quick run of a built-in template may keep one path only, and the list's own
/// behavior needs several; for the UI harness. `false` when no shown result has a path.
#[cfg(feature = "ui-harness")]
pub(in crate::gui) fn harness_repeat_paths(ui: &MainWindow, count: usize) -> bool {
    let grown = with_panel(|panel| {
        let Some(level) = panel.level_mut() else {
            return false;
        };
        let mut result = (*level.run.result).clone();
        let Some(first) = result.paths.first().cloned() else {
            return false;
        };
        let mut next = result.paths.iter().map(|path| path.id.0).max().unwrap_or(0);
        while result.paths.len() < count {
            next += 1;
            let mut copy = first.clone();
            copy.id = PathId(next);
            result.paths.push(copy);
        }
        let mut grown = stored_run(
            level.run.key,
            level.run.size_label,
            result,
            Arc::clone(&level.run.design),
            Arc::clone(&level.run.material),
            level.run.specific_gravity,
            level.run.picture_light(),
        );
        grown.gem = Arc::clone(&level.run.gem);
        level.run = Arc::new(grown);
        true
    });
    if grown {
        actions::start_pictures(ui);
        view::push_all(ui);
    }
    grown
}

#[cfg(test)]
pub(super) use bench::PathsBench;

#[cfg(test)]
mod bench {
    use super::{
        super::{state::PendingRun, view::read_form},
        show,
    };
    use crate::{
        MainWindow, PathsModel,
        bridge::render_thread::RenderContext,
        gui::{
            editor::{state::EditorState, variants::VariantsHandle},
            solid_preview::preview_state::{NullSink, SolidLastSolved, SolidPreviewState},
        },
        harness_support::refuse_next_thread,
    };
    use pleochroma::optics::materials::GemMaterial;
    use pleochroma_cut_core::{
        ConstraintTier, Design, History, PreformSpec, ScheduleMeta,
        explore::{SenseResult, sense_design_observed},
    };
    use pleochroma_editor::{
        EditorSession, explore_view::form_from_values, material_lookup::design_stone_material,
    };
    use slint::ComponentHandle;
    use std::{
        cell::RefCell,
        rc::Rc,
        sync::{Arc, Mutex},
    };

    /// A main window with the Paths panel wired, over the standard round brilliant.
    pub(in super::super) struct PathsBench {
        pub ui: MainWindow,
        pub state: Rc<RefCell<EditorState>>,
        pub render_ctx: Arc<Mutex<RenderContext>>,
    }

    impl PathsBench {
        /// The window over the standard round brilliant in diamond.
        pub(in super::super) fn new() -> Self {
            let state = Rc::new(RefCell::new(EditorState::fresh_from_session(
                EditorSession::with_history(Self::brilliant(), History::new()),
            )));
            let ui = MainWindow::new().expect("the main window builds");
            let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
            let preview_state = SolidPreviewState::new(Arc::new(NullSink));
            let solid_last_solved = SolidLastSolved::default();
            crate::gui::editor::stone_preview::setup_stone_preview(
                &ui,
                &state,
                &render_ctx,
                &preview_state,
                &solid_last_solved,
            );
            super::super::setup_explore(
                &ui,
                &state,
                &render_ctx,
                &preview_state,
                &solid_last_solved,
                &VariantsHandle::default(),
            );
            Self {
                ui,
                state,
                render_ctx,
            }
        }

        /// [`show`] without a trace: the starts of the picture and the page worker are refused.
        pub(in super::super) fn show(&self, paths: u32, further: bool) {
            assert!(self.quietly(|ui| show(ui, paths, further)));
        }

        /// What `start_run` would file now: a first run of the open design with the form of
        /// the main window.
        pub(in super::super) fn pending(&self) -> PendingRun {
            let deps = super::super::deps().expect("the bench has wired the panel");
            let form = form_from_values(&read_form(&self.ui.global::<PathsModel>()))
                .expect("the bench's form reads");
            let (design, _) = deps.open_design().expect("the editor state is free");
            let origin = deps.origin().expect("the editor state is free");
            let stone = design_stone_material(&design, &deps.custom_materials())
                .expect("the bench's material resolves");
            PendingRun {
                specific_gravity: deps.gravity_of(&design),
                design: Arc::new(design),
                gem: Arc::new(stone.rendered(0.0)),
                config: form.config(),
                options: form.options(),
                size_label: form.size.label(),
                origin,
                from_title: String::new(),
                first_level: true,
                further_from: None,
            }
        }

        /// The message the main window shows, empty when none has come since the last call.
        pub(in super::super) fn said(&self) -> String {
            if !self.ui.get_toast_visible() {
                return String::new();
            }
            self.ui.set_toast_visible(false);
            self.ui.get_toast_message().to_string()
        }

        /// A look at the bench's own design, for the tests that need one.
        pub(in super::super) fn sense() -> Arc<SenseResult> {
            let design = Self::brilliant();
            let sense = sense_design_observed(
                &design,
                &GemMaterial::diamond(),
                None,
                30,
                None,
                &|| false,
            )
            .expect("the standard round brilliant can be rated");
            Arc::new(sense)
        }

        /// [`Self::sense`] as the panel keeps it, with no stone name.
        pub(in super::super) fn base() -> super::super::state::SensedBase {
            super::super::state::SensedBase {
                sense: Self::sense(),
                stone: String::new(),
            }
        }

        /// The standard round brilliant in diamond.
        fn brilliant() -> Design {
            let mut design = Design::new(
                PreformSpec::block(2.0, 1.0, 2.0),
                ScheduleMeta::standard_round_brilliant(),
                ConstraintTier::standard_round_brilliant(),
            );
            design.material.name = Some("Diamond".to_owned());
            design
        }

        /// Runs `act` with the next starts of "paths-pictures" and "paths-detail" refused.
        pub(in super::super) fn quietly<R>(&self, act: impl FnOnce(&MainWindow) -> R) -> R {
            let no_pictures = refuse_next_thread("paths-pictures");
            let no_detail = refuse_next_thread("paths-detail");
            let answer = act(&self.ui);
            let _ = no_pictures.withdraw();
            let _ = no_detail.withdraw();
            answer
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{super::pictures::PictureLight, PathsBench, show};
    use crate::{PathsModel, gui::editor::explore::state::with_panel};
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::{ComponentHandle, Model};
    use std::sync::Arc;

    #[test]
    fn a_staged_result_has_the_levels_and_paths_asked_for() {
        on_ui_thread(|| {
            let bench = PathsBench::new();
            let model = bench.ui.global::<PathsModel>();
            bench.show(2, false);
            assert_eq!(model.get_cards().row_count(), 2);
            // The pictures were started under the light of the bench's own render context.
            let light = PictureLight::capture(&bench.render_ctx);
            assert!(with_panel(|panel| {
                let made = panel.levels[0].run.picture_light();
                made.is_some_and(|made| made.same_as(&light))
            }));
            assert!(!model.get_detail_open());
            with_panel(|panel| {
                assert_eq!(panel.levels.len(), 1);
                assert!(!panel.detail_open);
                let second = &panel.levels[0].run.result.paths[1];
                let main = second
                    .design
                    .tiers
                    .iter()
                    .find(|tier| tier.name == "Pavilion Main")
                    .expect("the pavilion main tier");
                assert!((main.angle_deg + 42.0).abs() < 1e-9, "{}", main.angle_deg);
                assert!((second.figures.table_up.brilliance_pct - 82.0).abs() < 1e-6);
                assert!((second.figures.tilt_means.brilliance - 72.0).abs() < 1e-6);
            });

            assert_eq!(Arc::strong_count(&PathsBench::sense()), 1);

            bench.show(3, true);
            assert_eq!(model.get_cards().row_count(), 3);
            with_panel(|panel| {
                assert_eq!(panel.levels.len(), 2);
                let from = &panel.levels[0].run.result.paths[0];
                let run = &panel.levels[1].run;
                assert_eq!(run.key, 2);
                assert_eq!(*run.design, from.design);
                let base = &run.result.base.figures;
                assert!((base.table_up.brilliance_pct - 81.0).abs() < 1e-6);
                assert!((base.tilt_means.brilliance - 71.0).abs() < 1e-6);
                let first = &run.result.paths[0].figures;
                assert!((first.table_up.brilliance_pct - 82.0).abs() < 1e-6);
                assert!((first.tilt_means.brilliance - 72.0).abs() < 1e-6);
            });

            bench.state.borrow_mut().session.design.tiers.clear();
            assert!(!bench.quietly(|ui| show(ui, 2, false)));
            assert_eq!(with_panel(|panel| panel.levels.len()), 2);
        });
    }
}
