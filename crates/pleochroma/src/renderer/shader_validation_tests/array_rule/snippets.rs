//! The array-rule scanner on literal WGSL snippets: it reports
//! every forbidden form and none of the allowed ones.
//!
//! This is a child of `shader_array_rule_tests`.

use super::{ArrayRuleKind, ArrayRuleViolation, array_rule_violations};

/// The bindings every snippet shares: an output buffer, a record type with an array member and a
/// storage buffer of those records.
const HEAD: &str = "\
@group(0) @binding(0) var<storage, read_write> out: array<f32>;
struct S { v: array<f32, 8>, n: u32 }
@group(0) @binding(1) var<storage, read> cases: array<S>;
";

/// The violations of a complete module: the shared head, the `helpers`, and a compute entry point
/// whose body is `body` (the global index is `i`).
fn scan(helpers: &str, body: &str) -> Vec<ArrayRuleViolation> {
    let source = format!(
        "{HEAD}{helpers}\n@compute @workgroup_size(1)\n\
         fn main(@builtin(global_invocation_id) gid: vec3<u32>) {{ let i = gid.x; {body} }}\n"
    );
    array_rule_violations("snippet", &source)
}

/// Whether `violations` hold one of `kind` (named `name` when given).
fn has(violations: &[ArrayRuleViolation], kind: ArrayRuleKind, name: Option<&str>) -> bool {
    violations
        .iter()
        .any(|v| v.kind == kind && name.is_none_or(|n| v.name.as_deref() == Some(n)))
}

/// A function-scope array variable is a violation, however it is declared.
#[test]
fn a_local_array_variable_is_reported() {
    let typed = scan(
        "",
        "var a: array<f32, 8> = array<f32, 8>(); out[i] = a[i % 8u];",
    );
    assert!(has(&typed, ArrayRuleKind::Local, Some("a")), "{typed:?}");
    let inferred = scan("", "var a = array<f32, 2>(1.0, 2.0); out[0] = a[i % 2u];");
    assert!(
        has(&inferred, ArrayRuleKind::Local, Some("a")),
        "{inferred:?}"
    );
    let value = scan("", "let a = array<f32, 2>(1.0, 2.0); out[0] = a[i % 2u];");
    assert!(
        !value.is_empty(),
        "a `let` array indexed at run time passes"
    );
}

/// A pointer to an array, written over several lines, is a violation; the
/// line-by-line scan would miss it. A by-value array and an array result are violations too.
#[test]
fn array_parameters_and_results_are_reported() {
    let pointer = scan(
        "fn f(\n    p: ptr<function, array<f32, 8>>,\n) -> f32 { return (*p)[0]; }",
        "var t: array<f32, 8> = array<f32, 8>(); out[0] = f(&t);",
    );
    assert!(
        has(&pointer, ArrayRuleKind::Argument, Some("p")),
        "{pointer:?}"
    );
    let by_value = scan(
        "fn f(a: array<f32, 8>) -> f32 { return a[0]; }",
        "out[0] = f(array<f32, 8>());",
    );
    assert!(
        has(&by_value, ArrayRuleKind::Argument, Some("a")),
        "{by_value:?}"
    );
    let result = scan(
        "fn f() -> array<f32, 8> { return array<f32, 8>(); }",
        "let r = f(); out[0] = r[0];",
    );
    assert!(has(&result, ArrayRuleKind::Result, None), "{result:?}");
}

/// A struct with an array member is an array: as a local, a pointer parameter, a by-value
/// parameter and a result.
#[test]
fn a_record_with_an_array_member_counts_as_an_array() {
    let local = scan("", "var s = S(); out[0] = s.v[i % 8u];");
    assert!(has(&local, ArrayRuleKind::Local, Some("s")), "{local:?}");
    let pointer = scan(
        "fn f(s: ptr<function, S>) -> u32 { return (*s).n; }",
        "var s = S(); out[0] = f32(f(&s));",
    );
    assert!(
        has(&pointer, ArrayRuleKind::Argument, Some("s")),
        "{pointer:?}"
    );
    let by_value = scan(
        "fn g(s: S) -> u32 { return s.n; }",
        "out[0] = f32(g(cases[i]));",
    );
    assert!(
        has(&by_value, ArrayRuleKind::Argument, Some("s")),
        "{by_value:?}"
    );
    let result = scan(
        "fn h() -> S { return S(); }",
        "let r = h(); out[0] = f32(r.n);",
    );
    assert!(has(&result, ArrayRuleKind::Result, None), "{result:?}");
}

/// A whole-record load, a storage array passed by value and a whole-table copy or reset
/// of a private table are values that hold an array.
#[test]
fn whole_array_values_are_reported() {
    let record = scan("", "let c = cases[i]; out[0] = c.v[0];");
    assert!(has(&record, ArrayRuleKind::Value, None), "{record:?}");
    let passed = scan(
        "struct M { bands: array<f32, 4> }\n\
         @group(0) @binding(2) var<storage, read> material: M;\n\
         fn f(a: array<f32, 4>) -> f32 { return a[0]; }",
        "out[0] = f(material.bands);",
    );
    assert!(has(&passed, ArrayRuleKind::Value, None), "{passed:?}");
    assert!(
        has(&passed, ArrayRuleKind::Argument, Some("a")),
        "{passed:?}"
    );
    let table = "var<private> T: array<f32, 8> = array<f32, 8>();";
    let copy = scan(table, "let t = T; out[0] = t[0];");
    assert!(has(&copy, ArrayRuleKind::Value, None), "{copy:?}");
    let reset = scan(table, "T = array<f32, 8>(); out[0] = T[0];");
    assert!(has(&reset, ArrayRuleKind::Value, None), "{reset:?}");
}

/// A function-scope `var` without an initialiser is reported by name.
#[test]
fn an_uninitialised_var_is_reported() {
    let violations = scan("", "var x: f32; x = 1.0; out[0] = x;");
    assert!(
        has(&violations, ArrayRuleKind::Uninitialised, Some("x")),
        "{violations:?}"
    );
    assert!(
        violations
            .iter()
            .any(|v| v.kind == ArrayRuleKind::Uninitialised && v.function == "main"),
        "{violations:?}"
    );
}

/// The `(function, variable)` pairs reported as uninitialised in the snippet with `body` as the
/// entry point's body.
fn uninitialised(helpers: &str, body: &str) -> Vec<(String, String)> {
    scan(helpers, body)
        .into_iter()
        .filter(|v| v.kind == ArrayRuleKind::Uninitialised)
        .map(|v| (v.function, v.name.unwrap_or_default()))
        .collect()
}

/// Fails when a declaration is only seen with a space after `var`, on one line
/// or as a statement of its own. Each snippet passes naga; only the initialiser is missing.
#[test]
fn every_spelling_of_a_missing_initialiser_is_reported_once() {
    let found = [("main".to_owned(), "x".to_owned())];
    for declaration in [
        "var x: f32;",
        "var\tx: f32;",
        "var\nx: f32;",
        "var\r\n    x\n    : f32\n    ;",
        "var/* /* nested */ */x: f32;",
        "var // why\n x: f32;",
        "var<function> x: f32;",
        "var < function >\nx: f32;",
    ] {
        let body = format!("{declaration} x = 1.0; out[0] = x;");
        assert_eq!(uninitialised("", &body), found, "{declaration:?}");
    }
    let loops = "for (var k: u32; k < 2u; k = k + 1u) { out[k] = 1.0; }";
    assert_eq!(
        uninitialised("", loops),
        [("main".to_owned(), "k".to_owned())]
    );
    let helper = "fn f() -> f32 { var y: f32; y = 1.0; return y; }";
    assert_eq!(
        uninitialised(helper, "out[0] = f();"),
        [("f".to_owned(), "y".to_owned())]
    );
}

/// Fails when initialised, commented-out or module-scope declarations are
/// reported.
#[test]
fn initialised_commented_and_module_declarations_are_not_reported() {
    for body in [
        "var x: f32 = 1.0; out[0] = x;",
        "var\tx\n: f32\n=\nf32(i); out[0] = x;",
        "var<function> x = out[0]; out[0] = x;",
        "for (var k = 0u; k < 2u; k = k + 1u) { out[k] = 1.0; }",
        "for (var k: u32 = i; k < 2u; k = k + 1u) { out[k] = 1.0; }",
        "// var x: f32;\n /* var y: f32; */ out[0] = 1.0;",
    ] {
        assert_eq!(
            uninitialised("", body),
            [] as [(String, String); 0],
            "{body:?}"
        );
    }
    let module = "var<private> T: array<f32, 4>;\nvar<workgroup> W: array<f32, 4>;";
    assert_eq!(
        uninitialised(module, "out[0] = T[i % 4u] + W[0];"),
        [] as [(String, String); 0]
    );
}

/// The allowed form reports nothing: private and workgroup tables read and written element
/// by element, a storage buffer of records read as `cases[i].v[k]`, a record without arrays passed
/// and returned, `arrayLength`, and initialised vars.
#[test]
fn the_table_form_is_not_reported() {
    let helpers = "struct P { a: f32, b: f32 }\n\
        var<private> T: array<f32, 8> = array<f32, 8>();\n\
        var<workgroup> W: array<f32, 64>;\n\
        @group(0) @binding(3) var<storage, read_write> buf: array<f32>;\n\
        fn g(p: P) -> P { return P(p.b, p.a); }";
    let body = "for (var k = 0u; k < 8u; k = k + 1u) { T[k] = f32(k); }\n\
        var sum = 0.0;\n\
        for (var k = 0u; k < 8u; k = k + 1u) { sum = sum + T[k] + cases[i].v[k]; }\n\
        W[i % 64u] = sum;\n\
        let x = cases[i].n;\n\
        var m = g(P(1.0, 2.0));\n\
        out[0] = sum + f32(x) + m.a + W[0] + f32(arrayLength(&buf));";
    let violations = scan(helpers, body);
    assert!(violations.is_empty(), "{violations:?}");
}

/// A private table is scratch: a zero-valued one is accepted, one with literal elements (the
/// `ZONE_GL_X` form) is reported by the predicate `no_private_table_carries_constant_data` uses.
#[test]
fn a_private_table_with_literal_elements_is_reported() {
    let module_of = |table: &str| {
        let source = format!(
            "{HEAD}{table}\n@compute @workgroup_size(1)\n\
             fn main(@builtin(global_invocation_id) gid: vec3<u32>) {{ out[0] = T[gid.x % 4u]; }}\n"
        );
        super::validated("snippet", &source)
    };
    let zero = module_of("var<private> T: array<f32, 4> = array<f32, 4>();");
    assert_eq!(
        super::private_tables_with_data(&zero.0),
        Vec::<String>::new()
    );
    let literal = module_of("var<private> T: array<f32, 4> = array<f32, 4>(0.1, 0.2, 0.3, 0.4);");
    assert_eq!(super::private_tables_with_data(&literal.0), ["T"]);
}

/// A violation prints its unit, function, kind, name and type.
#[test]
fn a_violation_prints_all_its_fields() {
    let violations = scan(
        "fn f(\n    p: ptr<function, array<f32, 8>>,\n) -> f32 { return (*p)[0]; }",
        "var t: array<f32, 8> = array<f32, 8>(); out[0] = f(&t);",
    );
    let text = violations
        .iter()
        .find(|v| v.kind == ArrayRuleKind::Argument)
        .expect("the pointer parameter is reported")
        .to_string();
    for part in ["snippet", "fn f", "Argument", " p ", "array"] {
        assert!(text.contains(part), "`{part}` is missing from `{text}`");
    }
}
