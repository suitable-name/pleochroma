//! The work of an oriented scatter event, read from the validated Naga IR: each random axis is
//! built once per weighting step and once for the chosen index, and each shader path that
//! scatters builds its oriented medium once, inside its guard, and hands that value to every
//! piece that takes one.

use naga::{Expression, Function, Handle, Module, Statement};

use super::{
    SHADERS,
    module_cache::{checked, validated, visit_statements},
};

type Expr = Handle<Expression>;
type Rule = Result<(), String>;

const AXIS: &str = "ori_random_axis";
const BUILD: &str = "oriented_medium";
const GUARD: &str = "material_oriented_active";
pub(super) const MEGAKERNEL: &str = "spectral_transport.generated.wgsl";

pub(super) fn unit(name: &str) -> &'static str {
    SHADERS
        .iter()
        .find(|(unit, _)| *unit == name)
        .unwrap_or_else(|| panic!("{name} is a shipped unit"))
        .1
}

/// The shipped unit with `from`, which occurs once, replaced by `to`.
fn broken(name: &str, edits: &[(&str, &str)]) -> String {
    edits
        .iter()
        .fold(unit(name).replace("\r\n", "\n"), |source, (from, to)| {
            assert_eq!(source.matches(from).count(), 1, "{name}: `{from}`");
            source.replacen(from, to, 1)
        })
}

pub(super) fn parse(label: &str, source: &str) -> super::module_cache::ValidatedModule {
    checked(label, source, super::device_capabilities())
        .unwrap_or_else(|error| panic!("the changed unit must stay valid: {error}"))
}

pub(super) fn name_of(module: &Module, function: Handle<Function>) -> &str {
    module.functions[function].name.as_deref().unwrap_or("?")
}

pub(super) fn function<'m>(module: &'m Module, name: &str) -> Result<&'m Function, String> {
    module
        .functions
        .iter()
        .find(|(_, function)| function.name.as_deref() == Some(name))
        .map(|(_, function)| function)
        .ok_or_else(|| format!("the unit declares no `{name}`"))
}

/// One call of a function body, with the conditions whose `if` branch it sits in.
pub(super) struct Call<'f> {
    pub(super) at: usize,
    pub(super) callee: Handle<Function>,
    pub(super) arguments: &'f [Expr],
    pub(super) result: Option<Expr>,
    pub(super) guards: Vec<Expr>,
}

/// The calls of `block` in lexical order.
pub(super) fn calls<'f>(block: &'f naga::Block, guards: &mut Vec<Expr>, out: &mut Vec<Call<'f>>) {
    for statement in block {
        match statement {
            Statement::Call {
                function,
                arguments,
                result,
            } => out.push(Call {
                at: out.len(),
                callee: *function,
                arguments,
                result: *result,
                guards: guards.clone(),
            }),
            Statement::Block(body) => calls(body, guards, out),
            Statement::If {
                condition,
                accept,
                reject,
            } => {
                guards.push(*condition);
                calls(accept, guards, out);
                guards.pop();
                calls(reject, guards, out);
            }
            Statement::Switch { cases, .. } => {
                for case in cases {
                    calls(&case.body, guards, out);
                }
            }
            Statement::Loop {
                body, continuing, ..
            } => {
                calls(body, guards, out);
                calls(continuing, guards, out);
            }
            _ => {}
        }
    }
}

/// How often the functions reachable from `from` call `wanted`.
fn reachable_calls(module: &Module, from: &Function, wanted: &str) -> usize {
    let mut seen = std::collections::BTreeSet::new();
    let mut queue = vec![from];
    let mut count = 0;
    while let Some(function) = queue.pop() {
        let mut found = Vec::new();
        calls(&function.body, &mut Vec::new(), &mut found);
        for call in found {
            count += usize::from(name_of(module, call.callee) == wanted);
            if seen.insert(call.callee.index()) {
                queue.push(&module.functions[call.callee]);
            }
        }
    }
    count
}

/// The medium `caller` builds: the only build, under the guard when `guarded`, stored at most
/// once, and passed as it is to each of the `consumers`, which run after it.
fn medium_flow(module: &Module, caller: &Function, guarded: bool, consumers: &[&str]) -> Rule {
    let mut found = Vec::new();
    calls(&caller.body, &mut Vec::new(), &mut found);
    let builds: Vec<&Call<'_>> = found
        .iter()
        .filter(|call| name_of(module, call.callee) == BUILD)
        .collect();
    let [build] = builds.as_slice() else {
        return Err(format!("the medium is built {} times", builds.len()));
    };
    let is_guard = |condition: &Expr| {
        matches!(caller.expressions[*condition],
            Expression::CallResult(target) if name_of(module, target) == GUARD)
    };
    if guarded && !build.guards.iter().any(is_guard) {
        return Err(format!("the medium is built outside `{GUARD}`"));
    }
    let value = build.result.ok_or("the build returns nothing")?;

    // A `var` holds the value through one store; a `let` is the value itself.
    let mut holder = None;
    visit_statements(&caller.body, &mut |statement| {
        if let Statement::Store {
            pointer,
            value: stored,
        } = *statement
            && stored == value
        {
            holder = Some(pointer);
        }
    });
    if let Some(holder) = holder {
        let (mut medium_stored, mut overwritten) = (false, false);
        visit_statements(&caller.body, &mut |statement| {
            if let Statement::Store {
                pointer,
                value: stored,
            } = *statement
                && pointer == holder
            {
                overwritten |= medium_stored && stored != value;
                medium_stored |= stored == value;
            }
        });
        if overwritten {
            return Err("the medium variable is written over after the build".to_owned());
        }
    }
    let is_medium = |argument: Expr| {
        argument == value
            || matches!(caller.expressions[argument],
                Expression::Load { pointer } if Some(pointer) == holder)
    };

    for &consumer in consumers {
        let uses: Vec<&Call<'_>> = found
            .iter()
            .filter(|call| name_of(module, call.callee) == consumer)
            .collect();
        let [call] = uses.as_slice() else {
            return Err(format!("`{consumer}` is called {} times", uses.len()));
        };
        let index = module.functions[call.callee]
            .arguments
            .iter()
            .position(|argument| {
                module.types[argument.ty].name.as_deref() == Some("OrientedMedium")
            })
            .ok_or_else(|| format!("`{consumer}` takes no medium"))?;
        if call.at < build.at || !is_medium(call.arguments[index]) {
            return Err(format!("`{consumer}` is not given the built medium"));
        }
    }
    Ok(())
}

/// The medium rules of one event kernel: one reachable build, in the entry, feeding `consumers`.
fn kernel_medium(module: &Module, entry: &str, guarded: bool, consumers: &[&str]) -> Rule {
    let point = module
        .entry_points
        .iter()
        .find(|point| point.name == entry)
        .ok_or_else(|| format!("no entry point `{entry}`"))?;
    let reachable = reachable_calls(module, &point.function, BUILD);
    if reachable != 1 {
        return Err(format!("`{entry}` reaches {reachable} medium builds"));
    }
    medium_flow(module, &point.function, guarded, consumers)
}

const NEE_HG_CONSUMERS: [&str; 2] = ["bounce_scatter_nee", "bounce_scatter_commit"];
const ORIENTED_CONSUMERS: [&str; 2] = ["bounce_scatter_sample", "bounce_scatter_commit"];
const MEGAKERNEL_CONSUMERS: [&str; 3] = [
    "bounce_scatter_sample",
    "bounce_scatter_nee",
    "bounce_scatter_commit",
];

fn megakernel_medium(module: &Module) -> Rule {
    let transport = module
        .entry_points
        .iter()
        .find(|point| point.name == "transport_main")
        .ok_or("no entry point `transport_main`")?;
    let reachable = reachable_calls(module, &transport.function, BUILD);
    if reachable != 1 {
        return Err(format!(
            "`transport_main` reaches {reachable} medium builds"
        ));
    }
    let scatter = function(module, "bounce_scatter")?;
    medium_flow(module, scatter, true, &MEGAKERNEL_CONSUMERS)
}

/// Fails when a path that scatters an oriented stone does not build its
/// medium once inside its guard and give it to each piece, or the plain haze builds one.
#[test]
fn each_oriented_path_builds_its_medium_once_and_hands_it_on() {
    let mega = validated(MEGAKERNEL, unit(MEGAKERNEL));
    megakernel_medium(&mega.0).expect("the megakernel");

    let nee = validated("ew_nee_hg", unit("ew_nee_hg.generated.wgsl"));
    kernel_medium(&nee.0, "ew_nee_hg", true, &NEE_HG_CONSUMERS).expect("ew_nee_hg");
    let oriented = validated(
        "ew_scatter_oriented",
        unit("ew_scatter_oriented.generated.wgsl"),
    );
    kernel_medium(
        &oriented.0,
        "ew_scatter_oriented",
        false,
        &ORIENTED_CONSUMERS,
    )
    .expect("ew_scatter_oriented");

    // No other event kernel, the plain haze's included, builds a medium.
    let mut building = Vec::new();
    for (name, source) in SHADERS.iter().filter(|(name, _)| name.starts_with("ew_")) {
        let module = validated(name, source);
        for point in &module.0.entry_points {
            if reachable_calls(&module.0, &point.function, BUILD) > 0 {
                building.push(point.name.clone());
            }
        }
    }
    building.sort_unstable();
    assert_eq!(building, ["ew_nee_hg", "ew_scatter_oriented"]);
    let probe = include_str!("../shaders/nee_probe.wgsl");
    assert_eq!(
        super::perf_pins::code(probe)
            .matches("oriented_medium()")
            .count(),
        1
    );
}

/// Fails when the check accepts a missing build, a build outside its guard or
/// a consumer that is given an empty medium.
#[test]
fn a_dropped_moved_or_replaced_medium_is_reported() {
    let guarded = "var m = OrientedMedium();\n    if (material_oriented_active()) {\n        \
                   m = oriented_medium();\n    }";
    let outside = "var m = OrientedMedium();\n    m = oriented_medium();\n    \
                   if (material_oriented_active()) {\n    }";
    // The unit also holds the megakernel's own build, so each edit names the kernel's block.
    let dropped = "var m = OrientedMedium();\n    if (material_oriented_active()) {\n    }";
    for (edit, fault) in [
        ((guarded, dropped), "reaches 0 medium builds"),
        ((guarded, outside), "built outside"),
        (
            (
                "bounce_scatter_nee(&s, rc, m, ew.bounce",
                "bounce_scatter_nee(&s, rc, OrientedMedium(), ew.bounce",
            ),
            "`bounce_scatter_nee` is not given",
        ),
        (
            (
                "bounce_scatter_commit(&s, m, ew.bounce",
                "bounce_scatter_commit(&s, OrientedMedium(), ew.bounce",
            ),
            "`bounce_scatter_commit` is not given",
        ),
    ] {
        let source = broken("ew_nee_hg.generated.wgsl", &[edit]);
        let module = parse("changed ew_nee_hg", &source);
        let error = kernel_medium(&module.0, "ew_nee_hg", true, &NEE_HG_CONSUMERS)
            .expect_err("a broken kernel passes");
        assert!(error.contains(fault), "{fault}: {error}");
    }

    let source = broken(
        "ew_scatter_oriented.generated.wgsl",
        &[(
            "bounce_scatter_sample(&s, &h, rc, m, ew.bounce",
            "bounce_scatter_sample(&s, &h, rc, OrientedMedium(), ew.bounce",
        )],
    );
    let module = parse("changed ew_scatter_oriented", &source);
    let error = kernel_medium(&module.0, "ew_scatter_oriented", false, &ORIENTED_CONSUMERS)
        .expect_err("an empty medium passes");
    assert!(
        error.contains("`bounce_scatter_sample` is not given"),
        "{error}"
    );

    let source = broken(
        MEGAKERNEL,
        &[(
            "bounce_scatter_nee(s, rc, m, bounce",
            "bounce_scatter_nee(s, rc, OrientedMedium(), bounce",
        )],
    );
    let error = megakernel_medium(&parse("changed megakernel", &source).0)
        .expect_err("an empty medium passes");
    assert!(
        error.contains("`bounce_scatter_nee` is not given"),
        "{error}"
    );
}

/// Every call below `block`, by callee name.
fn called(module: &Module, block: &naga::Block) -> Vec<String> {
    let mut found = Vec::new();
    calls(block, &mut Vec::new(), &mut found);
    found
        .iter()
        .map(|call| name_of(module, call.callee).to_owned())
        .collect()
}

/// The statements of `block` with nested plain blocks spliced in.
fn flat<'f>(block: &'f naga::Block, out: &mut Vec<&'f Statement>) {
    for statement in block {
        match statement {
            Statement::Block(body) => flat(body, out),
            other => out.push(other),
        }
    }
}

/// The sample builds one axis in each weighting step, calls nothing while it picks, and builds
/// the chosen index's axis once after the pick.
fn axis_work(module: &Module) -> Rule {
    let sample = function(module, "ori_random_needle_sample")?;
    let mut statements = Vec::new();
    flat(&sample.body, &mut statements);
    let loops: Vec<usize> = statements
        .iter()
        .enumerate()
        .filter(|(_, statement)| matches!(statement, Statement::Loop { .. }))
        .map(|(at, _)| at)
        .collect();
    let [weighting, picking] = loops[..] else {
        return Err(format!("{} loops instead of two", loops.len()));
    };
    let in_loop = |at: usize| match statements[at] {
        Statement::Loop {
            body, continuing, ..
        } => {
            let mut names = called(module, body);
            names.extend(called(module, continuing));
            names
        }
        _ => Vec::new(),
    };
    if in_loop(weighting) != [AXIS] {
        return Err(format!("the weighting step calls {:?}", in_loop(weighting)));
    }
    if !in_loop(picking).is_empty() {
        return Err(format!("the pick loop calls {:?}", in_loop(picking)));
    }
    let mut found = Vec::new();
    calls(&sample.body, &mut Vec::new(), &mut found);
    let axes: Vec<&Call<'_>> = found
        .iter()
        .filter(|call| name_of(module, call.callee) == AXIS)
        .collect();
    let [_, chosen] = axes[..] else {
        return Err(format!("{} axis calls instead of two", axes.len()));
    };
    let loads_chosen = chosen.arguments.first().is_some_and(|&argument| {
        let Expression::Load { pointer } = sample.expressions[argument] else {
            return false;
        };
        matches!(sample.expressions[pointer], Expression::LocalVariable(local)
            if sample.local_variables[local].name.as_deref() == Some("chosen"))
    });
    let used = found.iter().any(|call| {
        name_of(module, call.callee) == "ori_needle_sample"
            && chosen
                .result
                .is_some_and(|axis| call.arguments.contains(&axis))
    });
    if !loads_chosen || !used {
        return Err("the sample does not use the axis of the chosen index".to_owned());
    }
    Ok(())
}

/// Fails when an axis is built while picking, or not once for the chosen one,
/// although the unit still holds two calls and reads the weight table.
#[test]
fn the_random_needle_sample_builds_axes_only_where_they_are_used() {
    let shipped = validated(MEGAKERNEL, unit(MEGAKERNEL));
    axis_work(&shipped.0).expect("the shipped sample");

    let pick = "acc = acc + ORI_AXIS_WEIGHT[j];";
    let commented = broken(
        MEGAKERNEL,
        &[(
            pick,
            "/* ori_random_axis(j) */ acc = acc\n            + ORI_AXIS_WEIGHT[j]; // \
             ori_random_axis(j)\n",
        )],
    );
    axis_work(&parse("reformatted sample", &commented).0).expect("comments are no calls");

    let every_step = broken(
        MEGAKERNEL,
        &[
            (
                "var chosen: u32 = ORI_RANDOM_AXES - 1u;",
                "var chosen: u32 = ORI_RANDOM_AXES - 1u;\n    var picked: vec3<f32> = \
                 vec3<f32>(0.0, 0.0, 0.0);",
            ),
            (
                pick,
                "picked = ori_random_axis(j);\n        acc = acc + ORI_AXIS_WEIGHT[j];",
            ),
            (
                "return ori_needle_sample(w_i, ori_random_axis(chosen), beta",
                "return ori_needle_sample(w_i, picked, beta",
            ),
        ],
    );
    let error = axis_work(&parse("axis per pick step", &every_step).0)
        .expect_err("work in the pick loop passes");
    assert!(error.starts_with("the pick loop calls"), "{error}");
}

#[cfg(all(not(target_arch = "wasm32"), feature = "gpu"))]
mod device;
