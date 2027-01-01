//! The material check set without a window: its plan, its labels, its file names and the jobs
//! it adds.

use super::{
    add::{add_jobs, free_outputs},
    check_set::{
        EXTRA_MATERIALS, SHOTS, SetEnd, Shot, check_file_name, check_label, extra_materials,
        set_distance, set_of, shot_scene, told,
    },
    convert::{StillJobInputs, build_still_job},
    edit::{naming::JobKindTag, tests_material::still_job},
};
use crate::{
    bridge::{
        export_thread::{ExportParams, RemoteSelection, SceneSnapshot, StoneLook, TrayOptions},
        render_thread::RenderContext,
    },
    gui::{
        messages::MessageKind,
        render::render_export::{
            queue::framed_distance,
            stone_measures::{StoneMeasures, Wanted},
        },
        vault_desk::Vault,
    },
    settings::model::{PRESENTATION_TRAY_REFLECTION, built_in_presets},
};
use pleochroma::{
    color::ColorSpace,
    optics::materials::GemMaterial,
    render_setup::StonePose,
    renderer::engine::EngineSpec,
};
use pleochroma_cut_test_support::{app_source::parts, markdown::Page};
use pleochroma_render_jobs::{
    RenderJobFile,
    job::{DesignInfo, new_job_token},
    paths::path_text,
};
use pleochroma_rules::flat;
use pleochroma_vault::db::sqlite::Database;
use std::{
    collections::HashSet,
    path::Path,
    sync::{Arc, Mutex},
};

/// The check set's lighting looks at the stone again: a stone that is not closed leaves with
/// neither effect.
#[test]
fn the_check_set_leaves_an_open_stone_without_effects() {
    let shot = Shot {
        tilted: false,
        preset: "Presentation",
        light: "Presentation",
    };
    let lit = |ctx: RenderContext| {
        let base = SceneSnapshot::capture(&Mutex::new(ctx)).expect("Diamond resolves");
        shot_scene(&base, shot, 1.0, None).expect("a built-in lighting")
    };
    let open = lit(RenderContext {
        active_planes: Arc::new(Vec::new()),
        ..RenderContext::default()
    });
    assert!(!open.remote_stone_shadow());
    assert_eq!(open.remote_tray_reflection().to_bits(), 0);
    assert!(!open.tray.stone_closed());

    let closed = lit(RenderContext::default());
    assert!(closed.tray.stone_shadow());
    assert!(closed.tray.stone_closed());
    assert_eq!(
        closed.tray.reflection().to_bits(),
        PRESENTATION_TRAY_REFLECTION.to_bits()
    );
}

/// Every still of the set looks straight down on the whole stone, whatever the live camera was.
/// Fails if the set keeps an angle, a pan or a zoom of the screen.
#[test]
fn every_still_looks_straight_down_on_the_whole_stone() {
    let capture = |ctx: RenderContext| {
        SceneSnapshot::capture(&Mutex::new(ctx)).expect("Diamond resolves")
    };
    let zoomed = capture(RenderContext {
        yaw: 0.7,
        pitch: 0.3,
        camera_roll: 0.2,
        camera_pan: [0.3, -0.1],
        distance: 0.8,
        ..RenderContext::default()
    });
    let plain = capture(RenderContext::default());
    let wanted = Wanted {
        corners: false,
        radius: true,
        look: false,
    };
    let radius = StoneMeasures::of(&plain.active_planes, &plain.tools, wanted).radius;
    let camera = |scene: &SceneSnapshot| {
        [
            scene.yaw,
            scene.pitch,
            scene.camera_roll,
            scene.camera_pan[0],
            scene.camera_pan[1],
            scene.distance,
        ]
        .map(f32::to_bits)
    };
    let mut by_size = Vec::new();
    for (width, height) in [(1920_u32, 1080_u32), (1000, 1000), (500, 1000)] {
        let distance = set_distance(radius, width, height).expect("the stone has an outline");
        let framed = framed_distance(radius, width as f32 / height as f32).expect("framed");
        for shot in SHOTS {
            let first = shot_scene(&zoomed, shot, distance, None).expect("a built-in lighting");
            let second = shot_scene(&plain, shot, distance, None).expect("a built-in lighting");
            assert_eq!(camera(&first), camera(&second), "{width} x {height}");
            let straight_down = [0.0, std::f32::consts::FRAC_PI_2, 0.0, 0.0, 0.0, framed];
            assert_eq!(camera(&first), straight_down.map(f32::to_bits));
        }
        by_size.push(distance);
    }
    assert!(by_size[2] > by_size[1], "{by_size:?}");
}

#[test]
fn a_stone_without_an_outline_is_refused() {
    let refusal = Err("The stone has no outline to frame.".to_string());
    assert_eq!(framed_distance(None, 1.0), None);
    assert_eq!(set_distance(None, 1920, 1080), refusal);
    let wanted = Wanted {
        corners: false,
        radius: true,
        look: false,
    };
    let radius = StoneMeasures::of(&[], &[], wanted).radius;
    assert_eq!(set_distance(radius, 1920, 1080), refusal);
}

/// A check picture takes the look at the stone that was measured once, and looks for itself only
/// without one.
#[test]
fn the_whole_check_set_shares_one_look_at_the_stone() {
    let base = SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
        .expect("Diamond resolves");
    let open = StoneLook::at(&[], &[]);
    let measured = StoneLook::at(&base.active_planes, &base.tools);
    let mut with_a_look = 0;
    for shot in SHOTS {
        let values = built_in_presets()
            .into_iter()
            .find(|preset| preset.name == shot.preset)
            .expect("the built-in exists")
            .values()
            .sanitised();
        let asks = TrayOptions::asks(values.stone_shadow, values.tray_reflection);
        with_a_look += usize::from(asks);
        for (look, closed) in [(Some(open), !asks), (Some(measured), true), (None, true)] {
            let scene = shot_scene(&base, shot, 1.0, look).expect("a built-in lighting");
            assert_eq!(scene.tray.stone_closed(), closed, "{shot:?} {look:?}");
            assert_eq!(scene.tray.stone_shadow(), values.stone_shadow);
            assert_eq!(
                scene.tray.reflection().to_bits(),
                values.tray_reflection.to_bits()
            );
        }
    }
    assert!(with_a_look > 0, "a lighting of the set asks for a look");
}

/// A check picture takes nothing of the light on screen.
#[test]
fn the_check_set_is_lit_by_the_saved_lighting_alone() {
    let plain = SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
        .expect("Diamond resolves");
    let mut changed = plain.clone();
    changed.env_map = Some(Arc::new(
        pleochroma::renderer::env_map::EnvironmentMap::uniform(2, 2, [1.0, 1.0, 1.0]),
    ));
    changed.light_yaw = 1.0;
    changed.surface_glare = 0.25;
    changed.exposure = 3.0;
    let lit = |scene: &SceneSnapshot| {
        format!(
            "{:?}",
            (
                scene.light_yaw,
                scene.light_pitch,
                scene.lighting_preset,
                scene.surface_glare,
                scene.backdrop,
                scene.head_shadow_deg,
                scene.tray,
                scene.hdr_orientation,
                scene.exposure,
            )
        )
    };
    let mut lights = Vec::new();
    for shot in SHOTS {
        let first = shot_scene(&changed, shot, 1.0, None).expect("a built-in lighting");
        let second = shot_scene(&plain, shot, 1.0, None).expect("a built-in lighting");
        assert_eq!(lit(&first), lit(&second), "{shot:?}");
        assert!(first.env_map.is_none() && second.env_map.is_none());
        lights.push(format!("{:?}", (first.lighting_preset, first.light_yaw)));
    }
    assert_ne!(lights[0], lights[1], "the two lights of the set differ");
}

/// Every job of the set for a design whose material is `own`: the four stills, each in `own` and
/// then in the extra materials, as `(label, material)`.
fn planned(own: &str) -> Vec<(String, String)> {
    let mut planned = Vec::new();
    for shot in SHOTS {
        planned.push((check_label("Pentalume", shot, own), own.to_string()));
        for material in extra_materials(own) {
            planned.push((check_label("Pentalume", shot, &material), material));
        }
    }
    planned
}

#[test]
fn a_design_in_its_own_material_gets_twelve_jobs() {
    assert_eq!(planned("Sapphire").len(), 12);
}

#[test]
fn a_design_in_one_of_the_extra_materials_gets_eight_jobs() {
    for own in EXTRA_MATERIALS {
        assert_eq!(planned(own).len(), 8, "{own}");
    }
    assert_eq!(planned("quartz").len(), 8, "the names compare without case");
    assert_eq!(
        extra_materials("Quartz"),
        vec!["Cubic Zirconia".to_string()]
    );
    assert_eq!(
        extra_materials("Cubic Zirconia"),
        vec!["Quartz".to_string()]
    );
}

#[test]
fn the_four_stills_are_table_up_and_tilted_in_two_lightings() {
    let up = SHOTS.iter().filter(|shot| !shot.tilted).count();
    assert_eq!((up, SHOTS.len() - up), (2, 2));
    let lights: HashSet<&str> = SHOTS.iter().map(|shot| shot.light).collect();
    assert_eq!(lights, HashSet::from(["Light Tent", "Daylight"]));
    let distinct: HashSet<String> = SHOTS
        .iter()
        .map(|shot| format!("{} {}", shot.pose_word(), shot.light))
        .collect();
    assert_eq!(distinct.len(), 4);
}

/// The hint of the menu item says which materials, poses and lights are queued.
#[test]
fn the_check_set_hint_names_what_is_queued() {
    let hints: Vec<String> = parts("ui/components/parameters_panel/stone_tab.slint")
        .iter()
        .flat_map(pleochroma_rules::SourceText::literals)
        .map(|literal| flat(&literal.text))
        .filter(|text| text.starts_with("Queue still pictures of this design"))
        .collect();
    let [hint] = &hints[..] else {
        panic!("one hint of the check set, found {hints:?}");
    };
    let tilts: Vec<f32> = SHOTS
        .iter()
        .filter(|shot| shot.tilted)
        .map(|shot| shot.pose().tilt_deg)
        .collect();
    let lights: HashSet<&str> = SHOTS.iter().map(|shot| shot.light).collect();
    assert_eq!((tilts.len(), lights.len(), SHOTS.len()), (2, 2, 4));

    let tilted = format!("tilted by {} degrees", tilts[0]);
    let said = [
        "in its own material",
        "table up",
        tilted.as_str(),
        "each in two lights",
    ];
    for words in EXTRA_MATERIALS.into_iter().chain(said) {
        assert!(hint.contains(words), "{words}: {hint}");
    }
}

#[test]
fn the_tilted_pose_leans_ten_degrees_and_the_other_is_the_table_up() {
    for shot in SHOTS {
        let pose = shot.pose();
        if shot.tilted {
            assert!((pose.tilt_deg - 10.0).abs() < f32::EPSILON);
            assert!(!pose.is_identity());
        } else {
            assert_eq!(pose, StonePose::IDENTITY);
        }
    }
}

#[test]
fn every_label_of_the_set_is_distinct_and_names_the_design_and_the_material_last() {
    let jobs = planned("Sapphire");
    let labels: HashSet<&str> = jobs.iter().map(|(label, _)| label.as_str()).collect();
    assert_eq!(labels.len(), 12);
    for (label, material) in &jobs {
        assert!(
            label.starts_with("Pentalume \u{b7} check \u{b7} "),
            "{label}"
        );
        assert!(label.ends_with(&format!(" \u{b7} {material}")), "{label}");
    }
}

#[test]
fn every_check_file_says_what_it_shows() {
    const MATERIALS: [&str; 3] = ["Sapphire", "Quartz", "Cubic Zirconia"];
    let all = |design: &str| -> Vec<(Shot, &'static str, String)> {
        SHOTS
            .iter()
            .flat_map(|&shot| {
                MATERIALS.map(|material| {
                    (shot, material, check_file_name(design, shot, material))
                })
            })
            .collect()
    };
    let distinct = |names: &[(Shot, &'static str, String)]| {
        names
            .iter()
            .map(|(_, _, name)| name.as_str())
            .collect::<HashSet<_>>()
            .len()
    };
    let pose = |shot: Shot| {
        if shot.tilted {
            "tilted 10 deg"
        } else {
            "table up"
        }
    };
    let tail = |shot: Shot, material: &str| {
        format!(" - check - {} - {} - {material}.png", pose(shot), shot.light)
    };

    let names = all("Pentalume");
    assert_eq!(distinct(&names), 12);
    for word in ["table up", "tilted 10 deg"] {
        let with = names.iter().filter(|(_, _, name)| name.contains(word));
        assert_eq!(with.count(), 6, "{word}");
    }
    for (shot, material, name) in &names {
        assert!(!name.contains("(2)"), "{name}");
        assert_eq!(name, &format!("Pentalume{}", tail(*shot, material)));
    }
    assert_eq!(
        check_file_name("Pentalume", SHOTS[3], "Cubic Zirconia"),
        "Pentalume - check - tilted 10 deg - Daylight - Cubic Zirconia.png"
    );

    let long = all(&"x".repeat(300));
    assert_eq!(distinct(&long), 12);
    for (shot, material, name) in &long {
        assert_eq!(name.chars().count(), 124, "{name}");
        assert!(name.ends_with(&tail(*shot, material)), "{name}");
    }

    let long_material = check_file_name("Pentalume", SHOTS[3], &"m".repeat(300));
    assert!(long_material.chars().count() <= 124, "{long_material}");
    assert!(
        long_material.starts_with("Pentalume - check - "),
        "{long_material}"
    );
    for (design, start) in [
        ("", "Untitled design - check - "),
        ("CON", "_CON - check - "),
        ("Round. ", "Round - check - "),
    ] {
        let name = check_file_name(design, SHOTS[0], "Sapphire");
        assert!(name.starts_with(start), "{name}");
    }
    let slashed = check_file_name("Pentalume", SHOTS[0], "A/B");
    assert!(slashed.ends_with(" - A_B.png"), "{slashed}");
}

/// The four stills of the set in `own`, as `set_of` takes them.
fn stills_in(own: &str) -> Vec<(Shot, RenderJobFile)> {
    SHOTS
        .map(|shot| {
            let mut still = still_job(own, false);
            still.design.material = own.to_owned();
            (shot, still)
        })
        .to_vec()
}

/// A stand-in for the copies of Copy to Materials: the still in each of `names`.
fn copies_of(still: &RenderJobFile, names: &[String]) -> Vec<RenderJobFile> {
    names
        .iter()
        .map(|name| {
            let mut copy = still.clone();
            copy.scene.material.name.clone_from(name);
            copy.design.material.clone_from(name);
            copy.token = new_job_token();
            copy
        })
        .collect()
}

/// The set of `stills` for "Pentalume" in `folder`, with [`copies_of`] as the copies.
fn pentalume_set(
    stills: Vec<(Shot, RenderJobFile)>,
    folder: &Path,
) -> Result<Vec<RenderJobFile>, String> {
    set_of(stills, folder, "Pentalume", |still, names| {
        Ok(copies_of(still, names))
    })
}

/// The set counts what it renders: the previewed material of the scene, not the name the
/// render context still holds.
#[test]
fn the_set_counts_the_material_it_renders() {
    let context = RenderContext {
        material_name: "Sapphire".into(),
        material_override: Some(GemMaterial::by_name("Quartz").expect("a built-in material")),
        ..RenderContext::default()
    };
    let scene = SceneSnapshot::capture(&Mutex::new(context)).expect("the material resolves");
    let stills: Vec<(Shot, RenderJobFile)> = SHOTS
        .map(|shot| {
            let still = build_still_job(
                &StillJobInputs {
                    scene: &scene,
                    params: ExportParams {
                        engine: EngineSpec::default(),
                        width: 16,
                        height: 16,
                        samples_per_pixel: 1,
                        max_bounces: 4,
                    },
                    color_space: ColorSpace::Srgb,
                    remote: &RemoteSelection::local_only(),
                    output: Path::new("check.png"),
                    label: check_label("Pentalume", shot, &scene.material.name),
                    design: DesignInfo::default(),
                    preset_label: shot.preset.to_string(),
                    adaptive: None,
                    path_cache: None,
                },
                1,
            )
            .expect("a still job");
            (shot, still)
        })
        .to_vec();
    let dir = tempfile::tempdir().expect("temp dir");
    let set = pentalume_set(stills, dir.path()).expect("built");
    assert_eq!(set.len(), 8);
    for (at, job) in set.iter().enumerate() {
        let material = ["Quartz", "Cubic Zirconia"][at % 2];
        assert_eq!(job.scene.material.name, material, "{at}");
    }
    assert_eq!(
        told(&SetEnd::Queued(set.len())),
        ("8 check renders queued.".to_owned(), MessageKind::Success)
    );
}

#[test]
fn a_check_set_is_built_and_added_whole() {
    let dir = tempfile::tempdir().expect("temp dir");
    let set = pentalume_set(stills_in("Sapphire"), dir.path()).expect("built");
    assert_eq!(set.len(), 12);
    let mut tokens: Vec<_> = set.iter().map(|job| job.token.clone()).collect();
    tokens.sort();
    tokens.dedup();
    assert_eq!(tokens.len(), 12);
    for (at, job) in set.iter().enumerate() {
        let material = ["Sapphire", "Quartz", "Cubic Zirconia"][at % 3];
        assert_eq!(job.scene.material.name, material, "{at}");
        assert_eq!(job.design.material, material, "{at}");
        let file = check_file_name("Pentalume", SHOTS[at / 3], material);
        assert_eq!(Ok(job.output.clone()), path_text(&dir.path().join(file)));
    }
    let quartz = pentalume_set(stills_in("Quartz"), dir.path()).expect("built");
    assert_eq!(quartz.len(), 8);

    let refused = set_of(
        stills_in("Sapphire"),
        dir.path(),
        "Pentalume",
        |_: &RenderJobFile, _: &[String]| Err("no such material".to_owned()),
    );
    assert_eq!(refused, Err("no such material".to_owned()));
    #[cfg(unix)]
    {
        let unwritable =
            pentalume_set(stills_in("Sapphire"), &super::tests_freeze::not_unicode());
        let sentence = pleochroma_render_jobs::paths::NOT_UNICODE_SENTENCE;
        assert_eq!(unwritable, Err(sentence.to_owned()));
    }

    let file = dir.path().join("queue.sqlite");
    let library = Database::new(file.to_str()).expect("vault");
    let library = Arc::new(Mutex::new(library));
    let vault = Vault::for_test(Arc::clone(&library), file.to_str().map(str::to_owned));
    let other = rusqlite::Connection::open(&file).expect("connection");
    other
        .execute_batch(
            "CREATE TRIGGER refuse BEFORE INSERT ON render_jobs \
             WHEN (SELECT COUNT(*) FROM render_jobs) = 4 \
             BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .expect("trigger");
    add_jobs(&vault, set.clone(), 7).expect_err("the fifth insert fails");
    let listed = || vault.read(Database::list_render_jobs).expect("list");
    assert_eq!(listed().len(), 0);

    other.execute_batch("DROP TRIGGER refuse").expect("drop");
    let ids = add_jobs(&vault, set.clone(), 7).expect("added");
    assert_eq!(ids.len(), 12);
    let outputs: Vec<String> = listed().into_iter().map(|meta| meta.output_path).collect();
    let wanted: Vec<String> = set.into_iter().map(|job| job.output).collect();
    assert_eq!(outputs, wanted);
}

#[test]
fn the_manual_names_the_check_files_as_the_program_does() {
    let topic = Page::topic("06-materials-and-refractive-index#the-material-check-set");
    let file = check_file_name("Pentalume", SHOTS[3], "Cubic Zirconia");
    assert!(topic.contains(&file), "{file}");
    let any = Shot {
        tilted: false,
        preset: "Light Tent",
        light: "\u{2039}light\u{203a}",
    };
    // The manual quotes a pattern with each filled-in part between angle marks.
    let pattern = check_label("\u{2039}design\u{203a}", any, "\u{2039}material\u{203a}")
        .replace("table up", "\u{2039}pose\u{203a}");
    assert_eq!(
        pattern,
        "\u{2039}design\u{203a} \u{b7} check \u{b7} \u{2039}pose\u{203a} \u{b7} \u{2039}light\u{203a} \u{b7} \u{2039}material\u{203a}"
    );
    assert!(topic.contains(&pattern), "{pattern}");
    assert!(!topic.contains("check \u{b7} material \u{b7} pose"));
}

#[test]
fn a_queued_output_is_not_reused_by_the_check_set() {
    let wanted = vec![(Path::new("out").join("Pentalume.png"), JobKindTag::Still); 8];
    let taken = vec![Path::new("out").join("Pentalume.png")];
    let outputs = free_outputs(&wanted, &taken, &|_| false);
    assert_eq!(outputs.iter().collect::<HashSet<_>>().len(), 8);
    assert!(
        !outputs.contains(&taken[0]),
        "a queued output is not reused"
    );
}
