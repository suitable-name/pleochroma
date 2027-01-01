//! The one name of every thing: the old names that no text a user reads may use.

use crate::flat;

/// An old name that is wrong wherever a user reads it, and the name to write instead.
pub struct Retired {
    /// The old name, matched with its letter case.
    pub old: &'static str,
    /// The name to write instead.
    pub say: &'static str,
}

const fn retired(old: &'static str, say: &'static str) -> Retired {
    Retired { old, say }
}

/// The old names, compared with their letter case.
pub const RETIRED: &[Retired] = &[
    retired("Abandon Solve", "Cancel Solve"),
    retired("Cancel/Abandon", "Cancel"),
    retired("Catalog (", "Library ("),
    retired("from catalog", "from the library"),
    retired("the catalog", "the library"),
    retired("Parameters Dock", "side panel"),
    retired("Edit view", "Design"),
    retired("Design view", "Design"),
    retired("3D tab", "Design"),
    retired("Live Render", "Path-Traced"),
    retired("Path Traced", "Path-Traced"),
    retired("Ray Traced", "Ray-Traced"),
    retired("Tier List", "Tier Table"),
    retired("tier list", "tier table"),
    retired("scale-reference", "anchor"),
    retired("Stone Width", "Girdle Width"),
    retired("stone width", "girdle width"),
    retired("Set Baseline", "Set as Baseline"),
    retired("Schedule", "cutting instructions"),
    retired("schedule", "cutting instructions"),
    retired("schedules", "cutting instructions"),
    retired("Edit Instructions as Text", "Edit as Text"),
    retired("Cut slider", "Cut To slider"),
    retired("Cut Step", "Cut To"),
    retired("Tilt Performance Curve Analysis", "Tilt Performance"),
    retired("Thumbnail", "Preview Image"),
    retired("thumbnail", "preview image"),
    retired("remote worker", "coordinator"),
    retired("Remote worker", "Coordinator"),
    retired("Remote Worker", "Coordinator"),
    retired("in Settings", "in File > Remote Rendering..."),
    retired("the Settings", "File > Remote Rendering..."),
    retired("HDR environment", "HDR map"),
    retired("environment map", "HDR map"),
    retired("Simple mode", "Simple interface"),
    retired("Advanced mode", "Advanced interface"),
    retired("Back to design", "Back to Design"),
    retired("Back to my view", "Back to My View"),
    retired("Snapshot", "Baseline"),
    retired("Observer section", "Viewer card"),
    retired("Snap to Gear Steps", "Snap Angle and Depth"),
];

/// Strings that hold a retired name and are no text: `place` is the file that uses the string.
pub struct Technical {
    /// The whole string.
    pub literal: &'static str,
    /// The file that uses it, from the workspace root.
    pub place: &'static str,
    /// What the string is.
    pub why: &'static str,
}

/// The strings that hold a retired name and are identifiers.
pub const TECHNICAL: &[Technical] = &[
    Technical {
        literal: "export-schedule",
        place: "apps/pleochroma-cut/src/gui/editor/native_io/export.rs",
        why: "the name of a thread",
    },
    Technical {
        literal: "schedule_cutting_sheet",
        place: "crates/pleochroma-editor/src/guide/web_offer/overlay.rs",
        why: "an outline target of the browser",
    },
    Technical {
        literal: "schedule_diagram",
        place: "crates/pleochroma-editor/src/guide/web_offer/overlay.rs",
        why: "an outline target of the browser",
    },
];

/// Whether `literal`, as a whole, is such a string.
#[must_use]
pub fn is_technical(literal: &str) -> bool {
    TECHNICAL.iter().any(|technical| technical.literal == literal)
}

/// The old names of [`RETIRED`] in `text`, each once, in the order of the table.
#[must_use]
pub fn retired_in(text: &str) -> Vec<&'static Retired> {
    retired_among(RETIRED, text)
}

/// The old names of `table` in `text`, each once, in the order of the table.
///
/// A name counts with its letter case, as whole words, also over a line break.
#[must_use]
pub fn retired_among<'a>(table: &'a [Retired], text: &str) -> Vec<&'a Retired> {
    let text = flat(text);
    table
        .iter()
        .filter(|retired| holds_words(&text, retired.old))
        .collect()
}

/// Whether `old` stands in `text` with no letter or digit directly before or after it. A name
/// that ends in `(` has no such end.
fn holds_words(text: &str, old: &str) -> bool {
    let word = |ch: Option<char>| ch.is_some_and(char::is_alphanumeric);
    text.match_indices(old).any(|(at, _)| {
        !word(text[..at].chars().next_back())
            && (old.ends_with('(') || !word(text[at + old.len()..].chars().next()))
    })
}

#[cfg(test)]
mod tests {
    use super::{RETIRED, TECHNICAL, is_technical, retired_in};

    /// A text and the old names of the cutting instructions found in it.
    const SCHEDULE_CASES: &[(&str, &[&str])] = &[
        ("Copy Cutting Schedule", &["Schedule"]),
        ("read from the schedule", &["schedule"]),
        ("the schedule's index", &["schedule"]),
        ("several schedules", &["schedules"]),
        ("the\nschedule", &["schedule"]),
        ("the tilt schedule", &["schedule"]),
        ("Cannot write this schedule as .asc", &["schedule"]),
        ("The converted schedule cannot be read", &["schedule"]),
        ("Exported edited schedule to x", &["schedule"]),
        ("a solve is scheduled", &[]),
        ("the scheduler", &[]),
        ("the cutting instructions", &[]),
        ("", &[]),
    ];

    /// Pins that "schedule" is retired in every form and that other words are not.
    #[test]
    fn the_word_schedule_is_retired_in_every_form() {
        for &(text, expected) in SCHEDULE_CASES {
            let found: Vec<_> = retired_in(text).iter().map(|retired| retired.old).collect();
            assert_eq!(found, expected, "{text}");
        }
        let entries: Vec<_> = RETIRED
            .iter()
            .filter(|retired| retired.old.contains("chedule"))
            .map(|retired| (retired.old, retired.say))
            .collect();
        assert_eq!(
            entries,
            [
                ("Schedule", "cutting instructions"),
                ("schedule", "cutting instructions"),
                ("schedules", "cutting instructions"),
            ]
        );
    }

    /// Pins that only the exact identifier is no text, and that each needs its permission.
    #[test]
    fn a_technical_string_is_no_text() {
        for technical in TECHNICAL {
            assert!(is_technical(technical.literal), "{}", technical.literal);
            assert!(!technical.why.is_empty() && !technical.place.is_empty());
            assert_ne!(
                retired_in(technical.literal).len(),
                0,
                "{}",
                technical.literal
            );
        }
        for text in ["export-schedule now", "Schedule", ""] {
            assert!(!is_technical(text), "{text}");
        }
    }

    /// A text and the old names found in it.
    const CASES: &[(&str, &[&str])] = &[
        ("The Tier List", &["Tier List"]),
        ("tier\nlist", &["tier list"]),
        ("tier lists", &[]),
        ("Tier list", &[]),
        ("Catalog (3 of 9)", &["Catalog ("]),
        ("Catalogue", &[]),
        ("the Live Render", &["Live Render"]),
        ("the live render", &[]),
        ("Path Traced", &["Path Traced"]),
        ("Path-Traced", &[]),
        ("Tier\nList", &["Tier List"]),
        ("Tier Lists", &[]),
        ("Catalog (12 of 40)", &["Catalog ("]),
        ("Catalogs (", &[]),
        ("Thumbnail and Thumbnail", &["Thumbnail"]),
        ("Stone Width, Set Baseline", &["Stone Width", "Set Baseline"]),
        ("", &[]),
    ];

    /// Pins that an old name counts with its letter case, as whole words and over a line break,
    /// and that the table offers no name it forbids.
    #[test]
    fn a_retired_name_is_found_as_a_whole_word() {
        for &(text, expected) in CASES {
            let found: Vec<_> = retired_in(text).iter().map(|retired| retired.old).collect();
            assert_eq!(found, expected, "{text}");
        }
        for (index, entry) in RETIRED.iter().enumerate() {
            assert!(!entry.say.is_empty() && entry.say != entry.old, "{}", entry.old);
            for (other, retired) in RETIRED.iter().enumerate() {
                if other != index {
                    assert_ne!(retired.old, entry.old);
                    assert!(!entry.say.contains(retired.old), "{}: {}", entry.old, entry.say);
                }
            }
        }
    }
}
