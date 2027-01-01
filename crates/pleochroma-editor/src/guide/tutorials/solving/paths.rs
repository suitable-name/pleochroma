//! Design Paths: the lesson that senses a design, explores structural paths, previews one, reads
//! what it costs and applies it.

use super::{RICH, TOOLS, event, events};
use crate::guide::{Guide, GuideCategory, GuideStep, StartingState};

/// The id of the lesson.
///
/// The tutorial videos and the completion marks hang on it, so it never changes.
pub const LESSON_ID: &str = "optimizing-explore-paths";

/// The lessons of this file, in browser order.
pub fn guides() -> Vec<Guide> {
    vec![explore_paths()]
}

/// The lesson "Explore Paths", in six steps.
///
/// It starts from the Rich Teaching Design, the design the Optimize lessons use: four tiers (a
/// table, a crown main ring, a girdle and a pavilion main ring), so a Quick run stays short. The
/// lesson's texts call it "the lesson design" and never say a design's name.
fn explore_paths() -> Guide {
    explore_paths_late(explore_paths_early())
}

fn explore_paths_early() -> Guide {
    Guide::new(
        LESSON_ID,
        "Explore Paths",
        "Let the app read a stone, look for structural ways forward that Optimize cannot take, preview a path and apply it.",
        GuideCategory::Optimizing,
    )
    .starting(StartingState::Template(RICH))
    .step(
        GuideStep::new(
            "A stone with a flat center",
            "A design can have good figures and still look flat in places: the center may go dark when you look straight down. Angles alone cannot fix that.",
        )
        .actions(["Look at the stone face up in the viewport."])
        .check("a dark or flat patch in the middle of the stone.")
        .allow(TOOLS),
    )
    .step(
        GuideStep::new(
            "Let the app say what it sees",
            "Design Paths first reads the pattern of the stone, table up and gently rocked.",
        )
        .actions([
            "Open the [[Optimize]] tab.",
            "Pick [[Paths]].",
            "Click [[Look at This Design]].",
        ])
        .check("the sentences under What the App Sees.")
        .goal(
            event(events::PATHS_SENSED),
            "the app to read the design",
        )
        .highlight("paths_mode")
        .allow(TOOLS),
    )
    .step(
        GuideStep::new(
            "Let the app look for other ways forward",
            "Design Paths tries structural changes the Optimize search cannot make, and keeps the ones that can be cut.",
        )
        .actions([
            "Pick [[Quick]] under How Far to Look.",
            "Click [[Explore Paths]].",
            "Wait for the cards: each one changes the stone in its own way.",
        ])
        .check("cards, each with two pictures and a sentence.")
        .why("A run starts only when you click, and it never changes your design.")
        .goal(
            event(events::PATHS_FINISHED),
            "a Design Paths run to finish",
        )
        .highlight("paths_explore_button")
        .allow(TOOLS),
    )
}

fn explore_paths_late(guide: Guide) -> Guide {
    guide
    .step(
        GuideStep::new(
            "Look at a path on the stone",
            "Each card says what it changes, what it fixes and what it costs. Nothing changes until you apply it.",
        )
        .actions([
            "Click [[Preview]] on the first card.",
            "Click [[Back to Paths]] if the viewport took the place of the cards.",
            "Hover the rocked picture to see your design at the same pose.",
        ])
        .check("the center of the stone: what the path changed there.")
        .goal(
            event(events::PATHS_PREVIEWED),
            "a path previewed on the stone",
        )
        .highlight("paths_gallery")
        .allow(TOOLS),
    )
    .step(
        GuideStep::new(
            "Read what it costs",
            "A path is a trade. The chips show the gain and the largest cost, and the badges say how it cuts.",
        )
        .actions([
            "Read the chips on the card.",
            "Click [[More]] to see every figure and what changes on the sheet.",
            "Click [[All Paths]].",
        ])
        .check("the badges on the card, and the rows marked New if the path adds a tier.")
        .highlight("paths_gallery")
        .allow(TOOLS),
    )
    .step(
        GuideStep::new(
            "Apply it, or leave it",
            "Applying is one step. Undo brings your design back, and the Trials list keeps both.",
        )
        .actions([
            "Click [[Apply]] on the path you like.",
            "Press [[Undo]] to see your design again.",
        ])
        .check("what the path changed in the Tiers tab, for example a new tier.")
        .why("Apply is one undo step, so Undo puts the whole design back.")
        .goal(event(events::PATHS_APPLIED), "a path to be applied")
        .highlight("paths_gallery")
        .allow(TOOLS),
    )
}
