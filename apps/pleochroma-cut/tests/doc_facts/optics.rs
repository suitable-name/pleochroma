//! How the material editor's way out treats its color search, and what the render job
//! converter leaves to the window.

use pleochroma_cut_test_support::{
    app_source::{production_sources, source},
    markdown::Page,
};
use pleochroma_rules::SlintTree;

const DIALOG: &str = "ui/components/material_editor_dialog.slint";

/// Save and Delete close through the same handler as Cancel, so none of them leaves a search
/// running.
#[test]
fn the_material_editor_closes_in_one_place() {
    let source = source(DIALOG);
    assert_eq!(source.code().matches("material_editor_open = false").count(), 1);

    let tree = SlintTree::new(&source);
    let blocks = tree.blocks();
    let close = (0..blocks.len())
        .find(|&id| {
            blocks[id].handler
                && blocks[id].name == "close"
                && blocks[id].parent.is_some_and(|parent| {
                    blocks[parent].component.as_deref() == Some("MaterialEditorDialog")
                })
        })
        .expect("the close handler of the dialog");
    let text = tree.text(close);
    let told = text
        .find("PhysicscolorModel.dialog_closed()")
        .expect("the handler says that the dialog closed");
    let closed = text
        .find("ViewportModel.material_editor_open = false")
        .expect("the handler closes the dialog");
    assert!(told < closed);
}

/// The number of entries of the list literal `list`, split at the commas outside brackets.
fn entries(list: &str) -> usize {
    let inner = list
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .expect("a list");
    let mut depth = 0_i32;
    let mut count = 0;
    let mut filled = false;
    for ch in inner.chars() {
        if ch == ',' && depth == 0 {
            count += usize::from(filled);
            filled = false;
        } else {
            depth += i32::from(matches!(ch, '[' | '(')) - i32::from(matches!(ch, ']' | ')'));
            filled |= !ch.is_whitespace();
        }
    }
    count + usize::from(filled)
}

/// The undo of the optics takes a form of one shape only (`DraftOptics::VALUES`, `CHOICES` and
/// `COEFFICIENTS`), so a field added to the dialog alone would switch it off.
#[test]
fn the_dialog_sends_the_whole_form() {
    let tree = SlintTree::new(&source(DIALOG));
    let bindings: Vec<_> = (0..tree.blocks().len())
        .flat_map(|id| tree.bindings(id))
        .collect();
    for (name, expected) in [
        ("draft-values", 5),
        ("draft-choices", 9),
        ("draft-coefficients", 30),
    ] {
        let binding = bindings
            .iter()
            .find(|binding| binding.name == name)
            .expect(name);
        assert_eq!(entries(&binding.value), expected, "{name}");
    }
}

/// Who may print the stored name of a lighting: the files that store it, the file name
/// placeholder `{lighting}` and the name of a quality tile (another type). Every other place
/// shows the title.
#[test]
fn a_stored_label_is_shown_nowhere() {
    const ALLOWED: &[(&str, usize, &str)] = &[
        ("src/gui/render/design_lighting/stored.rs", 1, "stored"),
        ("src/gui/render_jobs/view/load.rs", 1, "stored as lighting_rig"),
        ("src/gui/render/quality.rs", 2, "the setting and a quality tile"),
        ("src/gui/render_jobs/edit/naming.rs", 1, "the placeholder"),
        ("src/gui/render/render_export/queue.rs", 1, "the placeholder"),
        ("src/gui/render/render_export/wiring/preview.rs", 1, "the placeholder"),
        ("src/gui/tilt/video_export/naming.rs", 1, "the placeholder"),
    ];
    let mut found: Vec<(String, usize)> = production_sources()
        .iter()
        .filter_map(|file| {
            let code: String = file.code().split_whitespace().collect();
            let count = code.matches("preset.label()").count();
            (count > 0).then(|| (file.path().to_owned(), count))
        })
        .collect();
    found.sort();
    let mut expected: Vec<(String, usize)> = ALLOWED
        .iter()
        .map(|&(path, count, _)| (path.to_owned(), count))
        .collect();
    expected.sort();
    assert_eq!(found, expected);
}

/// The page of the special builds names the second color row as the dialog does.
#[test]
fn the_special_builds_page_names_the_path_of_the_stone() {
    let page = Page::open("docs/special-builds.md");
    assert!(
        page.flat()
            .contains("the color along this stone's own path")
    );
}

/// The module list of the optics is each module's own first lines, so it cannot fall behind.
#[test]
fn every_optics_module_says_what_it_holds() {
    let root = source("src/gui/optics/mod.rs");
    let code = root.code();
    let names: Vec<&str> = code
        .lines()
        .filter_map(|line| line.trim().strip_prefix("pub mod "))
        .filter_map(|rest| rest.strip_suffix(';'))
        .collect();
    assert!(names.len() >= 14, "{names:?}");
    for name in names {
        let module = source(&format!("src/gui/optics/{name}.rs"));
        let comments = module.comments();
        let first = comments
            .first()
            .unwrap_or_else(|| panic!("{name}: no comment"));
        assert!(module.text().starts_with("//!"), "{name}");
        assert!(
            first.line == 1 && first.doc && first.text.trim().len() >= 20,
            "{name}: {first:?}"
        );
    }
    let own: Vec<String> = root
        .comments()
        .into_iter()
        .map(|comment| comment.text.trim().to_owned())
        .collect();
    let own = own.join(" ");
    assert!(
        own.contains("Each module says in its first lines what it holds"),
        "{own}"
    );
    assert!(own.matches("[`").count() <= 2, "{own}");
}

/// What the build offers limits a new choice of lighting, not the rendering of a stored job.
#[test]
fn a_render_job_does_not_ask_what_the_build_offers() {
    let converter = source("src/gui/render_jobs/convert.rs");
    assert!(!converter.code().contains("offered_lighting"));
}
