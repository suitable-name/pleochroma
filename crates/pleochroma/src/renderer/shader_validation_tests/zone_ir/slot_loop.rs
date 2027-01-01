//! The slot loop behind a zone total, proven from the control and data flow that feeds the value
//! the function returns.

use std::collections::BTreeSet;

use naga::{
    BinaryOperator, Block, Expression, Function, Handle, Literal, LocalVariable, MathFunction,
    Module, Statement,
};

use super::super::module_cache::visit_statements;
use super::{constant_name, literal, operands, path_of};

type Expr = Handle<Expression>;
type Local = Handle<LocalVariable>;

/// What one pass of a slot loop adds to its total.
#[derive(Clone, Copy)]
pub(super) enum Sum {
    /// `total + ZONE_LEN[i]`, starting at `ZONE_LEN[0]`.
    Lengths,
    /// The fused product of `mass.shapes[j - 1u]` and the scattering row of slot `j`, starting at
    /// the base term.
    Rate,
}

/// Why a slot loop is refused.
enum Refusal {
    Shape(&'static str),
    Induction(&'static str),
    Accumulator(&'static str),
}

/// The statements of `block` in order, nested plain blocks opened and `Emit` left out.
fn flat<'a>(block: &'a Block, out: &mut Vec<&'a Statement>) {
    for statement in block {
        match statement {
            Statement::Emit(_) => {}
            Statement::Block(inner) => flat(inner, out),
            other => out.push(other),
        }
    }
}

fn flattened(block: &Block) -> Vec<&Statement> {
    let mut out = Vec::new();
    flat(block, &mut out);
    out
}

/// The one function under proof, with the expressions its loop evaluates anew in each pass.
struct Loop<'m> {
    module: &'m Module,
    function: &'m Function,
    emitted: BTreeSet<usize>,
}

impl Loop<'_> {
    /// Whether every load `expression` uses is taken inside the loop.
    fn fresh(&self, expression: Expr) -> bool {
        let found = &self.function.expressions[expression];
        let stale = matches!(found, Expression::Load { .. })
            && !self.emitted.contains(&expression.index());
        !stale && operands(found).into_iter().all(|used| self.fresh(used))
    }

    fn local_of(&self, pointer: Expr) -> Option<Local> {
        match self.function.expressions[pointer] {
            Expression::LocalVariable(local) => Some(local),
            _ => None,
        }
    }

    fn loaded_local(&self, expression: Expr) -> Option<Local> {
        match self.function.expressions[expression] {
            Expression::Load { pointer } => self.local_of(pointer),
            _ => None,
        }
    }

    fn is_local(&self, expression: Expr, local: Local) -> bool {
        self.loaded_local(expression) == Some(local)
    }

    fn is_u32(&self, expression: Expr, wanted: u32) -> bool {
        literal(self.function, expression) == Some(Literal::U32(wanted))
    }

    fn is_argument(&self, expression: Expr, wanted: u32) -> bool {
        matches!(self.function.expressions[expression],
            Expression::FunctionArgument(index) if index == wanted)
    }

    fn is_path(&self, expression: Expr, wanted: &str) -> bool {
        path_of(self.module, self.function, expression).is_some_and(|(_, path)| path == wanted)
    }

    /// Whether `expression` is `op` of one operand passing `first` and one passing `second`, in
    /// either order.
    fn pair(
        &self,
        expression: Expr,
        op: BinaryOperator,
        first: impl Fn(Expr) -> bool,
        second: impl Fn(Expr) -> bool,
    ) -> bool {
        matches!(self.function.expressions[expression],
            Expression::Binary { op: found, left, right } if found == op
                && (first(left) && second(right) || first(right) && second(left)))
    }

    /// Whether `expression` loads the element of the module array `name` whose index passes
    /// `at`.
    fn element(&self, expression: Expr, name: &str, at: impl Fn(Expr) -> bool) -> bool {
        let Expression::Load { pointer } = self.function.expressions[expression] else {
            return false;
        };
        matches!(self.function.expressions[pointer],
            Expression::Access { base, index } if self.is_path(base, name) && at(index))
    }

    fn first_length(&self, expression: Expr) -> bool {
        let Expression::Load { pointer } = self.function.expressions[expression] else {
            return false;
        };
        matches!(self.function.expressions[pointer],
            Expression::AccessIndex { base, index: 0 } if self.is_path(base, "ZONE_LEN"))
    }

    /// The scattering row of the slot `slot`.
    fn row(&self, expression: Expr, slot: Local) -> bool {
        self.pair(
            expression,
            BinaryOperator::Add,
            |alpha| {
                self.element(alpha, "ZONE_SCATTER_ALPHA", |at| {
                    self.pair(
                        at,
                        BinaryOperator::Add,
                        |start| {
                            self.pair(
                                start,
                                BinaryOperator::Multiply,
                                |j| self.is_local(j, slot),
                                |eight| self.is_u32(eight, 8),
                            )
                        },
                        |k| self.is_argument(k, 1),
                    )
                })
            },
            |sigma| {
                self.element(sigma, "ZONE_SCATTER_SIGMA_S", |at| self.is_argument(at, 1))
            },
        )
    }

    /// Whether `expression` is `mass.shapes[slot - 1u]`.
    fn shape_of(&self, expression: Expr, slot: Local) -> bool {
        matches!(self.function.expressions[expression],
            Expression::Access { base, index } if self.is_path(base, "mass.shapes")
                && matches!(self.function.expressions[index],
                    Expression::Binary { op: BinaryOperator::Subtract, left, right }
                        if self.is_local(left, slot) && self.is_u32(right, 1)))
    }

    /// Whether `value` is the next total of the pass over `slot`.
    fn adds(&self, value: Expr, sum: Sum, total: Local, slot: Local) -> bool {
        match sum {
            Sum::Lengths => self.pair(
                value,
                BinaryOperator::Add,
                |so_far| self.is_local(so_far, total),
                |read| self.element(read, "ZONE_LEN", |at| self.is_local(at, slot)),
            ),
            Sum::Rate => matches!(self.function.expressions[value],
                Expression::Math { fun: MathFunction::Fma, arg, arg1: Some(other),
                    arg2: Some(so_far), .. }
                    if self.is_local(so_far, total)
                        && (self.shape_of(arg, slot) && self.row(other, slot)
                            || self.shape_of(other, slot) && self.row(arg, slot))),
        }
    }

    /// Whether `value` is the total before the first pass.
    fn starts(&self, value: Expr, sum: Sum) -> bool {
        match sum {
            Sum::Lengths => self.first_length(value),
            Sum::Rate => self.pair(
                value,
                BinaryOperator::Multiply,
                |base| self.is_path(base, "mass.base"),
                |row| {
                    self.pair(
                        row,
                        BinaryOperator::Add,
                        |alpha| {
                            self.element(alpha, "ZONE_SCATTER_ALPHA", |at| self.is_argument(at, 1))
                        },
                        |sigma| {
                            self.element(sigma, "ZONE_SCATTER_SIGMA_S", |at| {
                                self.is_argument(at, 1)
                            })
                        },
                    )
                },
            ),
        }
    }

    /// The index the leading guard of `body` bounds by `ZONE_SLOTS`.
    fn guard(&self, body: &[&Statement]) -> Result<Local, Refusal> {
        let refused = Refusal::Induction("the loop does not stop at `ZONE_SLOTS`");
        let Some(&&Statement::If {
            condition,
            ref accept,
            ref reject,
        }) = body.first()
        else {
            return Err(refused);
        };
        if !flattened(accept).is_empty()
            || !matches!(flattened(reject)[..], [&Statement::Break])
            || !self.fresh(condition)
        {
            return Err(refused);
        }
        let (index, bound) = match self.function.expressions[condition] {
            Expression::Binary {
                op: BinaryOperator::Less,
                left,
                right,
            } => (left, right),
            Expression::Binary {
                op: BinaryOperator::Greater,
                left,
                right,
            } => (right, left),
            _ => return Err(refused),
        };
        if constant_name(self.module, self.function, bound) != Some("ZONE_SLOTS") {
            return Err(refused);
        }
        self.loaded_local(index).ok_or(refused)
    }

    /// Whether `continuing` is exactly `slot = slot + 1u`.
    fn advances_by_one(&self, continuing: &Block, slot: Local) -> bool {
        let [&Statement::Store { pointer, value }] = flattened(continuing)[..] else {
            return false;
        };
        self.local_of(pointer) == Some(slot)
            && self.fresh(value)
            && self.pair(
                value,
                BinaryOperator::Add,
                |index| self.is_local(index, slot),
                |one| self.is_u32(one, 1),
            )
    }

    /// The stores before the loop set the total and the index up, and nothing else happens.
    fn set_up(
        &self,
        before: &[&Statement],
        sum: Sum,
        total: Local,
        slot: Local,
    ) -> Result<(), Refusal> {
        let (mut totals, mut slots) = (Vec::new(), Vec::new());
        for &statement in before {
            let &Statement::Store { pointer, value } = statement else {
                return Err(Refusal::Shape("something else runs before the loop"));
            };
            match self.local_of(pointer) {
                Some(local) if local == total => totals.push(value),
                Some(local) if local == slot => slots.push(value),
                _ => return Err(Refusal::Shape("something else is stored before the loop")),
            }
        }
        let starts_at_one = match slots[..] {
            [] => self.function.local_variables[slot]
                .init
                .is_some_and(|init| self.is_u32(init, 1)),
            [value] => self.is_u32(value, 1),
            _ => false,
        };
        if !starts_at_one {
            return Err(Refusal::Induction("the index does not start at one"));
        }
        match totals[..] {
            [value] if self.starts(value, sum) => Ok(()),
            _ => Err(Refusal::Accumulator("the total does not start at slot 0")),
        }
    }
}

/// How often a statement of `block`, at any depth, passes `wanted`.
fn count(block: &Block, wanted: impl Fn(&Statement) -> bool) -> usize {
    let mut found = 0;
    visit_statements(block, &mut |statement| found += usize::from(wanted(statement)));
    found
}

fn prove(module: &Module, function: &Function, sum: Sum) -> Result<(), Refusal> {
    let top = flattened(&function.body);
    let one_return = count(&function.body, |s| matches!(s, Statement::Return { .. })) == 1;
    let one_loop = count(&function.body, |s| matches!(s, Statement::Loop { .. })) == 1;
    let [ref before @ .., looped, last] = top[..] else {
        return Err(Refusal::Shape("there is no loop followed by a return"));
    };
    let &Statement::Return {
        value: Some(returned),
    } = last
    else {
        return Err(Refusal::Shape("the function does not end by returning"));
    };
    let &Statement::Loop {
        ref body,
        ref continuing,
        break_if,
    } = looped
    else {
        return Err(Refusal::Shape("the return does not follow the loop"));
    };
    if !one_return || !one_loop || break_if.is_some() {
        return Err(Refusal::Shape("there is another way through the function"));
    }
    let mut emitted = BTreeSet::new();
    for block in [body, continuing] {
        visit_statements(block, &mut |statement| {
            if let Statement::Emit(range) = statement {
                emitted.extend(range.clone().map(Handle::index));
            }
        });
    }
    let found = Loop {
        module,
        function,
        emitted,
    };
    let Some(total) = found.loaded_local(returned) else {
        return Err(Refusal::Accumulator("the returned value is no running total"));
    };
    let passes = flattened(body);
    let slot = found.guard(&passes)?;
    let leaves = |s: &Statement| {
        matches!(
            s,
            Statement::Break | Statement::Continue | Statement::Kill
        )
    };
    if count(body, leaves) != 1 || count(continuing, leaves) != 0 {
        return Err(Refusal::Induction("the loop can leave or skip a pass early"));
    }
    if !found.advances_by_one(continuing, slot) {
        return Err(Refusal::Induction("the index does not advance by one"));
    }
    let [_, &Statement::Store { pointer, value }] = passes[..] else {
        return Err(Refusal::Accumulator("a pass does more than add one slot"));
    };
    if total == slot || found.local_of(pointer) != Some(total) {
        return Err(Refusal::Accumulator(
            "the loop does not add to the returned total",
        ));
    }
    if !found.fresh(value) || !found.adds(value, sum, total, slot) {
        return Err(Refusal::Accumulator("a pass does not add its own slot"));
    }
    found.set_up(before, sum, total, slot)
}

/// Refuses `function` unless it returns the sum of every slot, in order.
pub(super) fn check(
    module: &Module,
    function: &Function,
    name: &str,
    sum: Sum,
) -> Result<(), String> {
    prove(module, function, sum).map_err(|refusal| {
        let (part, why) = match refusal {
            Refusal::Shape(why) => ("shape", why),
            Refusal::Induction(why) => ("induction", why),
            Refusal::Accumulator(why) => ("accumulator", why),
        };
        format!("`{name}` {part}: {why}")
    })
}
