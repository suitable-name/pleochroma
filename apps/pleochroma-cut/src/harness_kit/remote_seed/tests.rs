//! Tests of the remote of a recording run.

use super::*;
use std::{cell::RefCell, net::TcpListener, sync::Mutex};

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|&name| name.to_owned()).collect()
}

/// The seed of `text` and the addresses `reach` was asked for; every address answers.
fn answered(text: &str) -> (RemoteSeed, Vec<String>) {
    let asked = RefCell::new(Vec::new());
    let seed = seed_from_text(text, &|addresses: &[String]| {
        asked.replace(addresses.to_vec());
        true
    })
    .expect("a readable remote");
    (seed, asked.into_inner())
}

#[test]
fn every_saved_host_is_a_private_word() {
    let (seed, asked) = answered(
        r#"
[settings.remote]
addresses = ["first.example:7878", "second.example:7878", "[2001:db8::7]:7878"]

[settings.remote.connection]
name = "Attic Box"
address = "first.example:7878"
"#,
    );
    assert_eq!(
        seed.private_words,
        names(&["attic box", "first.example", "second.example", "2001:db8::7"])
    );
    let saved = [
        "first.example:7878",
        "second.example:7878",
        "[2001:db8::7]:7878",
    ];
    assert_eq!(asked, names(&saved));
    let held = [
        "Render Server",
        "live_compute_target = \"Both\"",
        "enabled = false",
    ];
    for text in held.into_iter().chain(saved) {
        assert!(seed.seed.contains(text), "{text} is not in {}", seed.seed);
    }
    assert!(!seed.seed.contains("Attic Box"), "{}", seed.seed);

    let (seed, asked) = answered(
        r#"
[settings.remote]
addresses = ["a.example:1", "b.example:1", "c.example:1", "d.example:1"]

[settings.remote.connection]
name = "Attic Box"
address = "old.example:7878"
"#,
    );
    assert_eq!(
        seed.private_words,
        names(&[
            "attic box",
            "old.example",
            "a.example",
            "b.example",
            "c.example",
            "d.example"
        ])
    );
    assert_eq!(asked, names(&["a.example:1", "b.example:1", "c.example:1"]));

    let (seed, asked) = answered(
        "[settings.remote.connection]\nname = \"\"\naddress = \"plainhost\"\n",
    );
    assert_eq!(seed.private_words, names(&["plainhost"]));
    assert_eq!(asked, names(&["plainhost"]));
}

#[test]
fn the_remote_is_used_when_any_saved_address_answers() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback listener");
    let good = listener.local_addr().expect("the listener's address");
    let (release, stalled) = mpsc::channel::<()>();
    let stalled = Mutex::new(stalled);
    let both = names(&["stalled.example:1", "good.example:1"]);
    let limit = Duration::from_secs(5);
    assert!(any_reachable_within(&both, limit, move |name| {
        if name == "stalled.example:1" {
            // Blocks until the test drops its end.
            stalled.lock().map(|receiver| receiver.recv().ok()).ok();
            Ok(Vec::new())
        } else {
            Ok(vec![good])
        }
    }));
    assert!(!any_reachable_within(&both, limit, |_| {
        Err(io::Error::other("no such name"))
    }));
    assert!(!any_reachable_within(&both, limit, |_| Ok(Vec::new())));
    assert!(!any_reachable_within(&[], limit, |_| Ok(Vec::new())));
    drop(release);
}

#[test]
fn a_lookup_that_never_answers_ends_with_the_deadline() {
    let (keep_alive, stalled) = mpsc::channel::<()>();
    let stalled = Mutex::new(stalled);
    let answered = any_reachable_within(
        &names(&["stalled.invalid:1"]),
        Duration::ZERO,
        move |_| {
            stalled.lock().map(|receiver| receiver.recv().ok()).ok();
            Ok(Vec::new())
        },
    );
    drop(keep_alive);
    assert!(!answered);
}

#[test]
fn an_error_never_quotes_the_settings_file() {
    let cases = [
        (
            "[settings.remote.connection\naddress = \"203.0.113.77:4242\" = =\n",
            true,
            "the settings file is not valid TOML",
        ),
        (
            "[settings]",
            true,
            "the settings file has no [settings.remote]",
        ),
        (
            "[settings.remote]\naddresses = \"203.0.113.77:4242\"\n",
            true,
            "the [settings.remote] of the settings file cannot be read",
        ),
        (
            "[settings.remote.connection]\nname = \"203.0.113.77\"\n",
            true,
            "the remote has no address",
        ),
        (
            "[settings.remote.connection]\naddress = \"203.0.113.77:4242\"\n",
            false,
            "the remote does not answer",
        ),
    ];
    for (text, answer, sentence) in cases {
        let error = seed_from_text(text, &|_| answer).err().unwrap_or_default();
        assert_eq!(error, sentence, "{text}");
        assert!(!error.contains("203.0.113"), "{error}");
    }
}
