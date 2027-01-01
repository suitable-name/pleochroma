//! Finds a test in a registered module of a named target, and a production symbol in its file.
//! This reads source text. Only a run record shows what was executed.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::PathBuf,
    rc::Rc,
};

use super::{
    items::{self, Build, Function, Scope},
    lex,
};

/// One cargo target of a package.
#[derive(Debug)]
pub struct Target {
    /// The root source file, relative to the workspace root.
    pub root: String,
    /// The features the run enables.
    pub build: Build,
    /// False for a target with its own `main` (a window harness).
    pub libtest: bool,
}

/// A test that exists, is registered and compiled.
#[derive(Debug)]
pub struct Test {
    /// The file that declares it, relative to the workspace root.
    pub file: String,
    /// The tokens of its body.
    pub body: Vec<String>,
}

/// The workspace sources, with in-memory replacements for the defect fixtures.
#[derive(Debug)]
pub struct Sources {
    root: PathBuf,
    overlay: BTreeMap<String, String>,
    tokens: BTreeMap<String, Rc<Vec<String>>>,
    skips: BTreeSet<String>,
}

fn table_of<'a>(manifest: &'a toml::Table, kind: &str, name: &str) -> Option<&'a toml::Table> {
    manifest
        .get(kind)?
        .as_array()?
        .iter()
        .filter_map(toml::Value::as_table)
        .find(|table| table.get("name").and_then(toml::Value::as_str) == Some(name))
}

/// The features a run enables: `default`, `none` or a list that replaces the default set.
/// `default` may be listed with more features.
fn features(manifest: &toml::Table, spec: &str) -> Result<BTreeSet<String>, String> {
    let declared = manifest.get("features").and_then(toml::Value::as_table);
    let mut wanted: Vec<String> = spec
        .split(',')
        .filter(|name| *name != "none")
        .map(str::to_owned)
        .collect();
    let mut active = BTreeSet::new();
    while let Some(name) = wanted.pop() {
        if name.contains('/') || name.starts_with("dep:") || active.contains(&name) {
            continue;
        }
        let entry = declared.and_then(|table| table.get(&name));
        let Some(entry) = entry else {
            if name == "default" {
                continue;
            }
            return Err(format!("unknown feature {name}"));
        };
        let listed = entry.as_array().into_iter().flatten();
        wanted.extend(listed.filter_map(toml::Value::as_str).map(str::to_owned));
        active.insert(name);
    }
    Ok(active)
}

fn parent_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// The folder that holds the child modules of the file `path`.
fn child_folder(path: &str, is_root: bool) -> String {
    let file = path.rsplit_once('/').map_or(path, |(_, name)| name);
    if is_root || matches!(file, "mod.rs" | "main.rs" | "lib.rs") {
        parent_of(path).to_owned()
    } else {
        path.strip_suffix(".rs").unwrap_or(path).to_owned()
    }
}

/// What a target with its own `main` runs under a check's name.
enum Registration {
    /// The path of a function, as written.
    Function(Vec<String>),
    /// The tokens of a closure written in place.
    Closure(Vec<String>),
}

/// The path that starts `tokens` and ends before a comma or a closing bracket.
fn path_at(tokens: &[String]) -> Vec<String> {
    tokens
        .iter()
        .take_while(|token| !matches!(token.as_str(), "," | ")" | "}"))
        .filter(|token| *token != ":")
        .cloned()
        .collect()
}

/// The `run:` field that follows `tokens` inside the same braces.
fn run_field(tokens: &[String]) -> Option<Vec<String>> {
    let mut at = 0;
    while at < tokens.len() && tokens[at] != "}" {
        if tokens[at] == "run" && tokens.get(at + 1).is_some_and(|token| token == ":") {
            return Some(path_at(&tokens[at + 2..]));
        }
        at += lex::group_len(&tokens[at..]);
    }
    None
}

/// `Piece::new("name", seed, run)`: the third argument of the call that opens at `open`.
fn third_argument(tokens: &[String], open: usize) -> Option<Registration> {
    let end = open + lex::group_len(&tokens[open..]);
    let arguments = items::arguments(tokens.get(open + 1..end.checked_sub(1)?)?);
    let run = arguments.get(2)?;
    Some(match run.first().map(String::as_str) {
        Some("|" | "move") => Registration::Closure(run.to_vec()),
        _ => Registration::Function(path_at(run)),
    })
}

/// How the file with `tokens` registers the check `quoted`: a `("name", function)` entry, a
/// `name: "name", .. run: function` struct or a `Piece::new("name", seed, run)` call.
fn registration(tokens: &[String], quoted: &str) -> Option<Registration> {
    let found = tokens
        .iter()
        .enumerate()
        .filter(|(_, token)| *token == quoted);
    for (at, _) in found {
        let before = |back: usize| at.checked_sub(back).map(|index| tokens[index].as_str());
        let comma = tokens.get(at + 1).is_some_and(|token| token == ",");
        if before(1) == Some("(") && comma {
            let constructor = before(2) == Some("new") && before(5) == Some("Piece");
            return if constructor {
                third_argument(tokens, at - 1)
            } else {
                Some(Registration::Function(path_at(&tokens[at + 2..])))
            };
        }
        if before(1) == Some(":") && before(2) == Some("name") {
            return run_field(&tokens[at + 1..]).map(Registration::Function);
        }
    }
    None
}

/// Where the walk of a module tree stands.
struct Place {
    file: String,
    folder: String,
    scope: Scope,
}

impl Sources {
    /// The sources below the workspace root `root`.
    #[must_use]
    pub const fn new(root: PathBuf) -> Self {
        Self {
            root,
            overlay: BTreeMap::new(),
            tokens: BTreeMap::new(),
            skips: BTreeSet::new(),
        }
    }

    /// Declares that the guard `let .. = guard() else { return; }` cannot fire in this tree.
    ///
    /// A ledger calls this only for a guard whose condition it asserts itself (a folder of the
    /// workspace that a packaged crate would not carry); every other early return stays a
    /// refusal.
    pub fn rule_out_skip(&mut self, guard: &str) {
        self.skips.insert(guard.to_owned());
    }

    /// Whether the tokens before a `return` are those of a ruled-out guard.
    #[must_use]
    pub fn ruled_out(&self, before: &[&str]) -> bool {
        matches!(before, [.., guard, "(", ")", "else", "{"] if self.skips.contains(*guard))
    }

    /// Replaces the text of `path` for this reader only.
    pub fn replace(&mut self, path: &str, text: &str) {
        self.tokens.remove(path);
        self.overlay.insert(path.to_owned(), text.to_owned());
    }

    /// The text of `path`, relative to the workspace root.
    ///
    /// # Errors
    ///
    /// When the file cannot be read.
    pub fn text(&self, path: &str) -> Result<String, String> {
        if let Some(text) = self.overlay.get(path) {
            return Ok(text.clone());
        }
        fs::read_to_string(self.root.join(path)).map_err(|error| format!("{path}: {error}"))
    }

    fn exists(&self, path: &str) -> bool {
        self.overlay.contains_key(path) || self.root.join(path).is_file()
    }

    fn tokens(&mut self, path: &str) -> Result<Rc<Vec<String>>, String> {
        if let Some(tokens) = self.tokens.get(path) {
            return Ok(Rc::clone(tokens));
        }
        let tokens = Rc::new(lex::words(&self.text(path)?));
        self.tokens.insert(path.to_owned(), Rc::clone(&tokens));
        Ok(tokens)
    }

    /// The target `spec` (`lib`, `bin:x`, `test:x`, `example:x`) of `package` with `enabled`.
    ///
    /// # Errors
    ///
    /// When the package, the target or a feature is unknown, or the target needs a feature
    /// that `enabled` does not switch on.
    pub fn target(&self, package: &str, spec: &str, enabled: &str) -> Result<Target, String> {
        let folder = ["apps", "crates"]
            .iter()
            .map(|top| format!("{top}/{package}"))
            .find(|folder| self.exists(&format!("{folder}/Cargo.toml")))
            .ok_or_else(|| format!("unknown package {package}"))?;
        let manifest: toml::Table = toml::from_str(&self.text(&format!("{folder}/Cargo.toml"))?)
            .map_err(|error| format!("{folder}/Cargo.toml: {error}"))?;
        let (kind, name) = spec.split_once(':').unwrap_or((spec, ""));
        let table = match kind {
            "lib" => manifest.get("lib").and_then(toml::Value::as_table),
            "bin" | "test" | "example" => table_of(&manifest, kind, name),
            _ => return Err(format!("unknown target {spec}")),
        };
        let conventional = match kind {
            "lib" => vec!["src/lib.rs".to_owned()],
            "bin" => vec![format!("src/bin/{name}.rs"), "src/main.rs".to_owned()],
            _ => vec![
                format!("{kind}s/{name}.rs"),
                format!("{kind}s/{name}/main.rs"),
            ],
        };
        let declared = table.and_then(|table| table.get("path")?.as_str());
        let root = declared
            .map(str::to_owned)
            .into_iter()
            .chain(conventional)
            .map(|path| format!("{folder}/{path}"))
            .find(|path| self.exists(path))
            .ok_or_else(|| format!("{package} has no target {spec}"))?;
        let build = Build {
            features: features(&manifest, enabled)?,
        };
        let required = table
            .and_then(|table| table.get("required-features")?.as_array())
            .into_iter()
            .flatten()
            .filter_map(toml::Value::as_str);
        for feature in required {
            if !build.features.contains(feature) {
                return Err(format!(
                    "target {spec} needs the feature {feature}, not in {enabled}"
                ));
            }
        }
        let libtest = table
            .and_then(|table| table.get("harness")?.as_bool())
            .unwrap_or(true);
        Ok(Target {
            root,
            build,
            libtest,
        })
    }

    fn place(&mut self, file: String, is_root: bool, build: &Build) -> Result<Place, String> {
        let tokens = self.tokens(&file)?;
        let scope = items::scope(&tokens, build);
        if let Some(off) = &scope.off {
            return Err(format!("{file} is not compiled: {off}"));
        }
        let folder = child_folder(&file, is_root);
        Ok(Place {
            file,
            folder,
            scope,
        })
    }

    /// Follows the declaration of the child module `name`.
    fn child(&mut self, place: Place, name: &str, build: &Build) -> Result<Place, String> {
        let Place {
            file,
            folder,
            scope,
        } = place;
        let declared: Vec<_> = scope
            .modules
            .into_iter()
            .filter(|m| m.name == name)
            .collect();
        let off = declared.iter().find_map(|module| module.marks.off.clone());
        let Some(module) = declared.into_iter().find(|m| m.marks.off.is_none()) else {
            return Err(off.map_or_else(
                || format!("module {name} is not registered in {file}"),
                |why| format!("module {name} in {file} is not compiled: {why}"),
            ));
        };
        if let Some(inline) = module.inline {
            return Ok(Place {
                file,
                folder: format!("{folder}/{name}"),
                scope: items::scope(&inline, build),
            });
        }
        let flat = format!("{folder}/{name}.rs");
        let next = if self.exists(&flat) {
            flat
        } else {
            format!("{folder}/{name}/mod.rs")
        };
        self.place(next, false, build)
    }

    /// The test `path` (as `cargo test -- --list` prints it) of `target`; for a target with its
    /// own `main`, the name a check is registered under.
    ///
    /// # Errors
    ///
    /// When the test is not registered, not compiled, ignored or not a test.
    pub fn test(&mut self, target: &Target, path: &str) -> Result<Test, String> {
        if !target.libtest {
            return self.scenario(target, path);
        }
        let mut parts: Vec<_> = path.split("::").collect();
        let name = parts.pop().unwrap_or_default();
        let mut place = self.place(target.root.clone(), true, &target.build)?;
        for part in parts {
            place = self.child(place, part, &target.build)?;
        }
        let file = place.file;
        let Some(found) = place.scope.functions.into_iter().find(|f| f.name == name) else {
            return Err(format!("no function {name} in {file}"));
        };
        let Function { marks, body, .. } = found;
        if let Some(why) = marks.off {
            return Err(format!("{name} is not compiled: {why}"));
        }
        if !marks.test {
            return Err(format!("{name} is not a #[test]"));
        }
        if marks.ignored {
            return Err(format!("{name} is ignored"));
        }
        Ok(Test { file, body })
    }

    /// A check of a target with its own `main`, found in the module tree of the target.
    fn scenario(&mut self, target: &Target, name: &str) -> Result<Test, String> {
        let quoted = format!("\"{name}\"");
        let mut pending = vec![self.place(target.root.clone(), true, &target.build)?];
        while let Some(place) = pending.pop() {
            let tokens = self.tokens(&place.file)?;
            match registration(&tokens, &quoted) {
                Some(Registration::Function(path)) => {
                    return self.registered_function(place, &path, &target.build);
                }
                Some(Registration::Closure(body)) => {
                    return Ok(Test {
                        file: place.file,
                        body,
                    });
                }
                None => {}
            }
            let children: Vec<_> = place
                .scope
                .modules
                .iter()
                .filter(|m| m.marks.off.is_none() && m.inline.is_none())
                .map(|m| m.name.clone())
                .collect();
            for child in children {
                let parent =
                    self.place(place.file.clone(), place.file == target.root, &target.build)?;
                pending.push(self.child(parent, &child, &target.build)?);
            }
        }
        Err(format!(
            "no check named {name} is registered in {}",
            target.root
        ))
    }

    fn registered_function(
        &mut self,
        mut place: Place,
        path: &[String],
        build: &Build,
    ) -> Result<Test, String> {
        let Some((name, modules)) = path.split_last() else {
            return Err("a registered check names no function".to_owned());
        };
        for module in modules {
            place = self.child(place, module, build)?;
        }
        let file = place.file;
        place
            .scope
            .functions
            .into_iter()
            .find(|f| f.name == *name && f.marks.off.is_none())
            .map(|found| Test {
                file: file.clone(),
                body: found.body,
            })
            .ok_or_else(|| format!("no function {name} in {file}"))
    }

    /// The body of the function `name` declared directly in `file`.
    ///
    /// # Errors
    ///
    /// When the file cannot be read or declares no such function.
    pub fn function(
        &mut self,
        file: &str,
        name: &str,
        build: &Build,
    ) -> Result<Vec<String>, String> {
        let tokens = self.tokens(file)?;
        items::scope(&tokens, build)
            .functions
            .into_iter()
            .find(|f| f.name == name)
            .map(|found| found.body)
            .ok_or_else(|| format!("no function {name} in {file}"))
    }

    /// Checks `path::item` or `path::Type::method`. Outside `.rs` the item is a text of the file.
    ///
    /// # Errors
    ///
    /// When the file cannot be read or does not declare the symbol.
    pub fn production(&mut self, location: &str) -> Result<(), String> {
        let missing = || format!("no production symbol {location}");
        let (path, symbol) = location.split_once("::").ok_or_else(missing)?;
        let is_rust = std::path::Path::new(path)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("rs"));
        if symbol.trim().is_empty() || path.contains("/tests/") {
            return Err(missing());
        }
        if !is_rust {
            return if self.text(path)?.contains(symbol) {
                Ok(())
            } else {
                Err(missing())
            };
        }
        let tokens = self.tokens(path)?;
        let (owner, item) = symbol
            .rsplit_once("::")
            .map_or((None, symbol), |(owner, item)| (Some(owner), item));
        let kinds = [
            "fn", "struct", "enum", "const", "static", "trait", "type", "mod", "union",
        ];
        let declared = tokens
            .windows(2)
            .any(|w| kinds.contains(&w[0].as_str()) && w[1] == item);
        let has_owner = owner.is_none_or(|owner| {
            tokens.iter().enumerate().any(|(at, token)| {
                (token == "impl" || token == "trait")
                    && tokens[at + 1..]
                        .iter()
                        .take_while(|next| *next != "{")
                        .any(|next| next == owner)
            })
        });
        if declared && has_owner {
            Ok(())
        } else {
            Err(missing())
        }
    }
}
