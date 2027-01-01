//! How click passes forward and judge their outcome.

use super::{Breach, Function, Packed, SourceText, name_character, sample, source, sources};

/// A click pass whose counts nobody judges.
const UNFINISHED: &str = "harness_unfinished-pass";

/// The press calls of a whole click pass.
const PASS_CALLS: [&str; 5] = [
    ".smoke_main(",
    ".smoke_main_with(",
    ".smoke_main_launching(",
    ".smoke_secondary(",
    ".smoke_secondary_launching(",
];

const SMOKE_WRAPPER: &str = "src/harness_kit/smoke.rs";
const WRAPPER_BODY: &str = r#"
    pub fn run(host: &mut dyn SmokeHost, smoke: &Smoke) -> SmokeStats {
        let captures = CaptureScope::enter(format!("smoke {}", smoke.state), CaptureKind::Smoke);
        uiprobe::smoke::run(&mut ScopedSmoke { host, captures: &captures }, smoke)
    }"#;

fn wrapper_forwards(source: &SourceText) -> bool {
    if source.path() != SMOKE_WRAPPER {
        return false;
    }
    let copied = |text: &str| Packed::pack(text).text;
    crate::settle::spoken_body(source, "pub fn run(")
        .is_some_and(|body| copied(&body) == copied(WRAPPER_BODY))
}

fn args_end(code: &str, from: usize) -> Option<usize> {
    let mut depth = 1;
    for (offset, ch) in code[from..].char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(from + offset + 1);
                }
            }
            _ => {}
        }
    }
    None
}

fn block_depth(code: &str) -> isize {
    code.chars().fold(0, |depth, ch| match ch {
        '{' => depth + 1,
        '}' => depth - 1,
        _ => depth,
    })
}

fn judged_smoke(packed: &Packed, function: &Function, at: usize) -> bool {
    let text = &packed.text;
    let Some(end) = args_end(text, at + "smoke::run(".len()) else {
        return false;
    };
    let before = &text[function.open + 1..at];
    before.match_indices("let ").any(|(start, _)| {
        let left = function.open + 1 + start;
        let binding = &text[left + "let ".len()..at];
        let Some((name, rhs)) = binding.split_once('=') else {
            return false;
        };
        if !name.starts_with(|ch: char| ch.is_ascii_alphabetic()) || !name.chars().all(name_character) {
            return false;
        }
        let after = if rhs.is_empty() {
            end
        } else if rhs.starts_with('{')
            && packed.block_end(left + "let ".len() + name.len() + 1) == Some(end)
        {
            end + 1
        } else {
            return false;
        };
        if !text[after..].starts_with(';') {
            return false;
        }
        let rest = &text[after + 1..function.end];
        let used = format!("&{name}");
        let shadowed = format!("let {name}=");
        rest.match_indices("finish_pass(").any(|(call, _)| {
            let start = call + "finish_pass(".len();
            let Some(end) = args_end(rest, start) else {
                return false;
            };
            !rest[..call].contains(&shadowed) && block_depth(&rest[..call]) == 0
                && rest[start..end - 1].split(',').nth(2) == Some(used.as_str())
        })
    })
}

/// The click engine runs whose counts are not judged, and the passes that are thrown away.
fn unfinished_passes(source: &SourceText) -> Vec<Breach> {
    let packed = Packed::new(source);
    let mut found = Vec::new();
    for function in packed.functions() {
        let body = &packed.text[function.open..=function.end];
        for (run, _) in body.match_indices("smoke::run(") {
            let at = function.open + run;
            let raw = body[..run].ends_with("uiprobe::");
            let judged = if raw {
                packed.text[function.start..].starts_with("fn run(host:") && wrapper_forwards(source)
            } else {
                judged_smoke(&packed, &function, at)
            };
            if !judged {
                found.push(packed.breach(source, UNFINISHED, at));
            }
        }
    }
    found.extend(
        packed
            .statements()
            .into_iter()
            .filter(|(_, statement, _)| {
                let thrown =
                    statement.starts_with("let _stats=") || statement.starts_with("let _=");
                thrown && PASS_CALLS.iter().any(|call| statement.contains(call))
            })
            .map(|(start, _, _)| packed.breach(source, UNFINISHED, start)),
    );
    found
}

pub(super) fn check() {
    let cases = [
        ("fn a() { let s = smoke::run(h, c); finish_pass(ctx, l, &s, before); }", 0),
        ("fn a() { let s = smoke::run(h, c); }", 1),
        ("fn a() { let s = { prep(); smoke::run(h, c) }; finish_pass(ctx, l, &s, before); }", 0),
        ("fn a() { let _ = smoke::run(h, c); finish_pass(ctx, l, &s, before); }", 1),
        ("fn a() { let s = smoke::run(h, c); finish_pass(ctx, l, &other, before); }", 1),
        ("fn a() { let s = smoke::run(h, c); if false { finish_pass(ctx, l, &s, before); } }", 1),
        ("fn a() { let s = smoke::run(h, c); let t = smoke::run(h, c); finish_pass(ctx, l, &t, before); }", 1),
        ("fn a() { let s = smoke::run(h, c); let s = other(); finish_pass(ctx, l, &s, before); }", 1),
        ("fn a() { finish_pass(ctx, l, &s, before); let s = smoke::run(h, c); }", 1),
        ("fn a() { smoke::run(h, c); } fn b() { finish_pass(ctx, l, &s, before); }", 1),
        ("fn a() { let _stats = ctx.smoke_main(\"x\", p); }", 1),
        ("fn a() { let _ = ctx.smoke_main(\"x\", p); }", 1),
        ("fn a() { let _stats = ctx.smoke_main_with(\"x\", p); }", 1),
        ("fn a() { let _ = ctx.smoke_secondary(\"x\", p); }", 1),
        ("fn a() { let _stats = ctx.smoke_secondary_launching(\"x\", p); }", 1),
        ("fn a() { let _stats = ctx.smoke_main_launching(\"x\", p); }", 1),
        ("fn a() { ctx.smoke_main(\"x\", p); }", 0),
        ("// smoke::run(", 0),
        ("", 0),
    ];
    for (text, expected) in cases {
        assert_eq!(unfinished_passes(&sample(text)).len(), expected, "{text}");
    }

    let wrapper = source(SMOKE_WRAPPER);
    assert!(wrapper_forwards(&wrapper));
    assert_eq!(wrapper.code().matches("uiprobe::smoke::run(").count(), 1);
    for changed in [
        WRAPPER_BODY.replace(", smoke)", ", different_smoke)"),
        WRAPPER_BODY.replace("}, smoke)", "}, smoke); SmokeStats::default()"),
    ] {
        let sample = SourceText::new(SMOKE_WRAPPER, &changed).expect("a broken wrapper");
        assert!(!wrapper_forwards(&sample));
        assert_eq!(unfinished_passes(&sample).len(), 1);
    }
    let wrong_home = sample(WRAPPER_BODY);
    assert!(!wrapper_forwards(&wrong_home));
    assert_eq!(unfinished_passes(&wrong_home).len(), 1);

    let mut runners = 0;
    let mut breaches = Vec::new();
    for folder in ["tests/ui_harness", "src/harness_kit"] {
        for file in sources(folder, "rs") {
            breaches.extend(unfinished_passes(&file));
            let packed = Packed::new(&file);
            runners += packed
                .functions()
                .iter()
                .filter(|function| {
                    packed.text[function.open..=function.end].contains("smoke::run(")
                })
                .count();
        }
    }
    assert_eq!(breaches, [] as [Breach; 0]);
    assert!(runners >= 4, "only {runners} functions run the click engine");
}

