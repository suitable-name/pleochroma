//! Scenarios use the planner's stone menu positions.

use super::{Breach, Packed, SourceText, breaches_in, calls_of, name_character, sample};

const NAME: &str = "invoke_stone_action";
const RULE: &str = "harness_stone-menu-position";

/// The action is the second argument. Commas inside expressions belong to those expressions.
fn action_argument(arguments: &str) -> Option<&str> {
    let mut depth = 0_usize;
    let mut start = None;
    for (offset, ch) in arguments.char_indices() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.checked_sub(1)?,
            ',' if depth == 0 => {
                if let Some(start) = start.replace(offset + 1) {
                    return Some(&arguments[start..offset]);
                }
            }
            _ => {}
        }
    }
    None
}

fn begins_with_number(value: &str) -> bool {
    value
        .trim_start_matches(['-', '+', '('])
        .starts_with(|ch: char| ch.is_ascii_digit())
}

fn local_number(item: &str) -> Option<&str> {
    let (definition, value) = item.split_once(';')?.0.split_once('=')?;
    let (name, _) = definition.trim_start().split_once(':')?;
    (name.chars().all(name_character) && begins_with_number(value)).then_some(name)
}

fn menu_positions(source: &SourceText) -> Vec<Breach> {
    let packed = Packed::new(source);
    let actions: Vec<_> = calls_of(&packed, NAME)
        .filter_map(|at| {
            let text = action_argument(&packed.text[at + NAME.len() + 1..])?;
            Some((at, text.trim_matches(['(', ')'])))
        })
        .collect();
    let mut breaches: Vec<_> = actions
        .iter()
        .filter(|(_, action)| begins_with_number(action))
        .map(|&(at, _)| packed.breach(source, RULE, at))
        .collect();
    breaches.extend(packed.words("const").filter_map(|at| {
        let name = local_number(&packed.text[at + "const".len()..])?;
        (name.split('_').any(|word| word == "LOCK")
            || actions.iter().any(|&(_, action)| action == name))
        .then(|| packed.breach(source, RULE, at))
    }));
    breaches
}

#[test]
fn no_scenario_writes_the_place_of_a_menu_row() {
    for (text, expected) in [
        ("model.invoke_stone_action(row(1, 2), 3, input);", 1),
        ("model.invoke_stone_action(0, harness_support::stone_menu::LOCK, input);", 0),
        ("const LOCK_ACTION: i32 = 3; model.invoke_stone_action(0, LOCK_ACTION, input);", 1),
        ("const OWN: i32 = 1; model.invoke_stone_action(0, OWN, input);", 1),
        ("model.invoke_stone_action(Default::default(), Default::default(), input);", 0),
        ("// model.invoke_stone_action(0, 3, input);", 0),
    ] {
        assert_eq!(menu_positions(&sample(text)).len(), expected, "{text}");
    }

    assert_eq!(
        breaches_in("tests/ui_harness", menu_positions),
        [] as [Breach; 0]
    );
}
