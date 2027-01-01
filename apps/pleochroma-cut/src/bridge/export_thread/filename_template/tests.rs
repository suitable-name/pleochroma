//! Tests of `filename_template`: variables, sanitising, the extension and collision handling.

use super::*;
use crate::local_time::{self, WallClock};
use pleochroma_cut_test_support::{app_source::source, markdown::Page};
use std::{collections::BTreeSet, path::PathBuf, time::Duration};

fn ctx() -> TemplateContext {
    TemplateContext {
        design: "Solitaire Round".to_string(),
        designer: "Marcel Tolkowsky".to_string(),
        shape: "Round".to_string(),
        material: "Diamond".to_string(),
        ri: "2.417".to_string(),
        width: 1920,
        height: 1080,
        spp: 256,
        bounces: 12,
        colorspace: "sRGB".to_string(),
        preset: String::new(),
        lighting: "Gem Studio Ring Lights".to_string(),
        yaw_deg: 34.377_2,
        pitch_deg: 25.78,
        distance: 2.4,
        exposure: 1.0,
    }
}

/// A fixed instant on a clock without an offset, for the tests that call [`render`].
fn fixed_now() -> NameClock {
    NameClock {
        unix_seconds: 1_709_618_828,
        wall: WallClock::with_offset(1_709_618_828, 0),
    }
}

// ---- render: every variable -------------------------------------------------------

/// Every `{name}` of lower-case letters in `text`.
fn placeholders(text: &str) -> BTreeSet<String> {
    text.split('{')
        .skip(1)
        .filter_map(|rest| rest.split_once('}'))
        .map(|(name, _)| name)
        .filter(|name| !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_lowercase()))
        .map(str::to_owned)
        .collect()
}

/// The names in front of `=>` in the lines of `source` between `fn substitute` and
/// `_ => return None`.
fn arms(source: &str) -> BTreeSet<String> {
    source
        .lines()
        .skip_while(|line| !line.contains("fn substitute"))
        .take_while(|line| !line.contains("_ => return None"))
        .filter_map(|line| line.split_once("=>"))
        .filter_map(|(pattern, _)| pattern.trim().strip_prefix('"')?.strip_suffix('"'))
        .map(str::to_owned)
        .collect()
}

/// The dialog's hint line, the manual and the code know the same variables.
#[test]
fn every_listed_placeholder_works_and_every_working_one_is_listed() {
    let hint = source("ui/components/export_dialog/output_location.slint")
        .literals()
        .into_iter()
        .find(|literal| literal.text.starts_with("{design} {designer}"))
        .expect("the hint line of the filename template")
        .text;
    let manual = Page::topic("09-rendering-and-export#output-location");
    let code = arms(
        &source("src/bridge/export_thread/filename_template/mod.rs").code_and_strings(),
    );

    assert_eq!(placeholders(&hint), code, "the hint line");
    assert_eq!(placeholders(&manual), code, "the manual");
    assert_eq!(code.len(), 19);
    assert_eq!(code.first().map(String::as_str), Some("bounces"));
    assert_eq!(code.last().map(String::as_str), Some("yaw"));
    for name in &code {
        let rendered = render(&format!("{{{name}}}"), &ctx(), fixed_now());
        assert!(
            !rendered.contains('{') && !rendered.contains('}'),
            "{{{name}}} must substitute to a real value, got {rendered:?}"
        );
    }

    let only_a = BTreeSet::from(["a".to_owned()]);
    assert_eq!(placeholders("{a} {B} {} {ab"), only_a);
    assert_eq!(
        arms("fn substitute\n\"a\" => 1,\n_ => return None\n\"b\" => 2"),
        only_a
    );
}

/// `{timestamp}` tells apart two names of the default template made one second apart.
#[test]
fn the_default_template_gives_two_names_one_second_apart() {
    let later = NameClock {
        unix_seconds: 1_709_618_829,
        wall: WallClock::with_offset(1_709_618_829, 0),
    };
    assert_eq!(
        render(DEFAULT_TEMPLATE, &ctx(), fixed_now()),
        "gem_export_Diamond_1920x1080_256spp_1709618828"
    );
    assert_eq!(
        render(DEFAULT_TEMPLATE, &ctx(), later),
        "gem_export_Diamond_1920x1080_256spp_1709618829"
    );
}

#[test]
fn render_substitutes_string_variables_verbatim() {
    let rendered = render("{design}-{designer}-{shape}-{ri}", &ctx(), fixed_now());
    assert_eq!(rendered, "Solitaire Round-Marcel Tolkowsky-Round-2.417");
}

#[test]
fn render_substitutes_numeric_variables() {
    let rendered = render("{width}x{height}_{spp}spp_{bounces}b", &ctx(), fixed_now());
    assert_eq!(rendered, "1920x1080_256spp_12b");
}

#[test]
fn render_formats_angles_and_floats_to_a_fixed_precision() {
    let rendered = render("{yaw}_{pitch}_{distance}_{exposure}", &ctx(), fixed_now());
    assert_eq!(rendered, "34.4_25.8_2.40_1.00");
}

#[test]
fn date_and_time_in_a_name_are_the_wall_clock_and_the_timestamp_is_not() {
    let template = "{date}_{time}_{timestamp}";
    let in_zone = |offset| {
        let now = NameClock {
            unix_seconds: 1_798_068_600,
            wall: WallClock::with_offset(1_798_068_600, offset),
        };
        render(template, &ctx(), now)
    };
    assert_eq!(in_zone(3_600), "2026-12-24_00-30-00_1798068600");
    assert_eq!(in_zone(0), "2026-12-23_23-30-00_1798068600");
    assert_eq!(
        render(template, &ctx(), fixed_now()),
        "2024-03-05_06-07-08_1709618828"
    );
}

#[test]
fn the_names_of_exports_and_video_folders_follow_the_clock_of_the_computer() {
    for offset in [43_200, -43_200] {
        let name = local_time::with_test_offset(offset, || {
            resolve_export_name("{timestamp}_{date}_{time}", &ctx())
        });
        let seconds: i64 = name
            .split('_')
            .next()
            .and_then(|first| first.parse().ok())
            .expect("the count leads the name");
        let (year, month, day, hour, minute, second) =
            WallClock::with_offset(seconds, offset).civil();
        assert_eq!(
            name,
            format!(
                "{seconds}_{year:04}-{month:02}-{day:02}_{hour:02}-{minute:02}-{second:02}.png"
            )
        );
    }
    let (before, after) = local_time::with_test_offset(0, || {
        (
            NameClock::at(SystemTime::UNIX_EPOCH - Duration::from_secs(5)),
            NameClock::at(SystemTime::UNIX_EPOCH + Duration::from_millis(1_500)),
        )
    });
    assert_eq!((before.unix_seconds, after.unix_seconds), (0, 1));
}

#[test]
fn render_substitutes_preset_and_lighting() {
    let mut with_preset = ctx();
    with_preset.preset = "Dramatic Spotlight".to_string();
    let rendered = render("{preset}_{lighting}", &with_preset, fixed_now());
    assert_eq!(rendered, "Dramatic Spotlight_Gem Studio Ring Lights");
}

#[test]
fn render_substitutes_colorspace() {
    assert_eq!(
        render("{colorspace}", &ctx(), fixed_now()),
        "sRGB".to_string()
    );
}

// ---- render: unknown/malformed variables ------------------------------------------

#[test]
fn unknown_variables_pass_through_literally() {
    let rendered = render("{material}_{totallyMadeUp}", &ctx(), fixed_now());
    assert_eq!(rendered, "Diamond_{totallyMadeUp}");
}

#[test]
fn an_unterminated_brace_is_emitted_literally_rather_than_panicking() {
    let rendered = render("{material}_{oops", &ctx(), fixed_now());
    assert_eq!(rendered, "Diamond_{oops");
}

#[test]
fn empty_braces_pass_through_literally() {
    let rendered = render("a{}b", &ctx(), fixed_now());
    assert_eq!(rendered, "a{}b");
}

// ---- resolved export names: sanitising ----------------------------------------------

#[test]
fn forbidden_characters_in_a_design_title_are_sanitised() {
    let mut c = ctx();
    c.design = "Ashoka® / \"Cut\": v2?*<>|".to_string();
    let name = resolve_export_name(DESIGN_ONLY, &c);
    for forbidden in ['/', '\\', ':', '"', '?', '*', '<', '>', '|'] {
        assert!(
            !name.contains(forbidden),
            "{name:?} must not contain {forbidden:?}"
        );
    }
}

#[test]
fn directory_traversal_via_a_scraped_title_cannot_escape_the_export_dir() {
    let mut c = ctx();
    c.design = "../../../etc/passwd".to_string();
    let name = resolve_export_name(DESIGN_ONLY, &c);
    assert!(!name.contains(['/', '\\']), "{name:?} holds a separator");
    assert_eq!(
        Path::new(&name).components().count(),
        1,
        "{name:?} must be a single path component"
    );
}

/// A template that is the design's name alone.
const DESIGN_ONLY: &str = "{design}";

#[test]
fn a_reserved_windows_device_name_is_not_used_verbatim() {
    let mut c = ctx();
    c.design = "CON".to_string();
    let name = resolve_export_name(DESIGN_ONLY, &c);
    let stem = Path::new(&name).file_stem().unwrap().to_string_lossy();
    assert_ne!(stem.to_ascii_uppercase(), "CON");
    for (design, expected) in [
        ("COM\u{b9}", "_COM\u{b9}.png"),
        ("conin$", "_conin$.png"),
        ("CON .x", "_CON .x.png"),
    ] {
        c.design = design.to_string();
        assert_eq!(resolve_export_name(DESIGN_ONLY, &c), expected);
    }
}

#[test]
fn trailing_dots_and_spaces_are_trimmed() {
    let mut c = ctx();
    c.design = "Trailing Title. ".to_string();
    let name = resolve_export_name(DESIGN_ONLY, &c);
    let stem = Path::new(&name).file_stem().unwrap().to_string_lossy();
    assert_eq!(stem, "Trailing Title");
}

/// The DEFAULT template includes `{material}`, and a material name with a space must
/// survive it, not just the exotic scraped-`{design}` case above.
#[test]
fn a_material_name_with_a_space_survives_the_default_template() {
    let mut c = ctx();
    c.material = "Cubic Zirconia".to_string();
    let name = resolve_export_name(DEFAULT_TEMPLATE, &c);
    assert!(
        name.contains("Cubic Zirconia"),
        "expected the material name preserved verbatim (spaces are valid filename \
             characters) in {name:?}"
    );
}

/// A free-typed custom material name is exactly as untrusted as a scraped design
/// title, so it must go through the same sanitising pass.
#[test]
fn a_custom_material_name_with_forbidden_characters_is_sanitised() {
    let mut c = ctx();
    c.material = "My/Weird:Material*Name".to_string();
    let name = resolve_export_name(DEFAULT_TEMPLATE, &c);
    for forbidden in ['/', ':', '*'] {
        assert!(
            !name.contains(forbidden),
            "{name:?} must not contain {forbidden:?}"
        );
    }
}

/// A rendered result that sanitises down to nothing must still fall back to a valid,
/// non-empty name rather than handing publication an empty name.
#[test]
fn an_all_dots_template_falls_back_to_a_non_empty_name() {
    let mut c = ctx();
    c.design = "...".to_string();
    c.material = String::new();
    let name = resolve_export_name("{design}{material}", &c);
    let stem = Path::new(&name).file_stem().unwrap().to_string_lossy();
    assert!(!stem.is_empty(), "must never resolve to an empty filename");
}

#[test]
fn an_entirely_empty_template_falls_back_to_a_non_empty_name() {
    let mut c = ctx();
    c.design = String::new();
    c.material = String::new();
    let name = resolve_export_name("{design}{material}", &c);
    let stem = Path::new(&name).file_stem().unwrap().to_string_lossy();
    assert!(!stem.is_empty(), "must never resolve to an empty filename");
}

/// DT10-3: fails when a DEL character stays in the name, a long title is not cut to 120
/// characters, or a template ending in `.png` loses or doubles its suffix on the way.
#[test]
fn picture_names_use_the_shared_stem_rule() {
    let mut c = ctx();
    c.design = "a\u{7f}b".to_string();
    assert_eq!(resolve_export_name(DESIGN_ONLY, &c), "a_b.png");
    c.design = "x".repeat(300);
    let cut = "x".repeat(120);
    assert_eq!(resolve_export_name(DESIGN_ONLY, &c), format!("{cut}.png"));
    assert_eq!(
        resolve_export_name("{design}.PNG", &c),
        format!("{cut}.PNG")
    );
    assert_eq!(resolve_export_name("CON.png", &c), "_CON.png");
}

// ---- resolved export names: extension -------------------------------------------------

#[test]
fn a_template_missing_an_extension_gets_png_appended() {
    let name = resolve_export_name("{material}", &ctx());
    let extension = Path::new(&name).extension().and_then(|e| e.to_str());
    assert_eq!(extension, Some("png"));
}

#[test]
fn a_template_already_ending_in_png_is_not_double_suffixed() {
    let name = resolve_export_name("{material}.png", &ctx());
    assert!(!name.to_ascii_lowercase().ends_with(".png.png"));
    assert!(name.to_ascii_lowercase().ends_with(".png"));
}

// ---- Filename resolution and publication ------------------------------------------

fn publish_named(dir: &Path, template: &str, context: &TemplateContext, bytes: &[u8]) -> PathBuf {
    let candidate = dir.join(resolve_export_name(template, context));
    super::super::publication::publish(
        &candidate,
        bytes,
        None,
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap()
    .unwrap()
}

#[test]
fn a_colliding_template_appends_a_numbered_suffix_rather_than_overwriting() {
    let dir = tempfile::tempdir().unwrap();
    let template = "{material}_{width}x{height}";
    let context = ctx();

    let first = publish_named(dir.path(), template, &context, b"first png");
    let second = publish_named(dir.path(), template, &context, b"second png");
    let third = publish_named(dir.path(), template, &context, b"third png");
    assert_ne!(first, second);
    assert!(
        second
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .ends_with("(2)")
    );
    assert!(
        third
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .ends_with("(3)")
    );
    assert_eq!(std::fs::read(first).unwrap(), b"first png");
    assert_eq!(std::fs::read(second).unwrap(), b"second png");
    assert_eq!(std::fs::read(third).unwrap(), b"third png");
}

#[test]
fn the_published_filename_equals_the_resolved_name_without_collisions() {
    let dir = tempfile::tempdir().unwrap();
    let mut context = ctx();
    context.design = "Ashoka / \"Cut\"".to_string();
    for template in [
        "{design}_{material}_{width}x{height}",
        "{design}",
        "",
        "CON",
    ] {
        let name = resolve_export_name(template, &context);
        let output = publish_named(dir.path(), template, &context, b"picture");
        assert_eq!(
            output.file_name().unwrap(),
            name.as_str(),
            "template {template:?}"
        );
        assert!(
            Path::new(&name)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("png"))
        );
        std::fs::remove_file(output).unwrap();
    }
}

