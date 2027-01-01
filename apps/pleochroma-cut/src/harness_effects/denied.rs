//! The controls a click-everything pass never presses, as plain data.
//!
//! [`COMMON_DENY`] holds for every pass. A pass over a whole window leaves
//! [`WHOLE_WINDOW_DENY`] alone on top; the passes over dialogs and windows press the destructive
//! controls on purpose, because their profile is rebuilt.

/// A control a click-everything pass never presses, known by its accessible label in any letter
/// case.
#[derive(Clone, Copy, Debug)]
pub struct Denied {
    /// Whether the whole label must equal [`Self::label`]; else the label contains it.
    pub exact: bool,
    /// The text the label is compared with.
    pub label: &'static str,
    /// Why the control is left alone, shown in the report notes.
    pub why: &'static str,
}

/// A rule on the whole label.
const fn named(label: &'static str, why: &'static str) -> Denied {
    Denied { exact: true, label, why }
}

/// A rule on a part of the label.
const fn holding(label: &'static str, why: &'static str) -> Denied {
    Denied { exact: false, label, why }
}

/// What leaves the app or the profile, reaches the network, or starts minutes of work.
pub const COMMON_DENY: &[Denied] = &[
    named("export", "opens the Export menu, driven by coverage_export_menu"),
    holding("start export", "runs an export"),
    holding("start queue", "long job: starts the queue worker"),
    holding("full render", "long job: renders previews for the whole set"),
    holding("quick (solid)", "long job: renders previews for the whole set"),
    holding("quick (ray-traced)", "long job: renders previews for the whole set"),
    holding("test connection", "network"),
    named("redeem", "network: claims certificates with a token"),
    holding("mirror library", "network: copies the remote library"),
    named("pair", "network: redeems a pairing link"),
    holding("check now", "network (GitHub release lookup)"),
    holding("check daily", "network (GitHub release lookup)"),
    holding(
        "material details",
        "opens the Material Reference window (driven by the material_reference scenarios)",
    ),
    holding(
        "material reference",
        "opens the Material Reference window (driven by the material_reference scenarios)",
    ),
];

/// What destroys data or changes a lot at once, which would leave little of the state to press.
pub const WHOLE_WINDOW_DENY: &[Denied] = &[
    holding("delete", "destroys data"),
    holding("remove", "destroys data"),
    holding("overwrite", "overwrites a file"),
    holding("discard", "discards work"),
    holding("replace", "replaces data"),
    holding("restore all", "mass change"),
    // Exact: the Steps panel's button of the same label is harmless, and the passes over that
    // panel press it; the states of the preview dialog deny it themselves.
    named("generate", "long batch job"),
];

#[cfg(test)]
mod tests;
