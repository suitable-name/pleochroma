//! The decisions of the Tools page about the picture and the engine, apart from the window:
//! the picture's file name, the question before a picture is replaced, the sample count each
//! engine remembers, and the words of a render that is running or being cancelled.

use std::path::{Path, PathBuf};

/// The Ray-Traced engine takes only these sample counts (anti-aliasing taps).
pub(super) const RAY_SAMPLES: [u32; 4] = [1, 4, 8, 16];

/// The sample count a Path-Traced render starts with.
const PATH_DEFAULT: &str = "256";

/// The sample count a Ray-Traced render starts with.
const RAY_DEFAULT: &str = "4";

/// The picture's path for the text typed or chosen: the same path when it already ends in
/// `.png` (any case), otherwise `.png` is added after the whole name, so `shot.v2` becomes
/// `shot.v2.png` and nothing the owner typed is cut off.
pub(super) fn picture_path(path: PathBuf) -> PathBuf {
    if path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("png"))
    {
        return path;
    }
    let mut name = path.into_os_string();
    name.push(".png");
    PathBuf::from(name)
}

/// The picture proposed for a scene file: the scene's own name with the extension `png`.
pub(super) fn picture_for_scene(scene: &Path) -> PathBuf {
    let mut picture = scene.to_path_buf();
    picture.set_extension("png");
    picture
}

/// Whether the text names a folder (it ends in a separator) rather than a file.
pub(super) fn names_a_folder(text: &str) -> bool {
    text.ends_with('/') || text.ends_with('\\')
}

/// What to do about a picture that already exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Overwrite {
    /// Nothing is there, or the owner already said yes to this very file: render.
    Go,
    /// A picture is there and the owner has not been asked: ask first.
    Ask,
}

/// The question before a picture is replaced. `confirmed` is the file the owner already agreed
/// to replace (pressing Render again); another file asks again.
pub(super) fn overwrite_step(exists: bool, confirmed: Option<&Path>, out: &Path) -> Overwrite {
    if exists && confirmed != Some(out) {
        Overwrite::Ask
    } else {
        Overwrite::Go
    }
}

/// The sentence that asks before a picture is replaced.
pub(super) fn overwrite_question(out: &Path) -> String {
    let name = out.file_name().map_or_else(
        || out.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    format!("{name} already exists. Press Render again to replace it, or choose another name.")
}

/// The sample count each engine had last, so switching engines and back keeps what the owner
/// typed instead of replacing it.
#[derive(Debug, Clone)]
pub(super) struct SampleMemory {
    path: String,
    ray: String,
    on_ray: bool,
}

impl SampleMemory {
    /// A memory for a page that starts on the Path-Traced engine.
    pub(super) fn new() -> Self {
        Self {
            path: PATH_DEFAULT.to_owned(),
            ray: RAY_DEFAULT.to_owned(),
            on_ray: false,
        }
    }

    /// The engine is now `to_ray` while the field shows `current`: remembers `current` for the
    /// engine that was left and returns the text the field shows now (the new engine's own
    /// count; the Ray-Traced one is always one the engine takes).
    pub(super) fn switched(&mut self, to_ray: bool, current: &str) -> String {
        if to_ray == self.on_ray {
            return current.to_owned();
        }
        if self.on_ray {
            current.clone_into(&mut self.ray);
        } else {
            current.clone_into(&mut self.path);
        }
        self.on_ray = to_ray;
        if to_ray {
            let valid = self
                .ray
                .trim()
                .parse::<u32>()
                .is_ok_and(|n| RAY_SAMPLES.contains(&n));
            if !valid {
                RAY_DEFAULT.clone_into(&mut self.ray);
            }
            self.ray.clone()
        } else {
            if self.path.trim().is_empty() {
                PATH_DEFAULT.clone_into(&mut self.path);
            }
            self.path.clone()
        }
    }
}

/// The status line of a render that runs for `seconds`; "Cancelling…" from the click on Cancel
/// until the render has ended (the GPU start and the shader build cannot be interrupted).
pub(super) fn status_line(cancelling: bool, elapsed: &str) -> String {
    let verb = if cancelling {
        "Cancelling"
    } else {
        "Rendering"
    };
    format!("{verb}\u{2026} {elapsed}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name that has another extension keeps it; only a missing `.png` is added.
    #[test]
    fn a_typed_name_keeps_everything_it_has() {
        assert_eq!(
            picture_path(PathBuf::from("shot.v2")),
            PathBuf::from("shot.v2.png")
        );
        assert_eq!(
            picture_path(PathBuf::from("shot")),
            PathBuf::from("shot.png")
        );
        assert_eq!(
            picture_path(PathBuf::from("a/shot.png")),
            PathBuf::from("a/shot.png")
        );
        assert_eq!(
            picture_path(PathBuf::from("a/SHOT.PNG")),
            PathBuf::from("a/SHOT.PNG")
        );
        assert_eq!(
            picture_path(PathBuf::from("a/b.jpg")),
            PathBuf::from("a/b.jpg.png")
        );
    }

    /// A path that ends in a separator names a folder, not a file.
    #[test]
    fn a_folder_is_not_a_picture_name() {
        assert!(names_a_folder("C:\\out\\"));
        assert!(names_a_folder("out/"));
        assert!(!names_a_folder("out/shot"));
    }

    #[test]
    fn the_picture_proposed_for_a_scene_takes_its_name() {
        assert_eq!(
            picture_for_scene(Path::new("a/b.json")),
            PathBuf::from("a/b.png")
        );
        assert_eq!(picture_for_scene(Path::new("c")), PathBuf::from("c.png"));
    }

    /// An existing picture is asked about once; the second press on the same file
    /// goes on, and another file asks again.
    #[test]
    fn an_existing_picture_is_asked_about_before_it_is_replaced() {
        let out = Path::new("a/shot.png");
        assert_eq!(overwrite_step(false, None, out), Overwrite::Go);
        assert_eq!(overwrite_step(true, None, out), Overwrite::Ask);
        assert_eq!(overwrite_step(true, Some(out), out), Overwrite::Go);
        assert_eq!(
            overwrite_step(true, Some(Path::new("a/other.png")), out),
            Overwrite::Ask
        );
        let question = overwrite_question(out);
        assert!(
            question.starts_with("shot.png already exists."),
            "{question}"
        );
    }

    /// Coming back from the Ray-Traced engine, the Path-Traced count the owner had
    /// is still there, also when it is one of 1, 4, 8 or 16.
    #[test]
    fn each_engine_remembers_its_own_sample_count() {
        let mut memory = SampleMemory::new();
        assert_eq!(
            memory.switched(true, "256"),
            "4",
            "the Ray engine starts at 4"
        );
        assert_eq!(
            memory.switched(false, "8"),
            "256",
            "the Path engine comes back to its count"
        );
        assert_eq!(
            memory.switched(true, "512"),
            "8",
            "the Ray engine keeps the 8 it had"
        );
        let mut odd = SampleMemory::new();
        assert_eq!(odd.switched(true, "16"), "4");
        assert_eq!(
            odd.switched(false, "16"),
            "16",
            "a Path count of 16 is not replaced"
        );
    }

    #[test]
    fn a_ray_count_the_engine_does_not_take_is_replaced_and_the_same_engine_is_left_alone() {
        let mut memory = SampleMemory::new();
        assert_eq!(
            memory.switched(false, "300"),
            "300",
            "no change of engine, no change of text"
        );
        memory.switched(true, "300");
        memory.switched(false, "300");
        assert_eq!(
            memory.switched(true, "300"),
            "4",
            "300 is no Ray count; it is not kept"
        );
    }

    /// Cancel changes the line at once, and it keeps the time.
    #[test]
    fn cancelling_is_said_until_the_render_ends() {
        assert_eq!(status_line(false, "9 s"), "Rendering\u{2026} 9 s");
        assert_eq!(status_line(true, "9 s"), "Cancelling\u{2026} 9 s");
    }
}
