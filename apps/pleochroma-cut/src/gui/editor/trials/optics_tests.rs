//! What the table and the detail read against measurements prepared here, when the optics a
//! trial was recorded under and those of the design now differ.

use super::{
    Catalogue, Hub, TrialOrigin,
    default_axis::read_if_moved,
    rescore::{self, Job, Outcome},
    test_support::{save_material, score},
};
use crate::bridge::render_thread::RenderContext;
use pleochroma::optics::{dispersion::DispersionModel, materials::GemMaterial};
use pleochroma_cut_core::Design;
use pleochroma_editor::{
    material_lookup::{EditorMaterialLookup, StoneMaterial, resolve_stone_material},
    sweep::RowMetrics,
    trials::{OTHER_OPTICS, RowView, TrialDraft, TrialSort, baseline_row_of, trial_rows_sorted},
};
use pleochroma_vault::db::sqlite::Database;
use std::sync::{Arc, Mutex, atomic::AtomicBool};

const NAME: &str = "My Quartz";

fn gem(index: f32) -> GemMaterial {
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

/// A brilliant with its pavilion main at `pavilion_deg`.
fn brilliant(refractive_index: f64, pavilion_deg: f64) -> Design {
    let mut design = super::test_support::brilliant();
    design.meta.refractive_index = refractive_index;
    design.tiers[5].angle_deg = pavilion_deg;
    design
}

fn material_of(now: &Design, custom: &[GemMaterial]) -> StoneMaterial {
    resolve_stone_material(
        &now.material,
        now.meta.refractive_index,
        &EditorMaterialLookup::new(custom),
    )
    .expect("the material resolves")
}

fn key_of(catalogue: &Catalogue, design: &Design) -> String {
    catalogue.key_of(
        &design.material,
        &design.render_effects,
        design.meta.refractive_index,
    )
}

fn draft(design: &Design, metrics: Option<RowMetrics>, key: String) -> TrialDraft {
    TrialDraft {
        design: design.clone(),
        solved: None,
        metrics,
        material_key: key,
        design_epoch: 1,
        label: "Same label".to_owned(),
        origin: TrialOrigin::Manual,
    }
}

/// Re-scores every trial of `hub` under `now` and checks each row and each detail against a
/// measurement of that trial's own design made here: no row reads its neighbor's figures.
fn rescore_and_check(hub: &mut Hub, now: &Design, custom: &[GemMaterial], case: &str) {
    let current = key_of(&hub.catalogue, now);
    let items = hub.rescore_items(now);
    assert_eq!(
        items.len(),
        hub.book.list.len(),
        "{case}: every trial is stale"
    );
    let material = material_of(now, custom);
    let job = Job {
        items,
        material: material.clone(),
    };
    let results = Mutex::new(Vec::new());
    rescore::run(&job, &AtomicBool::new(false), &results);
    for scored in results.into_inner().expect("not poisoned") {
        let metrics = match scored.outcome {
            Outcome::Figures(metrics) => Some(*metrics),
            Outcome::NoStone | Outcome::Failed => None,
        };
        assert!(
            hub.book
                .list
                .set_metrics(scored.number, metrics, &scored.filed_under)
        );
    }
    hub.book.current_key.clone_from(&current);

    let rows = trial_rows_sorted(&hub.book.list, None, TrialSort::Number, &current);
    let mut seen = Vec::new();
    for (trial, row) in hub.book.list.iter().zip(&rows) {
        let expected = score(&trial.design, &material);
        let wanted = baseline_row_of("", Some(&expected));
        let shown = pleochroma_editor::trials::row_of(row, &current);
        let texts = |row: &RowView| {
            row.cells
                .iter()
                .map(|cell| cell.text.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(texts(&shown), texts(&wanted), "{case}: the table");
        assert_eq!(trial.metrics, Some(expected), "{case}: the stored figures");
        let detail = hub
            .book
            .figures_of(trial, Some(&expected), &current, &hub.current_stamp());
        let scintillation = &detail.groups[0].rows[0];
        assert!(
            scintillation
                .value
                .starts_with(&format!("{:.1}", expected.scintillation_pct)),
            "{case}: the detail reads {}",
            scintillation.value
        );
        seen.push(expected);
    }
    assert_eq!(seen.len(), 2);
    assert_ne!(seen[0], seen[1], "control: the two trials differ");
}

/// The window's list is shared, not copied, for a listed name, an unnamed design and a name
/// that is in no list.
#[test]
fn a_trial_is_scored_in_the_material_the_window_lists() {
    let ctx = Mutex::new(RenderContext::default());
    RenderContext::lock(&ctx).custom_materials = Arc::new(vec![gem(1.76)]);
    let before = RenderContext::custom_catalog(&ctx);

    let mut design = brilliant(1.54, -41.0);
    design.material.name = Some(NAME.to_owned());
    let named = RenderContext::design_material(&ctx, &design).expect("the listed material");
    assert!((named.n_d() - 1.76).abs() < 1e-6, "{}", named.n_d());

    design.material.name = None;
    let unnamed = RenderContext::design_material(&ctx, &design).expect("the schedule index");
    assert_eq!(unnamed, material_of(&design, &[]));

    design.material.name = Some("Unobtainium".to_owned());
    let problem = RenderContext::design_material(&ctx, &design).expect_err("no such material");
    assert_eq!(
        problem.sentence(),
        "Material Unobtainium is not in the library. Pick a material in the Stone tab, or save \
         the custom material again."
    );
    assert!(Arc::ptr_eq(&before, &RenderContext::custom_catalog(&ctx)));
}

/// Two trials with one label and different pavilions, recorded at index 1.54 of an unnamed
/// design and read at 1.76.
#[test]
fn trials_of_another_refractive_index_read_their_own_measurements_after_a_rescore() {
    let mut hub = Hub::default();
    let now = brilliant(1.76, -41.0);
    for pavilion in [-41.0, -43.0] {
        let design = brilliant(1.54, pavilion);
        let old = score(&design, &material_of(&design, &[]));
        let key = key_of(&hub.catalogue, &design);
        hub.book.list.push(draft(&design, Some(old), key));
    }
    rescore_and_check(&mut hub, &now, &[], "schedule index");
}

/// A custom material edited in place keeps its name; its trials are read under the edited
/// optics after a re-score.
#[test]
fn trials_of_an_edited_custom_material_read_the_edited_optics_after_a_rescore() {
    let db = Database::new(Some(":memory:")).expect("an in-memory library");
    let db = Arc::new(Mutex::new(db));
    save_material(&db, NAME, 1.54);
    let mut hub = Hub {
        catalogue: Catalogue::new(&db),
        ..Hub::default()
    };
    let mut now = brilliant(1.54, -41.0);
    now.material.name = Some(NAME.to_owned());
    for pavilion in [-41.0, -43.0] {
        let mut design = brilliant(1.54, pavilion);
        design.material = now.material.clone();
        let old = score(&design, &material_of(&design, &[gem(1.54)]));
        let key = key_of(&hub.catalogue, &design);
        hub.book.list.push(draft(&design, Some(old), key));
    }
    save_material(&db, NAME, 1.76);
    let held = hub.catalogue.held_revision();
    let news = read_if_moved(&db.lock().expect("the vault is free"), held);
    hub.catalogue.take(news);
    rescore_and_check(&mut hub, &now, &[gem(1.76)], "custom edit");
}

/// The detail of a trial of another material shows no change against the Baseline, which was
/// scored under the material of the design now, and says why. The old detail compared them
/// and colored the difference while the table showed the same figures grey.
#[test]
fn the_detail_of_a_trial_of_other_optics_is_not_compared_with_the_baseline() {
    let design = brilliant(1.54, -41.0);
    let trial_figures = score(&design, &material_of(&design, &[]));
    let baseline = RowMetrics {
        scintillation_pct: trial_figures.scintillation_pct + 30.0,
        ..trial_figures
    };
    let mut hub = Hub::default();
    let own = key_of(&hub.catalogue, &design);
    let number = hub
        .book
        .list
        .push(draft(&design, Some(trial_figures), own.clone()));
    let trial = hub.book.list.get(number).expect("kept").clone();

    let stamp = hub.current_stamp();
    let compared = hub.book.figures_of(&trial, Some(&baseline), &own, &stamp);
    assert_ne!(compared.groups[0].rows[0].change, "", "control: comparable");

    let other = key_of(&hub.catalogue, &brilliant(1.76, -41.0));
    let elsewhere = hub.book.figures_of(&trial, Some(&baseline), &other, &stamp);
    let line = &elsewhere.groups[0].rows[0];
    assert_eq!(line.value, compared.groups[0].rows[0].value);
    assert_eq!((line.change.as_str(), line.tone), ("", 0));
    assert_eq!(line.tooltip, OTHER_OPTICS);
}
