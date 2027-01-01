//! The stored records: round trips bit for bit, versions, damage and every refusal of
//! `validate`.

use pleochroma::{
    geometry::tool::ToolPrimitive,
    renderer::engine::{EngineSpec, RenderEngine},
};

use super::*;
use crate::{
    still_queue::record::{StillLight, StillMap, StillOptical, StillSurfaces, Unread},
    storage_keys::sha256_hex,
};

/// A scene reads back with every number's bits, and without the run-time map number.
#[test]
fn a_scene_reads_back_bit_for_bit() {
    let mut scene = scene();
    scene.spec.camera.yaw = 0.1_f32 + 0.2;
    scene.spec.lighting.exposure = f32::from_bits(0x3f80_0001);
    scene.spec.planes[0].d = -(1.0_f32 / 3.0);
    scene.spec.hdr_id = Some(7);
    let text = scene.encode().expect("the scene encodes");
    let back = StillScene::decode(&text).expect("the scene decodes");
    assert_eq!(back.spec.camera.yaw.to_bits(), (0.1_f32 + 0.2).to_bits());
    assert_eq!(back.spec.lighting.exposure.to_bits(), 0x3f80_0001);
    assert_eq!(
        back.spec.planes[0].d.to_bits(),
        (-(1.0_f32 / 3.0)).to_bits()
    );
    assert_eq!(back.spec.hdr_id, None);
    scene.spec.hdr_id = None;
    assert_eq!(back, scene);
}

/// The stored names and values of the optical inputs: `has_hdr` and `frosted` are bools.
#[test]
fn the_optical_inputs_keep_their_stored_form() {
    let text = concat!(
        "{\"layers\":[true,false,false,false],\"opacity\":0.5,\"map_mode\":false,",
        "\"high_contrast\":false,\"scintillation\":false,\"material_name\":\"Diamond\",",
        "\"lighting_preset\":0,\"has_hdr\":true,\"head_shadow_deg\":0.0,\"distance\":3.0,",
        "\"frosted\":false,\"pose\":[0.0,0.0]}"
    );
    let optical: StillOptical = serde_json::from_str(text).expect("the stored form reads");
    assert_eq!(optical.light, StillLight::HdrMap);
    assert_eq!(optical.surfaces, StillSurfaces::Polished);
    assert_eq!(
        serde_json::to_string(&optical).expect("the record encodes"),
        text
    );
}

#[test]
fn a_number_that_is_not_finite_is_refused_before_writing() {
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut scene = scene();
        scene.spec.lighting.exposure = bad;
        let error = scene.encode().expect_err("not finite");
        assert!(error.contains("not finite"), "{error}");
    }
    assert!(scene().encode().is_ok());
}

#[test]
fn versions_and_damage_are_told_apart() {
    let mut page = Page::default();
    page.add();
    let meta = page.jobs[&1].clone();
    let newer = meta.replacen("\"version\":1", "\"version\":2", 1);
    assert_eq!(StillMeta::decode(&newer), Err(Unread::Newer));
    let older = meta.replacen("\"version\":1", "\"version\":0", 1);
    assert_eq!(StillMeta::decode(&older).map(|m| m.id), Ok(1));
    assert!(matches!(
        StillMeta::decode("not a record"),
        Err(Unread::Damaged(_))
    ));
    let strange = meta.replacen("\"queued\"", "\"asleep\"", 1);
    assert!(matches!(
        StillMeta::decode(&strange),
        Err(Unread::Damaged(_))
    ));

    let scene_text = page.scenes[&1].clone();
    let newer = scene_text.replacen("\"version\":1", "\"version\":2", 1);
    assert_eq!(StillScene::decode(&newer), Err(Unread::Newer));
}

/// A tool of an unknown kind.
fn broken_tool() -> ToolPrimitive {
    ToolPrimitive {
        kind: 99,
        sweep_kind: 0,
        pad: [0, 0],
        origin: [0.0; 4],
        axis: [0.0, 1.0, 0.0, 0.0],
        profile: [0.0; 4],
        sweep_dir: [0.0; 4],
    }
}

/// A part of a refusal's sentence, and the change of a good scene that earns it.
type Breakage = (&'static str, Box<dyn Fn(&mut StillScene)>);

/// Each rule of `validate` refuses its own broken scene; the unbroken one passes.
#[test]
fn validate_refuses_each_broken_scene() {
    assert_eq!(scene().validate(None), Ok(()));
    let ray = EngineSpec {
        engine: RenderEngine::RayTraced,
        ..EngineSpec::default()
    };
    let broken: [Breakage; 11] = [
        ("outside 1 to 4096", Box::new(|s| s.spec.width = 0)),
        ("outside 1 to 4096", Box::new(|s| s.spec.height = 4097)),
        ("samples per pixel", Box::new(|s| s.samples = 8)),
        (
            "samples per pixel",
            Box::new(move |s| {
                s.engine = ray;
                s.samples = 16;
            }),
        ),
        ("color space", Box::new(|s| s.color_space = 3)),
        (
            "not denoised",
            Box::new(move |s| {
                s.engine = ray;
                s.samples = 8;
                s.denoise = true;
            }),
        ),
        (
            "Denoise is available",
            Box::new(|s| {
                s.denoise = true;
                s.spec.width = 4096;
                s.spec.height = 2048;
            }),
        ),
        ("no facet planes", Box::new(|s| s.spec.planes.clear())),
        (
            "not a built-in preset",
            Box::new(|s| s.spec.material = MaterialSpec::catalogue("Nothing")),
        ),
        ("Tool 1", Box::new(|s| s.tools.push(broken_tool()))),
        (
            "facet_surfaces",
            Box::new(|s| s.effects.facet_surfaces = vec![0; 7]),
        ),
    ];
    for (expected, breaks) in &broken {
        let mut scene = scene();
        breaks(&mut scene);
        let error = scene.validate(None).expect_err(expected);
        assert!(error.contains(expected), "{expected}: {error}");
    }
    let mut camera = scene();
    camera.spec.camera.distance = 0.0;
    let error = camera.validate(None).expect_err("no camera");
    assert!(error.contains("camera"), "{error}");
}

/// A diagnostic job of a size that cannot hold its legend is refused, when it is added and
/// when a stored one is loaded; the same size without diagnostics stays allowed.
///
/// Fails when only the size's range is checked.
#[test]
fn a_diagnostic_picture_too_small_for_its_legend_is_refused() {
    let optical: StillOptical = serde_json::from_str(concat!(
        "{\"layers\":[true,true,true,true],\"opacity\":0.5,\"map_mode\":true,",
        "\"high_contrast\":false,\"scintillation\":true,\"material_name\":\"Diamond\",",
        "\"lighting_preset\":0,\"has_hdr\":false,\"head_shadow_deg\":0.0,\"distance\":3.0,",
        "\"frosted\":false,\"pose\":[0.0,0.0]}"
    ))
    .expect("the stored form reads");
    for (width, height) in [(1, 1), (5, 480), (640, 32), (4096, 1)] {
        let mut scene = scene();
        scene.spec.width = width;
        scene.spec.height = height;
        assert_eq!(scene.validate(None), Ok(()), "{width} x {height}, plain");
        scene.optical = Some(optical.clone());
        let error = scene.validate(None).expect_err("no room for the legend");
        assert!(error.contains("too small"), "{error}");
    }
    let mut roomy = scene();
    roomy.spec.width = 640;
    roomy.spec.height = 480;
    roomy.optical = Some(optical);
    assert_eq!(roomy.validate(None), Ok(()));
}

#[test]
fn a_named_map_must_be_present_and_match() {
    let mut scene = scene();
    scene.map = Some(StillMap {
        sha256: sha256_hex(b"map"),
        name: "sky.hdr".to_string(),
    });
    assert_eq!(scene.validate(Some(b"map")), Ok(()));
    assert_eq!(
        scene.validate(None),
        Err("The HDR map of this job is missing.".to_string())
    );
    assert_eq!(
        scene.validate(Some(b"other")),
        Err("The stored HDR map is not the 'sky.hdr' this job was added with.".to_string())
    );
}

/// A record of a newer version stays in the store, is shown as one line, is never
/// run or moved, and only Delete removes it.
#[test]
fn an_unread_record_is_kept_and_only_deleted() {
    let mut page = Page::three();
    let newer = page.jobs[&2].replacen("\"version\":1", "\"version\":2", 1);
    page.jobs.insert(2, newer.clone());
    page.reload(false);
    assert_eq!(page.ids(), [1, 3]);
    let view = page.queue.view(None, false);
    assert_eq!(view.list.rows.len(), 3);
    assert_eq!(view.list.rows[2].label, "Saved by a newer version");
    assert_eq!(view.list.queue_status, "2 waiting");
    assert_eq!(
        page.queue.plan(
            Command::Row(2, pleochroma_render_jobs::state::JobCommand::Pause),
            NOW
        ),
        Err(Refusal::Unreadable)
    );
    page.run(Command::ClearFinished);
    assert_eq!(page.render_next().0, 1);
    assert_eq!(page.jobs[&2], newer);
    page.run(Command::Row(
        2,
        pleochroma_render_jobs::state::JobCommand::Delete,
    ));
    assert!(!page.jobs.contains_key(&2) && !page.scenes.contains_key(&2));
    // A new job never takes a used id.
    page.add();
    assert_eq!(page.ids(), [1, 3, 4]);
}

/// The list carries the id of every job, also of a record that is not read.
#[test]
fn an_unread_record_is_listed_under_its_own_id() {
    let mut page = Page::three();
    let newer = page.jobs[&2].replacen("\"version\":1", "\"version\":2", 1);
    page.jobs.insert(2, newer);
    page.reload(false);
    let view = page.queue.view(None, false);
    let ids: Vec<i32> = view.list.rows.iter().map(|row| row.id).collect();
    assert_eq!(ids, [1, 3, 2]);
    assert_eq!(view.list.rows[2].label, "Saved by a newer version");
}
