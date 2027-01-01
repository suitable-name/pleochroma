//! Tests of the scrubber, and the sample secrets the other log tests use.

use super::scrub;

/// A pairing token the way the coordinator makes them (built here, not written out).
pub(super) fn sample_token() -> String {
    format!("GW1-{}-{}-{}", "ABCDEFGHJK", "LMNPQRSTUV", "WXYZ234567")
}

pub(super) fn sample_link() -> String {
    format!(
        "pleochroma://pair?v=1&host=192.168.1.5&port=7878&t={}",
        sample_token()
    )
}

pub(super) fn sample_pem() -> String {
    [
        "-----BEGIN PRIVATE KEY-----",
        "MIIEvQIBADANBgkqhkiG9w0BAQEFAASC",
        "Zm9vYmFyYmF6",
        "-----END PRIVATE KEY-----",
    ]
    .join("\n")
}

#[test]
fn scrub_removes_tokens_links_and_keys() {
    let token = sample_token();
    let out = scrub(&format!("issued {token} for the phone"));
    assert!(!out.contains("GW1-ABCDEFGH"), "{out}");
    assert!(out.starts_with("issued GW1-[removed] for"), "{out}");

    let link = sample_link();
    let out = scrub(&format!("link ({link}) shown"));
    assert!(!out.contains("host=") && !out.contains("GW1-"), "{out}");
    assert_eq!(out, "link (pleochroma://pair?[removed]) shown");
    assert_eq!(
        scrub("PLEOCHROMA://PAIR?x=1 done"),
        "pleochroma://pair?[removed] done"
    );

    let pem = sample_pem();
    let out = scrub(&format!("key {pem} after"));
    assert!(!out.contains("MIIEvQ") && !out.contains("BEGIN"), "{out}");
    assert_eq!(out, "key [private key removed] after");
    let rsa = pem
        .replace("BEGIN PRIVATE", "BEGIN RSA PRIVATE")
        .replace("END PRIVATE", "END RSA PRIVATE");
    assert_eq!(scrub(&rsa), "[private key removed]");
    // No END line: everything after the header goes.
    assert_eq!(
        scrub("x -----BEGIN PRIVATE KEY-----\nMIIE"),
        "x [private key removed]"
    );
}

#[test]
fn scrub_removes_lower_and_mixed_case_tokens() {
    let token = sample_token();
    let lower = token.to_ascii_lowercase();
    let out = scrub(&format!("issued {lower} for the phone"));
    assert_eq!(out, "issued GW1-[removed] for the phone");
    let mixed = format!("Gw1-{}", &token[4..]);
    assert_eq!(scrub(&mixed), "GW1-[removed]");
    assert_eq!(scrub("id=gw1-short"), "id=gw1-short");
}

/// The console scrubber works on formatted text, so it hides the value of a secret-named
/// field itself: quoted or bare, also between the style sequences of a colored console.
#[test]
fn scrub_hides_secret_named_fields() {
    assert_eq!(
        scrub("claim ok pairing_token=\"abc def\" device=\"S23\""),
        "claim ok pairing_token=<removed> device=\"S23\""
    );
    assert_eq!(
        scrub("x password=hunter2 next=1"),
        "x password=<removed> next=1"
    );
    assert_eq!(
        scrub("secret=\"a \\\" b\" tail=ok"),
        "secret=<removed> tail=ok"
    );
    // A colored console: ESC[3mnameESC[0mESC[2m=ESC[0mvalue.
    let colored = "\u{1b}[3mpassphrase\u{1b}[0m\u{1b}[2m=\u{1b}[0m\"swordfish\" \u{1b}[3mid\u{1b}[0m\u{1b}[2m=\u{1b}[0m7";
    let out = scrub(colored);
    assert!(!out.contains("swordfish"), "{out}");
    assert!(out.contains("=\u{1b}[0m<removed>"), "{out}");
    assert!(out.ends_with("=\u{1b}[0m7"), "{out}");
    // Names that only look similar stay as they are; so does a lone `=`.
    assert_eq!(scrub("tokens=5 a = b"), "tokens=5 a = b");
    assert_eq!(scrub("secret="), "secret=");
}

/// A `BEGIN` line that is no key header must not swallow the key header after it.
#[test]
fn scrub_finds_a_private_key_after_a_begin_line_that_is_no_header() {
    let text = format!("-----BEGIN broken\n{}\nafter", sample_pem());
    let out = scrub(&text);
    assert!(!out.contains("MIIEvQ") && !out.contains("Zm9v"), "{out}");
    assert_eq!(out, "-----BEGIN broken\n[private key removed]\nafter");
    // A certificate header followed by a key header on the same line.
    let out = scrub(&format!("-----BEGIN CERTIFICATE {}", sample_pem()));
    assert!(!out.contains("MIIEvQ"), "{out}");
    // A header cut off before its closing dashes is still a key.
    assert_eq!(
        scrub("x -----BEGIN PRIVATE KEY\nMIIE"),
        "x [private key removed]"
    );
}

/// A real token (five-symbol groups from `token::encode`), the same retyped with
/// spaces or line breaks, and a lower-case one are all removed.
#[test]
fn scrub_follows_the_token_decoders_grammar() {
    let real = pleochroma_net::token::encode(&[7u8; 32], &[9u8; 32]);
    assert!(pleochroma_net::token::decode(&real).is_ok());
    assert_eq!(
        scrub(&format!("issued {real} for")),
        "issued GW1-[removed] for"
    );
    let spaced = real.replace('-', " ").replacen("GW1 ", "GW1-", 1);
    assert!(pleochroma_net::token::decode(&spaced).is_ok());
    assert_eq!(
        scrub(&format!("typed {spaced} ok")),
        "typed GW1-[removed] ok"
    );
    let broken = real.replacen('-', "\n", 3).replacen("GW1\n", "GW1-", 1);
    let out = scrub(&broken);
    assert!(out.starts_with("GW1-[removed]"), "{out}");
    assert_eq!(out.matches("GW1").count(), 1, "{out}");
    assert_eq!(scrub(&real.to_ascii_lowercase()), "GW1-[removed]");
    // The words after a short code stay.
    assert_eq!(scrub("id=GW1-SHORT cert ok"), "id=GW1-SHORT cert ok");
}

/// The decoder takes the tag with no dash after it: the symbols at once, the groups kept, or
/// whitespace between the tag and the groups. The scrubber removes each of these forms.
#[test]
fn scrub_removes_tokens_whose_tag_has_no_dash() {
    let real = pleochroma_net::token::encode(&[7u8; 32], &[9u8; 32]);
    let no_dash_at_all = format!("GW1{}", real[4..].replace('-', ""));
    let dash_dropped = format!("GW1{}", &real[3..]);
    let spaces = real.replace('-', " ");
    assert!(spaces.starts_with("GW1 "));
    for variant in [no_dash_at_all, dash_dropped, spaces] {
        assert!(
            pleochroma_net::token::decode(&variant).is_ok(),
            "the decoder takes this form"
        );
        assert_eq!(scrub(&variant), "GW1-[removed]");
        assert_eq!(
            scrub(&format!("typed {variant} ok")),
            "typed GW1-[removed] ok"
        );
    }
    assert_eq!(scrub("GW1 cert ok"), "GW1 cert ok");
    assert_eq!(scrub("GW1abc ok"), "GW1abc ok");
}

/// An unquoted secret value with spaces goes whole, up to the next field; the
/// `name: "value"` form of a derived `Debug` goes too.
#[test]
fn scrub_removes_a_whole_unquoted_secret_and_the_debug_form() {
    assert_eq!(
        scrub("login password=correct horse battery next=1"),
        "login password=<removed> next=1"
    );
    assert_eq!(
        scrub("login password=correct horse\nnext line"),
        "login password=<removed>\nnext line"
    );
    let out = scrub("Claim { token: \"abc123\", id: 7 }");
    assert!(!out.contains("abc123"), "{out}");
    assert!(out.contains("id: 7"), "{out}");
}

#[test]
fn scrub_keeps_harmless_text() {
    let text = "device connected name=\"S23\" id=GW1-SHORT cert -----BEGIN CERTIFICATE----- ok";
    assert_eq!(scrub(text), text);
    assert_eq!(scrub("Größe ✓ 7878"), "Größe ✓ 7878");
}
