//! The margin bar under the Angle field is asked for by the Tier form's global and by the
//! design, never by a component.

use pleochroma_cut_test_support::app_source::{source, sources};

#[test]
fn the_bar_is_asked_for_by_the_draft_and_the_design_only() {
    let mut callers: Vec<String> = sources("ui", "slint")
        .iter()
        .filter(|file| file.code().contains("angle_live_preview("))
        .map(|file| file.path().to_owned())
        .collect();
    callers.sort();
    assert_eq!(
        callers,
        ["ui/models/editor.slint", "ui/models/tier_draft.slint"]
    );
    assert!(
        source("ui/models/editor.slint")
            .code()
            .contains("callback angle_live_preview();")
    );

    let sign_trick: Vec<String> = sources("ui", "slint")
        .into_iter()
        .chain(sources("src", "rs"))
        .filter(|file| file.code().contains("margin_preview_text"))
        .map(|file| file.path().to_owned())
        .collect();
    assert_eq!(sign_trick, [] as [String; 0]);

    assert!(
        source("src/gui/editor/design_moved.rs")
            .code()
            .contains("invoke_angle_live_preview()")
    );
}
