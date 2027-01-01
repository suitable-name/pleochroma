//! The capture loop run with a recording renderer.

use glam::Vec3;
use pleochroma::optics::raytracer::Estimator::{self, Branching, ExitCollection};

use super::{SceneRenderer, capture_scenes};
use crate::scenes::{SceneBundle, all_scenes};

/// The estimator each golden scene is specified to run, written out by hand.
const SPECIFIED: [(&str, Estimator); 13] = [
    ("scene01", Branching),
    ("scene02", Branching),
    ("scene03", Branching),
    ("scene04", Branching),
    ("scene05", Branching),
    ("scene06", Branching),
    ("scene07", Branching),
    ("scene08", Branching),
    ("scene09", Branching),
    ("scene10", Branching),
    ("scene11", Branching),
    ("scene12", ExitCollection),
    ("scene13", ExitCollection),
];

/// Records the selected estimator of every scene it is asked to render.
struct Recording {
    selected: Option<Estimator>,
    rendered: Vec<(&'static str, Option<Estimator>)>,
    refused: Option<usize>,
}

impl SceneRenderer for Recording {
    fn select_estimator(&mut self, estimator: Estimator) {
        self.selected = Some(estimator);
    }

    fn accumulate(&mut self, scene: &SceneBundle, _accum: &mut [Vec3]) -> Result<(), String> {
        // The selection is taken, so a scene rendered without its own selection records none.
        self.rendered.push((scene.name, self.selected.take()));
        if self.refused == Some(self.rendered.len()) {
            return Err("refused".to_owned());
        }
        Ok(())
    }
}

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "gpu_golden_capture_loop_{name}_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the temp directory can be created");
    dir
}

/// Every one of the 13 scenes is rendered with the estimator it is specified
/// for and gets its file. Fails when a scene declares another estimator, when the loop renders a
/// scene without selecting its estimator, or when a scene is left out.
#[test]
fn every_scene_is_rendered_with_its_specified_estimator() {
    let dir = scratch("estimators");
    let scenes = all_scenes();
    let mut recording = Recording {
        selected: None,
        rendered: Vec::new(),
        refused: None,
    };
    capture_scenes(&scenes, &dir, &mut recording).expect("every scene renders");
    let written = scenes
        .iter()
        .filter(|scene| dir.join(format!("{}.f32", scene.name)).exists())
        .count();
    let _ = std::fs::remove_dir_all(&dir);

    assert_eq!(written, 13);
    assert_eq!(recording.rendered.len(), SPECIFIED.len());
    for ((name, estimator), (prefix, specified)) in recording.rendered.iter().zip(SPECIFIED) {
        assert!(name.starts_with(prefix), "{name} is not {prefix}");
        assert_eq!(*estimator, Some(specified), "{name}");
    }
}

/// A scene that does not render ends the capture with its name, and nothing
/// after it is rendered. Fails when the loop goes on and publishes an incomplete capture.
#[test]
fn a_scene_that_does_not_render_ends_the_capture() {
    let dir = scratch("refused");
    let scenes = all_scenes();
    let mut recording = Recording {
        selected: None,
        rendered: Vec::new(),
        refused: Some(2),
    };
    let result = capture_scenes(&scenes, &dir, &mut recording);
    let second_written = dir.join(format!("{}.f32", scenes[1].name)).exists();
    let _ = std::fs::remove_dir_all(&dir);

    let reason = result.expect_err("the second scene is refused");
    assert!(reason.contains(scenes[1].name), "{reason}");
    assert_eq!(recording.rendered.len(), 2);
    assert!(!second_written);
}
