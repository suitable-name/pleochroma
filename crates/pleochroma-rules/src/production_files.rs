use std::{collections::BTreeMap, fs, io, path::Path};

use crate::{SourceFile, SourceText, production_part::gate_is_off};

/// The Rust files reachable from the crate's library or binary root. Unknown gates stay on.
///
/// # Errors
///
/// Returns an error when there is no crate root or a reachable file cannot be read as UTF-8.
/// A declaration of a missing module is left for the compiler to report.
pub fn production_files(base: &Path, off_features: &[&str]) -> io::Result<Vec<SourceFile>> {
    let source = base.join("src");
    let mut files = BTreeMap::new();
    for root in [source.join("lib.rs"), source.join("main.rs")] {
        if root.try_exists()? {
            follow_modules(base, &root, &source, off_features, &mut files)?;
        }
    }
    if files.is_empty() {
        return Err(io::Error::new(io::ErrorKind::NotFound,
            format!("{} has neither src/lib.rs nor src/main.rs", base.display())));
    }
    Ok(files.into_values().collect())
}

fn module_declaration(line: &str) -> Option<(&str, bool)> {
    let mut rest = line.trim();
    if let Some(after) = rest.strip_prefix("pub")
        && after.starts_with(|ch: char| ch.is_whitespace() || ch == '(')
    {
        rest = after.trim_start();
        if rest.starts_with('(') {
            rest = rest[rest.find(')')? + 1..].trim_start();
        }
    }
    let rest = rest.strip_prefix("mod")?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let rest = rest.trim_start();
    let name_text = rest.strip_prefix("r#").unwrap_or(rest);
    let end = name_text.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(name_text.len());
    let name = &name_text[..end];
    if name.is_empty() {
        return None;
    }
    match name_text[end..].trim_start().chars().next()? {
        ';' => Some((name, true)),
        '{' => Some((name, false)),
        _ => None,
    }
}

fn follow_modules(
    base: &Path,
    file: &Path,
    children: &Path,
    off_features: &[&str],
    found: &mut BTreeMap<String, SourceFile>,
) -> io::Result<()> {
    let relative = file.strip_prefix(base).unwrap_or(file).to_string_lossy().replace('\\', "/");
    if found.contains_key(&relative) {
        return Ok(());
    }
    let text = fs::read_to_string(file)
        .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", file.display())))?;
    let source = SourceText::new(&relative, &text)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, format!("invalid module path {relative}")))?;
    let modules = module_paths(&source, children, off_features)?;
    found.insert(relative.clone(), SourceFile::new(relative, text.into_bytes()));
    for (child, dir) in modules {
        follow_modules(base, &child, &dir, off_features, found)?;
    }
    Ok(())
}

#[derive(Default)]
struct Gate {
    text: String,
    depth: usize,
    off: bool,
}

impl Gate {
    fn consume<'a>(&mut self, mut code: &'a str, mut original: &str, off_features: &[&str]) -> &'a str {
        while self.depth != 0 || code.trim_start().starts_with("#[") {
            let at = attribute_end(code, &mut self.depth);
            let take = code[..at].chars().count();
            let original_end = original.char_indices().nth(take).map_or(original.len(), |(at, _)| at);
            self.text.push_str(&original[..original_end]);
            if self.depth != 0 {
                self.text.push('\n');
                return "";
            }
            self.off |= gate_is_off(&self.text, off_features);
            self.text.clear();
            code = &code[at..];
            original = &original[original_end..];
        }
        code
    }
}

fn attribute_end(code: &str, depth: &mut usize) -> usize {
    for (at, ch) in code.char_indices() {
        if ch == '[' {
            *depth += 1;
        } else if ch == ']' {
            *depth = depth.saturating_sub(1);
            if *depth == 0 {
                return at + 1;
            }
        }
    }
    code.len()
}

fn module_paths(
    source: &SourceText,
    children: &Path,
    off_features: &[&str],
) -> io::Result<Vec<(std::path::PathBuf, std::path::PathBuf)>> {
    let code = source.code();
    let originals = source.code_and_strings();
    let mut inline = Vec::new();
    let mut depth = 0_usize;
    let mut gate = Gate::default();
    let mut modules = Vec::new();
    for (line, original) in code.lines().zip(originals.lines()) {
        let line = gate.consume(line, original, off_features);
        if line.trim().is_empty() {
            continue;
        }
        if let Some((name, declared)) = module_declaration(line) {
            let (dir, inside_off) = inline.last().map_or((children, false),
                |(_, off, dir): &(usize, bool, std::path::PathBuf)| (dir.as_path(), *off));
            let off = gate.off || inside_off;
            let nested = dir.join(name);
            if !declared {
                inline.push((depth, off, nested));
            } else if !off {
                for candidate in [dir.join(format!("{name}.rs")), nested.join("mod.rs")] {
                    if candidate.try_exists()? {
                        modules.push((candidate, nested));
                        break;
                    }
                }
            }
        }
        gate.off = false;
        depth += line.matches('{').count();
        depth = depth.saturating_sub(line.matches('}').count());
        while inline.last().is_some_and(|(before, _, _)| depth <= *before) {
            inline.pop();
        }
    }
    Ok(modules)
}

#[cfg(test)]
mod tests {
    use std::{fs, io};

    use super::production_files;

    #[test]
    fn a_gated_mod_line_hides_its_file_from_the_production_walk() -> io::Result<()> {
        let root = std::env::temp_dir().join(format!("pleochroma_prod_walk_{}", std::process::id()));
        let src = root.join("src");
        let files = [
            ("lib.rs",
                "mod a;\n#[cfg(test)]\nmod b;\n#[cfg(any(\n    test,\n    feature = \"gpu-self-test\"\n))]\nmod c;\n\
                mod d {\n    mod e;\n    #[cfg(test)]\n    mod f {\n        mod g;\n    }\n}\n\
                #[cfg(not(test))]\nmod h;\n\
                #[cfg(all(test, not(target_arch = \"wasm32\")))]\nmod i;\n\
                #[cfg(any(target_arch = \"wasm32\", test))]\nmod j;\n\
                #[cfg(feature = \"stone-shadow\")]\nmod k;\n\
                #[cfg(all(\n    unix, // the host\n    test\n))]\nmod l;\n\
                #[cfg(feature = \"ui-harness\")]\nmod kit;\nmod gone;\npub(crate) mod m;\n"),
            ("main.rs", "mod only_main;\nmod a;\n#[cfg(test)] mod b;\n"),
            ("a.rs", ""), ("b.rs", ""), ("c.rs", ""), ("d/e.rs", ""), ("d/f/g.rs", ""),
            ("h.rs", ""), ("i.rs", ""), ("j.rs", ""), ("k.rs", ""), ("kit.rs", ""), ("l.rs", ""),
            ("m/mod.rs", ""), ("only_main.rs", ""),
        ];
        for (name, text) in files {
            let path = src.join(name);
            fs::create_dir_all(path.parent().unwrap_or(&src))?;
            fs::write(&path, text)?;
        }
        let paths = |off: &[&str]| -> io::Result<Vec<String>> {
            Ok(production_files(&root, off)?.into_iter().map(|file| file.path).collect())
        };
        let filtered = paths(&["gpu-self-test", "ui-harness"]);
        let all = paths(&[]);
        let cleanup = fs::remove_dir_all(&root);
        assert_eq!(filtered?, [
            "src/a.rs", "src/d/e.rs", "src/h.rs", "src/j.rs", "src/k.rs", "src/lib.rs",
            "src/m/mod.rs", "src/main.rs", "src/only_main.rs",
        ]);
        assert_eq!(all?, [
            "src/a.rs", "src/c.rs", "src/d/e.rs", "src/h.rs", "src/j.rs", "src/k.rs", "src/kit.rs",
            "src/lib.rs", "src/m/mod.rs", "src/main.rs", "src/only_main.rs",
        ]);
        cleanup
    }

    #[test]
    fn a_folder_without_a_crate_root_is_an_error() -> io::Result<()> {
        let empty = std::env::temp_dir().join(format!("pleochroma_prod_empty_{}", std::process::id()));
        fs::create_dir_all(&empty)?;
        let missing = production_files(&empty, &[]).err();
        fs::remove_dir_all(&empty)?;
        let root = std::env::temp_dir().join(format!("pleochroma_prod_bad_{}", std::process::id()));
        let src = root.join("src");
        fs::create_dir_all(&src)?;
        fs::write(src.join("lib.rs"), "mod bad;\n")?;
        fs::write(src.join("bad.rs"), [0xff, 0xfe])?;
        let unreadable = production_files(&root, &[]).err();
        fs::remove_dir_all(&root)?;
        assert!(missing.is_some_and(|error| error.kind() == io::ErrorKind::NotFound
            && error.to_string().contains(&empty.display().to_string())));
        assert!(unreadable.is_some_and(|error| error.kind() == io::ErrorKind::InvalidData
            && error.to_string().contains("bad.rs")));
        Ok(())
    }
}
