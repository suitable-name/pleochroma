//! The GPU self-test inventory, read from the files on disk first and from the declarations
//! second, so a module or check function that loses its declaration or its gate is still seen.

use super::scan::{Cfg, Item, Kind, Scanned, Visibility, compiles_with, scan};
use std::{collections::BTreeMap, fs, path::Path};

/// Sources as `path relative to the crate -> text`, with `/` separators.
pub type Tree = BTreeMap<String, String>;

pub const ROOT: &str = "src/renderer/gpu/";

/// The `*_check` modules that are private unit-test probes (one `#[test]`, no `pub fn run_*`):
/// they sit behind a test-only gate and stay private.
pub const TEST_ONLY_MODULES: [&str; 1] = ["renderer::gpu::edge_band_check"];

const SELF_TEST: &str = "feature=gpu-self-test";

/// The condition `#[cfg(any(test, feature = "gpu-self-test"))]` stands for.
fn self_test_gate() -> Cfg {
    Cfg::Any(vec![
        Cfg::Atom("test".to_owned()),
        Cfg::Atom(SELF_TEST.to_owned()),
    ])
}

/// No build without `cfg(test)` and without the feature compiles the item.
fn is_gated(gates: &[Cfg]) -> bool {
    !compiles_with(gates, &[("test", false), (SELF_TEST, false)])
}

/// The harness build (the feature, no `cfg(test)`) compiles the item.
fn is_in_harness(gates: &[Cfg]) -> bool {
    compiles_with(
        gates,
        &[("test", false), (SELF_TEST, true), ("feature=gpu", true)],
    )
}

fn is_check_module(name: &str) -> bool {
    name.ends_with("_check") || name == "ulp"
}

fn identity(module: &[String]) -> String {
    format!("renderer::gpu::{}", module.join("::"))
}

/// Reads every `.rs` file under [`ROOT`].
pub fn load_tree() -> Tree {
    let mut tree = Tree::new();
    read_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join(ROOT), &mut tree);
    tree
}

fn read_dir(dir: &Path, tree: &mut Tree) {
    for entry in fs::read_dir(dir).expect("the directory exists") {
        let path = entry.expect("a directory entry").path();
        if path.is_dir() {
            read_dir(&path, tree);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            let relative = path
                .strip_prefix(env!("CARGO_MANIFEST_DIR"))
                .expect("the file is inside the crate")
                .to_string_lossy()
                .replace('\\', "/");
            let text = fs::read_to_string(&path).expect("a source file is UTF-8");
            tree.insert(relative, text.replace("\r\n", "\n"));
        }
    }
}

/// The modules found on disk, each with its root files (`x.rs`, `x/mod.rs`) and its scan.
struct Modules {
    files: BTreeMap<Vec<String>, Vec<String>>,
    scans: BTreeMap<String, Scanned>,
}

impl Modules {
    fn discover(tree: &Tree) -> Self {
        let mut files: BTreeMap<Vec<String>, Vec<String>> = BTreeMap::new();
        let mut scans = BTreeMap::new();
        for (path, text) in tree {
            let Some(stem) = path
                .strip_prefix(ROOT)
                .and_then(|rest| rest.strip_suffix(".rs"))
            else {
                continue;
            };
            let mut module: Vec<String> = stem.split('/').map(str::to_owned).collect();
            if module.last().is_some_and(|last| last == "mod") {
                module.pop();
            }
            for length in 1..module.len() {
                files.entry(module[..length].to_vec()).or_default();
            }
            files.entry(module).or_default().push(path.clone());
            scans.insert(path.clone(), scan(text));
        }
        Self { files, scans }
    }

    /// The single root file of a module.
    fn root_file(&self, module: &[String]) -> Result<&str, String> {
        let files = self.files.get(module).map_or(&[][..], Vec::as_slice);
        match files {
            [file] => Ok(file),
            [] => Err(format!("{}: no module file", identity(module))),
            _ => Err(format!(
                "{}: more than one module file {files:?}",
                identity(module)
            )),
        }
    }

    /// The `mod name;` items of the parent's file that declare `module`.
    fn declarations(&self, module: &[String]) -> Result<Vec<&Item>, String> {
        let Some((name, parent)) = module.split_last() else {
            return Err("the gpu module has no declaration here".to_owned());
        };
        let parent_file = self.root_file(parent)?;
        let found: Vec<&Item> = self.scans[parent_file]
            .items
            .iter()
            .filter(|item| item.inline.is_empty())
            .filter(|item| matches!(&item.kind, Kind::ModDecl(declared) if declared == name))
            .collect();
        if found.is_empty() {
            return Err(format!(
                "{}: no `mod {name};` in {parent_file}",
                identity(module)
            ));
        }
        Ok(found)
    }

    /// The root file of a module and every condition on the way to it.
    fn locate(&self, module: &[String]) -> Result<(&str, Vec<Cfg>), String> {
        Ok((self.root_file(module)?, self.chain(module)?))
    }

    /// Every condition on the way from the gpu module to `module`, its file's own included.
    fn chain(&self, module: &[String]) -> Result<Vec<Cfg>, String> {
        let mut gates = Vec::new();
        for length in 1..=module.len() {
            let declarations = self.declarations(&module[..length])?;
            gates.push(Cfg::Any(
                declarations
                    .iter()
                    .map(|item| Cfg::All(item.gates.clone()))
                    .collect(),
            ));
        }
        let file = self.root_file(module)?;
        gates.extend(self.scans[file].inner.iter().cloned());
        Ok(gates)
    }
}

/// The check modules found on disk, as module paths, when each is declared once behind its gate;
/// every problem otherwise.
pub fn check_modules(tree: &Tree) -> Result<Vec<String>, Vec<String>> {
    let modules = Modules::discover(tree);
    let mut found = Vec::new();
    let mut problems = Vec::new();
    for module in modules.files.keys() {
        if !module.last().is_some_and(|name| is_check_module(name)) {
            continue;
        }
        found.push(identity(module));
        if let Err(problem) = check_module(&modules, module) {
            problems.push(problem);
        }
    }
    for (path, scanned) in &modules.scans {
        for item in &scanned.items {
            let Kind::ModDecl(name) = &item.kind else {
                continue;
            };
            if is_check_module(name)
                && !found
                    .iter()
                    .any(|module| module.rsplit("::").next() == Some(name.as_str()))
            {
                problems.push(format!("{path}: `mod {name};` has no file"));
            }
        }
    }
    if found.is_empty() {
        problems.push("the walk found no check module".to_owned());
    }
    if problems.is_empty() {
        Ok(found)
    } else {
        Err(problems)
    }
}

fn check_module(modules: &Modules, module: &[String]) -> Result<(), String> {
    let name = identity(module);
    modules.root_file(module)?;
    let declarations = modules.declarations(module)?;
    let [declaration] = declarations.as_slice() else {
        return Err(format!("{name}: declared {} times", declarations.len()));
    };
    let gates = modules.chain(module)?;
    if TEST_ONLY_MODULES.contains(&name.as_str()) {
        if compiles_with(&gates, &[("test", false)]) {
            return Err(format!("{name}: must carry a test-only gate"));
        }
        if declaration.visibility != Visibility::Private {
            return Err(format!("{name}: must stay a private module"));
        }
        return Ok(());
    }
    if !declaration.own.contains(&self_test_gate()) || !is_gated(&gates) || !is_in_harness(&gates) {
        return Err(format!(
            "{name}: must carry #[cfg(any(test, feature = \"gpu-self-test\"))], found {:?}",
            declaration.own
        ));
    }
    Ok(())
}

/// The public check functions of `renderer::gpu::frame` as `file: name`, when each of them and
/// each public re-export of one sits behind the self-test gate; every problem otherwise.
pub fn frame_exports(tree: &Tree) -> Result<Vec<String>, Vec<String>> {
    let modules = Modules::discover(tree);
    let mut found = Vec::new();
    let mut problems = Vec::new();
    for module in modules.files.keys() {
        if module.first().is_none_or(|first| first != "frame") {
            continue;
        }
        let (file, chain) = match modules.locate(module) {
            Ok(located) => located,
            Err(problem) => {
                problems.push(problem);
                continue;
            }
        };
        for item in &modules.scans[file].items {
            if item.visibility != Visibility::Public {
                continue;
            }
            let mut gates = chain.clone();
            gates.extend(item.gates.iter().cloned());
            match &item.kind {
                Kind::Function(name) if name.starts_with("run_") => {
                    found.push(format!("{file}: {name}"));
                    if !is_gated(&gates) {
                        problems.push(format!("{file}: `pub fn {name}` is not gated"));
                    }
                }
                Kind::Use(words) if exports_a_check(words) && !is_gated(&gates) => {
                    problems.push(format!("{file}: `pub use {words:?}` is not gated"));
                }
                _ => {}
            }
        }
    }
    problems.extend(root_re_exports(&modules));
    problems.extend(dispatch_helper(&modules).err());
    if found.is_empty() {
        problems.push("the walk found no frame check function".to_owned());
    }
    if problems.is_empty() {
        Ok(found)
    } else {
        Err(problems)
    }
}

fn exports_a_check(words: &[String]) -> bool {
    words.iter().any(|word| {
        word == "equivalence" || word.starts_with("run_") || word.starts_with("diagnose_")
    })
}

/// Ungated public re-exports of a frame check in `renderer/gpu/mod.rs`.
fn root_re_exports(modules: &Modules) -> Vec<String> {
    let root: &[String] = &[];
    let file = match modules.root_file(root) {
        Ok(file) => file,
        Err(problem) => return vec![problem],
    };
    modules.scans[file]
        .items
        .iter()
        .filter(|item| item.visibility == Visibility::Public && !is_gated(&item.gates))
        .filter_map(|item| match &item.kind {
            Kind::Use(words) if words.iter().any(|w| w == "frame") && exports_a_check(words) => {
                Some(format!("{file}: `pub use {words:?}` is not gated"))
            }
            _ => None,
        })
        .collect()
}

/// `encode_and_dispatch_with_tables` carries the self-test gate itself.
fn dispatch_helper(modules: &Modules) -> Result<(), String> {
    const HELPER: &str = "encode_and_dispatch_with_tables";
    let module = ["frame".to_owned(), "dispatch".to_owned()];
    let file = modules.root_file(&module)?;
    let item = modules.scans[file]
        .items
        .iter()
        .find(|item| matches!(&item.kind, Kind::Function(name) if name == HELPER))
        .ok_or_else(|| format!("{file} does not define `{HELPER}`"))?;
    if item.own.contains(&self_test_gate()) {
        Ok(())
    } else {
        Err(format!("{file}: `{HELPER}` must carry the self-test gate"))
    }
}
