//! The labels a lesson's name is read under.
//!
//! A lesson marks a control by the words the learner sees. Most controls are read under those
//! words. The others are listed here: a control with a fuller accessible label, a value of a
//! list (read on the list that offers it, which then has to accept input during the step) and
//! a caption whose control carries another label.

use pleochroma_web::harness::Page;

/// How a label on the page is recognized.
enum Pattern {
    Is(&'static str),
    Starts(&'static str),
    Ends(&'static str),
    Around(&'static str, &'static str),
}

impl Pattern {
    fn matches(&self, label: &str) -> bool {
        match *self {
            Self::Is(text) => label == text,
            Self::Starts(start) => label.starts_with(start),
            Self::Ends(end) => label.ends_with(end),
            Self::Around(start, end) => label.starts_with(start) && label.ends_with(end),
        }
    }
}

use Pattern::{Around, Ends, Is, Starts};

/// `(name a lesson marks, part of the surface's name or "" for every surface, label)`.
const ALIASES: &[(&str, &str, Pattern)] = &[
    // Values of lists.
    ("300 ms", "", Is("Auto:")),
    ("3 s", "", Is("Auto:")),
    ("Off", "", Is("Auto:")),
    ("Commercial", "", Is("Surface Finish Grade of This Tier")),
    (
        "Ground (Coarse)",
        "",
        Is("Surface Finish Grade of This Tier"),
    ),
    ("Ground (Fine)", "", Is("Surface Finish Grade of This Tier")),
    ("Ideal", "", Is("Surface Finish Grade of This Tier")),
    ("Prepolish", "", Is("Surface Finish Grade of This Tier")),
    ("All Gears", "", Is("Gear")),
    ("Block", "Preform", Is("Preform Shape")),
    ("Cylinder", "Preform", Is("Preform Shape")),
    ("All Shapes", "", Is("Shape")),
    ("Oldest First", "", Is("Sort Order")),
    ("Automatic", "", Is("Interface Scale")),
    ("Cauchy", "", Is("Dispersion Model")),
    ("Cauchy", "", Is("Axis Curve Model")),
    ("Sellmeier, 3 Terms", "", Is("Dispersion Model")),
    ("Sellmeier, 3 Terms", "", Is("Axis Curve Model")),
    ("Sapphire", "", Is("Preset Template")),
    ("Sapphire", "Planner", Is("Material of the Rough")),
    ("Sapphire", "Stone", Is("Material")),
    (
        "Glass (N-BK7)",
        "",
        Is("Copy Coefficients from a Built-In Material"),
    ),
    ("Exact Scale Value", "", Is("Meets")),
    ("Named Facet(s)", "", Is("Meets")),
    ("No limit", "Planner", Is("Most Stones per Layout")),
    // Controls with a fuller label, and captions of a control.
    ("Cut Mode", "", Is("Cutting Mode")),
    (
        "Girdle Facet Preset",
        "",
        Is("Girdle Facet Preset (90\u{b0}, Scale = 1)"),
    ),
    ("Pick in View", "", Is("Pick Meet Point in View")),
    ("Pick...", "Tier", Is("Pick Meet Point")),
    ("Custom Angle", "", Is("Custom Scratch Angle")),
    (
        "Surface Finish",
        "Tier",
        Is("Surface Finish Grade of This Tier"),
    ),
    (
        "Vary Anchored Tiers",
        "",
        Is("Vary Anchored Tiers (Keeps Each Facet's Girdle Edge)"),
    ),
    ("Evaluation Budget / Seed", "", Is("Evaluation Budget")),
    ("Girdle Width", "", Is("Girdle Width in Millimeters")),
    ("Edit...", "Stone", Is("Color Pattern...")),
    ("Azimuth", "Stone", Is("Crystal Axis Azimuth in Degrees")),
    ("Azimuth", "Planner", Is("Turn (deg)")),
    ("Turn", "Stone", Is("Second Axis Turn in Degrees")),
    ("Second Axis", "Stone", Is("Second Axis Turn in Degrees")),
    ("Second Axis", "Planner", Is("Second Axis (deg)")),
    ("Silk Color", "Stone", Is("Gray")),
    ("Pattern", "Stone", Is("Pinfire")),
    ("Render Settings", "view", Is("Settings")),
    ("Advanced", "", Is("Advanced Interface")),
    ("Apply", "Paths", Starts("Apply ")),
    ("Preview", "Paths", Starts("Preview ")),
    ("Compare...", "Paths", Starts("Compare ")),
    ("More", "Paths", Starts("More ")),
    ("Along the Axis", "", Starts("Along the Axis")),
    ("Load Preset Template", "Material", Is("Preset Template")),
    (
        "Copy From",
        "Material",
        Is("Copy Coefficients from a Built-In Material"),
    ),
    ("Dispersion", "Material Editor", Starts("Dispersion (")),
    ("Per-Axis Curves", "Material Editor", Is("Curves")),
    ("Keep", "Material Editor", Is("Keep body color")),
    ("Yellow", "Material Editor", Is("Yellow body color")),
    ("Keep", "Solid", Starts("Keep ")),
    ("Delete", "Color Pattern", Starts("Delete preset ")),
    ("Set", "Stone", Starts("Set for ")),
    ("Set", "Planner", Is("Change the Orientation Rule")),
    ("Done", "Planner", Is("Done with the Orientation Rule")),
    ("Tilt", "Stone", Is("Crystal Axis Tilt in Degrees")),
    ("Tilt", "Planner", Is("Tilt (deg)")),
    ("Turn", "Planner", Is("Turn (deg)")),
    ("Angle", "Tier", Is("Angle (deg)")),
    ("Along c", "Color Pattern", Is("Along c color")),
    ("Across c", "Color Pattern", Is("Across c color")),
    ("Custom", "Stone", Is("Custom...")),
    ("Open", "Variants", Starts("Open Variant ")),
    ("Rename", "Variants", Starts("Rename Variant ")),
    ("Crystal Axis", "Planner", Around("Step ", ": Crystal Axis")),
    ("Rough", "Planner", Around("Step ", ": Rough")),
    ("Yellow", "Stone", Is("Yellow")),
    ("My Presets", "Color Pattern", Is("Save Current")),
    ("Core", "Color Pattern", Ends(": Core")),
    ("Name", "Variants", Is("Variant Name")),
    ("Note", "Variants", Is("Variant Note")),
    // A job row's buttons are spoken with their job's number.
    ("Resume", "Render Jobs", Starts("Resume job ")),
    ("Restart", "Render Jobs", Starts("Restart job ")),
    ("Duplicate", "Render Jobs", Starts("Duplicate job ")),
    // Rough Planner.
    ("Open in Editor", "Planner", Starts("Open in Editor: ")),
    ("Show in Library", "Planner", Starts("Show in Library: ")),
    ("Change", "Planner", Is("Change the Orientation Rule")),
    ("Default", "Planner", Is("Material Default")),
    ("Rough X", "Planner", Is("Rough X (mm)")),
    ("Rough Y", "Planner", Is("Rough Y (mm)")),
    ("Rough Z", "Planner", Is("Rough Z (mm)")),
    ("Length", "Planner", Is("Length (mm)")),
    ("Diameter", "Planner", Is("Diameter (mm)")),
    ("Carat", "Planner", Is("Carat (ct)")),
    ("Tolerance", "Planner", Is("Tolerance (deg)")),
    ("Corner", "Planner", Is("+Corner")),
    ("Edge", "Planner", Is("+Edge")),
    ("Face", "Planner", Is("+Face")),
    (
        "File units",
        "Planner",
        Is("Unit of the Numbers in the Inclusion's File"),
    ),
    (
        "File units",
        "Planner",
        Is("Unit of the Numbers in a Mesh File"),
    ),
    ("Stones, up to", "Planner", Is("Most Stones per Layout")),
    ("Designs, up to", "Planner", Is("Most Designs per Layout")),
    ("Candidate designs", "Planner", Starts("Current Filter")),
    ("Filter", "Planner", Starts("Current Filter")),
    ("Pose", "Planner", Is("1")),
    (
        "Plan Settings",
        "Planner",
        Around("Step ", ": Plan Settings"),
    ),
    ("Shape Cuts", "Planner", Around("Step ", ": Shape Cuts")),
    ("Material", "Planner", Is("Material of the Rough")),
    (
        "Save 1 Starred...",
        "Planner",
        Is("Save 1 Starred Layout"),
    ),
    (
        "Save 2 Starred...",
        "Planner",
        Is("Save 2 Starred Layouts"),
    ),
    ("Save All...", "Planner", Is("Save All")),
];

/// For each name how many controls it is read as on `surface`, and how many of those accept
/// input.
pub(super) fn counts(page: &Page, surface: &str, names: &[&str]) -> Vec<(usize, usize)> {
    let shown = page.labels();
    let candidates: Vec<Vec<&str>> = names
        .iter()
        .map(|&name| {
            let aliases = ALIASES
                .iter()
                .filter(|(wanted, scope, _)| *wanted == name && surface.contains(scope))
                .flat_map(|(_, _, pattern)| {
                    shown
                        .iter()
                        .map(String::as_str)
                        .filter(|label| pattern.matches(label))
                });
            std::iter::once(name).chain(aliases).collect()
        })
        .collect();
    let mut counts = page.control_counts(&candidates.concat()).into_iter();
    candidates
        .iter()
        .map(|labels| {
            counts
                .by_ref()
                .take(labels.len())
                .fold((0, 0), |sum, next| (sum.0 + next.0, sum.1 + next.1))
        })
        .collect()
}
