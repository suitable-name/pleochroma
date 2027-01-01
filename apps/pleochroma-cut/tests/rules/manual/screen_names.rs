//! The names on screen, read from the Slint files and the Rust literals of the program.
//!
//! A Slint string is drawn, spoken (only a screen reader says it) or a hint (a tooltip, which
//! is no name). Its role follows from what the component does with the property, see
//! [`roles`]. Rust supplies the labels of menus, verdicts, lessons and commands, so every Rust
//! literal is drawn unless it is a log text.

mod gates;
mod phrases;
mod roles;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};

use pleochroma_cut_test_support::app_source::{folded_tree, production_sources, sources};
use pleochroma_rules::{Literal, SlintTree, SourceText, flat};

use self::{
    gates::Gates,
    roles::{Components, Role},
};

/// The folders of the Slint files that draw what a user reads.
const SLINT_FOLDERS: &[&str] = &[
    "ui",
    "../../crates/pleochroma-ui-kit/ui",
    "../../apps/pleochroma-worker/ui",
];

/// The folders of the Rust sources, beside the shipped app, whose sentences reach the screen.
const RUST_FOLDERS: &[&str] = &[
    "../../crates/pleochroma-editor/src",
    "../../crates/pleochroma-render-jobs/src",
    "../../crates/pleochroma-cut-core/src",
    "../../crates/pleochroma-formats/src",
    "../../crates/pleochroma-net/src",
    "../../crates/pleochroma-solid/src",
    "../../crates/pleochroma-vault/src",
    "../../apps/pleochroma-worker/src",
    "../../crates/pleochroma/src",
];

/// The Slint and Rust folders of the phone and the web app, for the sections about them.
const OTHER_SLINT: &[&str] = &[
    "../../apps/pleochroma-mobile-android/ui",
    "../../apps/pleochroma-web/ui",
];
const OTHER_RUST: &[&str] = &[
    "../../apps/pleochroma-mobile-android/src",
    "../../crates/pleochroma-mobile-core/src",
    "../../apps/pleochroma-web/src",
    "../../crates/pleochroma-web-core/src",
];

const LOG_MACROS: &[&str] = &["trace", "debug", "info", "warn", "error"];

/// How far before a literal the opening bracket of its log macro is looked for, in bytes.
const LOG_REACH: usize = 2_000;

/// What the screen does with a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    /// The name is drawn; `advanced_only` when every place of it is in the Advanced interface.
    Drawn { advanced_only: bool },
    /// Only a screen reader says it.
    SpokenOnly,
    /// No source holds it as a name.
    Missing,
}

/// The names the program draws and speaks, and the texts it joins.
pub struct ScreenNames {
    drawn: BTreeMap<String, bool>,
    spoken: BTreeSet<String>,
    /// The fixed parts of each text of the program, with the role of its string.
    phrases: Vec<(Role, Vec<String>)>,
}

impl ScreenNames {
    /// Reads the sources of the program.
    pub fn read() -> Self {
        let slint: Vec<_> = SLINT_FOLDERS.iter().flat_map(|dir| sources(dir, "slint")).collect();
        let mut rust = production_sources();
        for dir in RUST_FOLDERS {
            rust.extend(
                sources(dir, "rs")
                    .into_iter()
                    .map(|source| source.without_test_items(&["ui-harness"])),
            );
        }
        rust.retain(|source| {
            !source
                .path()
                .split('/')
                .any(|part| part.contains("test") || part.contains("harness"))
        });
        Self::from_sources(&slint, &rust)
    }

    /// Reads the sources of the phone and the web app. Only the sections about these apps are
    /// held against them: a wrong name of the desktop may be a right one there.
    pub fn of_phone_and_web() -> Self {
        let slint: Vec<_> = OTHER_SLINT.iter().flat_map(|dir| sources(dir, "slint")).collect();
        let mut rust: Vec<_> = OTHER_RUST
            .iter()
            .flat_map(|dir| sources(dir, "rs"))
            .map(|source| source.without_test_items(&[]))
            .collect();
        rust.retain(|source| !source.path().split('/').any(|part| part.contains("test")));
        Self::from_sources(&slint, &rust)
    }

    /// Reads the names of the given Slint and Rust sources.
    pub fn from_sources(slint: &[SourceText], rust: &[SourceText]) -> Self {
        let trees: Vec<SlintTree> = slint.iter().map(folded_tree).collect();
        let mut names = Self {
            drawn: BTreeMap::new(),
            spoken: BTreeSet::new(),
            phrases: Vec::new(),
        };
        names.read_slint(&trees);
        for source in rust {
            for literal in source.literals() {
                if !is_log_text(source, &literal) {
                    let name = normalized(&literal.text);
                    if !name.is_empty() {
                        names.drawn.entry(name).or_insert(false);
                    }
                    let phrase = phrases::of_literal(&literal.text);
                    if !phrase.is_empty() {
                        names.phrases.push((Role::Drawn, phrase));
                    }
                }
            }
        }
        names
    }

    /// What the program does with `name`. A name with a placeholder is also looked for in the
    /// joined texts that are drawn or spoken.
    pub fn find(&self, name: &str) -> Found {
        let name = normalized(name);
        if let Some(&advanced_only) = self.drawn.get(&name) {
            return Found::Drawn { advanced_only };
        }
        let filled = name.contains('\u{2039}');
        if filled && self.joins(&name, Some(Role::Drawn)) {
            Found::Drawn {
                advanced_only: false,
            }
        } else if self.spoken.contains(&name) || (filled && self.joins(&name, Some(Role::Spoken))) {
            Found::SpokenOnly
        } else {
            Found::Missing
        }
    }

    /// Whether a text of the program, also a tooltip, says `quote`.
    pub fn says(&self, quote: &str) -> bool {
        self.joins(&normalized(quote), None)
    }

    /// Whether a phrase of the given role, or of any, fits the quote.
    fn joins(&self, quote: &str, role: Option<Role>) -> bool {
        phrases::has_fixed_letters(quote)
            && self.phrases.iter().any(|(of, phrase)| {
                role.is_none_or(|role| role == *of) && phrases::fits(phrase, quote)
            })
    }

    fn read_slint(&mut self, trees: &[SlintTree]) {
        let mut components = Components::new(trees);
        let conditions = Gates::new(trees);
        for (file, tree) in trees.iter().enumerate() {
            for (id, block) in tree.blocks().iter().enumerate() {
                let gated = conditions.is_gated(file, id);
                for binding in tree.bindings(id) {
                    let texts = strings(&binding.value);
                    if texts.is_empty() {
                        continue;
                    }
                    let role = components.role_of_binding(file, id, &binding.name);
                    for text in &texts {
                        self.add(role, text, gated);
                    }
                    self.join(role, &binding.value);
                }
                // The entries of a list written at a `for` are the labels its element draws.
                if let Some(model) = tree.repeated_model(id) {
                    for text in strings(&model) {
                        self.add(Role::Drawn, &text, gated);
                    }
                    self.join(Role::Drawn, &model);
                }
                // The code of a handler or a function writes its strings into a model.
                if block.kind.is_empty() && !block.name.is_empty() && block.component.is_none() {
                    for text in strings(tree.text(id)) {
                        self.add(Role::Drawn, &text, gated);
                    }
                    self.join(Role::Drawn, tree.text(id));
                }
            }
        }
    }

    /// Keeps the phrases of a piece of Slint code.
    fn join(&mut self, role: Role, code: &str) {
        let found = phrases::of_slint(code);
        self.phrases.extend(found.into_iter().map(|phrase| (role, phrase)));
    }

    fn add(&mut self, role: Role, text: &str, gated: bool) {
        let name = normalized(text);
        if name.is_empty() {
            return;
        }
        match role {
            Role::Drawn => {
                self.drawn
                    .entry(name)
                    .and_modify(|advanced_only| *advanced_only &= gated)
                    .or_insert(gated);
            }
            Role::Spoken => {
                self.spoken.insert(name);
            }
            Role::Hint => {}
        }
    }
}

/// The decoded strings of a piece of Slint code.
fn strings(code: &str) -> Vec<String> {
    SourceText::new("value.slint", code).map_or_else(Vec::new, |source| {
        source.literals().into_iter().map(|literal| literal.text).collect()
    })
}

/// A name as it is compared: single spaces, three dots for an ellipsis, no trailing colon.
fn normalized(name: &str) -> String {
    let name = flat(name).replace('\u{2026}', "...");
    name.strip_suffix(':').map_or(name.as_str(), str::trim_end).to_owned()
}

/// Whether a Rust literal is the text of a log macro: the innermost bracket still open before
/// it follows `trace!`, `debug!`, `info!`, `warn!` or `error!`.
pub(super) fn is_log_text(source: &SourceText, literal: &Literal) -> bool {
    let end = literal.span.start;
    let mut start = end.saturating_sub(LOG_REACH);
    while !source.text().is_char_boundary(start) {
        start -= 1;
    }
    let code = source.code_in(start..end);
    let mut closed = 0_usize;
    for (at, ch) in code.char_indices().rev() {
        match ch {
            ')' => closed += 1,
            '(' if closed > 0 => closed -= 1,
            '(' => {
                return code[..at].trim_end().strip_suffix('!').is_some_and(|before| {
                    let name = before.rsplit(|ch: char| !ch.is_alphanumeric() && ch != '_').next();
                    name.is_some_and(|name| LOG_MACROS.contains(&name))
                });
            }
            _ => {}
        }
    }
    false
}
