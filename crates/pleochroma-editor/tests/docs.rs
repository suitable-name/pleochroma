//! Documentation checks: the crate documentation and `README` list every public module, and
//! the comments about the guide panel agree with the lessons.

use pleochroma_rules::{Scan, SourceText, flat};
use std::path::Path;

/// What a comment says when it claims that a dialog hides the guide panel.
const COVERED_CLAIMS: [&str; 4] = [
    "covers the guide panel",
    "covers the panel",
    "covers the lesson's panel",
    "cannot show its own panel",
];

/// The sentences of the comments of `source` that claim the guide panel is hidden.
fn covered(source: &SourceText) -> Vec<String> {
    let mut runs: Vec<(usize, String)> = Vec::new();
    for comment in source.comments() {
        match runs.last_mut() {
            Some((last, text)) if *last + 1 == comment.line => {
                *last = comment.line;
                text.push(' ');
                text.push_str(&comment.text);
            }
            _ => runs.push((comment.line, comment.text)),
        }
    }
    runs.iter()
        .flat_map(|(_, text)| {
            flat(text)
                .split(". ")
                .filter(|sentence| COVERED_CLAIMS.iter().any(|claim| sentence.contains(claim)))
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn no_lesson_comment_says_that_a_dialog_covers_the_guide_panel() {
    let sample = |text: &str| covered(&SourceText::new("a.rs", text).expect("Rust sample")).len();
    assert_eq!(
        sample("//! The Preferences dialog covers the guide\n//! panel while it is open.\n"),
        1
    );
    assert_eq!(sample("// The panel covers the picture.\n"), 0);
    assert_eq!(sample("const A: &str = \"covers the panel\";\n"), 0);

    let files = Scan::new(Path::new(env!("CARGO_MANIFEST_DIR")))
        .dir("src/guide")
        .walk()
        .expect("the guide sources can be read");
    let mut read = 0;
    let mut found = Vec::new();
    for file in &files {
        if Path::new(&file.path).extension().is_none_or(|ext| ext != "rs") {
            continue;
        }
        let text = file.text().expect("UTF-8 source");
        let source = SourceText::new(&file.path, text).expect("Rust source");
        read += 1;
        found.extend(
            covered(&source)
                .into_iter()
                .map(|sentence| format!("{}: {sentence}", file.path)),
        );
    }
    assert_eq!(found, Vec::<String>::new());
    assert!(read >= 50, "{read} files read");

    let lesson = SourceText::new(
        "surface_finish.rs",
        include_str!("../src/guide/tutorials/viewing/surface_finish.rs"),
    )
    .expect("Rust source");
    assert!(lesson.literals().iter().any(|literal| {
        literal
            .text
            .contains("While the Preferences dialog is open this panel stays visible")
    }));
}

/// The public module declarations of `lib_source`, in declaration order.
fn public_modules(lib_source: &str) -> Vec<&str> {
    lib_source
        .lines()
        .filter_map(|line| {
            let name = line.trim().strip_prefix("pub mod ")?.strip_suffix(';')?;
            (!name.is_empty()
                && name
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric() || character == '_'))
            .then_some(name)
        })
        .collect()
}

/// Whether the crate documentation in `lib_source` has a list entry for `module`.
fn in_crate_doc(lib_source: &str, module: &str) -> bool {
    let marker = format!("- [`{module}`]");
    lib_source.lines().any(|line| {
        line.trim_start()
            .strip_prefix("//!")
            .is_some_and(|doc| doc.trim_start().starts_with(marker.as_str()))
    })
}

/// Whether the README has a module list entry for `module`.
fn in_readme(readme: &str, module: &str) -> bool {
    let marker = format!("- **`{module}`**");
    readme
        .lines()
        .any(|line| line.trim_start().starts_with(marker.as_str()))
}

/// The public modules missing from the README or the crate documentation list.
fn undocumented(modules: &[&str], readme: &str, lib_source: &str) -> Vec<String> {
    modules
        .iter()
        .filter(|&&name| !in_readme(readme, name) || !in_crate_doc(lib_source, name))
        .map(|&name| name.to_string())
        .collect()
}

#[test]
fn the_readme_and_the_crate_doc_list_every_public_module() {
    let lib_source = include_str!("../src/lib.rs");
    let readme = include_str!("../README.md");
    let modules = public_modules(lib_source);
    assert!(
        modules.len() > 20,
        "the public module declarations are read"
    );
    assert!(modules.contains(&"session"), "the session module is public");
    assert!(
        !modules.contains(&"depth_rule"),
        "crate-private modules are not public"
    );
    assert!(
        !modules.contains(&"tier_label"),
        "crate-private modules are not public"
    );
    assert_eq!(
        undocumented(&modules, readme, lib_source),
        Vec::<String>::new(),
        "every public module is listed in the README and the crate documentation"
    );

    // A synthetic control: removing a listed module name from either list is detected.
    assert!(readme.contains("- **`trials`**"), "the README lists trials");
    let without_readme = readme.replace("- **`trials`**", "- trials");
    assert_eq!(
        undocumented(&modules, &without_readme, lib_source),
        vec!["trials".to_string()]
    );
    assert!(
        lib_source.contains("//! - [`variants`]"),
        "the crate documentation lists variants"
    );
    let without_doc = lib_source.replace("//! - [`variants`]", "//! - variants");
    assert_eq!(
        undocumented(&modules, readme, &without_doc),
        vec!["variants".to_string()]
    );
}
