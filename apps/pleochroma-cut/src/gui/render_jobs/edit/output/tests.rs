//! Tests of the names and outputs of the edit dialog.

use super::*;
use crate::{
    bridge::render_thread::RenderContext,
    gui::render_jobs::edit::{
        material::{JobMaterials, material_edit, resolve_job_material},
        naming::resolve_job_name,
        tests_kept::sapphire_video_seed,
        tests_save::{still_job, video_job},
    },
};
use pleochroma_render_jobs::{JobKind, state::JobState};
use pleochroma_vault::db::sqlite::{ExpectedRow, RenderJobState};

/// A seed of a queued job.
fn seed_of(job: RenderJobFile) -> Seed {
    let name = job.scene.material.name.clone();
    let expected = ExpectedRow {
        state: RenderJobState::Queued,
        frames_done: 0,
        revision: 0,
    };
    Seed::new(1, expected, JobState::Queued, job, vec![name])
}

/// A still seed that writes "out/a.png".
fn still_seed() -> Seed {
    seed_of(still_job("out/a.png"))
}

/// A video seed that writes "frames/spin (2)" under the video name "spin".
fn spin_seed() -> Seed {
    let mut job = video_job("frames/spin (2)");
    if let JobKind::TiltVideo(video) = &mut job.kind {
        video.video_name = "spin".to_string();
    }
    seed_of(job)
}

#[test]
fn a_typed_name_the_disk_would_not_take_is_refused_with_its_reason() {
    use JobKindTag::{Still as F, TiltVideo as V};
    let max = MAX_FILE_STEM_CHARS;
    let long = "a".repeat(max + 1);
    let long_video = format!("{}.png", "a".repeat(max - 3));
    let empty_file = || "The file name is empty.".to_string();
    let ends = |what: &str| format!("The {what} cannot end with a dot or a space.");
    let holds = |what: &str, c: char| format!("The {what} cannot contain \"{c}\".");
    let device = |name: &str, what: &str| {
        format!("\"{name}\" is a name Windows keeps for itself. Choose another {what}.")
    };
    let too_long = |what: &str| format!("The {what} cannot be longer than {max} characters.");
    let mut refused: Vec<(JobKindTag, String, String)> = vec![
        (F, String::new(), empty_file()),
        (F, "   ".into(), empty_file()),
        (F, ".png".into(), empty_file()),
        (V, String::new(), "The video name is empty.".into()),
        (F, "ring: final".into(), holds("file name", ':')),
        (V, "a/b".into(), holds("video name", '/')),
        (
            F,
            "a\u{7}b".into(),
            "The file name contains a character that cannot be shown.".into(),
        ),
        (F, "ring.".into(), ends("file name")),
        (F, ".".into(), ends("file name")),
        (V, "..".into(), ends("video name")),
        (F, "ring .png".into(), ends("file name")),
        (F, "ring\u{a0}.png".into(), ends("file name")),
        (F, "CON.png".into(), device("CON.png", "file name")),
        (V, "nul".into(), device("nul", "video name")),
        (F, long, too_long("file name")),
        (V, long_video, too_long("video name")),
    ];
    for c in ['\\', '*', '?', '"', '<', '>', '|'] {
        refused.push((F, format!("a{c}b"), holds("file name", c)));
    }
    for (kind, name, expected) in refused {
        assert_eq!(typed_name(&name, kind), Err(expected), "{name:?}");
    }

    let longest = format!("{}.png", "a".repeat(max));
    for (kind, name, expected) in [
        (F, "Ring 4K (2).png", "Ring 4K (2).png"),
        (F, " ring ", "ring"),
        (F, "Ring.PNG", "Ring.PNG"),
        (F, longest.as_str(), longest.as_str()),
        (F, "a_b", "a_b"),
        (F, "\u{20ac}\u{20ac}", "\u{20ac}\u{20ac}"),
        (V, "spin \u{b7} Quartz", "spin \u{b7} Quartz"),
        (V, "clip.png", "clip.png"),
    ] {
        let accepted = typed_name(name, kind);
        assert_eq!(accepted, Ok(expected.to_string()), "{name:?}");
        let stem = stem_of(expected, kind);
        assert_eq!(portable_file_stem(stem, max), stem, "{name:?}");
    }
}

#[test]
fn the_saves_to_line_is_the_place_the_job_writes_to() {
    type Change = fn(&mut Controls);
    let still_rows: [(Change, &str); 4] = [
        (|_| {}, "out/a.png"),
        (|c| c.file_name = "ring".into(), "out/ring.png"),
        (|c| c.file_name = "ring.PNG".into(), "out/ring.PNG"),
        (|c| c.output_folder = "new".into(), "new/a.png"),
    ];
    let video_rows: [(Change, &str); 3] = [
        (|_| {}, "frames/spin (2)"),
        (|c| c.output_folder = "new".into(), "new/spin"),
        (|c| c.video_name = "turn".into(), "frames/turn"),
    ];
    for (seed, rows) in [(still_seed(), &still_rows[..]), (spin_seed(), &video_rows[..])] {
        for (change, expected) in rows {
            let mut now = seed.controls.clone();
            change(&mut now);
            let wanted = wanted_output(&seed, &now).expect("a place");
            assert_eq!(wanted, Path::new(expected));
            assert_eq!(Path::new(&destination(&seed, &now)), Path::new(expected));
            let edit = edit_from_controls(&seed, &now).expect("an edit");
            let changed = now != seed.controls;
            assert_eq!(edit.output, changed.then_some(wanted), "{expected}");
            let renamed = now.video_name != seed.controls.video_name;
            assert_eq!(
                edit.video_name,
                renamed.then(|| "turn".to_string()),
                "{expected}"
            );
        }
    }
    for seed in [still_seed(), spin_seed()] {
        let mut now = seed.controls.clone();
        now.output_folder = "  ".into();
        assert_eq!(
            wanted_output(&seed, &now),
            Err("The output folder is empty.".to_string())
        );
        assert_eq!(destination(&seed, &now), "");
    }
    let seed = still_seed();
    let mut now = seed.controls.clone();
    now.file_name = "a:b".into();
    assert_eq!(
        wanted_output(&seed, &now),
        Err("The file name cannot contain \":\".".to_string())
    );
    assert_eq!(destination(&seed, &now), "");
}

#[test]
fn a_numbered_file_is_named_after_the_save() {
    for (wanted, got, expected) in [
        (
            "a/ring.png",
            "a/ring (2).png",
            Some("The name was taken, so it writes to ring (2).png."),
        ),
        (
            "frames/spin",
            "frames/spin (3)",
            Some("The name was taken, so it writes to spin (3)."),
        ),
        ("a/ring.png", "a/ring.png", None),
        ("a/ring.png", "/", None),
    ] {
        assert_eq!(
            taken_note(Path::new(wanted), Path::new(got)).as_deref(),
            expected,
            "{wanted} {got}"
        );
    }
}

#[test]
fn a_name_from_the_template_uses_the_chosen_material_while_the_curves_are_measured() {
    let mut seed = sapphire_video_seed(0);
    let materials = JobMaterials::of(&RenderContext::default());
    let change = resolve_job_material(&materials, &seed.job, "Sapphire").expect("resolves");
    seed.material_edit = Some(material_edit(change));
    let job = job_to_name(&seed, &seed.controls.clone()).expect("a job to name");
    assert_eq!(
        resolve_job_name(&job, "{material}", "{material}"),
        "Sapphire"
    );
}

#[test]
fn a_setting_that_does_not_build_gives_its_sentence_instead_of_an_old_name() {
    let seed = still_seed();
    let mut small = seed.controls.clone();
    small.size_preset = 2;
    small.custom_width = 8;
    small.custom_height = 8;
    let refused = job_to_name(&seed, &small).expect_err("too small");
    assert!(refused.contains("Minimum export size"), "{refused}");

    let mut blocked = still_seed();
    blocked.material_blocked = true;
    blocked.material_note = "Choose an available material.".into();
    assert_eq!(
        job_to_name(&blocked, &blocked.controls.clone()),
        Err("Choose an available material.".to_string())
    );

    let mut bad_name = seed.controls.clone();
    bad_name.file_name = "a:b".into();
    bad_name.output_folder = String::new();
    let named = job_to_name(&seed, &bad_name).expect("the typed name is ignored");
    assert_eq!(named.output, seed.job.output);

    let mut sized = seed.controls.clone();
    sized.size_preset = 2;
    sized.custom_width = 64;
    sized.custom_height = 48;
    let named = job_to_name(&seed, &sized).expect("a good size");
    assert_eq!((named.scene.width, named.scene.height), (64, 48));

    let mut video = sapphire_video_seed(0);
    video.material_edit = None;
    let named = job_to_name(&video, &video.controls.clone()).expect("nothing changed");
    assert_eq!(
        named.video().map(|video| &video.curves),
        video.job.video().map(|video| &video.curves)
    );

    let mut broken = still_job("out/a.png");
    broken.scene.width = 4;
    let broken = seed_of(broken);
    let refused = job_to_name(&broken, &broken.controls.clone()).expect_err("no such size");
    assert!(refused.contains("picture size"), "{refused}");
}
