use std::{collections::BTreeSet, ops::Range};

use crate::{SourceText, check::extension, flat};

/// The elements, handlers, and code blocks of one Slint file.
#[derive(Debug, Default)]
pub struct SlintTree {
    blocks: Vec<SlintBlock>,
    details: Vec<BlockDetails>,
    view: String,
    code_view: String,
    renames: Vec<(String, String)>,
}

/// A block in source order. A nonempty kind is an element type or an animation property.
#[derive(Debug, PartialEq, Eq)]
pub struct SlintBlock {
    pub parent: Option<usize>,
    pub kind: String,
    pub name: String,
    pub component: Option<String>,
    pub handler: bool,
    /// Whether the block is the body of a `global`, which has a `component` and no `kind`.
    pub global: bool,
    pub line: usize,
}

/// One `callback` declaration of a block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlintCallback {
    pub name: String,
    /// What stands behind `<=>`, with white space folded and names written with `-`.
    pub forward: Option<String>,
    pub line: usize,
}

/// One property assignment or two-way binding of a block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlintBinding {
    pub name: String,
    pub two_way: bool,
    pub value: String,
    pub line: usize,
}

#[derive(Debug)]
struct BlockDetails {
    body: Range<usize>,
    in_code: bool,
    condition: Option<String>,
    model: Option<String>,
    bindings: Vec<SlintBinding>,
    code: Range<usize>,
    callbacks: Vec<SlintCallback>,
}

struct Input {
    code: Vec<char>,
    offsets: Vec<usize>,
    code_offsets: Vec<usize>,
    newlines: Vec<usize>,
}

impl Input {
    fn new(source: &SourceText, view: &str, code_view: &str) -> Self {
        let mut code: Vec<_> = code_view.chars().collect();
        let source_offsets = offsets(source.text());
        let mut covered = 0;
        for span in source.string_spans() {
            if span.start < covered {
                continue;
            }
            let start = source_offsets.partition_point(|&at| at < span.start);
            let end = source_offsets.partition_point(|&at| at < span.end);
            for ch in &mut code[start..end] {
                if *ch != '\n' {
                    *ch = ' ';
                }
            }
            covered = span.end;
        }
        let newlines = code.iter().enumerate()
            .filter_map(|(at, &ch)| (ch == '\n').then_some(at)).collect();
        Self { code, offsets: offsets(view), code_offsets: offsets(code_view), newlines }
    }

    fn line(&self, at: usize) -> usize {
        self.newlines.partition_point(|&newline| newline < at) + 1
    }

    fn bytes(&self, range: Range<usize>) -> Range<usize> {
        self.offsets[range.start]..self.offsets[range.end]
    }
}

fn offsets(view: &str) -> Vec<usize> {
    view.char_indices().map(|(at, _)| at).chain([view.len()]).collect()
}

impl SlintTree {
    /// Reads the blocks and bindings of a Slint source. Other languages have no Slint blocks.
    #[must_use]
    pub fn new(source: &SourceText) -> Self {
        if extension(source.path()) != "slint" {
            return Self::default();
        }
        let mut tree = Self {
            view: source.code_and_strings(),
            code_view: source.code(),
            ..Self::default()
        };
        let input = Input::new(source, &tree.view, &tree.code_view);
        tree.read(&input);
        tree
    }

    /// The blocks in order of their opening braces.
    #[must_use]
    pub fn blocks(&self) -> &[SlintBlock] {
        &self.blocks
    }

    /// The blocks enclosing `id`, from its parent outwards.
    #[must_use]
    pub fn ancestors(&self, id: usize) -> Vec<usize> {
        self.parent_ids(id).collect()
    }

    fn parent_ids(&self, id: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(self.blocks.get(id).and_then(|block| block.parent),
            |&parent| self.blocks[parent].parent)
    }

    /// Every block inside `id`, in opening order.
    #[must_use]
    pub fn descendants(&self, id: usize) -> Vec<usize> {
        (id.saturating_add(1)..self.blocks.len())
            .take_while(|&child| self.parent_ids(child).any(|parent| parent == id))
            .collect()
    }

    /// The callbacks that `id` declares itself, in source order.
    ///
    /// A forward such as `callback x <=> child.y;` is in this list and in [`SlintTree::bindings`].
    #[must_use]
    pub fn callbacks(&self, id: usize) -> Vec<SlintCallback> {
        self.details.get(id).map_or_else(Vec::new, |block| block.callbacks.clone())
    }

    /// The renames of import and export lists, as `(original, alias)`.
    #[must_use]
    pub fn renames(&self) -> Vec<(String, String)> {
        self.renames.clone()
    }

    /// The block's content with comments and strings blanked, the code inside `\{..}` kept.
    #[must_use]
    pub fn code(&self, id: usize) -> &str {
        self.details.get(id).map_or("", |block| &self.code_view[block.code.clone()])
    }

    /// The direct bindings of `id`, in source order.
    #[must_use]
    pub fn bindings(&self, id: usize) -> Vec<SlintBinding> {
        self.details.get(id).map_or_else(Vec::new, |block| block.bindings.clone())
    }

    /// The block's content with comments blanked and literals kept.
    #[must_use]
    pub fn text(&self, id: usize) -> &str {
        self.details.get(id).map_or("", |block| &self.view[block.body.clone()])
    }

    /// The test of a conditional element.
    #[must_use]
    pub fn condition(&self, id: usize) -> Option<String> {
        self.details.get(id)?.condition.clone()
    }

    /// The model of a repeated element: what stands behind `in` of its `for`.
    #[must_use]
    pub fn repeated_model(&self, id: usize) -> Option<String> {
        self.details.get(id)?.model.clone()
    }

    fn read(&mut self, input: &Input) {
        let code = &input.code;
        let mut open = Vec::new();
        let mut start = 0;
        let mut at = 0;
        let mut paren_depth = 0_usize;
        let mut bracket_depth = 0_usize;
        while at < code.len() {
            let outer = paren_depth == 0 && bracket_depth == 0;
            match code[at] {
                '(' => paren_depth += 1,
                ')' => paren_depth = paren_depth.saturating_sub(1),
                '[' => bracket_depth += 1,
                ']' => bracket_depth = bracket_depth.saturating_sub(1),
                '<' if outer && is_property_type(&code[start..at]) => {
                    at = group_end(code, at, '<', '>');
                    continue;
                }
                '{' => {
                    let parent = open.last().copied();
                    let header = &code[start..at];
                    if outer && opens_block(header) {
                        let id = self.open_block(input, start..at, parent);
                        open.push(id);
                        start = at + 1;
                    } else {
                        let list = outer && open.is_empty() && name_list(header);
                        let end = group_end(code, at, '{', '}');
                        if list {
                            let names = code.get(at + 1..end.saturating_sub(1)).unwrap_or_default();
                            self.record_renames(names);
                            start = end;
                        } else if outer && braced_binding(header) {
                            self.record_binding(input, start..end, parent);
                            start = end;
                        }
                        at = end;
                        continue;
                    }
                }
                '}' if outer => {
                    if let Some(id) = open.pop() {
                        self.details[id].body.end = input.offsets[at];
                        self.details[id].code.end = input.code_offsets[at];
                    }
                    start = at + 1;
                }
                ';' if outer => {
                    self.record_binding(input, start..at, open.last().copied());
                    start = at + 1;
                }
                _ => {}
            }
            at += 1;
        }
    }

    fn open_block(&mut self, input: &Input, header: Range<usize>, parent: Option<usize>) -> usize {
        let code: String = input.code[header.clone()].iter().collect();
        let in_code = parent.is_some_and(|id| self.details[id].in_code);
        let id = self.blocks.len();
        let (block, code_body) = read_header(code.trim(), parent, input.line(header.end), in_code);
        let read = |range: Range<usize>| {
            flat(&self.view[input.bytes(header.start + range.start..header.start + range.end)])
        };
        let (condition, model) = if block.kind.is_empty() {
            (None, None)
        } else {
            let head = &input.code[header.clone()];
            (condition_range(head).map(read), model_range(head).map(read))
        };
        self.blocks.push(block);
        self.details.push(BlockDetails {
            body: input.offsets[header.end + 1]..self.view.len(),
            in_code: code_body,
            condition,
            model,
            bindings: Vec::new(),
            code: input.code_offsets[header.end + 1]..self.code_view.len(),
            callbacks: Vec::new(),
        });
        id
    }

    fn record_renames(&mut self, names: &[char]) {
        let list: String = names.iter().collect();
        for item in list.split(',') {
            let words: Vec<_> = item.split_whitespace().collect();
            if let [original, "as", alias] = words.as_slice()
                && original != alias
            {
                self.renames.push((original.replace('_', "-"), alias.replace('_', "-")));
            }
        }
    }

    fn record_binding(&mut self, input: &Input, range: Range<usize>, parent: Option<usize>) {
        let Some(id) = parent else {
            return;
        };
        if self.details[id].in_code {
            return;
        }
        if let Some(declared) = callback(input, &self.view, range.clone()) {
            self.details[id].callbacks.push(declared);
        }
        if let Some(binding) = binding(input, &self.view, range) {
            self.details[id].bindings.push(binding);
        }
    }
}

fn name_character(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, '_' | '-')
}

fn words(text: &str) -> impl DoubleEndedIterator<Item = &str> {
    text.split(|ch| !name_character(ch)).filter(|word| !word.is_empty())
}

/// Whether the `{` behind `header` opens the name list of an `import` or `export`.
fn name_list(header: &[char]) -> bool {
    let code: String = header.iter().collect();
    let mut leading = words(&code);
    let first = leading.next();
    first == Some("import") || (first == Some("export") && leading.next().is_none())
}

fn opens_block(header: &[char]) -> bool {
    if name_list(header) {
        return false;
    }
    let code: String = header.iter().collect();
    let code = code.trim_end();
    code.ends_with("=>") || code.ends_with(|ch| name_character(ch) || matches!(ch, ')' | ']'))
}

fn read_header(header: &str, parent: Option<usize>, line: usize, in_code: bool) -> (SlintBlock, bool) {
    let mut block = SlintBlock {
        parent, kind: String::new(), name: String::new(), component: None, handler: false,
        global: false, line,
    };
    if in_code {
        return (block, true);
    }
    if let Some(handler) = header.strip_suffix("=>") {
        let name = handler.split_once('(').map_or(handler, |(name, _)| name);
        block.name = flat(name).replace('_', "-");
        block.handler = true;
        return (block, true);
    }
    let all: Vec<_> = words(header).collect();
    let mut declaration = all.as_slice();
    while matches!(declaration.first(), Some(&("export" | "pure" | "public" | "protected"))) {
        declaration = &declaration[1..];
    }
    match declaration {
        ["function", name, ..] => {
            block.name = name.replace('_', "-");
            return (block, true);
        }
        [keyword @ ("component" | "global"), name, ..] => {
            block.global = *keyword == "global";
            block.component = Some(name.replace('_', "-"));
            if let ["component", _, "inherits", base, ..] = declaration {
                block.kind = base.replace('_', "-");
            }
        }
        _ => {
            if let Some((before, _)) = header.rsplit_once(":=") {
                block.name = words(before).next_back().unwrap_or_default().replace('_', "-");
            }
            block.kind = all.last().unwrap_or(&"").replace('_', "-");
        }
    }
    (block, false)
}

fn condition_range(header: &[char]) -> Option<Range<usize>> {
    let start = header.iter().position(|ch| !ch.is_whitespace())?;
    if !header[start..].starts_with(&['i', 'f'])
        || header.get(start + 2).is_none_or(|ch| name_character(*ch))
    {
        return None;
    }
    let end = colon_before_element(header)?;
    (end > start + 2).then_some(start + 2..end)
}

/// The place of the `:` between a condition or a model and its element.
fn colon_before_element(header: &[char]) -> Option<usize> {
    header.iter().enumerate().rev()
        .find_map(|(at, &ch)| (ch == ':' && header.get(at + 1) != Some(&'=')).then_some(at))
}

fn model_range(header: &[char]) -> Option<Range<usize>> {
    let start = header.iter().position(|ch| !ch.is_whitespace())?;
    if !header[start..].starts_with(&['f', 'o', 'r'])
        || header.get(start + 3).is_none_or(|ch| name_character(*ch))
    {
        return None;
    }
    let word = (start + 3..header.len()).find(|&at| {
        header[at..].starts_with(&['i', 'n'])
            && !name_character(header[at - 1])
            && header.get(at + 2).is_some_and(|ch| !name_character(*ch))
    })?;
    let end = colon_before_element(header)?;
    (end > word + 2).then_some(word + 2..end)
}

fn group_end(code: &[char], start: usize, open: char, close: char) -> usize {
    let mut depth = 1;
    for (offset, &ch) in code[start + 1..].iter().enumerate() {
        if ch == open {
            depth += 1;
        } else if ch == close {
            depth -= 1;
            if depth == 0 {
                return start + offset + 2;
            }
        }
    }
    code.len()
}

fn is_property_type(header: &[char]) -> bool {
    header.iter().collect::<String>().trim_end().strip_suffix("property")
        .is_some_and(|prefix| !prefix.ends_with(name_character))
}

fn braced_binding(header: &[char]) -> bool {
    let code: String = header.iter().collect();
    let trimmed = code.trim_end();
    trimmed.ends_with(':') || trimmed.ends_with("<=>")
}

fn callback(input: &Input, view: &str, range: Range<usize>) -> Option<SlintCallback> {
    let code = &input.code[range.clone()];
    let first = code.iter().position(|ch| !ch.is_whitespace())?;
    let statement: String = code[first..].iter().collect();
    let first_word = |text: &str| -> String {
        text.chars().take_while(|&ch| name_character(ch)).collect()
    };
    let mut rest = statement.as_str();
    loop {
        let word = first_word(rest);
        match word.as_str() {
            "pure" | "public" | "private" | "protected" => rest = rest[word.len()..].trim_start(),
            "callback" => break,
            _ => return None,
        }
    }
    let name = first_word(rest["callback".len()..].trim_start());
    if name.is_empty() {
        return None;
    }
    let forward = statement.find("<=>").map(|at| {
        let behind = first + statement[..at].chars().count() + 3;
        flat(&view[input.bytes(range.start + behind..range.end)]).replace('_', "-")
    });
    Some(SlintCallback {
        name: name.replace('_', "-"),
        forward,
        line: input.line(range.start + first),
    })
}

fn binding(input: &Input, view: &str, range: Range<usize>) -> Option<SlintBinding> {
    let code = &input.code[range.clone()];
    let mut at = code.iter().position(|ch| !ch.is_whitespace())?;
    loop {
        let start = at;
        at += code[at..].iter().take_while(|&&ch| name_character(ch)).count();
        if start == at {
            return None;
        }
        let name: String = code[start..at].iter().collect();
        at += code[at..].iter().take_while(|ch| ch.is_whitespace()).count();
        match name.as_str() {
            "in" | "out" | "in-out" | "in_out" | "private" | "callback" => {}
            "property" if code.get(at) == Some(&'<') => {
                at = group_end(code, at, '<', '>');
                at += code[at..].iter().take_while(|ch| ch.is_whitespace()).count();
            }
            _ => {
                let (two_way, width) = if code[at..].starts_with(&['<', '=', '>']) {
                    (true, 3)
                } else if code.get(at) == Some(&':') && code.get(at + 1) != Some(&'=') {
                    (false, 1)
                } else {
                    return None;
                };
                return Some(SlintBinding {
                    name: name.replace('_', "-"),
                    two_way,
                    value: flat(&view[input.bytes(range.start + at + width..range.end)]),
                    line: input.line(range.start + start),
                });
            }
        }
    }
}

/// A base type and all components that inherit it, directly or indirectly.
#[must_use]
pub fn slint_heirs(trees: &[SlintTree], base: &str) -> BTreeSet<String> {
    let mut kinds = BTreeSet::from([base.to_owned()]);
    loop {
        let before = kinds.len();
        for block in trees.iter().flat_map(SlintTree::blocks) {
            if let Some(component) = &block.component
                && kinds.contains(&block.kind)
            {
                kinds.insert(component.clone());
            }
        }
        if kinds.len() == before {
            return kinds;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{SlintBinding, SlintCallback, SlintTree, slint_heirs};
    use crate::SourceText;

    fn tree(path: &str, text: &str) -> SlintTree {
        let source = SourceText::new(path, text).unwrap_or_else(|| panic!("read {path}"));
        SlintTree::new(&source)
    }

    fn binding(name: &str, two_way: bool, value: &str, line: usize) -> SlintBinding {
        SlintBinding { name: name.to_owned(), two_way, value: value.to_owned(), line }
    }

    /// Declarations, bodies, comments and an interpolation.
    const DECLARATIONS: &str = r#"
import { SideWindow, ImportSlot } from "side_window.slint";
// callback commented() ;
export global Demo {
    callback handled(string);
    callback orphan();
    callback with-body() -> int;
    with-body => { return 1; }
    callback forwarded <=> inner.value;
}
component Row inherits Rectangle {
    callback picked(int);
    callback never(); /* callback hidden(); */
    in-out property <string> text: "a { b ; c";
    inner := Leaf { }
    Button { accessible-role: button; accessible-label: "ok"; }
    Rectangle { accessible-role: AccessibleRole.checkbox; }
    Text { text: "Tone \{root.tone} here"; }
}
export component Leaf inherits Rectangle { callback value(); }
export component Page inherits Window {
    Row { picked(i) => { } }
}
"#;

    #[test]
    fn the_slint_tree_lists_callbacks_renames_and_code() {
        let demo = tree("sample.slint", DECLARATIONS);
        let globals: Vec<_> = demo
            .blocks()
            .iter()
            .filter(|block| block.component.is_some())
            .map(|block| (block.component.as_deref(), block.kind.as_str(), block.global))
            .collect();
        assert_eq!(globals, [
            (Some("Demo"), "", true),
            (Some("Row"), "Rectangle", false),
            (Some("Leaf"), "Rectangle", false),
            (Some("Page"), "Window", false),
        ]);
        let declared: Vec<_> = (0..demo.blocks().len())
            .flat_map(|id| {
                let owner = demo.blocks()[id].component.clone();
                demo.callbacks(id).into_iter().map(move |one| (owner.clone(), one))
            })
            .collect();
        let one = |owner: &str, name: &str, forward: Option<&str>, line: usize| {
            let forward = forward.map(str::to_owned);
            (Some(owner.to_owned()), SlintCallback { name: name.to_owned(), forward, line })
        };
        assert_eq!(declared, [
            one("Demo", "handled", None, 5),
            one("Demo", "orphan", None, 6),
            one("Demo", "with-body", None, 7),
            one("Demo", "forwarded", Some("inner.value"), 9),
            one("Row", "picked", None, 12),
            one("Row", "never", None, 13),
            one("Leaf", "value", None, 20),
        ]);
        let label = demo.blocks().iter().position(|block| block.kind == "Text")
            .unwrap_or_else(|| panic!("no Text"));
        assert!(demo.code(label).contains("root.tone"));
        assert!(!demo.code(label).contains("Tone"));
        assert!(demo.text(label).contains("root.tone") && demo.text(label).contains("Tone"));

        let second = tree("b.slint", r#"import { Card as KitCard, Other, Same as Same } from "a.slint";
export { Leaf as KitLeaf } from "b.slint";
component A inherits KitCard { pure callback p(int) -> bool; private callback q; public callback r_s <=> root.t_u; }"#);
        let pair = |original: &str, alias: &str| (original.to_owned(), alias.to_owned());
        assert_eq!(second.renames(), [pair("Card", "KitCard"), pair("Leaf", "KitLeaf")]);
        assert_eq!(second.blocks()[0].component.as_deref(), Some("A"));
        let listed: Vec<_> = second.callbacks(0).into_iter()
            .map(|one| (one.name, one.forward)).collect();
        assert_eq!(listed, [
            ("p".to_owned(), None),
            ("q".to_owned(), None),
            ("r-s".to_owned(), Some("root.t-u".to_owned())),
        ]);
        let open_list = tree("c.slint", "export { A as B }\nexport component C inherits Window { }");
        assert_eq!(open_list.blocks()[0].component.as_deref(), Some("C"));
        assert_eq!(tree("a.rs", "use a::{b as c};").renames(), [] as [(String, String); 0]);
    }

    #[test]
    fn the_slint_tree_reads_whole_bindings_and_own_blocks() {
        let text = r#"export component Keys inherits FocusScope {
    in-out property <bool> is_live <=> root.live;
    property <int> unset;
    scope := FocusScope {
        enabled: root.live
            && root.shown; // off
        key_pressed(event) => { accept }
        changed has_focus => { root.x = 1; }
        inner := Rectangle { enabled: "a;b" == root.t; data: { a: 1, b: 2 }; }
    }
    if root.shown: Text { text: "x"; }
}
"#;
        for text in [text.to_owned(), text.replace('\n', "\r\n")] {
            let tree = tree("a.slint", &text);
            assert_eq!(tree.blocks().iter().map(|b| b.kind.as_str()).collect::<Vec<_>>(),
                ["FocusScope", "FocusScope", "", "", "Rectangle", "Text"]);
            assert_eq!(tree.blocks().iter().map(|b| b.name.as_str()).collect::<Vec<_>>(),
                ["", "scope", "key-pressed", "changed has-focus", "inner", ""]);
            assert_eq!(tree.blocks().iter().map(|b| b.handler).collect::<Vec<_>>(),
                [false, false, true, true, false, false]);
            assert_eq!(tree.blocks()[0].component.as_deref(), Some("Keys"));
            assert_eq!(tree.bindings(0), [binding("is-live", true, "root.live", 2)]);
            assert_eq!(tree.bindings(1), [binding("enabled", false, "root.live && root.shown", 5)]);
            assert_eq!(tree.bindings(4), [
                binding("enabled", false, r#""a;b" == root.t"#, 9),
                binding("data", false, "{ a: 1, b: 2 }", 9),
            ]);
            assert_eq!(tree.ancestors(4), [1, 0]);
            assert_eq!(tree.ancestors(0), [] as [usize; 0]);
            assert_eq!(tree.descendants(1), [2, 3, 4]);
            assert_eq!(tree.descendants(5), [] as [usize; 0]);
            assert_eq!(tree.text(5).trim(), r#"text: "x";"#);
            assert!(!tree.text(1).contains("off"));
        }
    }

    #[test]
    fn functions_handlers_and_code_are_no_elements() {
        let parsed = tree("a.slint", r#"export component Plain {
    in property <[{k: string, v: string}]> items: [
        { k: "a", v: "b" },
    ];
    function pick(a: int) -> int { if (a > 0) { return 1; } return 0; }
    area := TouchArea {
        clicked => { if root.on { root.x = 1; } else { root.x = 2; } }
    }
    animate width { duration: 100ms; }
}"#);
        let summarize = |tree: &SlintTree| {
            tree.blocks().iter().map(|block| {
                (block.kind.clone(), block.name.clone(), block.component.clone(), block.handler, block.line)
            }).collect::<Vec<_>>()
        };
        let owned = |(kind, name, component, handler, line): (&str, &str, Option<&str>, bool, usize)| {
            (kind.to_owned(), name.to_owned(), component.map(str::to_owned), handler, line)
        };
        assert_eq!(summarize(&parsed), [
            ("", "", Some("Plain"), false, 1),
            ("", "pick", None, false, 5),
            ("", "", None, false, 5),
            ("TouchArea", "area", None, false, 6),
            ("", "clicked", None, true, 7),
            ("", "", None, false, 7),
            ("", "", None, false, 7),
            ("width", "", None, false, 9),
        ].map(owned));
        assert_eq!(parsed.bindings(0), [binding("items", false, r#"[ { k: "a", v: "b" }, ]"#, 2)]);
        assert_eq!(parsed.bindings(7), [binding("duration", false, "100ms", 9)]);
        assert_eq!(parsed.descendants(4), [5, 6]);
        assert_eq!(parsed.ancestors(6), [4, 3, 0]);

        let globals = tree("a.slint", r#"import { Card, Row as KitRow } from "a.slint";
export { Leaf } from "b.slint";
export global Settings { in property <int> steps: 1; }
global Own { }
"#);
        assert_eq!(summarize(&globals), [
            ("", "", Some("Settings"), false, 3),
            ("", "", Some("Own"), false, 4),
        ].map(owned));
        assert_eq!(globals.bindings(0), [binding("steps", false, "1", 3)]);
        assert_eq!(tree("a.rs", "fn f() {}").blocks(), [] as [super::SlintBlock; 0]);
    }

    #[test]
    fn the_condition_of_a_block_is_read() {
        let tree = tree("a.slint", r"if root.advanced && root.x: Text { }
if root.a
    && root.b: Text { }
if root.a: row := Rectangle { }
if root.n == 1 ? root.a : root.b: Text { }
if GuideModel.shows_advanced(): MenuItem { }
Text { }
for row in root.rows: Text { }
clicked => { if (root.a) { } }
clicked => { }
component A inherits Rectangle { }
");
        assert_eq!(tree.blocks().len(), 11);
        assert_eq!((0..11).map(|id| tree.condition(id)).collect::<Vec<_>>(), [
            Some("root.advanced && root.x"), Some("root.a && root.b"), Some("root.a"),
            Some("root.n == 1 ? root.a : root.b"), Some("GuideModel.shows_advanced()"),
            None, None, None, None, None, None,
        ].map(|condition| condition.map(str::to_owned)));
    }

    #[test]
    fn the_model_of_a_repeated_element_is_read() {
        let tree = tree("a.slint", r#"for name[i] in ["General", "a: b"]: Text { }
for row in root.rows: item := Rectangle { }
for inner in root.in-use ? root.a : root.b: Text { }
if root.for-in: Text { }
format { }
clicked => { for x in y { } }
"#);
        assert_eq!((0..5).map(|id| tree.repeated_model(id)).collect::<Vec<_>>(), [
            Some(r#"["General", "a: b"]"#), Some("root.rows"),
            Some("root.in-use ? root.a : root.b"), None, None,
        ].map(|model| model.map(str::to_owned)));
        assert!((5..tree.blocks().len()).all(|id| tree.repeated_model(id).is_none()));
    }

    #[test]
    fn heirs_are_found_over_two_steps_and_over_files() {
        let trees = [
            tree("a.slint", "component C inherits B { }"),
            tree("b.slint", "component B inherits FocusScope { }"),
            tree("c.slint", "component D inherits Rectangle { }"),
        ];
        for (trees, base, expected) in [
            (&trees[..], "FocusScope", &["B", "C", "FocusScope"][..]),
            (&trees[..], "TouchArea", &["TouchArea"][..]),
            (&[][..], "FocusScope", &["FocusScope"][..]),
        ] {
            assert_eq!(slint_heirs(trees, base).into_iter().collect::<Vec<_>>(), expected);
        }
    }

    #[test]
    fn inherited_types_cross_files_and_interpolation_does_not_add_blocks() {
        let trees = [
            tree("a.slint", "component Leaf inherits Stem { }"),
            tree("b.slint", "component Stem inherits Rectangle { }"),
            tree("c.slint", r#"component Card {
                text: "\{ f({ k: "a;b" }) }"; width: 10px;
            }"#),
        ];
        assert_eq!(slint_heirs(&trees, "Rectangle").into_iter().collect::<Vec<_>>(),
            ["Leaf", "Rectangle", "Stem"]);
        assert_eq!(trees[2].blocks().len(), 1);
        assert_eq!(trees[2].bindings(0), [
            binding("text", false, r#""\{ f({ k: "a;b" }) }""#, 2),
            binding("width", false, "10px", 2),
        ]);
    }
}
