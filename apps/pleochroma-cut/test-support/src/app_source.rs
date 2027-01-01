//! Opens sources relative to the desktop app for source-text tests.

use std::{fs, path::{Path, PathBuf}};

use pleochroma_rules::{Scan, SlintTree, SourceText, flat, production_files};

const OFF_FEATURES: &[&str] = &["ui-harness"];

/// The desktop app directory.
///
/// # Panics
///
/// Panics when the manifest directory of this crate has no parent.
#[must_use]
pub fn app_root() -> PathBuf {
    let support = Path::new(env!("CARGO_MANIFEST_DIR"));
    support.parent().unwrap_or_else(|| panic!("{} has no parent", support.display())).to_path_buf()
}

/// Reads an app-relative file and normalizes CRLF.
///
/// # Panics
///
/// Panics with the path when the file cannot be read as UTF-8.
#[must_use]
pub fn read(path: &str) -> String {
    fs::read_to_string(app_root().join(path))
        .unwrap_or_else(|error| panic!("cannot read {path}: {error}"))
        .replace("\r\n", "\n")
}

/// Opens a supported app-relative source file.
///
/// # Panics
///
/// Panics with the path when the file is unreadable or has an unsupported language.
#[must_use]
pub fn source(path: &str) -> SourceText {
    SourceText::new(path, &read(path)).unwrap_or_else(|| panic!("{path}: unsupported source"))
}

/// The code and strings of an app-relative file, without comments and with white space folded.
///
/// # Panics
///
/// As [`source`].
#[must_use]
pub fn flat_code(path: &str) -> String {
    flat(&source(path).code_and_strings())
}

/// The folded code of the only block behind `head` in an app-relative file.
///
/// # Panics
///
/// Panics with the path and the head when `head` has no single block, and as [`source`].
#[must_use]
pub fn block(path: &str, head: &str) -> String {
    source(path)
        .block_after(head)
        .unwrap_or_else(|| panic!("{path}: no single block behind `{head}`"))
}

/// Opens the sorted sources of a directory and its descendants.
///
/// # Panics
///
/// Panics when a directory is unreadable or empty, a source is invalid UTF-8, or the extension
/// is unsupported.
#[must_use]
pub fn sources(dir: &str, extension: &str) -> Vec<SourceText> {
    assert!(matches!(extension, "rs" | "slint" | "wgsl"), "{extension}: unsupported source extension");
    let files = Scan::new(app_root()).dir(dir).walk()
        .unwrap_or_else(|error| panic!("cannot read {dir}: {error}"));
    let sources: Vec<_> = files.into_iter().filter(|file| {
        file.path.rsplit_once('.').is_some_and(|(_, ext)| ext == extension)
    }).map(|file| {
        let text = file.text().unwrap_or_else(|| panic!("{} is not UTF-8", file.path));
        SourceText::new(&file.path, text).unwrap_or_else(|| panic!("{}: unsupported source", file.path))
    }).collect();
    assert!(!sources.is_empty(), "no .{extension} files under {dir}");
    sources
}

/// Opens the modules of the shipped app, with test-only items blanked.
///
/// # Panics
///
/// Panics when a shipped module cannot be found or read.
#[must_use]
pub fn production_sources() -> Vec<SourceText> {
    production_files(&app_root(), OFF_FEATURES)
        .unwrap_or_else(|error| panic!("cannot read the shipped app: {error}"))
        .into_iter().map(|file| {
            let text = file.text().unwrap_or_else(|| panic!("{} is not UTF-8", file.path));
            SourceText::new(&file.path, text)
                .unwrap_or_else(|| panic!("{}: unsupported source", file.path))
                .without_test_items(OFF_FEATURES)
        }).collect()
}

/// The file `path` first, then the files of the folder of the same name beside it, by path.
///
/// A test that pins a sentence or a binding of a component reads its parts too, so moving a
/// section into a file of its own neither breaks the test nor hides the text from it.
///
/// # Panics
///
/// Panics with the path when the file cannot be read, or when a path below `src/` is no shipped
/// file, and as [`sources`].
#[must_use]
pub fn parts(path: &str) -> Vec<SourceText> {
    let (folder, extension) = path
        .rsplit_once('.')
        .unwrap_or_else(|| panic!("{path}: unsupported source"));
    if path.starts_with("src/") {
        return shipped_parts(path, folder);
    }
    let mut found = vec![source(path)];
    if app_root().join(folder).is_dir() {
        found.extend(sources(folder, extension));
    }
    found
}

/// The shipped module at `path` and the shipped modules below `folder`.
fn shipped_parts(path: &str, folder: &str) -> Vec<SourceText> {
    let below = format!("{folder}/");
    let (mut found, mut inside): (Vec<_>, Vec<_>) = production_sources()
        .into_iter()
        .filter(|file| file.path() == path || file.path().starts_with(&below))
        .partition(|file| file.path() == path);
    assert!(!found.is_empty(), "{path}: no shipped file");
    inside.sort_by(|first, second| first.path().cmp(second.path()));
    found.append(&mut inside);
    found
}

/// The code and strings of [`parts`], white space folded, one file after the other.
///
/// # Panics
///
/// As [`parts`].
#[must_use]
pub fn parts_text(path: &str) -> String {
    let texts: Vec<String> = parts(path)
        .iter()
        .map(|part| flat(&part.code_and_strings()))
        .collect();
    texts.join("\n")
}

/// Reads a Slint tree with each identifier using hyphens in its spelling.
///
/// # Panics
///
/// Panics when the input is not a Slint file.
#[must_use]
pub fn folded_tree(source: &SourceText) -> SlintTree {
    let path = source.path();
    assert!(
        Path::new(path)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("slint")),
        "{path}: expected a Slint source"
    );
    let folded = SourceText::new(path, &source.folded())
        .unwrap_or_else(|| panic!("{path}: unsupported source"));
    SlintTree::new(&folded)
}

/// Whether `code` holds the tokens of `expression` one after the other.
///
/// A token is a name or number with its `-` and `.` parts, a whole string, or one other
/// character; white space only separates them. An empty expression is in nothing.
#[must_use]
pub fn holds_tokens(code: &str, expression: &str) -> bool {
    let wanted = tokens(expression);
    !wanted.is_empty()
        && tokens(code)
            .windows(wanted.len())
            .any(|window| window == wanted.as_slice())
}

fn tokens(code: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = code.trim_start();
    while let Some(first) = rest.chars().next() {
        let length = if first == '"' {
            string_length(rest)
        } else if first.is_alphanumeric() || first == '_' {
            rest.find(|ch: char| !(ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.')))
                .unwrap_or(rest.len())
        } else {
            first.len_utf8()
        };
        let (token, after) = rest.split_at(length);
        found.push(token);
        rest = after.trim_start();
    }
    found
}

/// The length of the string that `text` starts with, both quotes included.
fn string_length(text: &str) -> usize {
    let mut escaped = false;
    for (at, ch) in text.char_indices().skip(1) {
        if escaped {
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            return at + 1;
        }
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use super::{
        app_root, block, flat_code, folded_tree, holds_tokens, parts, parts_text,
        production_sources, read, source, sources,
    };
    use pleochroma_rules::{SourceText, flat};

    #[test]
    fn a_commented_out_line_satisfies_no_pin() {
        let text = "// changed wanted => { self.take_focus(); }\nx:  \"a // b\";";
        let sample = SourceText::new("a.slint", text).unwrap_or_else(|| panic!("read sample"));
        assert_eq!(flat(&sample.code_and_strings()), "x: \"a // b\";");

        let handle = "ui/components/split_handle.slint";
        let code = flat_code(handle);
        assert!(code.contains("export component SplitHandle inherits Rectangle {"));
        assert!(read(handle).contains("A thin drag handle"));
        assert!(!code.contains("A thin drag handle"));

        let error = std::panic::catch_unwind(|| block("ui/app.slint", "no_such_head"))
            .err()
            .and_then(|error| error.downcast::<String>().ok());
        assert_eq!(
            error.map(|error| *error).as_deref(),
            Some("ui/app.slint: no single block behind `no_such_head`")
        );
    }

    #[test]
    fn the_pins_hold_for_both_line_ends() {
        let text = "reset() {\n    M.clear();\n    root.close();\n}\n";
        for form in [
            text.to_owned(),
            text.replace('\n', "\r\n"),
            text.replace("    ", " "),
        ] {
            let sample =
                SourceText::new("a.slint", &form).unwrap_or_else(|| panic!("read sample"));
            assert_eq!(
                flat(&sample.code_and_strings()),
                "reset() { M.clear(); root.close(); }"
            );
            assert_eq!(
                sample.block_after("reset()").as_deref(),
                Some("M.clear(); root.close();")
            );
        }
    }

    #[test]
    fn tokens_are_compared_whole() {
        let cases: &[(&str, &str, bool)] = &[
            ("if root.live { }", "root.live", true),
            ("if root.live-mode { }", "root.live", false),
            ("if xroot.live { }", "root.live", false),
            ("if !self.enabled { }", "self.enabled", true),
            (r#"debug("self.enabled {");"#, "self.enabled", false),
            ("if root.a&&root.b { }", "root.a && root.b", true),
            ("if root.b && root.a { }", "root.a && root.b", false),
            ("if root.a && x && root.b { }", "root.a && root.b", false),
            (r#"if root.m == "x y" { }"#, r#"root.m == "x y""#, true),
            (r#"if root.m == "x  y" { }"#, r#"root.m == "x y""#, false),
            (r#"a "x\"y" b"#, "b", true),
            ("anything", "", false),
            ("", "a", false),
            ("a", "a b", false),
        ];
        for &(code, expression, held) in cases {
            assert_eq!(holds_tokens(code, expression), held, "{code} | {expression}");
        }
    }

    #[test]
    fn the_app_files_are_opened_in_one_place() {
        let app = app_root();
        assert!(app.ends_with("pleochroma-cut") && app.join("src/lib.rs").is_file());
        assert!(!read("Cargo.toml").contains('\r'));
        assert_eq!(source("ui/app.slint").path(), "ui/app.slint");
        let files = sources("ui", "slint");
        assert!(files.len() > 100 && files.iter().any(|file| file.path() == "ui/app.slint"));
        assert!(files.windows(2).all(|pair| pair[0].path() < pair[1].path()));
        assert!(sources("../../crates/pleochroma-ui-kit/ui", "slint").len() > 10);
        let shipped = production_sources();
        assert!(shipped.iter().any(|file| file.path() == "src/lib.rs"));
        assert!(!shipped.iter().any(|file| file.path().starts_with("src/harness_kit")));
        let batch = shipped.iter().find(|file| file.path() == "src/bridge/export_thread/batch.rs")
            .unwrap_or_else(|| panic!("missing shipped export batch"));
        assert!(batch.code().contains("run_parts("));
        assert!(batch.code().contains("trace.trace_row("));

        let missing: &[(&str, fn())] = &[
            ("no/such.rs", || { let _ = read("no/such.rs"); }),
            ("Cargo.toml", || { let _ = source("Cargo.toml"); }),
            ("docs", || { let _ = sources("docs", "rs"); }),
            ("no_such_folder", || { let _ = sources("no_such_folder", "rs"); }),
            ("toml", || { let _ = sources("ui", "toml"); }),
        ];
        for &(name, open) in missing {
            let error = std::panic::catch_unwind(open).err().and_then(|error| error.downcast::<String>().ok());
            assert!(error.is_some_and(|error| error.contains(name)), "{name}");
        }
    }

    #[test]
    fn the_parts_of_a_file_are_the_file_and_its_folder() {
        let paths = |path: &str| -> Vec<String> {
            parts(path)
                .iter()
                .map(|part| part.path().to_owned())
                .collect()
        };

        let bar = paths("ui/components/editor_command_bar.slint");
        assert_eq!(bar[0], "ui/components/editor_command_bar.slint");
        assert!(
            bar[1..]
                .iter()
                .all(|path| path.starts_with("ui/components/editor_command_bar/")),
            "{bar:?}"
        );
        assert!(bar[1..].is_sorted(), "{bar:?}");
        assert_eq!(
            bar[1],
            "ui/components/editor_command_bar/analysis_groups.slint"
        );

        let sink = paths("src/gui/solid_sink.rs");
        assert_eq!(sink[0], "src/gui/solid_sink.rs");
        assert!(sink.contains(&"src/gui/solid_sink/publish.rs".to_owned()));
        assert!(!sink.contains(&"src/gui/solid_sink/tests.rs".to_owned()));

        for alone in ["ui/components/help_button.slint", "src/gui/help/topics.rs"] {
            assert_eq!(paths(alone), [alone], "{alone}");
        }
    }

    #[test]
    fn a_missing_file_has_no_parts() {
        for path in [
            "ui/no_such_file.slint",
            "src/no_such_file.rs",
            "src/gui/solid_sink/tests.rs",
        ] {
            let error = std::panic::catch_unwind(|| parts(path))
                .err()
                .and_then(|error| error.downcast::<String>().ok());
            assert!(error.is_some_and(|error| error.contains(path)), "{path}");
        }
    }

    #[test]
    fn the_text_of_the_parts_has_no_comment_and_no_seam() {
        let path = "ui/components/editor_command_bar.slint";
        let text = parts_text(path);
        let folded: Vec<String> = parts(path)
            .iter()
            .map(|part| flat(&part.code_and_strings()))
            .collect();
        assert_eq!(text.lines().collect::<Vec<_>>(), folded);
        assert!(text.contains("export component"));
        assert!(!text.contains("//"));
    }

    #[test]
    fn the_hard_strings_of_the_app_are_no_code() {
        let rust = r##"let previous = br#"{"status":"complete"}"#;
let after = 1;"##;
        let code = SourceText::new("a.rs", rust).unwrap_or_else(|| panic!("read sample")).code();
        assert!(!code.contains("status") && !code.contains("complete"), "{code}");
        assert!(code.contains("let previous") && code.contains("let after = 1;"), "{code}");

        let slint = r#"text: @markdown("\{root.tip != "" ? root.tip : root.hint}");
font-size: 12px;"#;
        let code = SourceText::new("a.slint", slint).unwrap_or_else(|| panic!("read sample")).code();
        assert_eq!(code.matches("root.tip").count(), 2, "{code}");
        assert_eq!(code.matches("root.hint").count(), 1, "{code}");
        assert!(code.contains("font-size: 12px;"), "{code}");
    }

    #[test]
    fn every_reader_of_source_text_is_the_shared_one() {
        let gone = [concat!("mask_", "comments"), concat!("source_", "mask")];
        let found: Vec<String> = ["test-support/src", "tests", "src"]
            .into_iter()
            .flat_map(|dir| sources(dir, "rs"))
            .filter(|file| gone.iter().any(|name| file.text().contains(name)))
            .map(|file| file.path().to_owned())
            .collect();
        assert_eq!(found, [] as [String; 0]);
    }

    #[test]
    fn a_folded_tree_writes_names_with_dashes() {
        let text = r#"component A inherits Rectangle {
    sw_fs := FocusScope { }
    border-width: sw_fs.has-focus && root.t == "a_b" ? 2px : 0px; // sw_fs
}"#;
        let sample = SourceText::new("a.slint", text).unwrap_or_else(|| panic!("read sample"));
        let tree = folded_tree(&sample);
        assert_eq!(tree.blocks()[1].name, "sw-fs");
        let bindings = tree.bindings(0);
        assert_eq!(bindings[0].name, "border-width");
        assert_eq!(bindings[0].value, r#"sw-fs.has-focus && root.t == "a_b" ? 2px : 0px"#);
        assert_eq!(bindings[0].line, 3);
        assert!(!tree.text(0).contains("//"));
    }

    #[test]
    #[should_panic(expected = "a.rs")]
    fn a_folded_tree_of_a_rust_file_is_refused() {
        let sample = SourceText::new("a.rs", "fn a() {}").unwrap_or_else(|| panic!("read sample"));
        let _ = folded_tree(&sample);
    }
}
