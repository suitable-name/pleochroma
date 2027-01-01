//! The Color Pattern section of the material editor: which of its looks a material shows, what
//! its buttons offer and the sentences it shows.
//!
//! Both front ends draw the section (the strip of zone colors, the one-line summary and the
//! buttons that open the Color Pattern window) and call [`section_decision`] to pick what it
//! shows from what a material's stored record holds, so priority and buttons cannot differ.
//!
//! | state | shown |
//! |---|---|
//! | [`STATE_NONE`] (0) | no pattern: "Add Pattern..." |
//! | [`STATE_HAS_PATTERN`] (1) | a stored pattern (or stored color zones): the strip, the summary, "Edit Pattern..." and "Remove Pattern" |
//! | [`STATE_BUILT_IN`] (2) | a built-in pattern: the strip and a note, no buttons |
//! | [`STATE_NEEDS_COLOR`] (3) | the material's color is not band rows yet: "Pick a color for this material first." |
//! | [`STATE_HIDDEN`] (4) | not offered: the caller does not mount the section |
//!
//! Nothing here touches a vault, a store or a window.

/// No pattern: "Add Pattern..." is offered.
pub const STATE_NONE: i32 = 0;
/// A stored pattern, or stored color zones: "Edit Pattern..." and "Remove Pattern".
pub const STATE_HAS_PATTERN: i32 = 1;
/// A built-in material's pattern (read-only).
pub const STATE_BUILT_IN: i32 = 2;
/// The material's color is not band rows yet: pick a color first.
pub const STATE_NEEDS_COLOR: i32 = 3;
/// Not offered: the section is hidden.
pub const STATE_HIDDEN: i32 = 4;

/// The summary of a built-in material's zones.
pub const BUILT_IN_SUMMARY: &str =
    "Built-in color zones. Save a copy under a new name to change them.";
/// The refusal of a pattern on a material not saved under the typed name.
pub const SAVE_FIRST_SENTENCE: &str = "Save the material first, then add a pattern.";
/// The refusal of Add Pattern on a material without band rows.
pub const NEEDS_COLOR_SENTENCE: &str = "Pick a color for this material first.";
/// The refusal of a pattern on a material whose physics recipe sets its color.
pub const PHYSICS_COLOR_SENTENCE: &str = "This material's color cannot have a pattern.";
/// The refusal of Add Pattern on a material that has a pattern or stored zones.
pub const HAS_PATTERN_SENTENCE: &str =
    "This material already has a pattern. Edit or remove it instead.";
/// The refusal of Edit Pattern on a material without one.
pub const NOTHING_TO_EDIT_SENTENCE: &str = "This material has no pattern to edit.";
/// The refusal of Remove Pattern on a material without one.
pub const NOTHING_TO_REMOVE_SENTENCE: &str = "This material has no pattern to remove.";

/// One of the section's three buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SectionButton {
    /// "Add Pattern...", which seeds a new pattern.
    Add,
    /// "Edit Pattern...", which opens the stored one.
    Edit,
    /// "Remove Pattern".
    Remove,
}

/// Why the callback of `button` must do nothing for this material, or `None` when the section
/// offers the button. The arguments are [`section_decision`]'s.
#[must_use]
pub const fn button_refusal(
    record: Option<&StoredPatternInfo>,
    built_in_pattern: bool,
    button: SectionButton,
) -> Option<&'static str> {
    let decision = section_decision(record, built_in_pattern);
    let offered = match button {
        SectionButton::Add => decision.buttons.add,
        SectionButton::Edit => decision.buttons.edit,
        SectionButton::Remove => decision.buttons.remove,
    };
    if offered {
        return None;
    }
    let Some(record) = record else {
        return Some(SAVE_FIRST_SENTENCE);
    };
    if record.physics_recipe {
        return Some(PHYSICS_COLOR_SENTENCE);
    }
    Some(match button {
        SectionButton::Add if decision.state == STATE_NEEDS_COLOR => NEEDS_COLOR_SENTENCE,
        SectionButton::Add => HAS_PATTERN_SENTENCE,
        SectionButton::Edit => NOTHING_TO_EDIT_SENTENCE,
        SectionButton::Remove => NOTHING_TO_REMOVE_SENTENCE,
    })
}

/// What a record stores of a material's color layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StoredLooks {
    /// The record has a stored Color Pattern, readable or not.
    pub pattern: bool,
    /// The record has stored color zones.
    pub zoning: bool,
}

/// What a stored custom material holds for its Color Pattern section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StoredPatternInfo {
    /// The stored pattern and color zones.
    pub looks: StoredLooks,
    /// An active physics recipe owns the material's color.
    pub physics_recipe: bool,
    /// The material's color is band rows, which a pattern starts from.
    pub color_is_bands: bool,
}

/// Which of the section's buttons are offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SectionButtons {
    /// "Add Pattern..." is offered.
    pub add: bool,
    /// "Edit Pattern..." is offered.
    pub edit: bool,
    /// "Remove Pattern" is offered.
    pub remove: bool,
}

/// What the section shows and offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SectionDecision {
    /// One of the `STATE_` constants.
    pub state: i32,
    /// The buttons that state offers.
    pub buttons: SectionButtons,
    /// "Zone Geometry Relative to Stone Size" is offered.
    pub show_relative: bool,
}

impl SectionDecision {
    /// The decision that shows `state` with the buttons that state has.
    const fn of(state: i32, show_relative: bool) -> Self {
        Self {
            state,
            buttons: SectionButtons {
                add: state == STATE_NONE,
                edit: state == STATE_HAS_PATTERN,
                remove: state == STATE_HAS_PATTERN,
            },
            show_relative,
        }
    }
}

/// Whether the relative checkbox is offered: for stored zones without a stored pattern (a
/// stored pattern keeps its own size setting in the Color Pattern window).
#[must_use]
pub const fn shows_relative_to_stone(pattern: bool, zoning: bool) -> bool {
    !pattern && zoning
}

/// The Color Pattern section of one material.
///
/// `record` is the material's stored custom record, `None` for a material the library does
/// not hold; `built_in_pattern` says a built-in material has zones of its own (Ametrine).
///
/// A stored record wins over the built-in zones of the same name. A physics recipe hides the
/// section; else a pattern or stored zones show the pattern section, band colors offer
/// "Add Pattern..." and anything else asks for a color first. Without a record the built-in
/// zones show read-only, and a material without them is hidden.
#[must_use]
pub const fn section_decision(
    record: Option<&StoredPatternInfo>,
    built_in_pattern: bool,
) -> SectionDecision {
    let Some(record) = record else {
        let state = if built_in_pattern {
            STATE_BUILT_IN
        } else {
            STATE_HIDDEN
        };
        return SectionDecision::of(state, false);
    };
    if record.physics_recipe {
        return SectionDecision::of(STATE_HIDDEN, false);
    }
    let StoredLooks { pattern, zoning } = record.looks;
    let show_relative = shows_relative_to_stone(pattern, zoning);
    let state = if pattern || zoning {
        STATE_HAS_PATTERN
    } else if record.color_is_bands {
        STATE_NONE
    } else {
        STATE_NEEDS_COLOR
    };
    SectionDecision::of(state, show_relative)
}

/// The summary of stored color zones without a stored pattern.
///
/// It reads like "Stored color zones · 2 zones · scales with stone size" and names no origin:
/// the zones may come from the Rough Color Wizard or from a copy of a built-in. `zones` counts
/// the base.
#[must_use]
pub fn stored_zones_summary(zones: usize, relative_to_stone: bool) -> String {
    format!(
        "Stored color zones \u{b7} {zones} zone{} \u{b7} {}",
        if zones == 1 { "" } else { "s" },
        if relative_to_stone {
            "scales with stone size"
        } else {
            "fixed in mm"
        }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stored material with band colors and nothing else.
    const PLAIN: StoredPatternInfo = StoredPatternInfo {
        looks: StoredLooks {
            pattern: false,
            zoning: false,
        },
        physics_recipe: false,
        color_is_bands: true,
    };

    fn decided(state: i32, add: bool, edit: bool, show_relative: bool) -> SectionDecision {
        SectionDecision {
            state,
            buttons: SectionButtons {
                add,
                edit,
                remove: edit,
            },
            show_relative,
        }
    }

    /// The states 0, 1, 2, 3 and 4 with their buttons, written as
    /// numbers. Fails when a built-in becomes editable or a stored pattern loses Edit.
    #[test]
    fn the_section_and_its_buttons_follow_the_material() {
        assert_eq!(
            section_decision(Some(&PLAIN), false),
            decided(0, true, false, false),
            "bands only"
        );
        let patterned = StoredPatternInfo {
            looks: StoredLooks {
                pattern: true,
                zoning: true,
            },
            ..PLAIN
        };
        assert_eq!(
            section_decision(Some(&patterned), false),
            decided(1, false, true, false),
            "a saved pattern"
        );
        assert_eq!(
            section_decision(None, true),
            decided(2, false, false, false),
            "a built-in without a record"
        );
        let colorless = StoredPatternInfo {
            color_is_bands: false,
            ..PLAIN
        };
        assert_eq!(
            section_decision(Some(&colorless), false),
            decided(3, false, false, false),
            "a saved record without bands"
        );
        assert_eq!(
            section_decision(None, false),
            decided(4, false, false, false),
            "a plain unrecorded material"
        );
    }

    #[test]
    fn conflicting_data_is_decided_by_priority() {
        let zoned = StoredPatternInfo {
            looks: StoredLooks {
                pattern: false,
                zoning: true,
            },
            color_is_bands: false,
            ..PLAIN
        };
        assert_eq!(
            section_decision(Some(&zoned), false),
            decided(1, false, true, true),
            "wizard zones win over the missing bands"
        );
        let recipe = StoredPatternInfo {
            looks: StoredLooks {
                pattern: true,
                zoning: true,
            },
            physics_recipe: true,
            ..PLAIN
        };
        assert_eq!(
            section_decision(Some(&recipe), true),
            decided(4, false, false, false),
            "a physics recipe hides the section"
        );
        assert_eq!(
            section_decision(Some(&PLAIN), true),
            decided(0, true, false, false),
            "a saved record wins over the built-in zones of its name"
        );
    }

    /// What each button's callback does for each kind of
    /// material: open (no sentence) only where the section offers it. Fails when a callback
    /// may act on a button that is not shown.
    #[test]
    fn a_button_that_is_not_offered_is_refused_with_its_reason() {
        use SectionButton::{Add, Edit, Remove};
        let patterned = StoredPatternInfo {
            looks: StoredLooks {
                pattern: true,
                zoning: false,
            },
            ..PLAIN
        };
        let zoned = StoredPatternInfo {
            looks: StoredLooks {
                pattern: false,
                zoning: true,
            },
            color_is_bands: false,
            ..PLAIN
        };
        let colorless = StoredPatternInfo {
            color_is_bands: false,
            ..PLAIN
        };
        let recipe = StoredPatternInfo {
            physics_recipe: true,
            ..patterned
        };
        let has = Some("This material already has a pattern. Edit or remove it instead.");
        let no_edit = Some("This material has no pattern to edit.");
        let no_remove = Some("This material has no pattern to remove.");
        let save = Some("Save the material first, then add a pattern.");
        let color = Some("Pick a color for this material first.");
        let physics = Some("This material's color cannot have a pattern.");
        for (name, record, built_in, expected) in [
            ("bands", Some(PLAIN), false, [None, no_edit, no_remove]),
            ("pattern", Some(patterned), false, [has, None, None]),
            ("zones", Some(zoned), false, [has, None, None]),
            (
                "no bands",
                Some(colorless),
                false,
                [color, no_edit, no_remove],
            ),
            ("recipe", Some(recipe), false, [physics; 3]),
            ("built-in zones", None, true, [save; 3]),
            ("unsaved", None, false, [save; 3]),
        ] {
            let answers =
                [Add, Edit, Remove].map(|button| button_refusal(record.as_ref(), built_in, button));
            assert_eq!(answers, expected, "{name}");
        }
    }

    #[test]
    fn the_zones_summary_counts_and_names_the_size_rule() {
        assert_eq!(
            stored_zones_summary(1, false),
            "Stored color zones \u{b7} 1 zone \u{b7} fixed in mm"
        );
        assert_eq!(
            stored_zones_summary(3, true),
            "Stored color zones \u{b7} 3 zones \u{b7} scales with stone size"
        );
    }
}
