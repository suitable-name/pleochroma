//! The words a job list uses for a job: the label and summary of a still picture, and the
//! label of its copy in another material.

/// The separator between a job label and its material: " · Sapphire".
const SUFFIX_SEPARATOR: &str = " \u{b7} ";

/// The name a still job has in the list: `Design · Preset · 1920×1080`, with "Current View"
/// for the picture that has no preset.
#[must_use]
pub fn still_label(design: &str, preset: &str, width: u32, height: u32) -> String {
    let view = if preset.is_empty() {
        "Current View"
    } else {
        preset
    };
    format!("{design} \u{b7} {view} \u{b7} {width}\u{d7}{height}")
}

/// The detail line of a still job:
/// `Sapphire · 1920 × 1080 · 1024 samples · 12 bounces · sRGB · Daylight`.
#[must_use]
pub fn still_summary(
    material: &str,
    width: u32,
    height: u32,
    samples: u32,
    max_bounces: u32,
    color_space: &str,
    lighting: &str,
) -> String {
    format!(
        "{material} \u{b7} {width} \u{d7} {height} \u{b7} {samples} samples \u{b7} {max_bounces} bounces \u{b7} {color_space} \u{b7} {lighting}"
    )
}

/// What lights a picture, in words: the file name of its HDR map, else the name of its rig.
#[must_use]
pub fn lighting_name(rig: &str, map: Option<&str>) -> String {
    map.and_then(|path| path.rsplit(['/', '\\']).next())
        .filter(|name| !name.is_empty())
        .unwrap_or(rig)
        .to_string()
}

/// `text` with " · `material`" at its end: replaced when `text` already ends in " · " and a name
/// of `known`, appended otherwise.
///
/// The label rule of Copy to Materials and of a material change; the video name follows it too.
#[must_use]
pub fn with_material_suffix(text: &str, material: &str, known: &[String]) -> String {
    let base = known
        .iter()
        .filter_map(|name| stem_before_suffix(text, name))
        .min_by_key(|stem| stem.len())
        .unwrap_or(text)
        .trim_end();
    if base.is_empty() {
        material.to_string()
    } else {
        format!("{base}{SUFFIX_SEPARATOR}{material}")
    }
}

/// `text` without a trailing " · `name`" (ASCII case ignored), or `None` when it has none.
fn stem_before_suffix<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let suffix_len = SUFFIX_SEPARATOR.len() + name.len();
    let cut = text.len().checked_sub(suffix_len)?;
    if !text.is_char_boundary(cut) {
        return None;
    }
    let (stem, tail) = text.split_at(cut);
    let separator = tail.get(..SUFFIX_SEPARATOR.len())?;
    let tail_name = tail.get(SUFFIX_SEPARATOR.len()..)?;
    (separator == SUFFIX_SEPARATOR && tail_name.eq_ignore_ascii_case(name)).then_some(stem)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn still_labels_and_summaries_use_the_plain_wording() {
        assert_eq!(
            still_label("Barion Oval", "", 1920, 1080),
            "Barion Oval \u{b7} Current View \u{b7} 1920\u{d7}1080"
        );
        assert_eq!(
            still_label("Barion Oval", "Studio", 3840, 2160),
            "Barion Oval \u{b7} Studio \u{b7} 3840\u{d7}2160"
        );
        assert_eq!(
            still_summary("Sapphire", 1920, 1080, 1024, 12, "sRGB", "Daylight"),
            "Sapphire \u{b7} 1920 \u{d7} 1080 \u{b7} 1024 samples \u{b7} 12 bounces \u{b7} sRGB \u{b7} Daylight"
        );
    }

    #[test]
    fn a_mapped_picture_is_named_by_its_map() {
        for (map, name) in [
            (None, "Daylight"),
            (Some("C:\\maps\\loft.hdr"), "loft.hdr"),
            (Some("/maps/loft.hdr"), "loft.hdr"),
            (Some("loft.hdr"), "loft.hdr"),
            (Some("C:\\maps/sub\\loft.hdr"), "loft.hdr"),
            (Some(""), "Daylight"),
            (Some("/maps/"), "Daylight"),
        ] {
            assert_eq!(lighting_name("Daylight", map), name, "{map:?}");
        }
    }

    #[test]
    fn the_label_suffix_is_replaced_not_stacked() {
        let known = vec!["Quartz".to_string(), "Sapphire".to_string()];
        let suffix = |text: &str| with_material_suffix(text, "Sapphire", &known);
        assert_eq!(suffix("RB 57"), "RB 57 \u{b7} Sapphire");
        assert_eq!(suffix("RB 57 \u{b7} Quartz"), "RB 57 \u{b7} Sapphire");
        assert_eq!(suffix("RB 57 \u{b7} sapphire"), "RB 57 \u{b7} Sapphire");
        assert_eq!(suffix("RB 57 \u{b7} Sapphire"), "RB 57 \u{b7} Sapphire");
        assert_eq!(
            suffix("RB 57 \u{b7} Pink"),
            "RB 57 \u{b7} Pink \u{b7} Sapphire",
            "an unknown suffix stays"
        );
        assert_eq!(suffix(""), "Sapphire");
        assert_eq!(suffix(" \u{b7} Quartz"), "Sapphire");
        assert_eq!(suffix("Rubin \u{e9}"), "Rubin \u{e9} \u{b7} Sapphire");
    }
}
