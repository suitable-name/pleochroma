//! The camera pitch of a job is what its sender chose. No read, edit or write takes one
//! angle for another: 1.48 rad, a stop the settings migrations treat as table-up, stays 1.48
//! in a job.

use super::{RenderJobFile, test_support::still_job};
use crate::{
    codec::{ReadNotes, from_text_with_notes, to_text},
    edit::JobEdit,
};
use pleochroma::optics::raytracer::{Camera, LightingPreset, camera::FACE_UP_PITCH};

/// The bits of the forward, right and up vectors of the camera at `job`'s pose.
fn camera_basis(job: &RenderJobFile) -> [u32; 9] {
    let scene = &job.scene;
    let camera = Camera::new(scene.yaw, scene.pitch, scene.distance, 42.0).expect("a valid pose");
    let [f, r, u] = [camera.forward, camera.right, camera.up];
    [f.x, f.y, f.z, r.x, r.y, r.z, u.x, u.y, u.z].map(f32::to_bits)
}

/// The text of a job as a file of the current format holds it.
fn current_text(job: &RenderJobFile) -> String {
    to_text(job).expect("written")
}

/// The same job as a format 1 file holds it: no backdrop marker.
fn format_one_text(job: &RenderJobFile) -> String {
    let mut value = serde_json::to_value(job).expect("the job is JSON");
    let marker = value
        .as_object_mut()
        .expect("a job is an object")
        .remove("scene_backdrop_model");
    assert!(marker.is_some(), "the current form has the marker");
    value.to_string()
}

/// The same job as a format 3 file under the Grading tray with the Stone Shadow held it,
/// which the reader takes the shadow from.
fn grading_shadow_text(job: &RenderJobFile) -> String {
    let mut job = job.clone();
    job.scene.lighting_preset = LightingPreset::IsoHemisphere;
    job.scene.backdrop = 0.9;
    job.scene.stone_shadow = true;
    job.format = 3;
    serde_json::to_string(&job).expect("the job is JSON")
}

/// read, edit without a change, write and read twice, for the current form, a format 1
/// file and a file the tray exception cleans; both signs of 1.48 and its neighbors, both poles
/// and ordinary views. Fails when a read or an edit changes the pitch, and with it the camera.
#[test]
fn a_job_file_keeps_its_camera_pitch_through_reads_and_edits() {
    let stop = 1.48_f32;
    for pitch in [
        stop,
        -stop,
        stop.next_up(),
        stop.next_down(),
        (-stop).next_up(),
        (-stop).next_down(),
        0.0,
        0.7,
        FACE_UP_PITCH,
        -FACE_UP_PITCH,
    ] {
        let mut original = still_job();
        original.scene.pitch = pitch;
        let basis = camera_basis(&original);
        let texts = [
            (current_text(&original), false),
            (format_one_text(&original), false),
            (grading_shadow_text(&original), true),
        ];
        for (form, (text, migrates)) in texts.into_iter().enumerate() {
            let what = format!("pitch {pitch}, form {form}");
            let check = |job: &RenderJobFile| {
                assert_eq!(job.scene.pitch.to_bits(), pitch.to_bits(), "{what}");
                assert_eq!(camera_basis(job), basis, "{what}");
            };
            let (read, notes) = from_text_with_notes(&text).expect("reads");
            assert_eq!(notes.shadow_dropped, migrates, "{what}");
            check(&read);
            let mut job = JobEdit::default().apply(&read).expect("edits");
            check(&job);
            for _ in 0..2 {
                let (again, notes) = from_text_with_notes(&current_text(&job)).expect("reads");
                assert_eq!(notes, ReadNotes::default(), "{what}");
                check(&again);
                job = again;
            }
        }
    }
}
