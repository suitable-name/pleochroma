//! What chapter 17 says about the switches, the menus and the views, compared with the screen.

use pleochroma_cut::gui::help::manual;
use pleochroma_cut_test_support::{app_source::source, markdown::Page};
use pleochroma_rules::{SlintTree, flat};

use super::gated_texts;
use crate::literals_of;

const PREFERENCES: &str = "17-preferences-and-accessibility";

/// The text of the one block of the chapter `stem` that starts with `start`, marks included,
/// white space joined.
fn block(stem: &str, start: &str) -> String {
    let chapter = manual::chapters()
        .iter()
        .find(|chapter| chapter.stem == stem)
        .expect("a chapter of the manual");
    let mut found = chapter
        .parsed
        .blocks
        .iter()
        .map(|block| flat(&block.text))
        .filter(|text| text.starts_with(start));
    let text = found
        .next()
        .unwrap_or_else(|| panic!("{stem}: no block starts with {start:?}"));
    assert_eq!(found.next(), None, "{stem}: two blocks start with {start:?}");
    text
}

/// The choices and the name of the smoothing row on the card of the Ray-Traced view.
fn ray_traced_card() -> (Vec<String>, Vec<String>) {
    let tree = SlintTree::new(&source(
        "ui/components/parameters_panel/render_output_tab.slint",
    ));
    let card = (0..tree.blocks().len())
        .find(|&id| {
            tree.blocks()[id].kind == "KitFoldCard"
                && tree.bindings(id).iter().any(|binding| {
                    binding.name == "label" && literals_of(&binding.value) == ["Ray-Traced View"]
                })
        })
        .expect("the card of the Ray-Traced view");
    let inside = tree.descendants(card);
    let texts_of = |kind: &str, name: &str| -> Vec<String> {
        let first = inside
            .iter()
            .copied()
            .find(|&id| tree.blocks()[id].kind == kind)
            .unwrap_or_else(|| panic!("no {kind} on the card"));
        tree.bindings(first)
            .into_iter()
            .filter(|binding| binding.name == name)
            .flat_map(|binding| literals_of(&binding.value))
            .collect()
    };
    (
        texts_of("KitFillSegments", "labels"),
        texts_of("KitRowName", "text"),
    )
}

/// Fails when chapter 17 names a control that only a special build draws, or the developer
/// document lacks one.
#[test]
fn chapter_seventeen_names_no_switch_of_a_special_build() {
    let names = gated_texts(
        "ui/components/preferences_dialog.slint",
        &["title", "text"],
        &[
            "SettingsModel.adaptive-sampling-build",
            "PreferencesModel.path-cache-available",
        ],
    );
    assert_eq!(
        names,
        [
            "Adaptive Sampling in the Viewport",
            "Speed Up Still Views With a Path Cache",
            "Path Cache Folder",
            "Path Cache Disk Limit (GB)",
            "Open Folder",
            "Clear Path Cache",
        ]
    );

    let chapter = Page::topic(PREFERENCES);
    let special = Page::open("docs/special-builds.md");
    for name in &names {
        assert!(!chapter.contains(name.as_str()), "{name}");
        assert!(special.flat().contains(&format!("**{name}**")), "{name}");
    }
    let instant = "Instant Lighting Changes in the Ray-Traced View";
    assert!(!names.iter().any(|name| name == instant));
    assert!(chapter.contains(instant));
}

/// Fails when the sample counts of the developer document are not those of the code.
#[test]
fn the_special_builds_document_states_the_sample_limits_of_the_viewport() {
    let code = source("src/bridge/render_thread/adaptive_view.rs").code();
    let constant = |name: &str| -> String {
        let (_, after) = code
            .split_once(&format!("{name}: u32 = "))
            .unwrap_or_else(|| panic!("no constant {name}"));
        let (value, _) = after
            .split_once(';')
            .unwrap_or_else(|| panic!("no end of {name}"));
        value.to_owned()
    };
    let least = constant("VIEWPORT_MIN_SPP");
    let cap = constant("MIN_ADAPTIVE_CAP");
    assert_eq!([least.as_str(), cap.as_str()], ["32", "64"]);

    let special = Page::open("docs/special-builds.md");
    for said in [
        format!("from {least} samples on"),
        format!("a sample count of {cap} or more"),
    ] {
        assert!(special.flat().contains(&said), "{said}");
    }
}

/// Fails when the list of hidden menu entries is not the list of the menus, in their order.
#[test]
fn the_manual_lists_every_menu_entry_the_simple_interface_hides() {
    let entries = gated_texts("ui/app.slint", &["title"], &["GuideModel.shows-advanced()"]);
    assert_eq!(
        entries,
        [
            "Export as Gem Cut Studio (.gcs)...",
            "Edit as Text...",
            "Angle Sweep...",
            "Regenerate Preview Images...",
            "Regenerate Tilt Curves...",
            "Compute RI Ranges...",
            "Regenerate Both...",
        ]
    );

    let point = block(PREFERENCES, "**Menus.**");
    let listed: Vec<&str> = point
        .split("**")
        .skip(1)
        .step_by(2)
        .skip(1)
        .map(|span| span.rsplit(" > ").next().unwrap_or(span))
        .collect();
    assert_eq!(listed, entries);
}

/// Fails when the section about the denoiser holds another subject, or the tab has two names.
#[test]
fn the_denoise_section_starts_with_the_denoiser() {
    let denoise = Page::topic(&format!("{PREFERENCES}#denoise-live-view"));
    let view = Page::topic(&format!("{PREFERENCES}#ray-traced-view-settings"));
    let (choices, row) = ray_traced_card();

    assert_eq!(choices, ["Off", "4\u{d7}", "8\u{d7}", "16\u{d7}"]);
    assert_eq!(row, ["Smoothing"]);
    for choice in &choices {
        assert!(view.contains(choice.as_str()), "{choice}: {view}");
    }
    for said in ["**Smoothing**", "**Fire**", "**Ray-Traced View**"] {
        assert!(view.contains(said), "{said}: {view}");
    }
    assert!(
        denoise.starts_with("The **Denoise Live View** switch"),
        "{denoise}"
    );
    for gone in ["Ray-Traced View", "startup"] {
        assert!(!denoise.contains(gone), "{gone}: {denoise}");
    }
    assert!(!Page::topic(PREFERENCES).contains("Render & Output"));
    let remembered = Page::topic(&format!("{PREFERENCES}#what-the-app-remembers"));
    assert!(
        remembered.contains("the program always starts in the Solid view"),
        "{remembered}"
    );
}

/// Fails when the comment above the batches counts them.
#[test]
fn the_comment_in_the_menu_file_counts_no_batches() {
    let menus = source("ui/app.slint");
    let text = menus.text();
    assert!(
        text.contains("The whole-library batches are advanced: the Simple interface leaves them out.")
    );
    assert!(!text.contains("The three whole-library batches"));
}
