//! Storage, publication, and reachability of event wavefront's shared indirect count.

use naga::{
    AddressSpace, BinaryOperator, Expression, Function, GlobalVariable, Handle, Literal, Module,
    Scalar, ScalarKind, Statement, StorageAccess, TypeInner,
    valid::{GlobalUse, ModuleInfo},
};

use super::module_cache::{validated, visit_statements};
use crate::shader_fixtures::shader_test_source;

struct DispatchWord {
    ray: Handle<GlobalVariable>,
    count: u32,
    params: Handle<GlobalVariable>,
    chunk_rays: u32,
}

fn dispatch_word(module: &Module) -> Result<DispatchWord, &'static str> {
    let (ray, storage) = module
        .global_variables
        .iter()
        .find(|(_, var)| var.name.as_deref() == Some("ray_core"))
        .ok_or("missing ray storage")?;
    if !matches!(storage.space, AddressSpace::Storage { access }
        if access.contains(StorageAccess::LOAD | StorageAccess::STORE))
        || storage.binding.as_ref().map(|b| (b.group, b.binding)) != Some((0, 41))
    {
        return Err("wrong ray storage binding or access mode");
    }
    let TypeInner::Array {
        base, stride: 128, ..
    } = module.types[storage.ty].inner
    else {
        return Err("wrong ray array layout");
    };
    let TypeInner::Struct {
        ref members,
        span: 128,
    } = module.types[base].inner
    else {
        return Err("wrong ray record layout");
    };
    let (count, field) = members
        .iter()
        .enumerate()
        .find(|(_, entry)| entry.name.as_deref() == Some("dispatch_workgroups"))
        .ok_or("missing dispatch count")?;
    if field.offset != 108 || members.last().map(|member| member.offset) != Some(112) {
        return Err("wrong indirect argument offset");
    }
    if !matches!(
        module.types[field.ty].inner,
        TypeInner::Atomic(Scalar {
            kind: ScalarKind::Uint,
            width: 4
        })
    ) {
        return Err("dispatch count is not an atomic u32");
    }
    let (params, uniform) = module
        .global_variables
        .iter()
        .find(|(_, var)| var.name.as_deref() == Some("ew"))
        .ok_or("missing chunk uniform")?;
    if uniform.space != AddressSpace::Uniform
        || uniform.binding.as_ref().map(|b| (b.group, b.binding)) != Some((0, 40))
    {
        return Err("wrong chunk uniform binding");
    }
    let TypeInner::Struct { members, .. } = &module.types[uniform.ty].inner else {
        return Err("wrong chunk uniform layout");
    };
    let chunk_rays = members
        .iter()
        .position(|m| m.name.as_deref() == Some("chunk_rays"))
        .ok_or("missing chunk size member")?;
    Ok(DispatchWord {
        ray,
        count: u32::try_from(count).expect("count member index"),
        params,
        chunk_rays: u32::try_from(chunk_rays).expect("chunk size member index"),
    })
}

fn verify_dispatch_publication(module: &Module, info: &ModuleInfo) -> Result<(), &'static str> {
    let word = dispatch_word(module)?;
    let (publisher, publish) = module
        .functions
        .iter()
        .find(|(_, function)| function.name.as_deref() == Some("ew_set_tag"))
        .ok_or("missing tag publisher")?;
    let stores = word.stores(publish);
    let [(index, Some(value))] = stores.as_slice() else {
        return Err("tag publisher must store the atomic dispatch count exactly once");
    };
    if !index.is_some_and(|index| word.is_tag_index(publish, index)) {
        return Err("publication does not address the destination's trailing dispatch record");
    }
    if !word.is_workgroup_count(publish, *value) {
        return Err("publication does not store ceil(chunk_rays / 64)");
    }
    if module
        .functions
        .iter()
        .any(|(handle, function)| handle != publisher && !word.stores(function).is_empty())
        || module
            .entry_points
            .iter()
            .any(|entry| !word.stores(&entry.function).is_empty())
    {
        return Err("dispatch count written directly outside the tag publisher");
    }
    let entry = module
        .entry_points
        .iter()
        .position(|entry| entry.name == "ew_generate")
        .ok_or("missing generate entry point")?;
    let mut calls_publisher = false;
    visit_statements(&module.entry_points[entry].function.body, &mut |stmt| {
        calls_publisher |=
            matches!(stmt, Statement::Call { function, .. } if *function == publisher);
    });
    if !calls_publisher || !info.get_entry_point(entry)[word.ray].contains(GlobalUse::WRITE) {
        return Err("generate does not reach tag publication");
    }
    let (reader, load) = module
        .functions
        .iter()
        .find(|(_, function)| function.name.as_deref() == Some("ew_load"))
        .ok_or("missing ray reader")?;
    if !info[reader][word.ray].contains(GlobalUse::READ)
        || load.expressions.iter().any(|(_, expression)| {
            matches!(*expression, Expression::Load { pointer } if word.record_index(load, pointer).is_some())
        })
    {
        return Err("ew_load must read ray data without accessing the indirect count");
    }
    Ok(())
}

type Expr = Handle<Expression>;

/// How an access reaches a record of the ray array.
#[derive(Clone, Copy)]
enum RecordSlot {
    /// Through a dynamic index expression.
    Dynamic(Expr),
    /// Through a constant index.
    Constant,
}

impl DispatchWord {
    fn record_index(&self, function: &Function, pointer: Expr) -> Option<RecordSlot> {
        let Expression::AccessIndex { base, index } = function.expressions[pointer] else {
            return None;
        };
        if index != self.count {
            return None;
        }
        let (base, index) = match function.expressions[base] {
            Expression::Access { base, index } => (base, RecordSlot::Dynamic(index)),
            Expression::AccessIndex { base, .. } => (base, RecordSlot::Constant),
            _ => return None,
        };
        matches!(function.expressions[base], Expression::GlobalVariable(handle) if handle == self.ray)
            .then_some(index)
    }

    fn stores(&self, function: &Function) -> Vec<(Option<Expr>, Option<Expr>)> {
        let mut stores = Vec::new();
        visit_statements(&function.body, &mut |stmt| {
            // Naga lowers atomicStore to Store through a pointer to an atomic scalar.
            let (pointer, value) = match *stmt {
                Statement::Store { pointer, value } => (pointer, Some(value)),
                Statement::Atomic { pointer, .. } => (pointer, None),
                _ => return,
            };
            if let Some(index) = self.record_index(function, pointer) {
                let index = match index {
                    RecordSlot::Dynamic(expression) => Some(expression),
                    RecordSlot::Constant => None,
                };
                stores.push((index, value));
            }
        });
        stores
    }

    fn is_chunk_size(&self, function: &Function, expression: Expr) -> bool {
        let Expression::Load { pointer } = function.expressions[expression] else {
            return false;
        };
        matches!(function.expressions[pointer], Expression::AccessIndex { base, index } if
            index == self.chunk_rays
            && matches!(function.expressions[base], Expression::GlobalVariable(handle) if handle == self.params))
    }

    fn is_tag_index(&self, function: &Function, expression: Expr) -> bool {
        matches!(function.expressions[expression], Expression::Binary { op: BinaryOperator::Add, left, right } if
            self.is_chunk_size(function, left) && matches!(function.expressions[right], Expression::FunctionArgument(1)))
    }

    fn is_workgroup_count(&self, function: &Function, expression: Expr) -> bool {
        let Expression::Binary {
            op: BinaryOperator::Divide,
            left,
            right,
        } = function.expressions[expression]
        else {
            return false;
        };
        matches!(
            function.expressions[right],
            Expression::Literal(Literal::U32(64))
        ) && matches!(function.expressions[left], Expression::Binary { op: BinaryOperator::Add, left, right } if
                self.is_chunk_size(function, left)
                && matches!(function.expressions[right], Expression::Literal(Literal::U32(63))))
    }
}

#[test]
fn ew_dispatch_count_checks_atomic_storage_and_actual_store_in_the_complete_unit() {
    let source = shader_test_source!("ew_generate.generated.wgsl");
    let (module, info) = &*validated("ew_generate", source);
    assert_eq!(verify_dispatch_publication(module, info), Ok(()));
}

/// The real `ew_generate` unit with its work-flag `atomicStore` turned
/// into a plain store, with the field type changed too, fails the rule:
/// `verify_dispatch_publication` names the count as not atomic. The unmutated unit passes (see
/// the test above).
#[test]
fn the_real_ew_generate_unit_fails_when_its_work_flag_store_is_made_plain() {
    let source = shader_test_source!("ew_generate.generated.wgsl");
    let atomic_store = "atomicStore(&ray_core[ew.chunk_rays + tag].dispatch_workgroups, (ew.chunk_rays + 63u) / 64u);";
    let plain_store =
        "ray_core[ew.chunk_rays + tag].dispatch_workgroups = (ew.chunk_rays + 63u) / 64u;";
    assert!(
        source.contains(atomic_store),
        "the unit publishes the count with atomicStore"
    );
    assert!(
        source.contains("dispatch_workgroups: atomic<u32>"),
        "the field is atomic"
    );

    // Naga 31's IR allows storing a scalar to an atomic (`valid/function.rs`,
    // "The Naga IR allows storing a scalar to an atomic"), so the plain store alone validates and
    // lowers to the same `Store` as `atomicStore`. The rule is carried by the field type below.
    let store_only = source.replace(atomic_store, plain_store);
    let both = store_only.replace(
        "dispatch_workgroups: atomic<u32>",
        "dispatch_workgroups: u32",
    );
    let (module, info) = &*validated("plain store and field", &both);
    assert_eq!(
        verify_dispatch_publication(module, info),
        Err("dispatch count is not an atomic u32")
    );
}

fn fixture(count_type: &str, store: &str, extra_store: &str) -> String {
    format!(
        "
struct Params {{ chunk_rays: u32, }}
struct Ray {{ @size(108) reserved: u32, dispatch_workgroups: {count_type}, ray_meta: vec4<u32>, }}
@group(0) @binding(40) var<uniform> ew: Params;
@group(0) @binding(41) var<storage, read_write> ray_core: array<Ray>;
fn ew_set_tag(i: u32, tag: u32) {{
    ray_core[i].ray_meta.z = tag;
    {store}
}}
fn ew_load(i: u32) -> u32 {{ return ray_core[i].ray_meta.x; }}
@compute @workgroup_size(64)
fn ew_generate() {{ ew_set_tag(ew_load(0u), 1u); {extra_store} }}
"
    )
}

#[test]
fn ew_dispatch_publication_rejects_non_atomic_wrong_or_missing_stores() {
    let correct = "atomicStore(/* harmless */ &ray_core[ew.chunk_rays + tag].dispatch_workgroups, (ew.chunk_rays + 63u) / 64u);";
    let atomic = "atomic<u32>";
    let check = |count_type: &str, store: &str, extra_store: &str| {
        let source = fixture(count_type, store, extra_store);
        let (module, info) = &*validated("dispatch publication fixture", &source);
        verify_dispatch_publication(module, info)
    };
    assert_eq!(check(atomic, correct, ""), Ok(()));
    assert_eq!(
        check(atomic, "", ""),
        Err("tag publisher must store the atomic dispatch count exactly once")
    );
    assert_eq!(
        check(
            atomic,
            &correct.replace("ew.chunk_rays + tag", "i + tag"),
            ""
        ),
        Err("publication does not address the destination's trailing dispatch record")
    );
    assert_eq!(
        check(atomic, &correct.replace("+ 63u", "+ 1u"), ""),
        Err("publication does not store ceil(chunk_rays / 64)")
    );
    assert_eq!(
        check(
            atomic,
            correct,
            "atomicStore(&ray_core[0u].dispatch_workgroups, 0u);"
        ),
        Err("dispatch count written directly outside the tag publisher")
    );
    assert_eq!(
        check(
            "u32",
            "ray_core[ew.chunk_rays + tag].dispatch_workgroups = 1u;",
            ""
        ),
        Err("dispatch count is not an atomic u32")
    );
}
