//! Verify that zone scratch is private and each segment prepares it before reading it.

use naga::{
    AddressSpace, Block, Expression, Function, GlobalVariable, Handle, Literal, Module, Statement,
    TypeInner, valid::GlobalUse,
};

use super::super::module_cache::{validated, visit_statements};
use crate::shader_fixtures::shader_test_source;

type Global = Handle<GlobalVariable>;

fn global(module: &Module, name: &str) -> Global {
    let (handle, var) = module
        .global_variables
        .iter()
        .find(|(_, var)| var.name.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("missing {name}"));
    assert_eq!(var.space, AddressSpace::Private, "{name}");
    assert!(
        matches!(module.types[var.ty].inner, TypeInner::Array { .. }),
        "{name}"
    );
    assert!(var.init.is_some(), "{name}");
    handle
}

fn function<'a>(module: &'a Module, name: &str) -> (Handle<Function>, &'a Function) {
    module
        .functions
        .iter()
        .find(|(_, f)| f.name.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("missing {name}"))
}

fn is_element(function: &Function, pointer: Handle<Expression>, global: Global) -> bool {
    let (Expression::Access { base, .. } | Expression::AccessIndex { base, .. }) =
        function.expressions[pointer]
    else {
        return false;
    };
    matches!(function.expressions[base], Expression::GlobalVariable(handle) if handle == global)
}

fn stores(block: &Block, function: &Function, table: Global) -> Vec<Handle<Expression>> {
    let mut values = Vec::new();
    visit_statements(block, &mut |statement| {
        if let Statement::Store { pointer, value } = *statement
            && is_element(function, pointer, table)
        {
            values.push(value);
        }
    });
    values
}

fn reads(block: &Block, function: &Function, table: Global) -> usize {
    let mut count = 0;
    visit_statements(block, &mut |statement| {
        if let Statement::Emit(expressions) = statement {
            count += expressions
                .clone()
                .filter(|&expr| {
                    matches!(function.expressions[expr], Expression::Load { pointer }
                    if is_element(function, pointer, table))
                })
                .count();
        }
    });
    count
}

fn calls(module: &Module, body: &Block) -> Vec<Handle<Function>> {
    let mut calls = Vec::new();
    visit_statements(body, &mut |statement| {
        if let Statement::Call { function, .. } = *statement {
            assert!(module.functions[function].name.is_some());
            calls.push(function);
        }
    });
    calls
}

fn guarded_block(function: &Function, predicate: Handle<Function>) -> &Block {
    function.body.iter().find_map(|statement| match *statement {
        Statement::If { condition, ref accept, .. }
            if matches!(function.expressions[condition], Expression::CallResult(f) if f == predicate)
            => Some(accept),
        _ => None,
    }).expect("scratch preparation or lookup is guarded by the index-dependent mode")
}

fn check_frame_indices(module: &Module, info: &naga::valid::ModuleInfo) {
    let table = global(module, "ABSORPTION_FRAME_INDICES");
    let (predicate, _) = function(module, "absorption_uses_indices");
    let (prepare, producer) = function(module, "absorption_prepare_indices");
    let (next_group, reader) = function(module, "absorption_next_group");
    let (compute, _) = function(module, "crystal_indices");
    let branch = guarded_block(producer, predicate);
    let writes = stores(branch, producer, table);
    assert_eq!(writes.len(), 1);
    assert_eq!(writes, stores(&producer.body, producer, table));
    assert!(matches!(producer.expressions[writes[0]], Expression::CallResult(f) if f == compute));
    assert!(info[prepare][table].contains(GlobalUse::WRITE));
    assert!(info[next_group][table].contains(GlobalUse::READ));
    let guarded_reads = reads(guarded_block(reader, predicate), reader, table);
    assert_eq!(guarded_reads, 2);
    assert_eq!(guarded_reads, reads(&reader.body, reader, table));
    for (handle, routine) in module.functions.iter() {
        if handle != prepare {
            assert!(
                stores(&routine.body, routine, table).is_empty(),
                "{:?} writes indices",
                routine.name
            );
        }
        let call_order = calls(module, &routine.body);
        if let Some(first_read) = call_order.iter().position(|&callee| callee == next_group) {
            assert!(
                call_order[..first_read].contains(&prepare),
                "{:?} reads before preparation",
                routine.name
            );
        }
    }
    let (_, absorption) = function(module, "zoned_interior_absorption");
    assert!(calls(module, &absorption.body).contains(&next_group));
}

pub(super) fn check_zone_tables() {
    let source = shader_test_source!("spectral_transport.generated.wgsl");
    let (module, info) = &*validated("zoned megakernel", source);
    for (table, writer) in [
        ("ZONE_Q", "zone_prepare_q"),
        ("ZONE_BP", "zone_prepare_sharp"),
        ("ZONE_BP", "zone_prepare_soft"),
        ("ZONE_SPANS", "zone_prepare_sharp"),
        ("ZONE_W", "zone_fractions_soft"),
        ("ZONE_FRAC", "zone_reset_fractions"),
        ("ZONE_LEN", "zone_lengths_local"),
        ("ZONE_MM", "zone_lengths_mm"),
        ("ZONE_ABSORB_DEPTH", "zoned_interior_absorption"),
    ] {
        let handle = global(module, table);
        let (writer_handle, owner) = function(module, writer);
        let saved = stores(&owner.body, owner, handle);
        assert!(
            info[writer_handle][handle].contains(GlobalUse::WRITE),
            "{table}: {writer}"
        );
        assert!(!saved.is_empty(), "{table}: {writer} has no store");
        if !matches!(table, "ZONE_Q" | "ZONE_SPANS" | "ZONE_W") {
            assert!(
                matches!(
                    owner.expressions[saved[0]],
                    Expression::Literal(Literal::F32(0.0))
                ),
                "{table}: {writer} does not reset first"
            );
        }
        if table == "ZONE_BP" {
            assert!(
                matches!(
                    owner.expressions[saved[1]],
                    Expression::Literal(Literal::F32(1.0))
                ),
                "{table}: {writer} does not initialize its interval end"
            );
        }
    }
    let (reset, _) = function(module, "zone_reset_fractions");
    for name in ["zone_fractions_sharp", "zone_fractions_soft"] {
        let (_, fractions) = function(module, name);
        assert!(
            calls(module, &fractions.body).contains(&reset),
            "{name} does not reset fractions"
        );
    }
    check_frame_indices(module, info);

    let source = shader_test_source!("ew_zoned_absorb.generated.wgsl");
    let (module, info) = &*validated("ew_zoned_absorb", source);
    check_frame_indices(module, info);
}
