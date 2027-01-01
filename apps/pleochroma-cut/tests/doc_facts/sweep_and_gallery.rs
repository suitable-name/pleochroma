//! What the comments of the Angle Sweep's colors and of the template gallery must not say.

use pleochroma_cut_test_support::app_source::source;
use pleochroma_rules::flat;

/// The comment text of `path`, its lines joined and the white space folded.
fn comments_of(path: &str) -> String {
    let lines: Vec<String> = source(path)
        .comments()
        .into_iter()
        .map(|comment| comment.text)
        .collect();
    flat(&lines.join(" "))
}

/// Every card of the gallery can be picked, and the numbers of the figure colors carry no
/// account of how they came about.
#[test]
fn the_wrong_sentences_are_gone_from_the_sweep_and_the_gallery() {
    for path in [
        "src/gui/editor/templates.rs",
        "ui/components/template_gallery.slint",
        "ui/components/sweep_dialog/sweep_style.slint",
    ] {
        let comments = comments_of(path);
        for wrong in [
            "not selectable yet",
            "TemplateCardData.ready",
            "last so the older numbers keep their meaning",
        ] {
            assert!(!comments.contains(wrong), "{path} still says {wrong:?}");
        }
    }
}
