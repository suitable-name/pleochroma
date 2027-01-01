//! Edits of a job that are not about a tilt video: the picture, the engine, the material, the
//! rules of a row. The video edits are in `tests_video`.

use super::{
    Decision, EditMode, EditRefusal, JobEdit, MaterialEdit, Requeue, SavePlan, decide, edit_rule,
    label_after_edit, path_text,
};
use crate::{
    ComputeChoice, JobColorSpace, RenderJobFile, TransferChoice,
    codec::to_text,
    format_for,
    job::test_support::{posed_still_job, still_job, video_job, zoned_still_job},
    state::JobState,
};
use pleochroma::{
    optics::{
        absorption::AbsorptionBand,
        fluorescence::{EmissionBand, Fluorescence, FluorescentEmitter},
        materials::GemMaterial,
    },
    renderer::engine::{EngineSpec, RayOptions, RenderEngine},
};
use pleochroma_net::scene::material_inclusions::MaterialInclusions;
use std::path::{Path, PathBuf};

/// an edit does not clean a job: a tray option its lighting does not take is refused
/// with the scene check's sentence. Fails when `apply` drops the option instead.
#[test]
fn an_edit_of_a_job_with_a_tray_option_out_of_scope_is_refused() {
    let mut job = still_job();
    job.scene.lighting_preset = pleochroma::optics::raytracer::LightingPreset::IsoHemisphere;
    job.scene.backdrop = 0.9;
    assert!(JobEdit::default().apply(&job).is_ok(), "no option: control");
    let mut shadowed = job.clone();
    shadowed.scene.stone_shadow = true;
    let mut reflecting = job;
    reflecting.scene.tray_reflection = 0.04;
    for (job, sentence) in [
        (
            shadowed,
            "Stone shadow needs a studio light with a backdrop.",
        ),
        (
            reflecting,
            "Tray reflection needs a studio light with a backdrop.",
        ),
    ] {
        assert_eq!(
            JobEdit::default().apply(&job),
            Err(EditRefusal::Invalid(sentence.to_owned()))
        );
    }
}

/// Fails when a row of the Save table changes: a change of a done job that keeps its frames
/// writes without asking, a rename asks, or a discarding change keeps the old result.
#[test]
fn the_save_table_decides_every_row() {
    use EditMode::{InPlace, KeepFramesRequeue, RequeueWithConfirm};
    let write = |new_state, reset_progress| {
        Decision::Write(SavePlan {
            new_state,
            reset_progress,
        })
    };
    let queued = Some(JobState::Queued);
    assert_eq!(
        decide(InPlace, false, false, Requeue::NotAsked),
        write(None, false)
    );
    assert_eq!(
        decide(InPlace, false, true, Requeue::NotAsked),
        write(None, true)
    );
    assert_eq!(
        decide(KeepFramesRequeue, true, false, Requeue::NotAsked),
        write(None, false)
    );
    assert_eq!(
        decide(KeepFramesRequeue, false, false, Requeue::NotAsked),
        write(queued, false)
    );
    assert_eq!(
        decide(KeepFramesRequeue, false, true, Requeue::NotAsked),
        write(queued, true)
    );
    assert_eq!(
        decide(RequeueWithConfirm, true, false, Requeue::NotAsked),
        write(None, false)
    );
    assert_eq!(
        decide(RequeueWithConfirm, false, false, Requeue::NotAsked),
        Decision::Ask
    );
    assert_eq!(
        decide(RequeueWithConfirm, false, false, Requeue::SaveOnly),
        write(None, false)
    );
    assert_eq!(
        decide(RequeueWithConfirm, false, false, Requeue::RenderAgain),
        write(queued, true)
    );
    assert_eq!(
        decide(RequeueWithConfirm, false, true, Requeue::NotAsked),
        write(queued, true)
    );
}

fn ray_job() -> RenderJobFile {
    let engine = EngineSpec {
        engine: RenderEngine::RayTraced,
        ray: RayOptions {
            aa_taps: 8,
            fire: true,
        },
    };
    let mut job = still_job();
    job.engine = engine;
    job.scene.engine = engine;
    job.compute.target = ComputeChoice::Local;
    job.set_samples_per_pixel(8);
    job.format = format_for(&job);
    job
}

/// `material` with no color zones, as a material change states it.
pub(super) const fn plain(material: GemMaterial) -> MaterialEdit {
    MaterialEdit {
        material,
        zoning: None,
    }
}

pub(super) fn other_material() -> GemMaterial {
    GemMaterial::all_materials()
        .into_iter()
        .find(|material| *material != GemMaterial::diamond())
        .expect("the built-in table holds more than one material")
}

#[test]
fn a_material_change_renames_the_material_of_the_design_record() {
    let mut before = still_job();
    let change = JobEdit {
        material: Some(plain(other_material())),
        ..JobEdit::default()
    };
    let after = change.apply(&before).expect("the material applies");
    assert_eq!(after.design.material, other_material().name);
    assert_eq!(after.design.material, after.scene.material.name);
    assert!(change.changes_pixels(&before));

    let untouched = JobEdit::default().apply(&before).expect("nothing applies");
    assert_eq!(untouched.design.material, "Diamond");

    before.design.material = "My old name".into();
    let relabel = JobEdit {
        label: Some("x".into()),
        ..JobEdit::default()
    };
    let relabelled = relabel.apply(&before).expect("the label applies");
    assert_eq!(relabelled.design.material, "My old name");
}

#[test]
fn an_empty_edit_keeps_every_job_byte_for_byte() {
    let none = JobEdit::default();
    for job in [
        still_job(),
        video_job(),
        ray_job(),
        posed_still_job(),
        zoned_still_job(),
    ] {
        let after = none.apply(&job).expect("an untouched job stays valid");
        assert_eq!(after, job);
        assert_eq!(to_text(&after), to_text(&job));
        assert!(!none.changes_pixels(&job));
        assert!(!none.resets_progress(&job));
        assert!(none.only_label_or_name());
        assert!(!none.needs_curves(&job));
    }
}

/// An edit never moves the format by hand: it stays where the job put it, which the format
/// tests pin for a posed job.
#[test]
fn the_format_stays_where_the_job_puts_it() {
    let posed = posed_still_job();
    let edit = JobEdit {
        label: Some("Posed".to_string()),
        ..JobEdit::default()
    };
    let after = edit.apply(&posed).expect("a label edit applies");
    assert_eq!(after.format, posed.format);
    assert_eq!(after.format, format_for(&posed));
    assert_eq!(after.token, posed.token);
}

#[test]
fn every_still_field_applies() {
    let before = still_job();
    let edit = JobEdit {
        target: Some(ComputeChoice::Remote),
        transfer: Some(TransferChoice::FinalPicture),
        size: Some((1920, 1080)),
        samples_per_pixel: Some(128),
        max_bounces: Some(9),
        color_space: Some(JobColorSpace::Rec2020),
        output: Some(PathBuf::from("renders/new.png")),
        label: Some("A new label".to_string()),
        material: Some(plain(other_material())),
        fluorescence: Some(Fluorescence::default()),
        ..JobEdit::default()
    };
    let after = edit.apply(&before).expect("the edit applies");
    assert_eq!(after.compute.target, ComputeChoice::Remote);
    assert_eq!(after.compute.transfer, TransferChoice::FinalPicture);
    assert_eq!((after.scene.width, after.scene.height), (1920, 1080));
    assert_eq!(after.samples_per_pixel(), 128);
    assert_eq!(after.scene.max_bounces, 9);
    assert_eq!(after.color_space(), JobColorSpace::Rec2020);
    assert_eq!(
        after.output,
        PathBuf::from("renders/new.png").to_string_lossy()
    );
    assert_eq!(after.label, "A new label");
    assert_eq!(after.scene.material, other_material());
    assert_eq!(after.token, before.token);
    assert_eq!(after.created_at, before.created_at);
}

/// a material change states its zones, so the zones of the previous material never stay
/// on the new one. Giving the same material with no zones removes them.
#[test]
fn a_material_change_with_no_zones_clears_the_old_zones() {
    let zoned = zoned_still_job();
    assert!(zoned.zoning.is_some());
    let edit = JobEdit {
        material: Some(plain(other_material())),
        ..JobEdit::default()
    };
    let after = edit.apply(&zoned).expect("a material change applies");
    assert!(after.zoning.is_none(), "the old zones do not stay");
    assert_eq!(after.scene.material, other_material());
    assert_eq!(after.format, format_for(&after));
    assert!(edit.changes_pixels(&zoned));

    let same_material = JobEdit {
        material: Some(plain(zoned.scene.material.clone())),
        ..JobEdit::default()
    };
    let after = same_material.apply(&zoned).expect("removing zones applies");
    assert!(after.zoning.is_none());
    assert!(same_material.changes_pixels(&zoned));
}

/// The zones of the edit replace the job's zones, and the same zones change nothing.
#[test]
fn a_material_change_sets_its_own_zones() {
    let zoned = zoned_still_job();
    let keep = JobEdit {
        material: Some(MaterialEdit {
            material: zoned.scene.material.clone(),
            zoning: zoned.zoning.clone(),
        }),
        ..JobEdit::default()
    };
    assert_eq!(keep.apply(&zoned).expect("it applies"), zoned);
    assert!(!keep.changes_pixels(&zoned));
}

/// A record with one needle family: not empty, so a job keeps it.
fn inclusion_record() -> MaterialInclusions {
    serde_json::from_value(serde_json::json!({
        "families": [{
            "kind": "Needle",
            "dir": [0.0, 0.0, 1.0],
            "sigma": 0.5,
            "p": 2,
            "lobe": 0.1,
            "rho": 0.5
        }],
        "structure": null
    }))
    .expect("the record reads")
}

const fn no_inclusions() -> MaterialInclusions {
    MaterialInclusions {
        families: Vec::new(),
        structure: None,
    }
}

/// the empty inclusion record is how a material change says "the new material has none",
/// so applying it stores nothing, and it changes the pixels only when the job held a record.
#[test]
fn an_empty_inclusion_record_means_none_for_apply_and_for_changes_pixels() {
    let bare = still_job();
    assert!(bare.scene.effects.material_inclusions.is_none());
    let empty = JobEdit {
        effects_material_inclusions: Some(no_inclusions()),
        ..JobEdit::default()
    };
    let after = empty.apply(&bare).expect("an empty record applies");
    assert!(after.scene.effects.material_inclusions.is_none());
    assert!(!empty.changes_pixels(&bare), "none over none is no change");

    let record = JobEdit {
        effects_material_inclusions: Some(inclusion_record()),
        ..JobEdit::default()
    };
    let busy = record.apply(&bare).expect("a record applies");
    assert_eq!(
        busy.scene.effects.material_inclusions,
        Some(inclusion_record())
    );
    assert!(record.changes_pixels(&bare));
    assert!(
        !record.changes_pixels(&busy),
        "the same record is no change"
    );

    let cleared = empty.apply(&busy).expect("the empty record clears");
    assert!(cleared.scene.effects.material_inclusions.is_none());
    assert!(empty.changes_pixels(&busy), "dropping a record is a change");
}

/// A material with one emitter: not the empty record.
fn emitter_record() -> Fluorescence {
    Fluorescence::new(vec![FluorescentEmitter {
        excitation: vec![AbsorptionBand::new(365.0, 40.0, 0.1)],
        emission: vec![EmissionBand::new(612.0, 10.0, 1.0)],
        quantum_yield: 0.5,
    }])
}

/// the emitter record edited next to the inclusions follows the same rule: the same
/// record is no change, a different one is, and the empty record removes it.
#[test]
fn an_emitter_record_edit_applies_and_changes_pixels_only_when_it_differs() {
    let bare = still_job();
    let set = JobEdit {
        fluorescence: Some(emitter_record()),
        ..JobEdit::default()
    };
    assert!(set.changes_pixels(&bare));
    let lit = set.apply(&bare).expect("an emitter record applies");
    assert_eq!(lit.scene.fluorescence, emitter_record());
    assert!(!set.changes_pixels(&lit), "the same record is no change");

    let none = JobEdit {
        fluorescence: Some(Fluorescence::default()),
        ..JobEdit::default()
    };
    assert!(!none.changes_pixels(&bare), "none over none is no change");
    assert!(none.changes_pixels(&lit));
    let cleared = none.apply(&lit).expect("the empty record clears");
    assert!(cleared.scene.fluorescence.is_empty());
}

/// the Ray-Traced engine runs on the workers, so any compute target is a legal edit.
#[test]
fn a_ray_job_takes_any_compute_target() {
    let ray = ray_job();
    for target in [
        ComputeChoice::Local,
        ComputeChoice::Remote,
        ComputeChoice::Both,
    ] {
        let edit = JobEdit {
            target: Some(target),
            ..JobEdit::default()
        };
        let after = edit.apply(&ray).expect("a Ray-Traced job takes the target");
        assert_eq!(after.compute.target, target);
    }
}

#[test]
fn ray_taps_set_both_engine_copies_and_the_samples() {
    let ray = ray_job();
    let edit = JobEdit {
        ray_taps: Some(16),
        ray_fire: Some(false),
        ..JobEdit::default()
    };
    let after = edit.apply(&ray).expect("taps and fire apply");
    assert_eq!(after.engine.ray.aa_taps, 16);
    assert_eq!(after.scene.engine.ray.aa_taps, 16);
    assert!(!after.engine.ray.fire);
    assert!(!after.scene.engine.ray.fire);
    assert_eq!(after.samples_per_pixel(), 16);
    assert!(edit.changes_pixels(&ray));
}

#[test]
fn a_ray_job_refuses_samples_and_a_path_job_refuses_taps() {
    let samples = JobEdit {
        samples_per_pixel: Some(64),
        ..JobEdit::default()
    };
    assert!(matches!(
        samples.apply(&ray_job()),
        Err(EditRefusal::Invalid(_))
    ));
    for edit in [
        JobEdit {
            ray_taps: Some(4),
            ..JobEdit::default()
        },
        JobEdit {
            ray_fire: Some(false),
            ..JobEdit::default()
        },
    ] {
        assert!(matches!(
            edit.apply(&still_job()),
            Err(EditRefusal::Invalid(_))
        ));
    }
    let odd = JobEdit {
        ray_taps: Some(5),
        ..JobEdit::default()
    };
    assert!(matches!(
        odd.apply(&ray_job()),
        Err(EditRefusal::Invalid(_))
    ));
}

#[test]
fn a_video_field_on_a_still_is_refused() {
    let edit = JobEdit {
        fps: Some(24),
        ..JobEdit::default()
    };
    assert!(matches!(
        edit.apply(&still_job()),
        Err(EditRefusal::Invalid(_))
    ));
}

#[test]
fn an_invalid_value_shows_the_validation_sentence() {
    let edit = JobEdit {
        size: Some((4, 4)),
        ..JobEdit::default()
    };
    let Err(EditRefusal::Invalid(sentence)) = edit.apply(&still_job()) else {
        panic!("a four pixel picture is refused");
    };
    assert!(sentence.contains("picture size"));
}

#[test]
fn only_the_picture_fields_change_pixels() {
    let still = still_job();
    let quiet = [
        JobEdit {
            target: Some(ComputeChoice::Local),
            ..JobEdit::default()
        },
        JobEdit {
            transfer: Some(TransferChoice::FinalPicture),
            ..JobEdit::default()
        },
        JobEdit {
            label: Some("x".to_string()),
            ..JobEdit::default()
        },
        JobEdit {
            output: Some(PathBuf::from("a.png")),
            ..JobEdit::default()
        },
        JobEdit {
            samples_per_pixel: Some(64),
            ..JobEdit::default()
        },
    ];
    for edit in &quiet {
        assert!(!edit.changes_pixels(&still));
    }
    let loud = [
        JobEdit {
            size: Some((100, 100)),
            ..JobEdit::default()
        },
        JobEdit {
            samples_per_pixel: Some(65),
            ..JobEdit::default()
        },
        JobEdit {
            max_bounces: Some(5),
            ..JobEdit::default()
        },
        JobEdit {
            color_space: Some(JobColorSpace::DisplayP3),
            ..JobEdit::default()
        },
        JobEdit {
            material: Some(plain(other_material())),
            ..JobEdit::default()
        },
    ];
    for edit in &loud {
        assert!(edit.changes_pixels(&still));
    }
    let video = video_job();
    for edit in [
        JobEdit {
            fps: Some(60),
            ..JobEdit::default()
        },
        JobEdit {
            keep_frames: Some(false),
            ..JobEdit::default()
        },
    ] {
        assert!(!edit.changes_pixels(&video));
    }
}

#[test]
fn only_a_label_or_name_is_only_a_label_or_name() {
    assert!(
        JobEdit {
            label: Some("x".to_string()),
            output: Some(PathBuf::from("a.png")),
            ..JobEdit::default()
        }
        .only_label_or_name()
    );
    for edit in [
        JobEdit {
            target: Some(ComputeChoice::Both),
            ..JobEdit::default()
        },
        JobEdit {
            transfer: Some(TransferChoice::FullData),
            ..JobEdit::default()
        },
        JobEdit {
            hdr_path: Some(PathBuf::from("map.hdr")),
            ..JobEdit::default()
        },
        JobEdit {
            video_name: Some("v".to_string()),
            ..JobEdit::default()
        },
        JobEdit {
            size: Some((64, 48)),
            ..JobEdit::default()
        },
    ] {
        assert!(!edit.only_label_or_name());
    }
}

#[test]
fn locating_an_hdr_map_changes_the_path_only() {
    let before = video_job();
    let edit = JobEdit {
        hdr_path: Some(PathBuf::from("maps/studio.hdr")),
        ..JobEdit::default()
    };
    let after = edit.apply(&before).expect("the path applies");
    let source = after.hdr.expect("the map stays");
    assert_eq!(
        source.path,
        PathBuf::from("maps/studio.hdr").to_string_lossy()
    );
    assert_eq!(
        source.sha256_hex,
        before.hdr.as_ref().expect("the video has a map").sha256_hex
    );
    assert!(!edit.changes_pixels(&before));
    assert!(matches!(
        edit.apply(&still_job()),
        Err(EditRefusal::Invalid(_))
    ));
}

/// Every state but a running one can be edited; the sentence of each mode says what saving does.
#[test]
fn edit_rule_has_six_rows() {
    assert_eq!(edit_rule(JobState::Queued), Ok(EditMode::InPlace));
    assert_eq!(edit_rule(JobState::Paused), Ok(EditMode::InPlace));
    assert_eq!(edit_rule(JobState::Failed), Ok(EditMode::KeepFramesRequeue));
    assert_eq!(edit_rule(JobState::Done), Ok(EditMode::RequeueWithConfirm));
    assert_eq!(
        edit_rule(JobState::Cancelled),
        Ok(EditMode::RequeueWithConfirm)
    );
    assert_eq!(edit_rule(JobState::Running), Err(EditRefusal::Running));
}

/// the refusal of a running job is the variant, with the one sentence of its `Display`.
#[test]
fn a_running_job_is_refused_with_the_running_variant() {
    let refusal = edit_rule(JobState::Running).unwrap_err();
    assert_eq!(refusal, EditRefusal::Running);
    assert_eq!(
        refusal.to_string(),
        "This job is rendering. Pause it first."
    );
    assert_eq!(refusal.to_string(), EditRefusal::RUNNING_SENTENCE);
}

/// the accessors read and write the same field for a still and for a video.
#[test]
fn the_accessors_read_and_write_the_kind_fields() {
    let mut still = still_job();
    assert!(still.video().is_none());
    assert_eq!(still.samples_per_pixel(), 64);
    still.set_samples_per_pixel(12);
    still.set_color_space(JobColorSpace::DisplayP3);
    assert_eq!(still.samples_per_pixel(), 12);
    assert_eq!(still.color_space(), JobColorSpace::DisplayP3);
    assert!(still.accel().is_off());

    let mut movie = video_job();
    let held = movie.video().expect("the test job is a video");
    assert_eq!(movie.samples_per_pixel(), held.samples_per_pixel);
    movie.set_samples_per_pixel(5);
    movie.set_color_space(JobColorSpace::Rec2020);
    let held = movie.video().expect("the test job is a video");
    assert_eq!(held.samples_per_pixel, 5);
    assert_eq!(held.color_space, JobColorSpace::Rec2020);
    assert_eq!(held.axes_iter().collect::<Vec<_>>(), [2]);
}

#[test]
fn the_label_follows_only_while_it_is_automatic() {
    assert_eq!(label_after_edit("Auto A", "Auto A", "Auto B"), "Auto B");
    assert_eq!(label_after_edit("Typed", "Auto A", "Auto B"), "Typed");
}

#[test]
fn a_unicode_path_becomes_its_text() {
    assert_eq!(
        path_text(Path::new("renders/gem.png")),
        Ok("renders/gem.png".to_string())
    );
}

/// A path that is not valid Unicode, on every platform.
fn not_unicode() -> PathBuf {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        PathBuf::from(std::ffi::OsStr::from_bytes(b"renders/gem\xff.png"))
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        PathBuf::from(std::ffi::OsString::from_wide(&[0x67, 0xD800, 0x2E, 0x70]))
    }
}

fn not_unicode_refusal() -> EditRefusal {
    EditRefusal::Invalid(
        "This path is not valid Unicode, and a job file can only hold text.".to_string(),
    )
}

/// a path that is not valid Unicode would be stored with replacement characters, which names
/// another file. Every edit that stores a path refuses it, with the sentence.
#[test]
fn a_path_that_is_not_unicode_is_refused_by_the_edits_that_store_one() {
    assert_eq!(path_text(&not_unicode()), Err(not_unicode_refusal()));
    let output = JobEdit {
        output: Some(not_unicode()),
        ..JobEdit::default()
    };
    assert_eq!(output.apply(&still_job()), Err(not_unicode_refusal()));
    let hdr = JobEdit {
        hdr_path: Some(not_unicode()),
        ..JobEdit::default()
    };
    let lit = video_job();
    assert!(lit.hdr.is_some(), "the test job is lit by a map");
    assert_eq!(hdr.apply(&lit), Err(not_unicode_refusal()));
}

/// a video whose frame folder is stored as the lossy text of a path that is not
/// Unicode is not that path, so an output edit naming it still moves the frames.
#[test]
fn a_path_that_is_not_unicode_is_never_the_stored_output() {
    let mut video = video_job();
    video.output = not_unicode().to_string_lossy().into_owned();
    let edit = JobEdit {
        output: Some(not_unicode()),
        ..JobEdit::default()
    };
    assert!(edit.resets_progress(&video));
}
