//! The User Guide dialog, the menu paths it names, the Stone tab it describes and the lesson
//! that walks it.

use super::common::{sources, web_app};
use pleochroma_editor::guide::{Guide, GuideCatalog, WebLibrary};
use std::{collections::BTreeSet, fs, path::Path};

#[test]
fn the_guide_and_menu_helpers_find_what_they_look_for() {
    let dialog = "heading: \"Start a Design\",\n\
                  body: \"File > Open reads files. Not in the browser build: remote rendering.\",\n\
                  heading: \"Limits\",\n\
                  body: \"Nothing else.\",\n";
    let sections = user_guide_sections(dialog);
    assert_eq!(
        sections,
        [
            (
                "Start a Design".to_owned(),
                "File > Open reads files. Not in the browser build: remote rendering.".to_owned()
            ),
            ("Limits".to_owned(), "Nothing else.".to_owned()),
        ]
    );
    let menus = menu_paths(concat!(
        "        Menu {\n",
        "            title: \"File\";\n",
        "            MenuItem {\n",
        "                title: \"Open... (Ctrl+O)\";\n",
        "                activated => { AppModel.open-file(); }\n",
        "            }\n",
        "            MenuItem {\n",
        "                title: \"Save Design (.psdd) (Ctrl+S)\";\n",
        "            }\n",
        "            Menu {\n",
        "                title: \"Selected Design\";\n",
        "                MenuItem {\n",
        "                    title: \"Exclude from or Include in Planner\";\n",
        "                }\n",
        "            }\n",
        "        }\n",
    ));
    let path = |parts: &[&str]| parts.iter().map(|p| (*p).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        menus,
        [
            path(&["File"]),
            path(&["File", "Open"]),
            path(&["File", "Save Design (.psdd)"]),
            path(&["File", "Selected Design"]),
            path(&[
                "File",
                "Selected Design",
                "Exclude from or Include in Planner"
            ]),
        ]
    );
    let right = "File > Open reads files. File > Save Design (.psdd) writes one. \
             File > Selected Design > Exclude from or Include in Planner sets it. \
             Render Settings > Anything is a panel.";
    assert_eq!(wrong_paths(right, &menus), [] as [String; 0]);
    for wrong in [
        "File > Open Sesame reads files.",
        "File > Openness.",
        "File > Save design (.psdd) writes one.",
        "File > Selected Design > Exclude from Planner.",
        "Tools > Open reads files.",
    ] {
        assert_eq!(wrong_paths(wrong, &menus).len(), 1, "{wrong}");
    }
}

/// The text of one file of the web app.
pub fn read_source(app: &Path, relative: &str) -> String {
    let path = app.join(relative);
    fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
}

/// The sections of the User Guide dialog: each `heading: "..."` with the `body: "..."` under it.
fn user_guide_sections(dialog: &str) -> Vec<(String, String)> {
    let mut sections: Vec<(String, String)> = Vec::new();
    let mut heading: Option<String> = None;
    for line in dialog.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("heading: \"") {
            heading = Some(rest.split('"').next().unwrap_or_default().to_owned());
        } else if let Some(rest) = trimmed.strip_prefix("body: \"")
            && let Some(name) = heading.take()
        {
            sections.push((name, rest.split('"').next().unwrap_or_default().to_owned()));
        }
    }
    sections
}

/// The `>` paths of the guide that lead into a dialog or panel, not through the menu bar.
const NOT_MENUS: &[&str] = &["Preferences", "Render Settings"];

/// A menu title as a learner reads it: without the shortcut and the ellipsis.
fn caption(title: &str) -> String {
    let shortcut = |tail: &str| {
        tail.strip_suffix(')').is_some_and(|keys| {
            keys.starts_with("Ctrl+") || keys.starts_with("Alt+") || keys == "?"
        })
    };
    let bare = match title.rsplit_once(" (") {
        Some((head, tail)) if shortcut(tail) => head,
        _ => title,
    };
    bare.trim_end_matches("...").to_owned()
}

/// Every menu and menu entry of `app.slint` with the menus around it, outermost first.
fn menu_paths(app_slint: &str) -> Vec<Vec<String>> {
    let mut paths = Vec::new();
    // The open menu blocks: the brace depth each began at, and its caption.
    let mut open: Vec<(usize, String)> = Vec::new();
    let mut depth = 0_usize;
    for line in app_slint.lines() {
        let code = line.trim();
        if code.ends_with("Menu {") || code.ends_with("MenuItem {") {
            open.push((depth, String::new()));
        }
        if let Some(title) = code
            .strip_prefix("title: \"")
            .and_then(|rest| rest.split('"').next())
            && let Some((at, name)) = open.last_mut()
            && *at + 1 == depth
            && name.is_empty()
        {
            *name = caption(title);
            paths.push(open.iter().map(|(_, name)| name.clone()).collect());
        }
        // Braces outside strings (every other piece between quotes).
        for outside in code.split('"').step_by(2) {
            depth += outside.matches('{').count();
            depth = depth.saturating_sub(outside.matches('}').count());
        }
        while open.last().is_some_and(|(at, _)| depth <= *at) {
            open.pop();
        }
    }
    paths
}

/// The complete caption at the start of `text`, and the words after it: capitalized words,
/// a file type in parentheses, and the small words between them, up to a punctuation mark.
fn caption_at(text: &str) -> (String, String) {
    const SMALL: &[&str] = &["and", "as", "for", "from", "in", "of", "or", "the", "to"];
    let capital = |word: &str| word.starts_with(char::is_uppercase);
    let words: Vec<&str> = text.split(' ').collect();
    let mut taken = Vec::new();
    for (at, word) in words.iter().enumerate() {
        let small = SMALL.contains(word)
            && words[at..]
                .iter()
                .find(|next| !SMALL.contains(next))
                .is_some_and(|next| capital(next));
        if !(capital(word) || word.starts_with("(.") || small) {
            break;
        }
        let bare = word.trim_end_matches([',', '.', ':', ';']);
        taken.push(bare);
        if bare.len() < word.len() {
            break;
        }
    }
    let rest = words[taken.len()..].join(" ");
    (taken.join(" "), rest)
}

/// Every `>` path of `body`: the text before it and its captions.
fn references(body: &str) -> Vec<(&str, Vec<String>)> {
    let parts: Vec<&str> = body.split(" > ").collect();
    let mut found = Vec::new();
    let mut at = 1;
    while at < parts.len() {
        let before = parts[at - 1];
        let mut path = Vec::new();
        loop {
            let (name, rest) = caption_at(parts[at]);
            path.push(name);
            at += 1;
            if !rest.is_empty() || at >= parts.len() {
                break;
            }
        }
        found.push((before, path));
    }
    found
}

/// The menu of `menus` whose title ends `before`.
fn menu_before<'a>(before: &str, menus: &'a [Vec<String>]) -> Option<&'a str> {
    menus
        .iter()
        .filter(|path| path.len() == 1)
        .map(|path| path[0].as_str())
        .find(|menu| {
            before
                .strip_suffix(menu)
                .is_some_and(|head| !head.ends_with(char::is_alphanumeric))
        })
}

/// The `>` paths of `body` that name no entry of `menus`.
fn wrong_paths(body: &str, menus: &[Vec<String>]) -> Vec<String> {
    references(body)
        .into_iter()
        .filter_map(|(before, path)| {
            let Some(menu) = menu_before(before, menus) else {
                let panel = NOT_MENUS.iter().any(|name| before.ends_with(name));
                return (!panel).then(|| format!("{before:?} > {path:?}: no such menu"));
            };
            let mut full = vec![menu.to_owned()];
            full.extend(path);
            (!menus.contains(&full)).then(|| full.join(" > "))
        })
        .collect()
}

/// Every text a learner reads in `guide`, one per line.
fn lesson_text(guide: &Guide) -> String {
    let mut lines = vec![guide.title.clone(), guide.summary.clone()];
    for step in &guide.steps {
        lines.push(step.title.clone());
        lines.push(step.intro.clone());
        lines.extend(step.actions.iter().cloned());
        lines.push(step.check.clone());
        lines.push(step.why.clone());
        lines.push(step.waiting.clone());
    }
    lines.join("\n")
}

/// Every menu path the User Guide names is, caption for caption, an entry of that
/// menu in `app.slint`, the Library menu included, and the inspector section describes its
/// six tabs.
#[test]
fn every_menu_path_of_the_user_guide_is_a_menu_entry() {
    let Some(app) = web_app() else {
        return;
    };
    let dialog = read_source(&app, "ui/components/user_guide_dialog.slint");
    let app_slint = read_source(&app, "ui/app.slint");
    let menus = menu_paths(&app_slint);
    let sections = user_guide_sections(&dialog);
    let edit = sections
        .iter()
        .find(|(heading, _)| heading == "Edit in the Side Panel")
        .expect("the guide has the side panel section");
    assert!(
        edit.1.contains("six tabs"),
        "the side panel section names every inspector tab: {:?}",
        edit.1
    );
    assert!(!edit.1.contains("five tabs"), "{:?}", edit.1);
    let mut named = BTreeSet::new();
    for (heading, body) in &sections {
        assert_eq!(wrong_paths(body, &menus), [] as [String; 0], "{heading}");
        named.extend(
            references(body)
                .into_iter()
                .filter_map(|(before, _)| menu_before(before, &menus)),
        );
    }
    assert_eq!(
        named,
        BTreeSet::from(["Design", "Edit", "File", "Help", "Library"]),
        "the menus the User Guide names paths of"
    );

    // The guide alone renaming an entry, or adding a word to one, is caught.
    let planner = "Library > Plan Rough...";
    assert!(dialog.contains(planner));
    for changed in ["Library > Plan the Rough...", "Library > Plan Rough Stones"] {
        let dialog = dialog.replace(planner, changed);
        let wrong: Vec<String> = user_guide_sections(&dialog)
            .iter()
            .flat_map(|(_, body)| wrong_paths(body, &menus))
            .collect();
        assert_eq!(wrong.len(), 1, "{changed}: {wrong:?}");
    }
}

/// The Stone tab holds the material card, the Material Menu and the color; the Design Settings
/// dialog only points at it, and Render Settings has no copy of the color list.
#[test]
fn the_stone_tab_holds_the_material_and_design_settings_does_not() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let source_of = |relative: &str| {
        slint
            .iter()
            .find(|(path, _)| path.as_str() == relative)
            .map_or_else(
                || panic!("the web app has no {relative}"),
                |(_, text)| text.clone(),
            )
    };
    let stone = source_of("ui/editor/stone_tab.slint");
    for literal in [
        "\"Material Menu\"",
        "label: \"Material\"",
        "Material Details...",
    ] {
        assert!(stone.contains(literal), "stone_tab.slint lacks {literal}");
    }
    assert!(
        !stone.contains("allows-advanced"),
        "the Stone tab is never parked behind GuideModel.allows-advanced()"
    );
    let settings = source_of("ui/editor/design_settings.slint");
    assert!(
        settings.contains("Edit in Stone Tab"),
        "design_settings.slint lacks the Stone tab pointer"
    );
    assert!(
        !settings.contains("material-options"),
        "design_settings.slint still holds the Material list"
    );
    assert!(
        !settings.contains("Apply Material"),
        "design_settings.slint still holds Apply Material"
    );
    let render = source_of("ui/components/render_settings_panel.slint");
    assert!(
        !render.contains("color-options"),
        "render_settings_panel.slint still copies the Body Color list"
    );
    let inspector = source_of("ui/editor/inspector.slint");
    let pill = stone_pill_block(&inspector).expect("inspector.slint has the Stone pill");
    assert!(
        !pill.contains("locked:"),
        "the Stone pill is never locked: {pill}"
    );
}

/// The Stone tab draws the desktop's COLOR tiles and SIZE section: the tile list with its
/// desktop label and its Default and Custom tiles, and the Girdle Width field bound to the
/// Preform tab's shared width text.
#[test]
fn the_stone_tab_draws_the_desktop_color_tiles() {
    let Some(app) = web_app() else {
        return;
    };
    let tiles = read_source(&app, "ui/editor/stone_color_tiles.slint");
    for literal in [
        "accessible-label: \"Body Color\"",
        "\"Default\"",
        "\"Custom\"",
    ] {
        assert!(tiles.contains(literal), "tiles lack {literal}");
    }
    let stone = read_source(&app, "ui/editor/stone_tab.slint");
    for literal in [
        "\"Girdle Width in Millimeters\"",
        "InspectorModel.girdle-diameter-mm",
    ] {
        assert!(stone.contains(literal), "tab lacks {literal}");
    }
}

/// The text of the inspector's Stone `TabPill` block, from its opening brace to its closing one.
fn stone_pill_block(inspector: &str) -> Option<String> {
    let at = inspector.find("label: \"Stone\";")?;
    let open = inspector[..at].rfind("TabPill {")? + "TabPill ".len();
    let mut depth = 0_i32;
    for (offset, ch) in inspector[open..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(inspector[open..=open + offset].to_owned());
                }
            }
            _ => {}
        }
    }
    None
}

/// The User Guide does not name a missing feature that the browser has: Deep Solve and the
/// library are in the app.
#[test]
fn the_user_guide_names_no_missing_feature_the_browser_has() {
    let Some(app) = web_app() else {
        return;
    };
    let dialog = read_source(&app, "ui/components/user_guide_dialog.slint");
    let sections = user_guide_sections(&dialog);
    let limits = sections
        .iter()
        .find(|(heading, _)| heading == "Limits")
        .expect("the guide has the Limits section");
    let optimize = read_source(&app, "ui/editor/optimize_tab.slint");
    assert!(
        optimize.contains("text: \"Deep Solve\""),
        "the Optimize tab has the Deep Solve section the guide would call missing"
    );
    assert!(
        app.join("ui/library/library_screen.slint").is_file(),
        "the library screen exists"
    );
    for feature in ["Deep Solve", "no library"] {
        assert!(
            !limits.1.contains(feature),
            "the Limits section names {feature:?} as missing: {:?}",
            limits.1
        );
    }
}

/// Every section heading the web User Guide lesson names is a heading of the dialog.
#[test]
fn every_user_guide_section_the_lesson_names_is_a_heading() {
    let Some(app) = web_app() else {
        return;
    };
    let dialog = read_source(&app, "ui/components/user_guide_dialog.slint");
    let headings: Vec<String> = dialog
        .lines()
        .filter_map(|line| line.trim().strip_prefix("heading: \""))
        .filter_map(|rest| rest.split('"').next())
        .map(str::to_owned)
        .collect();
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("app-help-viewer", WebLibrary::Available)
        .expect("the User Guide lesson is offered");
    let text = lesson_text(&guide);
    for wanted in ["Start a Design", "Limits"] {
        assert!(
            headings.iter().any(|heading| heading == wanted),
            "the User Guide dialog has no {wanted:?} heading: {headings:?}"
        );
        assert!(
            text.contains(wanted),
            "the web User Guide lesson does not name {wanted:?}: {text}"
        );
    }
}
