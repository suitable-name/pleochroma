//! Edits of one validated unit, located by the spans of its Naga IR, so that comments, spacing,
//! line breaks and equal text in other functions cannot move them.

use std::ops::Range;

use naga::{BinaryOperator, Expression, Function, Handle, Module, Statement};

use super::super::module_cache::{ValidatedModule, checked};
use super::super::zone_ir::constant_name;

/// A unit and the text it was parsed from.
pub(super) struct Unit<'s> {
    source: &'s str,
    validated: ValidatedModule,
}

fn parsed(source: &str) -> ValidatedModule {
    checked("edited zone unit", source, super::super::device_capabilities())
        .unwrap_or_else(|error| panic!("the unit does not validate: {error}"))
}

impl<'s> Unit<'s> {
    pub(super) fn new(source: &'s str) -> Self {
        Self {
            source,
            validated: parsed(source),
        }
    }

    pub(super) fn module(&self) -> &Module {
        &self.validated.0
    }

    fn handle(&self, name: &str) -> Handle<Function> {
        self.module()
            .functions
            .iter()
            .find(|(_, function)| function.name.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("the unit declares no `{name}`"))
            .0
    }

    pub(super) fn function(&self, name: &str) -> &Function {
        &self.module().functions[self.handle(name)]
    }

    /// Where the declaration of `name` begins.
    pub(super) fn function_start(&self, name: &str) -> usize {
        self.module()
            .functions
            .get_span(self.handle(name))
            .to_range()
            .expect("a declared function has a place")
            .start
    }

    /// Just after the opening brace of `name`.
    pub(super) fn body_start(&self, name: &str) -> usize {
        let start = self.function_start(name);
        start + self.source[start..].find('{').expect("a function body") + 1
    }

    /// The text of the one expression of `name` that `wanted` accepts.
    pub(super) fn expression(
        &self,
        name: &str,
        wanted: impl Fn(&Module, &Function, Handle<Expression>) -> bool,
    ) -> Range<usize> {
        let function = self.function(name);
        let found: Vec<_> = function
            .expressions
            .iter()
            .filter(|&(handle, _)| wanted(self.module(), function, handle))
            .map(|(handle, _)| handle)
            .collect();
        let [only] = found[..] else {
            panic!("`{name}` holds {} expressions to edit, not one", found.len());
        };
        function
            .expressions
            .get_span(only)
            .to_range()
            .expect("the edited expression has a place")
    }

    /// The whole text of the call whose place begins at `place`: Naga gives a built-in call the
    /// place of its name, so the range is taken up to the parenthesis that closes its arguments.
    pub(super) fn whole_call(&self, place: &Range<usize>) -> Range<usize> {
        let mut depth = 0_usize;
        for (at, c) in self.source[place.start..].char_indices() {
            match c {
                '(' => depth += 1,
                ')' if depth == 1 => return place.start..place.start + at + 1,
                ')' => depth -= 1,
                _ => {}
            }
        }
        panic!("the call at {} does not end", place.start);
    }

    /// The condition that compares the index of `name` with `ZONE_SLOTS`.
    pub(super) fn slot_condition(&self, name: &str) -> Range<usize> {
        self.expression(name, |module, function, handle| {
            matches!(function.expressions[handle],
                Expression::Binary { op: BinaryOperator::Less, right, .. }
                    if constant_name(module, function, right) == Some("ZONE_SLOTS"))
        })
    }

    /// The `return` statement that ends `name`.
    pub(super) fn return_statement(&self, name: &str) -> Range<usize> {
        self.function(name)
            .body
            .span_iter()
            .find(|(statement, _)| matches!(statement, Statement::Return { .. }))
            .and_then(|(_, span)| span.to_range())
            .unwrap_or_else(|| panic!("`{name}` returns nowhere at its top level"))
    }

    /// The unit with each range replaced by its text; an empty range inserts. The result must
    /// still validate.
    pub(super) fn replaced(&self, edits: &[(Range<usize>, &str)]) -> String {
        let mut ordered = edits.to_vec();
        ordered.sort_by_key(|(range, _)| (range.start, range.end));
        assert!(
            ordered.windows(2).all(|pair| pair[0].0.end <= pair[1].0.start),
            "the edits overlap"
        );
        let mut out = self.source.to_owned();
        for (range, text) in ordered.into_iter().rev() {
            out.replace_range(range, text);
        }
        assert_ne!(out, self.source, "the edit changes nothing");
        let _ = parsed(&out);
        out
    }
}
