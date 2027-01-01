//! The web Baseline lesson speaks the desktop's words.

use super::super::{DESKTOP_ONLY_PHRASES, web_adapt};
use crate::guide::{Guide, GuideCatalog, Platform};

/// Every text a learner reads in `guide`, one per line.
fn lines(guide: &Guide) -> Vec<String> {
    let mut lines = vec![guide.title.clone(), guide.summary.clone()];
    for step in &guide.steps {
        lines.push(step.title.clone());
        lines.push(step.intro.clone());
        lines.extend(step.actions.iter().cloned());
        lines.push(step.check.clone());
        lines.push(step.why.clone());
        lines.push(step.waiting.clone());
    }
    lines
}

/// The browser has the Baseline menu, the Compare to Baseline panel and the compare window,
/// so "Baseline" is a browser word and the Baseline lesson keeps all five desktop steps.
#[test]
fn the_web_says_baseline_like_the_desktop() {
    assert!(
        !DESKTOP_ONLY_PHRASES.contains(&"Baseline"),
        "\"Baseline\" is a browser word now"
    );
    let catalogue = GuideCatalog::new();
    let desktop = catalogue
        .get("solving-snapshot-compare")
        .expect("the lesson exists");
    let web = catalogue
        .guide_for("solving-snapshot-compare", Platform::Web)
        .expect("the lesson exists");
    let (_, problems) = web_adapt(desktop);
    assert!(problems.is_empty(), "{problems:?}");
    let offending: Vec<String> = lines(&web)
        .into_iter()
        .filter(|line| line.contains("Snapshot"))
        .collect();
    assert!(
        offending.is_empty(),
        "the web lesson still says Snapshot: {offending:?}"
    );
    assert_eq!(web.steps.len(), 5);
    assert_eq!(web.steps[0].actions, desktop.steps[0].actions);
}

/// The browser has the compare window: the Baseline lesson keeps all its desktop steps and
/// says the window opens over the editor rather than as a separate window.
pub(super) fn snapshot_lesson_keeps_all_its_steps() {
    assert!(
        !DESKTOP_ONLY_PHRASES.contains(&"compare window"),
        "the browser has the compare window"
    );
    let catalogue = GuideCatalog::new();
    let desktop = catalogue
        .get("solving-snapshot-compare")
        .expect("the lesson exists");
    let web = catalogue
        .guide_for("solving-snapshot-compare", Platform::Web)
        .expect("the lesson exists");
    assert_eq!(web.steps.len(), desktop.steps.len());
    assert_eq!(web.steps.len(), 5);
    assert!(super::words(desktop).contains("move and resize"));
    let web_words = super::words(&web);
    assert!(
        !web_words.contains("move and resize"),
        "the web lesson still describes a separate window:\n{web_words}"
    );
    assert!(web_words.contains("The compare window opens over the editor."));
}
