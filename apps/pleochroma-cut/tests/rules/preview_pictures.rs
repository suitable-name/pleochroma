//! What a library preview is made of is written once: its scene, its studio light and the hash of
//! its stored key.

use pleochroma_cut_test_support::app_source::production_sources;
use pleochroma_rules::SourceText;

use crate::hits;

/// A form, where it is looked for, and how often each shipped file there may hold it.
type Place = (&'static str, &'static str, &'static [(&'static str, usize)]);

const PLACES: [Place; 7] = [
    // A field of every scene literal, so its count is the number of scenes written by hand.
    (
        "camera_pan:",
        "src/bridge/preview_render",
        &[("src/bridge/preview_render.rs", 1)],
    ),
    ("EnvironmentSource::Studio {", "src/bridge/preview_render", &[]),
    // A hash written by hand multiplies this way.
    ("wrapping_mul(", "src/bridge/preview_render", &[]),
    // The short form of the fingerprint and the start of a batch read the setting; no picture
    // does it by itself.
    (
        "PreviewOptics::current(",
        "src/",
        &[
            ("src/bridge/preview_render/fingerprint.rs", 1),
            ("src/gui/batch/preview/wiring.rs", 1),
        ],
    ),
    // The shared encoder is the one PNG writer of the previews.
    (".write_to(", "src/bridge/preview_render", &[]),
    // A preview that the card draws goes through the stream.
    ("GpuBackend", "src/bridge/preview_render", &[]),
    // Every lane sends the job of the resolved design.
    (
        "PreviewJob {",
        "src/",
        &[("src/gui/batch/preview/engine/resolve.rs", 1)],
    ),
];

/// How often each file of `sources` under `folder` holds `form` in its code.
fn found(sources: &[SourceText], folder: &str, form: &str) -> Vec<(String, usize)> {
    sources
        .iter()
        .filter(|source| source.path().starts_with(folder))
        .filter_map(|source| {
            let count = hits("preview_pictures", source, &[form]).len();
            (count > 0).then(|| (source.path().to_owned(), count))
        })
        .collect()
}

#[test]
fn what_a_preview_is_made_of_is_written_once() {
    let sources = production_sources();
    for (form, folder, allowed) in PLACES {
        let allowed: Vec<(String, usize)> = allowed
            .iter()
            .map(|&(path, count)| (path.to_owned(), count))
            .collect();
        assert_eq!(found(&sources, folder, form), allowed, "{form}");
    }

    for (text, count) in [
        ("fn f() { let s = SceneState { camera_pan: [0.0; 2], ..x }; }", 1),
        ("// SceneState { camera_pan: [0.0; 2] }", 0),
    ] {
        let sample = SourceText::new("a.rs", text).expect("a Rust file is read");
        assert_eq!(hits("preview_pictures", &sample, &["camera_pan:"]).len(), count, "{text}");
    }
}
