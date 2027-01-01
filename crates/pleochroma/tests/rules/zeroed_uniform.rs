//! Where the sources build the transport uniform from zero, and whether each such site sets the
//! sky axis before it reads the uniform.

use pleochroma_rules::code_view;

/// The uniform's type name.
const UNIFORM: &str = "GpuTransportParams";

/// Whether the statement builds the uniform from zero.
fn builds_from_zero(statement: &str) -> bool {
    let turbofish = format!("zeroed::<{UNIFORM}>()");
    statement.contains(&turbofish)
        || (statement.contains(UNIFORM) && statement.contains("zeroed()"))
}

/// Whether `statement` names the binding `name` as a word of its own.
fn mentions(statement: &str, name: &str) -> bool {
    statement
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .any(|word| word == name)
}

/// The name a `let` statement binds.
fn bound_name(statement: &str) -> Option<&str> {
    let after = &statement[statement.rfind("let ")? + 4..];
    let after = after.trim_start();
    let after = after.strip_prefix("mut ").unwrap_or(after).trim_start();
    after
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .next()
        .filter(|name| !name.is_empty())
}

/// One entry per site of the file that builds the uniform from zero: `true` when the first
/// statement after it that names the binding assigns its `sky_axis`. Comments and literals do
/// not count.
pub fn zeroed_sites(path: &str, text: &str) -> Vec<bool> {
    let code = code_view(path, text);
    let statements: Vec<&str> = code.split(';').collect();
    let mut sites = Vec::new();
    for (index, statement) in statements.iter().enumerate() {
        if !builds_from_zero(statement) {
            continue;
        }
        let filled = bound_name(statement).is_some_and(|name| {
            let assignment = format!("{name}.sky_axis = ");
            statements[index + 1..]
                .iter()
                .find(|later| mentions(later, name))
                .is_some_and(|first| first.trim_start().starts_with(&assignment))
        });
        sites.push(filled);
    }
    sites
}

/// The check finds a filled site, and rejects one whose only mention of the axis is a comment,
/// one that uploads before it sets the axis and one without a binding.
#[test]
fn the_zeroed_uniform_check_reads_code_not_comments() {
    let zeroed = format!("let mut p: {UNIFORM} = bytemuck::Zeroable::zeroed();\n");
    let sites = |rest: &str| zeroed_sites("x.rs", &format!("fn f() {{\n{zeroed}{rest}}}\n"));
    assert_eq!(sites("p.sky_axis = UP;\nupload(&p);\n"), [true]);
    assert_eq!(sites("// p.sky_axis = UP;\nupload(&p);\n"), [false]);
    assert_eq!(sites("upload(&p);\np.sky_axis = UP;\n"), [false]);
    assert_eq!(sites("p.max_bounces = 1;\np.sky_axis = UP;\n"), [false]);
    let unbound = format!("fn f() {{ upload(&bytemuck::zeroed::<{UNIFORM}>()); }}\n");
    assert_eq!(zeroed_sites("x.rs", &unbound), [false]);
}
