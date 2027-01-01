//! What the callback check learns from the Slint sources.

use std::collections::{BTreeMap, BTreeSet};

use pleochroma_rules::{SlintBlock, SlintTree, SourceText};

/// A `callback` declaration.
pub struct Decl {
    pub owner: String,
    pub name: String,
    pub file: String,
    pub line: usize,
}

/// The declarations of all sources and what binds them.
#[derive(Default)]
pub struct Model {
    pub decls: Vec<Decl>,
    /// `(type, callback)` pairs bound by a body or `<=>` on that type's root or an instance.
    pub bound: BTreeSet<(String, String)>,
    /// Component name to the component it inherits.
    pub bases: BTreeMap<String, String>,
    /// `(component, callback, child id, child callback)` for `callback a <=> child.b;`.
    pub aliases: Vec<(String, String, String, String)>,
    /// `(component, element id)` to the element's type.
    pub ids: BTreeMap<(String, String), String>,
}

impl Model {
    /// Whether type `descendant` is `ancestor` or inherits from it (through custom components).
    pub fn inherits(&self, descendant: &str, ancestor: &str) -> bool {
        let mut current = descendant;
        for _ in 0..32 {
            if current == ancestor {
                return true;
            }
            match self.bases.get(current) {
                Some(base) => current = base,
                None => return false,
            }
        }
        false
    }
}

/// The type whose callbacks the statements of `block` bind.
fn type_of(block: &SlintBlock) -> Option<&str> {
    block
        .component
        .as_deref()
        .or_else(|| (!block.kind.is_empty()).then_some(block.kind.as_str()))
}

/// Feeds one file into `model`.
pub fn analyse_file(source: &SourceText, model: &mut Model) {
    let tree = SlintTree::new(source);
    let blocks = tree.blocks();
    for (id, block) in blocks.iter().enumerate() {
        let callbacks = tree.callbacks(id);
        if let Some(owner) = &block.component {
            if !block.kind.is_empty() {
                model.bases.insert(owner.clone(), block.kind.clone());
            }
            for callback in &callbacks {
                if let Some((child, target)) = callback
                    .forward
                    .as_deref()
                    .and_then(|forward| forward.split_once('.'))
                {
                    model.aliases.push((
                        owner.clone(),
                        callback.name.clone(),
                        child.trim().to_owned(),
                        target.trim().to_owned(),
                    ));
                }
                model.decls.push(Decl {
                    owner: owner.clone(),
                    name: callback.name.clone(),
                    file: source.path().to_owned(),
                    line: callback.line,
                });
            }
        }
        if block.handler
            && let Some(owner) = block.parent.and_then(|parent| type_of(&blocks[parent]))
        {
            model.bound.insert((owner.to_owned(), block.name.clone()));
        }
        if let Some(owner) = type_of(block) {
            // A forward declared here would answer itself.
            let declared = |name: &str| callbacks.iter().any(|callback| callback.name == name);
            for binding in tree.bindings(id) {
                if binding.two_way && !declared(&binding.name) {
                    model.bound.insert((owner.to_owned(), binding.name));
                }
            }
        }
        if !block.name.is_empty()
            && !block.kind.is_empty()
            && let Some(component) = tree
                .ancestors(id)
                .into_iter()
                .find_map(|above| blocks[above].component.clone())
        {
            model
                .ids
                .insert((component, block.name.clone()), block.kind.clone());
        }
    }
    // `Card as KitCard` makes `KitCard` another name of `Card`, kept as if it inherited it, so a
    // binding on an element of the new name counts. A name that has a base keeps it.
    for (original, alias) in tree.renames() {
        model.bases.entry(alias).or_insert(original);
    }
}
