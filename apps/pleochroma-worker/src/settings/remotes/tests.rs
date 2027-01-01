//! Tests of the list of remote coordinators.

use super::*;
use crate::test_support::TempDir;

mod pairing;

const FP: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn entry(id: &str, role: AccessRole) -> RemoteEntry {
    RemoteEntry {
        id: RemoteId(id.to_owned()),
        name: format!("Name of {id}"),
        addresses: vec!["10.0.0.1:7878".to_owned()],
        role,
        ca_fingerprint: FP.to_owned(),
        last_seen: Some(5),
    }
}

fn write_list(base: &Path, text: &str) {
    std::fs::write(base.join(REMOTES_FILE), text).unwrap();
}

fn read_list(base: &Path) -> String {
    std::fs::read_to_string(base.join(REMOTES_FILE)).unwrap()
}

/// A list holding one good entry and one with a role this build does not know.
const MIXED: &str = r#"
[[remote]]
id = "kept"
name = "Kept"
addresses = ["10.0.0.1:7878"]
role = "monitor"
ca_fingerprint = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"

[[remote]]
id = "newer"
name = "From a newer version"
role = "superuser"
ca_fingerprint = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
extra = 3
"#;

#[test]
fn the_list_round_trips() {
    let dir = TempDir::new("remotes-round");
    let entries = vec![
        entry("one", AccessRole::Monitor),
        entry("two", AccessRole::Admin),
    ];
    save_in(dir.path(), &entries).unwrap();
    assert_eq!(list_in(dir.path()), entries);
    assert_eq!(
        find_in(dir.path(), &RemoteId("two".into())),
        Some(entries[1].clone())
    );
}

#[test]
fn an_entry_this_build_does_not_understand_survives_a_save_and_an_update() {
    let dir = TempDir::new("remotes-unknown");
    write_list(dir.path(), MIXED);
    assert_eq!(list_in(dir.path()).len(), 1);
    assert!(update_in(dir.path(), &RemoteId("kept".into()), |e| e
        .last_seen =
        Some(9)));
    let text = read_list(dir.path());
    assert!(
        text.contains("superuser") && text.contains("extra"),
        "{text}"
    );
    assert_eq!(list_in(dir.path())[0].last_seen, Some(9));
    save_in(dir.path(), &[]).unwrap();
    assert!(read_list(dir.path()).contains("superuser"));
}

#[test]
fn a_new_id_never_reuses_the_id_of_an_entry_that_is_not_understood() {
    let taken = vec!["newer".to_owned(), "newer-2".to_owned()];
    assert_eq!(unique_id("Newer", &taken), "newer-3");
    assert_eq!(unique_id("Other", &taken), "other");
}

#[test]
fn a_list_that_cannot_be_read_stops_every_write() {
    let dir = TempDir::new("remotes-unreadable");
    // A folder where the file belongs: reading it fails with something other than "not found".
    std::fs::create_dir(dir.join(REMOTES_FILE)).unwrap();
    let id = RemoteId("kept".into());
    assert_eq!(list_in(dir.path()), Vec::new());
    assert!(!update_in(dir.path(), &id, |_| {}));
    assert!(save_in(dir.path(), &[entry("kept", AccessRole::Admin)]).is_err());
    assert!(remove_in(dir.path(), &id).is_err());
    assert!(dir.join(REMOTES_FILE).is_dir(), "nothing was replaced");
}

#[test]
fn a_file_that_is_not_utf8_is_not_overwritten() {
    let dir = TempDir::new("remotes-latin1");
    std::fs::write(dir.join(REMOTES_FILE), [0xB0_u8, 0xFF, 0x00]).unwrap();
    assert!(save_in(dir.path(), &[]).is_err());
    assert_eq!(
        std::fs::read(dir.join(REMOTES_FILE)).unwrap(),
        [0xB0, 0xFF, 0x00]
    );
}

#[test]
fn a_damaged_list_is_kept_under_a_stamped_name_and_never_overwritten_by_the_next() {
    let dir = TempDir::new("remotes-broken");
    write_list(dir.path(), "this is [not toml");
    assert_eq!(list_in(dir.path()), Vec::new());
    write_list(dir.path(), "again [broken");
    assert_eq!(list_in(dir.path()), Vec::new());
    let kept: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("remotes.toml.broken-"))
        .collect();
    assert_eq!(kept.len(), 2, "{kept:?}");
    let texts: Vec<String> = kept
        .iter()
        .map(|n| std::fs::read_to_string(dir.join(n)).unwrap())
        .collect();
    assert!(texts.iter().any(|t| t.contains("this is")));
    assert!(texts.iter().any(|t| t.contains("again")));
}

#[test]
fn a_re_pairing_that_cannot_rename_keeps_the_old_credentials() {
    let dir = TempDir::new("remotes-swap");
    let staging = dir.join(".staging-x");
    let target = dir.join("x");
    let aside = dir.join(".old-x");
    std::fs::create_dir(&staging).unwrap();
    std::fs::write(staging.join("client.key"), "new").unwrap();
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("client.key"), "old").unwrap();
    // Moving the old folder aside works; moving the new one in fails.
    let rename = |from: &Path, to: &Path| {
        if from == staging {
            Err(io::Error::other("injected"))
        } else {
            std::fs::rename(from, to)
        }
    };
    assert!(swap_credentials(&staging, &target, &aside, &rename).is_err());
    assert_eq!(
        std::fs::read_to_string(target.join("client.key")).unwrap(),
        "old"
    );
    assert!(!aside.exists());

    // And a working swap leaves the old folder aside for the caller to delete.
    let had_old =
        swap_credentials(&staging, &target, &aside, &|a, b| std::fs::rename(a, b)).unwrap();
    assert!(had_old);
    assert_eq!(
        std::fs::read_to_string(target.join("client.key")).unwrap(),
        "new"
    );
    assert_eq!(
        std::fs::read_to_string(aside.join("client.key")).unwrap(),
        "old"
    );
}

#[test]
fn forgetting_fails_loudly_when_the_credentials_cannot_be_deleted() {
    let dir = TempDir::new("remotes-forget");
    save_in(dir.path(), &[entry("kept", AccessRole::Monitor)]).unwrap();
    let id = RemoteId("kept".into());
    std::fs::create_dir_all(cert_dir_in(dir.path(), &id)).unwrap();
    let refuse = |_: &Path| Err(io::Error::other("in use"));
    let reason = remove_with(dir.path(), &id, &refuse).unwrap_err();
    assert!(reason.contains("still saved"), "{reason}");
    assert_eq!(list_in(dir.path()).len(), 1, "the entry stays");

    remove_in(dir.path(), &id).unwrap();
    assert_eq!(list_in(dir.path()), Vec::new());
    assert!(!cert_dir_in(dir.path(), &id).exists());
    // An unknown or unsafe id is ignored.
    remove_in(dir.path(), &RemoteId("../x".into())).unwrap();
    remove_in(dir.path(), &id).unwrap();
}

#[test]
fn ids_are_short_lowercase_names() {
    assert!(valid_id("my-pc-2"));
    assert!(!valid_id(""));
    assert!(!valid_id("-a"));
    assert!(!valid_id("A"));
    assert!(!valid_id("a/b"));
    assert_eq!(slug("Living Room PC!"), "living-room-pc");
    assert_eq!(slug("???"), "coordinator");
}

#[test]
fn viewer_addresses_default_the_port() {
    assert_eq!(
        parse_viewer_address(" 192.168.1.20 ").unwrap().to_string(),
        "192.168.1.20:7878"
    );
    assert_eq!(parse_viewer_address("10.0.0.1:9000").unwrap().port(), 9000);
    assert!(parse_viewer_address("0.0.0.0").is_err());
    assert!(parse_viewer_address("host").is_err());
    assert!(parse_viewer_address("10.0.0.1:0").is_err());
}

#[test]
fn a_link_without_a_name_is_called_coordinator() {
    assert_eq!(display_name("  "), "Coordinator");
    assert_eq!(display_name("Studio"), "Studio");
}

#[test]
fn a_viewer_or_worker_code_is_refused() {
    assert!(check_link_role(PeerRole::Admin).is_ok());
    assert!(check_link_role(PeerRole::Monitor).is_ok());
    assert!(check_link_role(PeerRole::Viewer).is_err());
    assert!(
        check_link_role(PeerRole::Worker)
            .unwrap_err()
            .contains("render computer")
    );
}

/// A pairing link for `role` with a well-formed token.
fn link_for(role: PeerRole) -> String {
    let token = pleochroma_net::token::encode(&[3_u8; 32], &[7_u8; 32]);
    PairingLink::new(
        role,
        "Garage server",
        vec!["127.0.0.1:7878".parse().unwrap()],
        7879,
        token,
    )
    .build()
    .unwrap()
}

/// A claimed bundle for `role`, made by a throw-away certificate authority.
fn bundle_for(base: &Path, role: PeerRole) -> ClaimedBundle {
    let pki_dir = base.join("pki");
    crate::pki::init(&pki_dir).unwrap();
    let issued = crate::pki::issue_client_in_memory(&pki_dir, "Laptop", role).unwrap();
    ClaimedBundle {
        ca_pem: issued.ca_pem,
        client_cert_pem: issued.client_cert_pem,
        client_key_pem: issued.client_key_pem,
    }
}

#[test]
fn remotes_toml_round_trips_in_the_documented_shape() {
    let dir = TempDir::new("remotes-shape");
    let base = dir.path();
    assert_eq!(list_in(base), Vec::new());
    let entries = vec![
        entry("garage-server", AccessRole::Admin),
        RemoteEntry {
            last_seen: None,
            ..entry("attic", AccessRole::Monitor)
        },
    ];
    save_in(base, &entries).unwrap();
    assert_eq!(list_in(base), entries);
    let text = read_list(base);
    assert!(text.contains("[[remote]]"), "{text}");
    assert!(text.contains("role = \"admin\""), "{text}");
    assert!(!base.join(format!("{REMOTES_FILE}.tmp")).exists());
}

/// The list goes through the shared atomic writer, so a leftover under the old fixed
/// temporary name does not stop a save and nothing but the list is added.
#[test]
fn saving_the_list_does_not_depend_on_a_fixed_temporary_name() {
    let dir = TempDir::new("remotes-temp-name");
    let base = dir.path();
    std::fs::create_dir_all(base.join(format!("{REMOTES_FILE}.tmp"))).unwrap();
    let entries = vec![entry("garage-server", AccessRole::Admin)];
    save_in(base, &entries).unwrap();
    assert_eq!(list_in(base), entries);
    let mut names: Vec<String> = std::fs::read_dir(base)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [REMOTES_FILE.to_owned(), format!("{REMOTES_FILE}.tmp")]
    );
}

/// Only usable entries are listed. An entry with an unusable id or role stays in the file, and a
/// broken file gets a stamped name (see the tests above about entries that are not understood).
#[test]
fn unusable_entries_are_not_listed() {
    let dir = TempDir::new("remotes-skip");
    write_list(
        dir.path(),
        "[[remote]]\nid = \"../evil\"\nname = \"x\"\nrole = \"admin\"\nca_fingerprint = \"\"\n\
         [[remote]]\nid = \"good\"\nname = \"x\"\nrole = \"local\"\nca_fingerprint = \"\"\n\
         [[remote]]\nid = \"fine\"\nname = \"x\"\nrole = \"monitor\"\nca_fingerprint = \"\"\n",
    );
    let listed = list_in(dir.path());
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, RemoteId("fine".to_owned()));
    assert_eq!(listed[0].role, AccessRole::Monitor);
    // They are kept, not dropped.
    assert!(update_in(dir.path(), &listed[0].id, |_| {}));
    assert!(read_list(dir.path()).contains("../evil"));
}

#[test]
fn ids_are_short_safe_and_unique() {
    assert_eq!(slug("Garage server"), "garage-server");
    assert_eq!(slug("  Büro-PC (2) "), "b-ro-pc-2");
    assert!(valid_id(&slug(&"x".repeat(200))));
    assert!(!valid_id("../x"));
    assert!(!valid_id(".staging-x"));
    let taken = vec!["garage-server".to_owned()];
    assert_eq!(unique_id("Garage server", &taken), "garage-server-2");
    assert_eq!(unique_id("Attic", &taken), "attic");
}

#[test]
fn a_viewer_link_is_refused_in_plain_words() {
    let err = add_from_link(&link_for(PeerRole::Viewer)).unwrap_err();
    assert!(
        err.starts_with("This code is for a phone or viewer"),
        "{err}"
    );
    assert!(!err.contains("GW1"), "{err}");
}

#[test]
fn a_worker_link_is_refused_in_plain_words() {
    let err = add_from_link(&link_for(PeerRole::Worker)).unwrap_err();
    assert!(
        err.starts_with("This code is for a render computer"),
        "{err}"
    );
}

#[test]
fn text_that_is_not_a_link_is_refused() {
    let err = add_from_link("hello there").unwrap_err();
    assert!(err.contains("pairing link"), "{err}");
    assert!(add_from_code("not-a-code", "192.168.1.20").is_err());
    assert!(
        add_from_code(
            &pleochroma_net::token::encode(&[1; 32], &[2; 32]),
            "not an address"
        )
        .unwrap_err()
        .contains("address")
    );
}

#[test]
fn a_monitor_bundle_is_stored_and_removed() {
    let work = TempDir::new("remotes-store");
    let base = work.path();
    let bundle = bundle_for(base, PeerRole::Monitor);
    let id = add_in(
        base,
        "Garage server",
        vec!["192.168.1.20:7878".to_owned()],
        &"cd".repeat(32),
        &bundle,
    )
    .unwrap();
    assert_eq!(id, RemoteId("garage-server".to_owned()));
    let dir = cert_dir_in(base, &id);
    for file in ["ca.pem", "client.pem", "client.key"] {
        assert!(dir.join(file).is_file(), "{file}");
    }
    let saved = find_in(base, &id).unwrap();
    assert_eq!(saved.role, AccessRole::Monitor);
    assert_eq!(saved.addresses, vec!["192.168.1.20:7878".to_owned()]);
    assert!(saved.last_seen.is_some());
    assert!(!read_list(base).contains("PRIVATE"));

    // The same authority again keeps the id and replaces the access; the old folder is gone.
    let other = TempDir::new("remotes-store-admin");
    let admin_bundle = bundle_for(other.path(), PeerRole::Admin);
    let again = add_in(
        base,
        "Garage server",
        vec!["192.168.1.21:7878".to_owned()],
        &"cd".repeat(32),
        &admin_bundle,
    )
    .unwrap();
    assert_eq!(again, id);
    assert_eq!(list_in(base).len(), 1);
    assert_eq!(find_in(base, &id).unwrap().role, AccessRole::Admin);
    assert!(!base.join(REMOTES_DIR).join(".old-garage-server").exists());
    assert!(
        !base
            .join(REMOTES_DIR)
            .join(".staging-garage-server")
            .exists()
    );

    assert!(update_in(base, &id, |e| e.last_seen = Some(5)));
    assert_eq!(find_in(base, &id).unwrap().last_seen, Some(5));
    assert!(!update_in(base, &RemoteId("nobody".to_owned()), |_| {}));

    remove_in(base, &id).unwrap();
    assert_eq!(list_in(base), Vec::new());
    assert!(!dir.exists());
    remove_in(base, &RemoteId("../pki".to_owned())).unwrap();
    assert!(base.join("pki").exists(), "an unsafe id deletes nothing");
}

/// A re-pairing whose list cannot be saved gives the old credentials back.
#[test]
fn a_re_pairing_that_cannot_save_the_list_restores_the_old_access() {
    let work = TempDir::new("remotes-resave");
    let base = work.path();
    let bundle = bundle_for(base, PeerRole::Monitor);
    let fingerprint = "cd".repeat(32);
    let id = add_in(base, "Garage", vec![], &fingerprint, &bundle).unwrap();
    let old_key = std::fs::read(cert_dir_in(base, &id).join("client.key")).unwrap();
    let other = TempDir::new("remotes-resave-new");
    let new_bundle = bundle_for(other.path(), PeerRole::Admin);
    let refuse = |_: &Path, _: &Loaded| Err("disk full".to_owned());
    let result = add_with(
        base,
        "Garage",
        vec![],
        &fingerprint,
        &new_bundle,
        &|a, b| std::fs::rename(a, b),
        &refuse,
    );
    assert_eq!(result, Err("disk full".to_owned()));
    assert_eq!(
        std::fs::read(cert_dir_in(base, &id).join("client.key")).unwrap(),
        old_key,
        "the old access is back"
    );
    assert_eq!(find_in(base, &id).unwrap().role, AccessRole::Monitor);
    assert!(!base.join(REMOTES_DIR).join(".old-garage").exists());
}

#[test]
fn a_viewer_certificate_is_refused_after_the_claim_and_leaves_nothing() {
    let work = TempDir::new("remotes-viewer-cert");
    let base = work.path();
    let bundle = bundle_for(base, PeerRole::Viewer);
    let err = add_in(base, "Garage", vec![], &"ef".repeat(32), &bundle).unwrap_err();
    assert!(
        err.starts_with("This code is for a phone or viewer"),
        "{err}"
    );
    assert_eq!(list_in(base), Vec::new());
    assert!(!cert_dir_in(base, &RemoteId("garage".to_owned())).exists());
    assert!(!base.join(REMOTES_DIR).join(".staging-garage").exists());
}
