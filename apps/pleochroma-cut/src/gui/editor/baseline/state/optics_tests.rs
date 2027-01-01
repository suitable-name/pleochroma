//! The strip's figures against measurements prepared here, under each optical input on its own:
//! the schedule's refractive index of an unnamed design, a custom material edited in place,
//! the Crystal Axis and the stone effects.

use super::*;
use crate::gui::editor::material_lookup::StoneMaterial;
use pleochroma::optics::{dispersion::DispersionModel, materials::GemMaterial};
use pleochroma_cut_core::{
    ConstraintTier, EdgeAbrasionEffects, PreformSpec, ScheduleMeta, StoneRenderEffects,
};
use pleochroma_editor::{
    baseline_view::book::DEBOUNCE_MS,
    material_lookup::{EditorMaterialLookup, resolve_stone_material},
    sweep::{ScoreOutcome, SweepOptions, score_design},
};
use pleochroma_vault::db::sqlite::{CustomMaterialParams, Database};
use std::sync::atomic::AtomicBool;

pub(super) const NAME: &str = "My Quartz";

/// The render-side custom material, as the window hands it to the scoring.
pub(super) fn gem(index: f32) -> GemMaterial {
    GemMaterial::new_custom_with_dispersion(
        NAME,
        DispersionModel::Cauchy {
            a: index,
            b: 0.0,
            c: 0.0,
        },
        0.0,
        [0.0; 3],
    )
}

/// Saves (or edits in place) the library row of the custom material.
fn save_row(db: &Arc<Mutex<Database>>, refractive_index: f32) {
    db.lock()
        .expect("the vault is free")
        .save_custom_material(&CustomMaterialParams {
            name: NAME,
            refractive_index,
            dispersion: 0.013,
            birefringence: 0.0,
            absorption_rgb: [0.0; 3],
            crystal_system: None,
            optical_character: None,
            biaxial_delta_beta_alpha: None,
            per_axis_dispersion_json: None,
            specific_gravity: None,
            color_recipe_json: None,
            dispersion_model_json: None,
            absorption_bands_json: None,
            c_axis_tilt_deg: None,
            c_axis_azimuth_deg: None,
            c_axis_second_azimuth_deg: None,
            inclusion_families_json: None,
            structure_json: None,
            gem_data_json: None,
        })
        .expect("the material saves");
}

pub(super) fn brilliant(refractive_index: f64) -> Design {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.meta.refractive_index = refractive_index;
    design.ensure_tier_ids();
    design
}

/// The figures of `design` measured here, under its own selection and index, with `custom` as
/// the custom materials.
pub(super) fn measured(design: &Design, now: &Design, custom: &[GemMaterial]) -> RowMetrics {
    let material: StoneMaterial = resolve_stone_material(
        &now.material,
        now.meta.refractive_index,
        &EditorMaterialLookup::new(custom),
    )
    .expect("the material resolves");
    let options = SweepOptions {
        tilt_average: false,
        workers: 1,
    };
    let outcome = score_design(design, None, &material, &options, &AtomicBool::new(false))
        .expect("not cancelled");
    match outcome {
        ScoreOutcome::Scored(scored) => scored.metrics,
        ScoreOutcome::NoStone(reason) => panic!("the design scores: {reason}"),
    }
}

/// A strip with a Baseline, a library with the custom material and its render copy.
pub(super) struct Strip {
    pub(super) hub: Hub,
    db: Arc<Mutex<Database>>,
    pub(super) render: Arc<Mutex<RenderContext>>,
    baseline: Design,
    pub(super) generation: u64,
}

impl Strip {
    pub(super) fn new() -> Self {
        let db = Database::new(Some(":memory:")).expect("an in-memory library");
        let db = Arc::new(Mutex::new(db));
        save_row(&db, 1.54);
        let render = Arc::new(Mutex::new(RenderContext::default()));
        RenderContext::lock(&render).custom_materials = Arc::new(vec![gem(1.54)]);
        let mut hub = Hub {
            catalogue: Catalogue::new(&db),
            render_ctx: Some(Arc::clone(&render)),
            ..Hub::default()
        };
        let at = Instant::now();
        let baseline = brilliant(1.54);
        let epoch = install_baseline(DesignSnapshot {
            design: baseline.clone(),
            solved: Some(baseline.solve().expect("every tier is pinned")),
            label: "Start".to_owned(),
            origin: SnapshotOrigin::Taken,
        });
        hub.baseline_installed(epoch, Origin::Set, None, &baseline, at);
        Self {
            hub,
            db,
            render,
            baseline,
            generation: 0,
        }
    }

    /// A solve of `design` arrives.
    pub(super) fn feed(&mut self, design: &Design) {
        self.generation += 1;
        let solved = design.solve().expect("every tier is pinned");
        self.hub
            .feed(&Arc::new(design.clone()), &solved, self.generation, Instant::now());
    }

    /// Runs the jobs the strip starts after the debounce, if it starts any.
    pub(super) fn settle(&mut self) -> bool {
        let at = Instant::now() + Duration::from_millis(DEBOUNCE_MS);
        let mut ran = false;
        // At most one job for the Baseline and one for the design.
        for _ in 0..2 {
            self.hub.advance(at, self.generation, false);
            self.hub.start_next(at);
            let Some(run) = self.hub.run.as_mut() else {
                break;
            };
            run.handle.wait();
            self.hub.poll_run(at);
            ran = true;
        }
        ran
    }

    pub(super) fn design_figures(&self) -> RowMetrics {
        let (_, metrics) = self
            .hub
            .book
            .design_figures(self.generation)
            .expect("the design was scored");
        metrics.expect("it gives a stone")
    }

    fn baseline_scored(&self) -> RowMetrics {
        let (_, metrics) = self.hub.book.baseline_figures().expect("scored");
        metrics.expect("it gives a stone")
    }

    /// The strip's view now.
    fn view(&mut self) -> View {
        self.hub.view(Instant::now(), true)
    }

    /// Both sides read what was measured here for `now`, and the card compares them.
    pub(super) fn assert_reads(&mut self, now: &Design, custom: &[GemMaterial], case: &str) {
        assert_eq!(
            self.design_figures(),
            measured(now, now, custom),
            "{case}: design"
        );
        assert_eq!(
            self.baseline_scored(),
            measured(&self.baseline, now, custom),
            "{case}: Baseline"
        );
        let cells = self.view().cells;
        assert!(
            cells.iter().any(|cell| !cell.delta.is_empty()),
            "{case}: the card compares"
        );
    }
}

/// An unnamed design is scored at the schedule's index; changing it re-scores the Baseline too.
/// The old strip compared the material selection alone, which the index does not change, so the
/// Baseline kept the figures of the index before.
#[test]
fn a_changed_refractive_index_of_an_unnamed_design_rescores_the_baseline() {
    let mut strip = Strip::new();
    let low = brilliant(1.54);
    strip.feed(&low);
    assert!(strip.settle());
    strip.assert_reads(&low, &[], "index 1.54");
    let before = strip.design_figures();

    let high = brilliant(1.76);
    strip.feed(&high);
    assert!(strip.settle());
    strip.assert_reads(&high, &[], "index 1.76");
    assert_ne!(strip.design_figures(), before, "control: the index counts");
    assert_eq!(
        strip.view().note,
        "Baseline re-scored for the design's refractive index."
    );
}

/// A custom material edited in place keeps its name: both sides are measured again under the
/// edited optics, with no new solve. The old strip kept both, under the same selection.
#[test]
fn a_custom_material_edited_in_place_is_measured_again() {
    let mut strip = Strip::new();
    let mut design = brilliant(1.54);
    design.material.name = Some(NAME.to_owned());
    strip.feed(&design);
    assert!(strip.settle());
    strip.assert_reads(&design, &[gem(1.54)], "before the edit");
    let before = (strip.design_figures(), strip.baseline_scored());

    save_row(&strip.db, 1.76);
    RenderContext::lock(&strip.render).custom_materials = Arc::new(vec![gem(1.76)]);
    assert!(strip.settle(), "the edit starts a job");
    strip.assert_reads(&design, &[gem(1.76)], "after the edit");
    assert_ne!(strip.design_figures(), before.0);
    assert_ne!(strip.baseline_scored(), before.1);
    assert!(!strip.settle(), "control: once is enough");
}

/// Set as Baseline on the open design takes the design's figures over only while they are those
/// of the optics now: after a library edit it waits for the new measurement.
#[test]
fn set_baseline_does_not_take_over_figures_of_the_optics_before() {
    let mut strip = Strip::new();
    let mut design = brilliant(1.54);
    design.material.name = Some(NAME.to_owned());
    strip.feed(&design);
    assert!(strip.settle());
    let old = strip.design_figures();
    let set = |strip: &mut Strip| {
        let epoch = install_baseline(DesignSnapshot {
            design: design.clone(),
            solved: Some(design.solve().expect("every tier is pinned")),
            label: "Set".to_owned(),
            origin: SnapshotOrigin::Taken,
        });
        strip
            .hub
            .baseline_installed(epoch, Origin::Set, None, &design, Instant::now());
        strip.baseline = design.clone();
    };
    set(&mut strip);
    assert_eq!(strip.baseline_scored(), old, "control: taken over at once");

    save_row(&strip.db, 1.76);
    RenderContext::lock(&strip.render).custom_materials = Arc::new(vec![gem(1.76)]);
    set(&mut strip);
    assert!(
        strip.hub.book.baseline_figures().is_none(),
        "not the old optics'"
    );
    assert!(strip.settle());
    strip.assert_reads(&design, &[gem(1.76)], "after the edit");
}

/// The design is measured in its own Crystal Axis and the Baseline in its own; effects the
/// figures ignore (manual, "What the Figures Ignore") leave them as the clear stone's while the
/// key they are filed under names them.
#[test]
fn the_axis_is_measured_as_recorded_and_effects_leave_the_figures() {
    let mut strip = Strip::new();
    let mut plain = brilliant(1.54);
    plain.material.name = Some("Rutile".to_owned());
    let mut turned = plain.clone();
    turned.render_effects = StoneRenderEffects {
        c_axis_override_enabled: true,
        c_axis_tilt_deg: 90.0,
        ..StoneRenderEffects::default()
    };
    strip.feed(&turned);
    assert!(strip.settle());
    strip.assert_reads(&turned, &[], "turned axis");
    assert_ne!(
        strip.design_figures(),
        measured(&plain, &plain, &[]),
        "control: the axis counts"
    );

    let mut abraded = turned.clone();
    abraded.render_effects.edge_abrasion = EdgeAbrasionEffects {
        width: 0.02,
        alpha: 0.4,
        halo_rq_nm: 0.0,
    };
    strip.feed(&abraded);
    assert!(strip.settle());
    assert_eq!(strip.design_figures(), measured(&turned, &turned, &[]));
    let (key, _) = strip
        .hub
        .book
        .design_figures(strip.generation)
        .expect("scored");
    assert!(key.contains(";fx="), "{key}");
}
