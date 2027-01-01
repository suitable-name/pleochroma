//! Tests of the lighting of a job view when this build does not offer the job's rig.

use super::{
    load::{backdrop_shown, exposure_shown, look_from_job},
    tests_hdr::mapped_job,
    tests_view::{job_from, lit_context},
};
use crate::gui::{optics::offered_lighting::offered, render_jobs::convert};
use pleochroma::optics::raytracer::{LightingPreset, metered_exposure};

/// How the note about a replaced rig begins.
const NOTE_START: &str = "This program does not offer";

fn names_a_replacement(notes: &[String]) -> bool {
    notes.iter().any(|note| note.starts_with(NOTE_START))
}

#[test]
fn a_replaced_rig_is_shown_metered_and_named() {
    let (mut job, _) = job_from(lit_context("Sapphire", 1.1));
    job.scene.lighting_preset = LightingPreset::UvLamp365;
    job.scene.exposure = 1.337;
    let shown = offered(LightingPreset::UvLamp365);
    let (yaw, pitch) = (job.scene.light_yaw, job.scene.light_pitch);
    let look = look_from_job(&job, 3);
    assert_eq!(look.lighting.lighting_rig, shown.label());
    let factor = metered_exposure(1.0, shown, yaw, pitch);
    assert_eq!(
        look.exposure.to_bits(),
        exposure_shown(1.337, factor).value.to_bits()
    );
    assert_eq!(
        look.lighting.backdrop,
        backdrop_shown(job.scene.backdrop, shown, yaw, pitch).choice
    );
    if shown == LightingPreset::UvLamp365 {
        assert!(!names_a_replacement(&look.notes), "{:?}", look.notes);
    } else {
        let note = format!(
            "This program does not offer the lighting of this job. The view shows {} instead; the job itself is rendered under its own lighting.",
            shown.title()
        );
        assert_eq!(look.notes.first(), Some(&note));
    }

    let (mut mapped, _, _) = mapped_job("rig");
    mapped.scene.lighting_preset = LightingPreset::UvLamp365;
    let look = look_from_job(&mapped, 3);
    assert!(!names_a_replacement(&look.notes), "{:?}", look.notes);
    assert_eq!(
        look.exposure.to_bits(),
        exposure_shown(mapped.scene.exposure, 1.0).value.to_bits()
    );

    let (offered_job, _) = job_from(lit_context("Sapphire", 1.1));
    let look = look_from_job(&offered_job, 3);
    assert!(!names_a_replacement(&look.notes), "{:?}", look.notes);
}

#[test]
fn the_view_shows_a_replacement_and_the_render_keeps_the_jobs_lighting() {
    let (mut job, _) = job_from(lit_context("Sapphire", 1.1));
    job.scene.lighting_preset = LightingPreset::UvLamp365;
    assert_eq!(
        convert::snapshot_from_job(&job, None).lighting_preset,
        LightingPreset::UvLamp365
    );
    assert_eq!(
        look_from_job(&job, 3).lighting.lighting_rig,
        offered(LightingPreset::UvLamp365).label()
    );
}
