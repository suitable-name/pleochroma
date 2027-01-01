//! The two halo sites of a rough polish (`surface_begin`, `surface_finish_event`), each read in
//! its own function: the lobe's anisotropy gates the scratch draw, and the frame is given that
//! flag and the drawn direction. The ground arm's own draw is not part of either.

use naga::{BinaryOperator, Expression, Literal, Module, Statement};

use super::{
    module_cache::{validated, visit_statements},
    oriented_ir::{Call, MEGAKERNEL, calls, function, name_of, parse, unit},
};

const SITES: [&str; 2] = ["surface_begin", "surface_finish_event"];
const CPU: &str = include_str!("../../optics/raytracer/surface/dispatch.rs");

/// The one call of `name` among the calls of the function `site`.
fn only_call<'a, 'f>(
    module: &Module,
    found: &'a [Call<'f>],
    site: &str,
    name: &str,
) -> Result<&'a Call<'f>, String> {
    let matching: Vec<&Call<'f>> = found
        .iter()
        .filter(|call| name_of(module, call.callee) == name)
        .collect();
    match matching.as_slice() {
        [call] => Ok(call),
        _ => Err(format!("{site} calls `{name}` {} times", matching.len())),
    }
}

/// The halo frame of the function `site`, or what is wrong with it.
fn halo_site(module: &Module, site: &str) -> Result<(), String> {
    let body = function(module, site)?;
    let mut found = Vec::new();
    calls(&body.body, &mut Vec::new(), &mut found);
    let frame = only_call(module, &found, site, "ground_frame_new")?;
    let draw = only_call(module, &found, site, "surf_across_scratches")?;

    // The flag: `surf_anisotropy(..) > 1.0`.
    let flag = frame.arguments[2];
    let reads_anisotropy = matches!(
        body.expressions[flag],
        Expression::Binary { op: BinaryOperator::Greater, left, right }
            if matches!(body.expressions[left],
                Expression::CallResult(callee) if name_of(module, callee) == "surf_anisotropy")
                && matches!(body.expressions[right],
                    Expression::Literal(Literal::F32(one)) if one.to_bits() == 1.0f32.to_bits())
    );
    if !reads_anisotropy {
        return Err(format!(
            "{site}: the frame's flag is not the anisotropy test"
        ));
    }
    if draw.guards.last() != Some(&flag) {
        return Err(format!("{site}: the scratch draw is not gated by the flag"));
    }

    // The direction: a load of the variable the gated draw is stored in.
    let Expression::Load { pointer } = body.expressions[frame.arguments[1]] else {
        return Err(format!(
            "{site}: the frame's direction is not the drawn one"
        ));
    };
    let drawn = draw.result.ok_or("the draw returns nothing")?;
    let mut stores_draw = false;
    visit_statements(&body.body, &mut |statement| {
        if let Statement::Store { pointer: to, value } = *statement {
            stores_draw |= to == pointer && value == drawn;
        }
    });
    if !stores_draw || draw.at > frame.at {
        return Err(format!(
            "{site}: the frame's direction is not the drawn one"
        ));
    }
    Ok(())
}

/// The shipped megakernel with line endings normalised.
fn shipped() -> String {
    unit(MEGAKERNEL).replace("\r\n", "\n")
}

/// `source` with occurrence `nth` of `count` occurrences of `from` replaced by `to`.
fn replace_nth(source: &str, from: &str, to: &str, nth: usize, count: usize) -> String {
    let sites: Vec<usize> = source.match_indices(from).map(|(at, _)| at).collect();
    assert_eq!(sites.len(), count, "`{from}`");
    let mut changed = source.to_owned();
    changed.replace_range(sites[nth]..sites[nth] + from.len(), to);
    changed
}

/// The frame call both sites ship.
const FRAME: &str = "let frame = ground_frame_new(n_side, across, has_across);";

/// Fails when either site reads another flag, passes another direction
/// or draws outside its gate, even though the other site and a comment spell it correctly. The
/// CPU twin draws under the same gate.
#[test]
fn each_halo_site_is_checked_on_its_own() {
    let module = validated(MEGAKERNEL, unit(MEGAKERNEL));
    for site in SITES {
        halo_site(&module.0, site).expect("the shipped site");
    }

    let source = shipped();
    let comment = format!("// {FRAME}\n    let frame = ground_frame_new");
    let begin_gate = "if (has_across) {\n        across = surf_across_scratches(w,";
    let finish_gate = "if (has_across) {\n            across = surf_across_scratches(word,";
    let mut broken = Vec::new();
    for (nth, gate) in [begin_gate, finish_gate].into_iter().enumerate() {
        for wrong in ["(n_side, across, true);", "(n_side, n_side, has_across);"] {
            let to = format!("{comment}{wrong}");
            broken.push((nth, replace_nth(&source, FRAME, &to, nth, 2)));
        }
        let open = gate.replacen("has_across", "true", 1);
        broken.push((nth, replace_nth(&source, gate, &open, 0, 1)));
    }
    assert_eq!(broken.len(), 6);
    for (nth, changed) in broken {
        let module = parse("changed halo site", &changed);
        let error = halo_site(&module.0, SITES[nth]).expect_err("a broken site passes");
        assert!(error.starts_with(SITES[nth]), "{error}");
        halo_site(&module.0, SITES[1 - nth]).expect("the other site is untouched");
    }

    let roughness = CPU
        .split_once("fn roughness_event(")
        .and_then(|(_, rest)| rest.split_once("\n}"))
        .expect("the CPU twin declares roughness_event")
        .0;
    let squeezed: String = roughness.split_whitespace().collect();
    assert!(squeezed.contains("(surface.anisotropy()>1.0).then(||across_scratches("));
}

#[cfg(all(not(target_arch = "wasm32"), feature = "gpu"))]
mod device;
