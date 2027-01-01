//! The manual chapter on render jobs says that a job keeps its color zones, the export document
//! and the CLI README name the format of a Ray-Traced job with zones, and none of them says that
//! the engine drops the zones.

/// `text` with every run of white space collapsed to one space, so a sentence wrapped over
/// lines reads as one.
fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

const MANUAL: &str = include_str!("../../pleochroma-cut/docs/manual/23-render-jobs.md");
const README: &str = include_str!("../README.md");
const EXPORT: &str = include_str!("../../pleochroma-cut/docs/export.md");

#[test]
fn the_docs_say_a_ray_traced_job_keeps_its_zones() {
    for (name, text) in [
        ("manual chapter 23", MANUAL),
        ("export document", EXPORT),
        ("CLI README", README),
    ] {
        let text = flat(text);
        assert!(
            !text.contains("Ray-Traced job never carries zones"),
            "{name} still says a Ray-Traced job never carries zones"
        );
        assert!(
            !text.contains("the Ray-Traced engine renders the base color"),
            "{name} still says the Ray-Traced engine renders the base color"
        );
    }
    for (name, text) in [("export document", EXPORT), ("CLI README", README)] {
        let text = flat(text);
        assert!(
            ["format 10", "Format 10", "format: 10"]
                .iter()
                .any(|needle| text.contains(needle)),
            "{name} does not name format 10"
        );
    }
    let manual = flat(MANUAL);
    assert!(manual.contains(
        "It also keeps the stone as the picture showed it: its color zones (Chapter 29)"
    ));
    assert!(!manual.contains("`format:"));
    assert!(flat(README).contains("Format 10: a Ray-Traced job with color zones"));
}

const RENDERING: &str = include_str!("../../pleochroma-cut/docs/manual/09-rendering-and-export.md");
const VIEWING: &str = include_str!("../../pleochroma-cut/docs/manual/02-catalogue-and-viewing.md");
const PATTERNS: &str =
    include_str!("../../pleochroma-cut/docs/manual/29-custom-materials-and-color-patterns.md");
const SCENE: &str = include_str!("../../pleochroma-worker/docs/scene.md");
const OVERLAYS: &str =
    include_str!("../../pleochroma-cut/ui/components/solid_viewport/overlays.slint");
const PATTERN_SECTION: &str =
    include_str!("../../pleochroma-cut/ui/components/material_editor/color_pattern_section.slint");

/// The manual, the worker docs and the Slint notes say that the Ray-Traced engine renders
/// color zones, and no longer list zoning among what it omits or say it shows the base color.
#[test]
fn the_docs_say_the_ray_traced_engine_renders_color_zones() {
    for (name, text) in [
        ("manual chapter 9", RENDERING),
        ("manual chapter 2", VIEWING),
        ("manual chapter 29", PATTERNS),
        ("worker scene docs", SCENE),
        ("overlays.slint", OVERLAYS),
        ("color_pattern_section.slint", PATTERN_SECTION),
    ] {
        let text = flat(text);
        for stale in [
            "Ray-Traced shows the base color",
            "Ray-Traced has no zones",
            "haze, zoning",
            "haze, edge rounding or diffuse frost light. Energy past the bounce limit is omitted. This material",
            "scattering, zones and rounding",
        ] {
            assert!(!text.contains(stale), "{name} still says \"{stale}\"");
        }
    }
    assert!(flat(RENDERING).contains("Ray-Traced renders the zones on the processor"));
    assert!(flat(VIEWING).contains("it renders color zones"));
    assert!(flat(PATTERNS).contains("Patterns show in the Path-Traced and Ray-Traced views."));
    assert!(flat(PATTERNS).contains("The pattern. Ray-Traced renders the zones on the processor."));
    assert!(flat(SCENE).contains("it renders color zones"));
    assert!(
        flat(PATTERN_SECTION).contains("Patterns show in the Path-Traced and Ray-Traced views.")
    );
}
