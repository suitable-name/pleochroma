//! The mirror check of the browser's Slint texts against the desktop's: every label, hint
//! and reader name of a desktop file has to be on the matching control of the browser.
//!
//! Both sides are read as elements (`parser`), so a text in a comment, under `if false` or
//! on an element bound to `visible: false` does not count. A label has to be shown by some
//! browser element. A hint or reader name of a desktop control that has a caption of its
//! own has to be a hint or reader name of a browser control with that caption; the caption
//! may sit on the element itself, on a direct child or on its parent (a tooltip wrapper).
//!
//! Every text a value can show counts, so both branches of a condition are compared. A text
//! the browser words its own way on purpose is an entry of the exceptions, with the reason
//! beside it.

mod control_names;
mod list_rows;
mod parser;
mod tests;
mod tooltips;

use crate::common::{sources, web_app};
use parser::{RECORD, Token, Tree, parse};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// The attributes whose string literals are texts the learner reads; a name that ends in one
/// of them (`busy_hint`, `reader_label`) counts too.
const TEXT_ATTRIBUTES: &[&str] = &[
    "text",
    "title",
    "label",
    "hint",
    "tooltip",
    "placeholder-text",
];

/// A desktop text the browser does not have: `text`, on the desktop control `control` (its
/// caption, or its element type when it has none). Another control showing the same words
/// is still checked.
#[derive(Debug, Clone, Copy)]
pub struct Except<'a> {
    pub text: &'a str,
    pub control: &'a str,
}

/// How a text is offered to the learner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Shown,
    Hint,
    Name,
}

/// The role the desktop attribute `name` gives its text.
fn desktop_role(name: &str) -> Role {
    if name.ends_with("hint") || name.ends_with("tooltip") {
        Role::Hint
    } else if name == "accessible-label" {
        Role::Name
    } else {
        Role::Shown
    }
}

/// The kit's wrapped text, the one child of a `Tooltip`.
const TOOLTIP_TEXT: &str = "TooltipText";

fn is_tooltip_element(kind: &str) -> bool {
    kind.contains("Tooltip")
}

/// Whether the browser binding `name` of an element of type `kind` offers a text in `role`.
fn browser_offers(role: Role, kind: &str, name: &str) -> bool {
    match role {
        Role::Shown => true,
        Role::Hint => {
            name.ends_with("hint")
                || name.ends_with("tooltip")
                || name == "accessible-description"
                || (name == "text" && is_tooltip_element(kind))
        }
        Role::Name => {
            name.ends_with("label") || name.ends_with("name") || name.ends_with("caption")
        }
    }
}

/// Whether the desktop binding `name` captions its control.
fn is_caption(name: &str) -> bool {
    name != "placeholder-text"
        && ["text", "title", "label", "caption"]
            .iter()
            .any(|end| name.ends_with(end))
}

/// Every literal the live elements of `source` can show, in order and without repeats.
pub fn live_literals(source: &str) -> Vec<String> {
    let tree = parse(source);
    let mut found: Vec<String> = Vec::new();
    for (id, element) in tree.elements.iter().enumerate() {
        if !tree.is_live(id) {
            continue;
        }
        for binding in &element.bindings {
            for literal in tree.literals(id, binding) {
                if !found.contains(&literal) {
                    found.push(literal);
                }
            }
        }
    }
    found
}

/// One text a desktop file offers.
struct Required {
    kind: String,
    attribute: String,
    text: String,
    captions: Vec<String>,
}

impl Required {
    fn excepted(&self, except: &Except<'_>) -> bool {
        self.text == except.text
            && (except.control == self.kind
                || except.control == self.text
                || self
                    .captions
                    .iter()
                    .any(|caption| caption == except.control))
    }
}

/// `text` as it is read: each interpolation `\{..}` is written `\{}`, whatever it holds.
fn words(text: &str) -> String {
    let mut read = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        read.push(ch);
        if ch != '\\' {
            continue;
        }
        let Some(escaped) = chars.next() else {
            break;
        };
        read.push(escaped);
        if escaped == '{' {
            skip_interpolation(&mut chars);
            read.push('}');
        }
    }
    read
}

/// Moves `chars` past the `}` that ends the interpolation they stand in.
fn skip_interpolation(chars: &mut std::str::Chars<'_>) {
    let mut depth = 1_usize;
    let mut quoted = false;
    while let Some(ch) = chars.next() {
        match ch {
            '\\' if quoted => {
                chars.next();
            }
            '"' => quoted = !quoted,
            '{' if !quoted => depth += 1,
            '}' if !quoted => {
                depth -= 1;
                if depth == 0 {
                    return;
                }
            }
            _ => {}
        }
    }
}

/// Whether a `(` after the tokens `before` holds the arguments of a call; those of
/// `@markdown(..)` and `@tr(..)` are the text itself.
fn is_call(before: &[Token]) -> bool {
    let mut before = before.iter().rev();
    before.next().is_some_and(|name| name.word().is_some())
        && before.next().is_none_or(|mark| !mark.is("@"))
}

/// The position of the `)` matching the `(` at `open`, or the last token.
fn closing_parenthesis(value: &[Token], open: usize) -> usize {
    let mut depth = 0_usize;
    for (at, token) in value.iter().enumerate().skip(open) {
        if token.is("(") {
            depth += 1;
        } else if token.is(")") {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return at;
            }
        }
    }
    value.len().saturating_sub(1)
}

/// The literals `value` can show: those of each branch of a condition and each piece of a
/// joined text.
///
/// A literal in the condition itself or in the arguments of a call is none; `@markdown(..)`
/// and `@tr(..)` show theirs.
fn shown_texts(value: &[Token]) -> Vec<&str> {
    let mut found = Vec::new();
    // The number of texts at the start of each open branch.
    let mut branches = vec![0_usize];
    let mut at = 0;
    while let Some(token) = value.get(at) {
        match token {
            Token::Str(text) => {
                if !words(text).replace(r"\{}", "").trim().is_empty() {
                    found.push(text.as_str());
                }
            }
            Token::Punct(mark) => match mark.as_str() {
                "(" if is_call(&value[..at]) => at = closing_parenthesis(value, at),
                "(" | "[" | "{" => branches.push(found.len()),
                ")" | "]" | "}" => {
                    if branches.len() > 1 {
                        branches.pop();
                    }
                }
                // What the branch held so far was the condition.
                "?" => found.truncate(branches.last().copied().unwrap_or(0)),
                ":" | "," => {
                    if let Some(start) = branches.last_mut() {
                        *start = found.len();
                    }
                }
                _ => {}
            },
            Token::Word(_) => {}
        }
        at += 1;
    }
    found
}

/// The texts the [`TEXT_ATTRIBUTES`] of the live elements of `tree` can show, each with the
/// texts the captions of its element can show.
fn required(tree: &Tree) -> Vec<Required> {
    let mut found = Vec::new();
    for (id, element) in tree.elements.iter().enumerate() {
        if !tree.is_live(id) {
            continue;
        }
        for (at, binding) in element.bindings.iter().enumerate() {
            let attribute = TEXT_ATTRIBUTES
                .iter()
                .any(|end| binding.name.ends_with(end));
            if !attribute {
                continue;
            }
            let captions: Vec<String> = element
                .bindings
                .iter()
                .enumerate()
                .filter(|(other, caption)| *other != at && is_caption(&caption.name))
                .flat_map(|(_, caption)| shown_texts(&caption.value))
                .map(str::to_owned)
                .collect();
            found.extend(shown_texts(&binding.value).into_iter().map(|text| Required {
                kind: element.kind.clone(),
                attribute: binding.name.clone(),
                text: text.to_owned(),
                captions: captions.clone(),
            }));
        }
    }
    found
}

/// The texts the text attributes of `source` can show, without repeats.
pub fn text_literals(source: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for required in required(&parse(source)) {
        if !found.contains(&required.text) {
            found.push(required.text);
        }
    }
    found
}

/// The literals that belong to the control at `id`: the element's own, its direct
/// children's and its parent's; a tooltip element also takes its siblings', and a struct
/// literal stands alone. The wrapped text of a tooltip counts as its tooltip.
fn control_literals(tree: &Tree, id: usize) -> Vec<String> {
    let id = match tree.elements[id].parent {
        Some(tooltip) if tree.elements[id].kind == TOOLTIP_TEXT => tooltip,
        _ => id,
    };
    let element = &tree.elements[id];
    let mut members = vec![id];
    if element.kind != RECORD {
        members.extend(tree.children(id));
        // A component's own root does not count as a parent: its property defaults belong
        // to no particular child.
        if let Some(parent) = element
            .parent
            .filter(|&parent| tree.elements[parent].parent.is_some_and(|above| above != 0))
        {
            members.push(parent);
            if is_tooltip_element(&element.kind) {
                members.extend(tree.children(parent));
            }
        }
    }
    members
        .into_iter()
        .filter(|&member| tree.is_live(member))
        .flat_map(|member| {
            tree.elements[member]
                .bindings
                .iter()
                .flat_map(move |binding| tree.literals(member, binding))
        })
        .collect()
}

/// Whether the browser file `tree` offers `required` on the matching control.
fn offers(tree: &Tree, required: &Required) -> bool {
    let role = desktop_role(&required.attribute);
    let text = words(&required.text);
    let captions: Vec<String> = required
        .captions
        .iter()
        .map(|caption| words(caption))
        .collect();
    tree.elements.iter().enumerate().any(|(id, element)| {
        tree.is_live(id)
            && element.bindings.iter().any(|binding| {
                browser_offers(role, &element.kind, &binding.name)
                    && tree
                        .literals(id, binding)
                        .iter()
                        .any(|literal| words(literal) == text)
            })
            && (role == Role::Shown
                || captions.is_empty()
                || control_literals(tree, id)
                    .iter()
                    .any(|literal| captions.contains(&words(literal))))
    })
}

/// One line per text of the desktop sources `desktop` (name and text) that the browser
/// sources `browser` lack on its control, unless an entry of `except` names it.
pub fn mirror_problems(
    desktop: &[(&str, &str)],
    browser: &[&str],
    except: &[Except<'_>],
) -> Vec<String> {
    let browser: Vec<Tree> = browser.iter().map(|source| parse(source)).collect();
    let mut problems: Vec<String> = Vec::new();
    for (name, source) in desktop {
        for required in required(&parse(source)) {
            if except.iter().any(|except| required.excepted(except))
                || browser.iter().any(|tree| offers(tree, &required))
            {
                continue;
            }
            let problem = format!(
                "{name}: {} {:?}: {} \"{}\"",
                required.kind, required.captions, required.attribute, required.text
            );
            if !problems.contains(&problem) {
                problems.push(problem);
            }
        }
    }
    problems
}

/// The desktop app's folder, or `None` when this crate was built without the workspace around
/// it.
pub fn desktop_app() -> Option<PathBuf> {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/pleochroma-cut");
    app.join("ui").is_dir().then_some(app)
}

/// Every text of the desktop files `desktop` (paths under `apps/pleochroma-cut/ui`) is on
/// the matching control of the browser files `web` (paths under `apps/pleochroma-web/ui`),
/// unless an entry of `except` names it.
pub fn assert_mirrored(desktop: &[&str], web: &[&str], except: &[Except<'_>]) {
    let Some(web_app) = web_app() else {
        return;
    };
    let Some(desktop_app) = desktop_app() else {
        return;
    };
    let slint = sources(&web_app, "ui", "slint");
    let browser: Vec<&str> = web
        .iter()
        .map(|path| {
            slint
                .iter()
                .find(|(relative, _)| relative == &format!("ui/{path}"))
                .map_or_else(
                    || panic!("the web app has no ui/{path}"),
                    |(_, text)| text.as_str(),
                )
        })
        .collect();
    let desktop_sources: Vec<(&str, String)> = desktop
        .iter()
        .map(|path| {
            let file = desktop_app.join("ui").join(path);
            let text = fs::read_to_string(&file)
                .unwrap_or_else(|error| panic!("cannot read {}: {error}", file.display()));
            (*path, text)
        })
        .collect();
    let desktop_sources: Vec<(&str, &str)> = desktop_sources
        .iter()
        .map(|(path, text)| (*path, text.as_str()))
        .collect();
    let problems = mirror_problems(&desktop_sources, &browser, except);
    assert!(
        problems.is_empty(),
        "the browser files {web:?} lack these texts on these controls:\n  {}",
        problems.join("\n  ")
    );
}
