//! Doc facts of the client handshake function and of the README example that calls it.

use super::{Fact, Rel, check, values_after};
use pleochroma_net::client::{self, handshake::handshake};

const README: &str = include_str!("../../README.md");
const CLIENT_MOD: &str = include_str!("../../src/client/mod.rs");
const CLIENT_HANDSHAKE: &str = include_str!("../../src/client/handshake.rs");

/// The README example performs its handshake with `client::handshake_with_hello`, which the
/// `client` module exports; `client::handshake` is a module, so `client::handshake(stream)` is
/// not a call.
#[test]
fn the_readme_example_calls_the_handshake_function_the_client_module_exports() {
    let exported = CLIENT_MOD.contains("handshake_with_hello,")
        || CLIENT_MOD.contains("handshake_with_hello}");
    assert!(
        exported,
        "client/mod.rs no longer re-exports handshake_with_hello"
    );
    // The function the example names must be callable at that path.
    let _: fn(&mut std::io::Cursor<Vec<u8>>, &pleochroma_net::messages::Hello) -> _ =
        client::handshake_with_hello;
    assert!(
        !README.contains("client::handshake("),
        "the README calls the module `client::handshake` as a function"
    );
    check(&[Fact {
        row: "the README example names client::handshake_with_hello",
        file: "README.md",
        stated: values_after(README, "client::handshake"),
        rel: Rel::Equal,
        code: vec!["_with_hello".to_owned()],
    }]);
}

/// The client handshake function exists only as `client::handshake::handshake` (the `client`
/// module re-exports `handshake_with_hello`, not `handshake`), and the module doc links it as
/// `handshake()`: a plain `[`handshake`]` link is ambiguous with the module of the same name
/// `crate::handshake` that the file imports.
#[test]
fn the_client_handshake_function_is_reached_by_its_full_path_and_linked_unambiguously() {
    let _: fn(&mut std::io::Cursor<Vec<u8>>) -> _ = handshake;
    assert!(
        !CLIENT_MOD.contains("pub use handshake::handshake,")
            && !CLIENT_MOD.contains("    handshake, "),
        "client/mod.rs re-exports `handshake` now: the docs may link it by the short path"
    );
    assert!(
        !CLIENT_HANDSHAKE.contains("[`handshake`]"),
        "client/handshake.rs links the function ambiguously as [`handshake`]"
    );
    assert!(CLIENT_HANDSHAKE.contains("[`handshake()`]"));
}
