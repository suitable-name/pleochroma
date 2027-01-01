//! Facts of the contents page, and that no page for the cutter has a known breach.

use pleochroma_cut::gui::help::manual;
use pleochroma_cut_test_support::{app_source::read, markdown::Page};

use super::FOR_THE_CUTTER;

/// `text` with the target of every link taken out, and the targets in order.
fn split_links(text: &str) -> (String, Vec<String>) {
    let mut pieces = text.split("](");
    let mut plain = pieces.next().map_or_default(str::to_owned);
    let mut targets = Vec::new();
    for piece in pieces {
        let (target, rest) = piece.split_once(')').unwrap_or((piece, ""));
        targets.push(target.to_owned());
        plain.push(']');
        plain.push_str(rest);
    }
    (plain, targets)
}

#[test]
fn the_contents_page_reads_library_and_keeps_its_file_names() {
    let (plain, targets) = split_links("a [B](c.md) d [E](f.md#g)");
    assert_eq!(plain, "a [B] d [E]");
    assert_eq!(targets, ["c.md", "f.md#g"]);
    let (plain, targets) = split_links("no link");
    assert_eq!(plain, "no link");
    assert_eq!(targets, [] as [String; 0]);

    let (text, targets) = split_links(&Page::topic("README"));
    let text = text.to_lowercase();
    // The British word is written in parts for the spelling rule.
    for gone in ["catalog", "catalogue", concat!("col", "our"), "snapshot"] {
        assert!(!text.contains(gone), "the contents page says {gone:?}");
    }
    for claim in [
        "a library browser for faceting designs",
        "the proportions printed for the design",
        "how many pictures a library batch keeps in flight",
    ] {
        assert!(text.contains(claim), "{claim}: {text}");
    }
    for stem in [
        "02-catalogue-and-viewing",
        "14-retarget-snapshot-compare-tilt-curves",
    ] {
        let file = format!("{stem}.md");
        assert!(targets.contains(&file), "{file}: {targets:?}");
        assert!(
            manual::CHAPTERS.iter().any(|chapter| chapter.stem == stem),
            "{stem}"
        );
    }
}

#[test]
fn the_contents_page_offers_no_photo_tool() {
    for id in [
        "README",
        "appendix-a-glossary",
        "appendix-c-render-materials",
    ] {
        let text = Page::topic(id).to_lowercase();
        for gone in ["photos on", "from photos", "camera rig", "rough color"] {
            assert!(!text.contains(gone), "{id} says {gone:?}");
        }
    }

    let contents = Page::topic("README").to_lowercase();
    assert!(!contents.contains("photo"), "{contents}");
    assert!(!contents.contains("chapter 24"), "{contents}");
    let entry = contents
        .split_once("29. [")
        .and_then(|(_, rest)| rest.split_once("30. ["))
        .map_or("", |(entry, _)| entry);
    assert!(entry.contains("ametrine"), "{entry}");

    let appendix = Page::topic("appendix-c-render-materials").to_lowercase();
    assert!(!appendix.contains("chapter 24"), "{appendix}");
    let optics = Page::open("docs/manual/appendix-c-render-materials.md").table("Optics and Color");
    let row = optics
        .iter()
        .find(|row| row.first().is_some_and(|cell| cell == "Ametrine"))
        .map_or_default(|row| row.join(" ").to_lowercase());
    assert!(row.contains("(chapter 29)"), "{row}");
}

/// The names of the Cargo features that `manifest` declares.
fn declared_features(manifest: &str) -> Vec<&str> {
    manifest
        .lines()
        .skip_while(|line| line.trim() != "[features]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once(" = [").map(|(name, _)| name))
        .collect()
}

#[test]
fn the_contents_page_does_not_ask_whether_the_editor_is_there() {
    let manifest = read("Cargo.toml");
    let features = declared_features(&manifest);
    assert!(features.contains(&"physical-color"), "{features:?}");
    for name in features {
        assert!(!name.contains("editor"), "{name}");
    }

    let contents = Page::topic("README");
    assert!(
        contents
            .contains("where your library and settings live, and what renders your pictures."),
        "{contents}"
    );
    for gone in ["on your build", "whether the editor"] {
        assert!(!contents.contains(gone), "the contents page says {gone:?}");
    }

    let appendix = Page::topic("appendix-b-keyboard-shortcuts");
    assert!(
        appendix.contains(
            "Undo, Redo and F5 (Solve), do nothing until a design is open in the editor."
        ),
        "{appendix}"
    );
    assert!(!appendix.contains("ships in every build"), "{appendix}");
}

#[test]
fn the_pages_of_the_appendices_have_no_known_breach() {
    let pages = FOR_THE_CUTTER.map(|stem| format!("docs/manual/{stem}.md"));
    let pages: Vec<&str> = pages.iter().map(String::as_str).collect();
    assert_eq!(crate::listed_rows(&pages), [] as [String; 0]);
}

#[test]
fn the_contents_page_writes_menu_paths_as_the_manual_does() {
    let contents = Page::topic("README");
    assert!(!contents.contains('\u{2192}'), "{contents}");
    for claim in [
        "**Library > Plan Rough...**",
        "**File > Render Jobs...**",
        "**Help > Glossary**",
    ] {
        assert!(contents.contains(claim), "{claim}: {contents}");
    }
    let glossary = Page::topic("appendix-a-glossary");
    for claim in ["traveling at slightly different", "HDR map"] {
        assert!(glossary.contains(claim), "the glossary lacks {claim:?}");
    }
    for gone in ["proposal", "catalog's"] {
        assert!(!glossary.contains(gone), "the glossary says {gone:?}");
    }
    let appendix = Page::topic("appendix-c-render-materials");
    for gone in ["**cited**", "**derived**"] {
        assert!(!appendix.contains(gone), "appendix C says {gone:?}");
    }
}
