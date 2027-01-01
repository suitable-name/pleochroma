//! The zone rules read from the validated Naga IR of one
//! unit, over the functions one entry point reaches. Spelling, comments and unrelated shadowing
//! declarations change nothing; another bound, index or store does.

mod slot_loop;

use std::collections::BTreeSet;

use naga::{
    AddressSpace, ArraySize, BinaryOperator, Expression, Function, Handle, Literal, MathFunction,
    Module, Statement, TypeInner,
};

use self::slot_loop::Sum;
use super::module_cache::{checked, visit_statements};
use crate::optics::zoning::{MAX_PRISM_SIDES, MAX_SOFTNESS_MM, MAX_ZONES, MIN_SOFTNESS_MM};

type Expr = Handle<Expression>;
type Rule = Result<(), String>;

/// The functions every unit with a zoned interior must reach.
const COMMON: [&str; 9] = [
    "zone_lengths_local",
    "zone_fractions_soft",
    "zone_prepare_soft",
    "zone_polygon",
    "zone_polygon_gauge",
    "zone_side",
    "zone_len_total",
    "zone_lengths_mm",
    "zoned_interior_absorption",
];

/// What `expression` uses as operands.
fn operands(expression: &Expression) -> Vec<Expr> {
    match *expression {
        Expression::Binary { left, right, .. } => vec![left, right],
        Expression::Unary { expr: one, .. }
        | Expression::As { expr: one, .. }
        | Expression::Splat { value: one, .. }
        | Expression::Swizzle { vector: one, .. }
        | Expression::AccessIndex { base: one, .. }
        | Expression::Load { pointer: one } => vec![one],
        Expression::Math {
            arg,
            arg1,
            arg2,
            arg3,
            ..
        } => [Some(arg), arg1, arg2, arg3]
            .into_iter()
            .flatten()
            .collect(),
        Expression::Select {
            condition,
            accept,
            reject,
        } => vec![condition, accept, reject],
        Expression::Compose { ref components, .. } => components.clone(),
        Expression::Access { base, index } => vec![base, index],
        _ => Vec::new(),
    }
}

/// The type and the dotted path (`material.zones.header.zone_count`) `expression` reads.
pub(super) fn path_of(
    module: &Module,
    function: &Function,
    expression: Expr,
) -> Option<(Handle<naga::Type>, String)> {
    match function.expressions[expression] {
        Expression::GlobalVariable(handle) => {
            let global = &module.global_variables[handle];
            Some((global.ty, global.name.clone()?))
        }
        Expression::FunctionArgument(index) => {
            let argument = function.arguments.get(usize::try_from(index).ok()?)?;
            let ty = match module.types[argument.ty].inner {
                TypeInner::Pointer { base, .. } => base,
                _ => argument.ty,
            };
            Some((ty, argument.name.clone()?))
        }
        Expression::AccessIndex { base, index } => {
            let (ty, path) = path_of(module, function, base)?;
            match module.types[ty].inner {
                TypeInner::Struct { ref members, .. } => {
                    let member = members.get(usize::try_from(index).ok()?)?;
                    Some((member.ty, format!("{path}.{}", member.name.as_deref()?)))
                }
                TypeInner::Array { base, .. } => Some((base, format!("{path}[{index}]"))),
                _ => None,
            }
        }
        Expression::Access { base, .. } => {
            let (ty, path) = path_of(module, function, base)?;
            match module.types[ty].inner {
                TypeInner::Array { base, .. } => Some((base, format!("{path}[]"))),
                _ => None,
            }
        }
        Expression::Load { pointer } => path_of(module, function, pointer),
        _ => None,
    }
}

/// Whether `expression` is a value taken out of memory (not a pointer into it).
fn is_value(function: &Function, expression: Expr) -> bool {
    match function.expressions[expression] {
        Expression::Load { .. } => true,
        Expression::AccessIndex { base, .. } | Expression::Access { base, .. } => {
            is_value(function, base)
        }
        _ => false,
    }
}

/// The expressions of `function` that read `path`.
fn reads(module: &Module, function: &Function, path: &str) -> Vec<Expr> {
    function
        .expressions
        .iter()
        .filter(|&(handle, expression)| {
            let value = match *expression {
                Expression::Load { .. } => true,
                Expression::AccessIndex { base, .. } => is_value(function, base),
                _ => false,
            };
            value && path_of(module, function, handle).is_some_and(|(_, found)| found == path)
        })
        .map(|(handle, _)| handle)
        .collect()
}

/// The name of the module constant `expression` is, `None` for anything else (a local of the
/// same name included).
pub(super) fn constant_name<'m>(module: &'m Module, function: &Function, expression: Expr) -> Option<&'m str> {
    match function.expressions[expression] {
        Expression::Constant(handle) => module.constants[handle].name.as_deref(),
        _ => None,
    }
}

fn literal(function: &Function, expression: Expr) -> Option<Literal> {
    match function.expressions[expression] {
        Expression::Literal(value) => Some(value),
        _ => None,
    }
}

fn is_zero(function: &Function, expression: Expr) -> bool {
    matches!(literal(function, expression), Some(Literal::U32(0)))
        || matches!(literal(function, expression), Some(Literal::F32(value)) if value == 0.0)
}

/// A table value `function` may read, and the clamp that makes it safe.
#[derive(Clone, Copy)]
enum Bound {
    /// `min(value, ceiling)`; a comparison with zero is allowed too.
    Ceiling(&'static str),
    /// `clamp(value, floor, ceiling)`; a comparison with zero is allowed too.
    Range(&'static str, &'static str),
    /// `clamp(value, 1u, ceiling)`.
    FromOne(&'static str),
}

impl Bound {
    /// Whether `user` is a permitted use of the raw value `raw`.
    fn permits(self, module: &Module, function: &Function, user: &Expression, raw: Expr) -> bool {
        let named = |expr: Expr, name: &str| constant_name(module, function, expr) == Some(name);
        match (self, user) {
            (
                Self::Ceiling(_) | Self::Range(..),
                &Expression::Binary {
                    op:
                        BinaryOperator::Greater
                        | BinaryOperator::NotEqual
                        | BinaryOperator::Equal
                        | BinaryOperator::Less,
                    left,
                    right,
                },
            ) => is_zero(function, if left == raw { right } else { left }),
            (
                Self::Ceiling(ceiling),
                &Expression::Math {
                    fun: MathFunction::Min,
                    arg,
                    arg1: Some(other),
                    ..
                },
            ) => (arg == raw && named(other, ceiling)) || (other == raw && named(arg, ceiling)),
            (
                Self::Range(floor, ceiling),
                &Expression::Math {
                    fun: MathFunction::Clamp,
                    arg,
                    arg1: Some(low),
                    arg2: Some(high),
                    ..
                },
            ) => arg == raw && named(low, floor) && named(high, ceiling),
            (
                Self::FromOne(ceiling),
                &Expression::Math {
                    fun: MathFunction::Clamp,
                    arg,
                    arg1: Some(low),
                    arg2: Some(high),
                    ..
                },
            ) => {
                arg == raw
                    && literal(function, low) == Some(Literal::U32(1))
                    && named(high, ceiling)
            }
            _ => false,
        }
    }
}

/// Every use of the raw value `raw` goes through `bound`.
fn uses_are_bounded(module: &Module, function: &Function, raw: Expr, bound: Bound) -> bool {
    let expressions = function.expressions.iter().all(|(_, user)| {
        !operands(user).contains(&raw) || bound.permits(module, function, user, raw)
    });
    let mut statements = true;
    visit_statements(&function.body, &mut |statement| {
        statements &= match *statement {
            Statement::Store { value, .. } => value != raw,
            Statement::Call { ref arguments, .. } => !arguments.contains(&raw),
            Statement::If { condition, .. } => condition != raw,
            Statement::Switch { selector, .. } => selector != raw,
            Statement::Return { value } => value != Some(raw),
            _ => true,
        };
    });
    expressions && statements
}

/// The unit, its entry and the functions that entry reaches.
struct Reached<'m> {
    module: &'m Module,
    functions: Vec<(&'m str, &'m Function)>,
}

impl<'m> Reached<'m> {
    fn new(module: &'m Module, entry: &str) -> Result<Self, String> {
        let entry_point = module
            .entry_points
            .iter()
            .find(|point| point.name == entry)
            .ok_or_else(|| format!("no entry point `{entry}`"))?;
        let mut seen = BTreeSet::new();
        let mut queue = vec![&entry_point.function];
        let mut functions = Vec::new();
        while let Some(function) = queue.pop() {
            let mut callees = Vec::new();
            visit_statements(&function.body, &mut |statement| {
                if let Statement::Call {
                    function: callee, ..
                } = *statement
                {
                    callees.push(callee);
                }
            });
            for callee in callees {
                if seen.insert(callee.index()) {
                    let target = &module.functions[callee];
                    queue.push(target);
                    functions.push((target.name.as_deref().unwrap_or_default(), target));
                }
            }
        }
        Ok(Self { module, functions })
    }

    fn function(&self, name: &str) -> Result<&'m Function, String> {
        self.functions
            .iter()
            .find(|(found, _)| *found == name)
            .map(|&(_, function)| function)
            .ok_or_else(|| format!("`{name}` is not reached"))
    }

    fn calls(&self, caller: &str, wanted: &str) -> Result<usize, String> {
        let mut count = 0;
        visit_statements(&self.function(caller)?.body, &mut |statement| {
            if let Statement::Call { function, .. } = *statement {
                count +=
                    usize::from(self.module.functions[function].name.as_deref() == Some(wanted));
            }
        });
        Ok(count)
    }
}

/// The module constants the bounds name carry the CPU's limits.
fn check_constants(module: &Module) -> Rule {
    let value = |name: &str| -> Result<Literal, String> {
        let constant = module
            .constants
            .iter()
            .find(|(_, constant)| constant.name.as_deref() == Some(name))
            .ok_or_else(|| format!("no constant `{name}`"))?
            .1;
        match module.global_expressions[constant.init] {
            Expression::Literal(value) => Ok(value),
            _ => Err(format!("`{name}` is not a literal")),
        }
    };
    let zones = u32::try_from(MAX_ZONES).expect("a small zone count");
    for (name, expected) in [
        ("ZONE_MAX", Literal::U32(zones)),
        ("ZONE_SLOTS", Literal::U32(zones + 1)),
        ("ZONE_MAX_SIDES", Literal::U32(MAX_PRISM_SIDES)),
        ("ZONE_MIN_SOFTNESS", Literal::F32(MIN_SOFTNESS_MM)),
        ("ZONE_MAX_SOFTNESS", Literal::F32(MAX_SOFTNESS_MM)),
    ] {
        let found = value(name)?;
        if found != expected {
            return Err(format!("`{name}` is {found:?}, the CPU has {expected:?}"));
        }
    }
    Ok(())
}

/// Every reached read of a table value that bounds a loop or an index is clamped.
fn check_bounds(reached: &Reached<'_>) -> Rule {
    let table = [
        (
            "material.zones.header.zone_count",
            Bound::Ceiling("ZONE_MAX"),
        ),
        (
            "material.zones.header.softness",
            Bound::Range("ZONE_MIN_SOFTNESS", "ZONE_MAX_SOFTNESS"),
        ),
        (
            "material.zones.header.soft_subdiv",
            Bound::FromOne("ZONE_MAX_SUBDIV"),
        ),
    ];
    for &(name, function) in &reached.functions {
        for (path, bound) in table {
            for raw in reads(reached.module, function, path) {
                if !uses_are_bounded(reached.module, function, raw, bound) {
                    return Err(format!("`{name}` uses `{path}` unclamped"));
                }
            }
        }
    }
    // The rule above is not vacuous: these functions do read the values.
    for (name, path) in [
        ("zone_lengths_local", "material.zones.header.zone_count"),
        (
            "zoned_interior_absorption",
            "material.zones.header.zone_count",
        ),
        ("zone_prepare_soft", "material.zones.header.softness"),
        ("zone_fractions_soft", "material.zones.header.soft_subdiv"),
    ] {
        if reads(reached.module, reached.function(name)?, path).is_empty() {
            return Err(format!("`{name}` no longer reads `{path}`"));
        }
    }
    // The side count bounds the polygon spans and the gauge.
    for name in ["zone_polygon", "zone_polygon_gauge"] {
        let function = reached.function(name)?;
        let raw = function
            .expressions
            .iter()
            .find(|&(handle, expression)| {
                matches!(expression, Expression::FunctionArgument(_))
                    && path_of(reached.module, function, handle)
                        .is_some_and(|(_, path)| path == "n_sides")
            })
            .map(|(handle, _)| handle)
            .ok_or_else(|| format!("`{name}` takes no `n_sides`"))?;
        let bound = Bound::Ceiling("ZONE_MAX_SIDES");
        let bounds_a_loop = function.expressions.iter().any(|(clamped, expression)| {
            bound.permits(reached.module, function, expression, raw)
                && matches!(expression, Expression::Math { .. })
                && function.expressions.iter().any(|(_, user)| {
                    matches!(*user, Expression::Binary { op: BinaryOperator::Less, right, .. }
                        if right == clamped)
                })
        });
        if !bounds_a_loop || !uses_are_bounded(reached.module, function, raw, bound) {
            return Err(format!(
                "`{name}` bounds its loop by an unclamped `n_sides`"
            ));
        }
    }
    Ok(())
}

/// The totals are sums over the slots in order, with no literal last slot.
fn check_slots(reached: &Reached<'_>) -> Rule {
    let module = reached.module;
    for &(name, function) in &reached.functions {
        for (handle, expression) in function.expressions.iter() {
            if let Expression::AccessIndex { base, index } = *expression
                && index != 0
                && matches!(function.expressions[base], Expression::GlobalVariable(global)
                    if module.global_variables[global].name.as_deref() == Some("ZONE_LEN"))
            {
                return Err(format!(
                    "`{name}` reads `ZONE_LEN` by the literal slot {index} ({handle:?})"
                ));
            }
        }
    }
    let total = reached.function("zone_len_total")?;
    slot_loop::check(module, total, "zone_len_total", Sum::Lengths)?;
    if reached.calls("zone_lengths_mm", "zone_len_total")? != 1 {
        return Err("`zone_lengths_mm` does not take the total once".to_owned());
    }
    Ok(())
}

/// The kernel takes its prism side normals from the table and no trigonometry.
fn check_kernel(reached: &Reached<'_>) -> Rule {
    let module = reached.module;
    for &(name, function) in &reached.functions {
        let trigonometry = name.starts_with("zone_")
            && function.expressions.iter().any(|(_, expression)| {
                matches!(
                    *expression,
                    Expression::Math {
                        fun: MathFunction::Sin | MathFunction::Cos,
                        ..
                    }
                )
            });
        if trigonometry {
            return Err(format!("`{name}` takes a sine or cosine"));
        }
    }
    let side = reached.function("zone_side")?;
    if !side.expressions.iter().any(|(handle, _)| {
        path_of(module, side, handle).is_some_and(|(_, path)| path == "material.zones.sides[]")
    }) {
        return Err("`zone_side` does not read the table".to_owned());
    }
    for (caller, callee) in [
        ("zone_polygon", "zone_side"),
        ("zone_polygon_gauge", "zone_side"),
        ("zone_prepare_soft", "zone_prepare_q"),
    ] {
        if reached.calls(caller, callee)? != 1 {
            return Err(format!("`{caller}` does not call `{callee}` once"));
        }
    }
    Ok(())
}

/// The megakernel's scatter copy: its totals run over the slots and its tables stay private.
fn check_scatter(reached: &Reached<'_>) -> Rule {
    let module = reached.module;
    reached.function("zoned_scatter_zone_alphas")?;
    let rate = reached.function("zoned_weighted_rate")?;
    slot_loop::check(module, rate, "zoned_weighted_rate", Sum::Rate)?;
    let private = module.global_variables.iter().any(|(_, global)| {
        global.name.as_deref() == Some("ZONE_SCATTER_ALPHA")
            && global.space == AddressSpace::Private
    });
    if !private {
        return Err("`ZONE_SCATTER_ALPHA` is not a private table".to_owned());
    }
    for &(name, function) in &reached.functions {
        let large_pointer = function.arguments.iter().any(|argument| {
            matches!(module.types[argument.ty].inner,
                TypeInner::Pointer { base, space: AddressSpace::Function }
                    if matches!(module.types[base].inner,
                        TypeInner::Array { size: ArraySize::Constant(size), .. } if size.get() == 40))
        });
        if large_pointer {
            return Err(format!("`{name}` takes a 40-element function array"));
        }
        let five_slots = name.starts_with("zone")
            && function.expressions.iter().any(|(_, expression)| {
                matches!(*expression, Expression::Binary { op: BinaryOperator::Less, right, .. }
                    if literal(function, right) == Some(Literal::U32(5)))
            });
        if five_slots {
            return Err(format!("`{name}` bounds a loop by the literal five slots"));
        }
    }
    Ok(())
}

/// All zone rules over the functions `entry` of `source` reaches; `scatter` adds the rules of
/// the megakernel's scatter copy.
pub(super) fn check(label: &str, source: &str, entry: &str, scatter: bool) -> Rule {
    let unit = checked(label, source, super::device_capabilities())
        .unwrap_or_else(|error| panic!("the unit must stay valid: {error}"));
    let reached = Reached::new(&unit.0, entry)?;
    for name in COMMON {
        reached.function(name)?;
    }
    check_constants(&unit.0)?;
    check_bounds(&reached)?;
    check_slots(&reached)?;
    check_kernel(&reached)?;
    if scatter {
        check_scatter(&reached)?;
    }
    Ok(())
}
