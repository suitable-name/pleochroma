//! What a writer freezes so that the file holds the job: the Ray options of a Path-Traced job
//! and the inclusions the scene's material carries.

use super::{
    JobKind, RenderJobFile, format_for,
    test_support::{message, still_job, written},
};
use crate::codec::{JobFileError, from_text, to_text};
use pleochroma::{
    optics::{
        inclusions::{FamilyKind, InclusionSet, ResolvedFamily},
        materials::GemMaterial,
    },
    renderer::engine::{EngineSpec, RayOptions, RenderEngine},
};
use pleochroma_net::scene::material_inclusions::MaterialInclusions;

/// The engine the export dialog freezes by default: Path-Traced, with its 16 anti-aliasing taps
/// and the fire switch in the Ray options.
fn dialog_engine() -> EngineSpec {
    EngineSpec {
        engine: RenderEngine::PathTraced,
        ray: RayOptions {
            aa_taps: 16,
            fire: true,
        },
    }
}

/// A material with silk along its crystal axis, the way a custom material stores it.
fn silky_material() -> GemMaterial {
    let family: ResolvedFamily = serde_json::from_value(serde_json::json!({
        "kind": serde_json::to_value(FamilyKind::Needle).expect("the kind is written"),
        "dir": [0.0, 1.0, 0.0],
        "sigma": 0.2,
        "p": 2,
        "lobe": 0.05,
        "rho": 0.0,
    }))
    .expect("the family reads");
    GemMaterial::diamond().with_inclusions(InclusionSet::new(&[family]))
}

/// A still whose material carries silk, with the effects record that carries it to a worker.
fn silky_still() -> RenderJobFile {
    let mut job = still_job();
    job.scene.material = silky_material();
    job.scene.effects.material_inclusions = MaterialInclusions::of_material(&job.scene.material);
    assert!(job.scene.effects.material_inclusions.is_some());
    job
}

/// the file leaves the `engine` key out for a Path-Traced job but writes the scene's
/// copy in full, so a file the export dialog wrote holds its 16 taps only in the scene. It
/// loads, and both copies hold the one canonical value.
#[test]
fn a_path_traced_file_with_the_dialogs_ray_options_in_its_scene_loads() {
    let mut value = written(&still_job());
    assert!(
        value.get("engine").is_none(),
        "a Path-Traced job has no key"
    );
    value["scene"]["engine"] = serde_json::to_value(dialog_engine()).expect("the engine writes");
    let job = from_text(&value.to_string()).expect("the file loads");
    assert_eq!(job.engine, job.scene.engine);
    assert_eq!(job.engine.ray, RayOptions::default());
    assert_eq!(job.engine.engine, RenderEngine::PathTraced);
}

/// a writer that normalises the engine writes a job that reads back as
/// written; one that does not is told so, instead of writing a file that differs.
#[test]
fn the_ray_options_of_a_path_traced_job_take_one_value_before_it_is_written() {
    let mut job = still_job();
    job.engine = dialog_engine();
    job.scene.engine = dialog_engine();
    assert_eq!(job.validate(), Ok(()), "the two copies agree");
    assert!(matches!(to_text(&job), Err(JobFileError::Unencodable(_))));
    job.normalise_engine();
    assert_eq!(job.engine, EngineSpec::default());
    assert_eq!(job.scene.engine, EngineSpec::default());
    let text = to_text(&job).expect("the normalised job is written");
    assert_eq!(from_text(&text).expect("and read back"), job);
}

/// A Ray-Traced job keeps its options: they decide the picture.
#[test]
fn a_ray_traced_job_keeps_its_ray_options() {
    let mut job = still_job();
    job.engine = EngineSpec {
        engine: RenderEngine::RayTraced,
        ray: RayOptions {
            aa_taps: 4,
            fire: false,
        },
    };
    job.scene.engine = job.engine;
    let before = job.clone();
    job.normalise_engine();
    assert_eq!(job, before);
}

/// the material's own inclusion set is left out of the file by the material's serde, so
/// a job that still holds one is refused with a sentence, like the zones.
#[test]
fn a_material_that_still_carries_its_own_inclusions_is_refused() {
    let mut job = silky_still();
    job.format = format_for(&job);
    assert_eq!(
        message(&job),
        "The scene's material still carries its own inclusions; they belong in the scene's effects, where they survive the file."
    );
    assert!(matches!(to_text(&job), Err(JobFileError::Invalid(_))));
}

/// moving the set out checks that the effects carry it, and the job is then written and
/// read back as it is, with the families the effects hold.
#[test]
fn the_inclusions_of_the_material_are_carried_by_the_effects_in_the_file() {
    let mut job = silky_still();
    job.move_material_inclusions_to_effects()
        .expect("the effects carry the set");
    assert!(job.scene.material.inclusions.is_none());
    job.format = format_for(&job);
    let text = to_text(&job).expect("the job is written");
    let back = from_text(&text).expect("the job is read back");
    assert_eq!(back, job);
    let carried = back
        .scene
        .effects
        .material_inclusions
        .expect("the record survives");
    assert_eq!(carried.families.len(), 1);
}

/// A set the effects do not carry would be lost by the file, so the job is not frozen.
#[test]
fn a_set_the_effects_do_not_carry_is_refused_and_kept() {
    let mut job = silky_still();
    job.scene.effects.material_inclusions = None;
    let error = job.move_material_inclusions_to_effects().unwrap_err();
    assert_eq!(
        error,
        JobFileError::Invalid(
            "The material's inclusions (silk or play-of-color) cannot be stored in the job file, so the job would be rendered without them.".to_string()
        )
    );
    assert!(
        job.scene.material.inclusions.is_some(),
        "a refused job keeps its material"
    );
}

/// The Ray-Traced engine ignores inclusions, so its job only drops the set.
#[test]
fn a_ray_traced_job_drops_the_inclusions_it_ignores() {
    let mut job = silky_still();
    job.scene.effects.material_inclusions = None;
    job.engine.engine = RenderEngine::RayTraced;
    job.scene.engine = job.engine;
    job.move_material_inclusions_to_effects()
        .expect("nothing is lost");
    assert!(job.scene.material.inclusions.is_none());
    assert!(matches!(job.kind, JobKind::Still(_)));
}
