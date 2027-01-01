//! Evaluate only the part of cfg that is known in every non-test build.

use super::lex::Token;

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Always,
    Never,
    Unknown,
}

impl State {
    const fn invert(self) -> Self {
        match self {
            Self::Always => Self::Never,
            Self::Never => Self::Always,
            Self::Unknown => Self::Unknown,
        }
    }

    const fn and(self, other: Self) -> Self {
        match (self, other) {
            (Self::Never, _) | (_, Self::Never) => Self::Never,
            (Self::Always, Self::Always) => Self::Always,
            _ => Self::Unknown,
        }
    }
}

fn arguments<'a, 's>(mut tokens: &'a [Token<'s>]) -> impl Iterator<Item = &'a [Token<'s>]> {
    std::iter::from_fn(move || {
        if tokens.is_empty() {
            return None;
        }
        let mut i = 0;
        while i < tokens.len() && tokens[i].word != "," {
            i += tokens[i].span;
        }
        let argument = &tokens[..i];
        tokens = tokens.get(i + 1..).unwrap_or_default();
        Some(argument)
    })
}

fn evaluate(tokens: &[Token<'_>]) -> State {
    let tokens = match tokens {
        [rest @ .., last] if last.word == "," => rest,
        _ => tokens,
    };
    match tokens {
        [one] if one.word == "test" => State::Never,
        [name, open, args @ .., close] if open.word == "(" && close.word == ")" => {
            let mut values = arguments(args).map(evaluate);
            match name.word {
                "not" => values.next().expect("not has a predicate").invert(),
                "all" => values.fold(State::Always, State::and),
                "any" => values
                    .map(State::invert)
                    .fold(State::Always, State::and)
                    .invert(),
                _ => State::Unknown,
            }
        }
        _ => State::Unknown,
    }
}

#[derive(Default)]
pub(super) struct Attributes<'s> {
    pub excluded: bool,
    pub path: Option<&'s str>,
}

impl<'s> Attributes<'s> {
    pub fn add(&mut self, tokens: &[Token<'s>]) {
        match tokens {
            [one] if one.word == "test" => self.excluded = true,
            [name, eq, value] if name.word == "path" && eq.word == "=" => {
                self.path = Some(value.word);
            }
            [name, open, args @ .., close] if open.word == "(" && close.word == ")" => {
                match name.word {
                    "cfg" => self.excluded |= evaluate(args) == State::Never,
                    "cfg_attr" => {
                        let mut parts = arguments(args);
                        let condition = evaluate(parts.next().expect("cfg_attr has a predicate"));
                        for part in parts {
                            if condition == State::Always {
                                self.add(part);
                            } else if condition == State::Unknown {
                                assert!(
                                    !part.iter().any(|token| token.word == "path"),
                                    "cannot resolve a feature-dependent module path"
                                );
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}
