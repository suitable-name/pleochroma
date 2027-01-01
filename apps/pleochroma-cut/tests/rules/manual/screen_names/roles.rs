//! The role of a Slint string.
//!
//! The name of a property does not tell its role: `label` is the drawn text of one component
//! and only the spoken name of another. A property that a component declares therefore has
//! the role of what the component does with it, followed through the components it is handed
//! on to.

use std::collections::{BTreeMap, BTreeSet};

use pleochroma_rules::{SlintTree, SourceText};

/// What a user gets of a string. The order is the strength: the first one wins.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Role {
    Drawn,
    Hint,
    Spoken,
}

/// One declaration of a component.
struct Definition {
    base: String,
    declared: BTreeSet<String>,
    /// The bindings of the component's blocks that read a property of the component: the
    /// file, the block, the name of the binding and the properties its value reads.
    reads: Vec<(usize, usize, String, BTreeSet<String>)>,
}

/// The components of all read files, and the roles worked out for their properties.
pub(super) struct Components<'a> {
    trees: &'a [SlintTree],
    definitions: BTreeMap<String, Vec<Definition>>,
    answers: BTreeMap<(String, String), Option<Role>>,
    working: BTreeSet<(String, String)>,
    /// Set when a circle was cut, so that a partial answer is not kept.
    cut: bool,
}

impl<'a> Components<'a> {
    pub(super) fn new(trees: &'a [SlintTree]) -> Self {
        let mut definitions: BTreeMap<String, Vec<Definition>> = BTreeMap::new();
        for (file, tree) in trees.iter().enumerate() {
            for (root, block) in tree.blocks().iter().enumerate() {
                if let Some(name) = &block.component {
                    definitions
                        .entry(name.clone())
                        .or_default()
                        .push(definition(tree, file, root));
                }
            }
        }
        Self {
            trees,
            definitions,
            answers: BTreeMap::new(),
            working: BTreeSet::new(),
            cut: false,
        }
    }

    /// The role of the strings of the binding `name` of a block.
    pub(super) fn role_of_binding(&mut self, file: usize, id: usize, name: &str) -> Role {
        if let Some(role) = self.fixed_role(file, id, name) {
            return role;
        }
        let answer = self.owner(file, id, name).and_then(|owner| self.answer(&owner, name));
        answer.or_else(|| role_of_name(name)).unwrap_or(Role::Drawn)
    }

    /// The role that needs no look into a component: spoken names and tooltips.
    fn fixed_role(&self, file: usize, id: usize, name: &str) -> Option<Role> {
        if name.starts_with("accessible-") {
            return Some(Role::Spoken);
        }
        let tree = &self.trees[file];
        let in_tooltip = std::iter::once(id)
            .chain(tree.ancestors(id))
            .any(|block| tree.blocks()[block].kind == "Tooltip");
        in_tooltip.then_some(Role::Hint)
    }

    /// The component that declares the property a binding sets, if one does.
    fn owner(&self, file: usize, id: usize, name: &str) -> Option<String> {
        let block = &self.trees[file].blocks()[id];
        let owner = block.component.as_ref().unwrap_or(&block.kind);
        self.declares(owner, name, &mut BTreeSet::new())
            .then(|| owner.clone())
    }

    fn declares(&self, component: &str, property: &str, seen: &mut BTreeSet<String>) -> bool {
        if !seen.insert(component.to_owned()) {
            return false;
        }
        self.definitions.get(component).is_some_and(|definitions| {
            definitions.iter().any(|definition| {
                definition.declared.contains(property)
                    || self.declares(&definition.base, property, seen)
            })
        })
    }

    /// What a component does with its property; `None` when nothing tells.
    fn answer(&mut self, component: &str, property: &str) -> Option<Role> {
        let key = (component.to_owned(), property.to_owned());
        if let Some(&answer) = self.answers.get(&key) {
            return answer;
        }
        if !self.working.insert(key.clone()) {
            self.cut = true;
            return None;
        }
        let mut reads = Vec::new();
        let mut bases = Vec::new();
        for definition in self.definitions.get(component).into_iter().flatten() {
            for (file, id, name, properties) in &definition.reads {
                if properties.contains(property) {
                    reads.push((*file, *id, name.clone()));
                }
            }
            bases.push(definition.base.clone());
        }
        let mut answer: Option<Role> = None;
        for (file, id, name) in reads {
            answer = stronger(answer, self.contribution(file, id, &name));
        }
        for base in bases {
            if self.declares(&base, property, &mut BTreeSet::new()) {
                answer = stronger(answer, self.answer(&base, property));
            }
        }
        self.working.remove(&key);
        if !self.cut || self.working.is_empty() {
            self.answers.insert(key, answer);
        }
        if self.working.is_empty() {
            self.cut = false;
        }
        answer
    }

    /// What one binding that reads a property tells about that property.
    fn contribution(&mut self, file: usize, id: usize, name: &str) -> Option<Role> {
        if let Some(role) = self.fixed_role(file, id, name) {
            return Some(role);
        }
        if let Some(owner) = self.owner(file, id, name) {
            if self.working.contains(&(owner.clone(), name.to_owned())) {
                self.cut = true;
                return None;
            }
            if let Some(role) = self.answer(&owner, name) {
                return Some(role);
            }
        }
        role_of_name(name)
    }
}

fn stronger(first: Option<Role>, second: Option<Role>) -> Option<Role> {
    first.into_iter().chain(second).min()
}

/// The role a property name alone tells; `None` for a name that says nothing.
fn role_of_name(name: &str) -> Option<Role> {
    match name {
        "text" | "title" | "placeholder-text" | "model" => Some(Role::Drawn),
        "hint" | "hints" | "reason" | "tip" | "tooltip" | "description" => Some(Role::Hint),
        "reader-label" | "reader-labels" | "access-label" | "alabel" => Some(Role::Spoken),
        _ => name.ends_with("-hint").then_some(Role::Hint),
    }
}

fn definition(tree: &SlintTree, file: usize, root: usize) -> Definition {
    let declared = declarations(tree.text(root))
        .into_iter()
        .map(|(_, name)| name)
        .collect();
    let mut reads = Vec::new();
    for id in std::iter::once(root).chain(tree.descendants(root)) {
        for binding in tree.bindings(id) {
            let properties = properties_read(&binding.value, id == root);
            if !properties.is_empty() {
                reads.push((file, id, binding.name, properties));
            }
        }
    }
    Definition {
        base: tree.blocks()[root].kind.clone(),
        declared,
        reads,
    }
}

fn name_character(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, '_' | '-')
}

/// The names `p` of every `root.p` in the code of a value, and of `self.p` when asked.
fn properties_read(value: &str, with_self: bool) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let Some(source) = SourceText::new("value.slint", value) else {
        return found;
    };
    let code = source.code();
    let prefixes: &[&str] = if with_self { &["root.", "self."] } else { &["root."] };
    for prefix in prefixes {
        for (at, _) in code.match_indices(prefix) {
            if code[..at].ends_with(|ch: char| name_character(ch) || ch == '.') {
                continue;
            }
            let name: String = code[at + prefix.len()..]
                .chars()
                .take_while(|&ch| name_character(ch))
                .collect();
            if !name.is_empty() {
                found.insert(name);
            }
        }
    }
    found
}

/// The type and name of every `property` declared directly in the body of a block. A
/// declaration without a type has an empty one.
pub(super) fn declarations(body: &str) -> Vec<(String, String)> {
    let Some(source) = SourceText::new("value.slint", body) else {
        return Vec::new();
    };
    let code = source.code();
    let mut found = Vec::new();
    let mut depth = 0_usize;
    let mut word = String::new();
    let mut rest = code.as_str();
    while let Some(ch) = rest.chars().next() {
        rest = &rest[ch.len_utf8()..];
        if name_character(ch) {
            word.push(ch);
            if rest.starts_with(name_character) {
                continue;
            }
            if depth == 0 && word == "property" {
                let (ty, after) = property_type(rest.trim_start());
                let after = after.trim_start();
                let name: String = after.chars().take_while(|&ch| name_character(ch)).collect();
                if !name.is_empty() {
                    found.push((ty.to_owned(), name));
                }
                rest = after;
            }
            word.clear();
        } else if ch == '{' {
            depth += 1;
        } else if ch == '}' {
            depth = depth.saturating_sub(1);
        }
    }
    found
}

/// Splits `<type> rest` into the type and the rest.
fn property_type(text: &str) -> (&str, &str) {
    let Some(inner) = text.strip_prefix('<') else {
        return ("", text);
    };
    let mut depth = 1_usize;
    for (at, ch) in inner.char_indices() {
        if ch == '<' {
            depth += 1;
        } else if ch == '>' && !inner[..at].ends_with('=') {
            depth -= 1;
            if depth == 0 {
                return (inner[..at].trim(), &inner[at + 1..]);
            }
        }
    }
    ("", text)
}
