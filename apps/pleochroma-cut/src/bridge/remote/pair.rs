//! Pairing this viewer with a coordinator from a pairing link.
//!
//! The "Paste pairing link" part of the Remote Coordinator dialog. [`read_pairing_link`]
//! checks the pasted text and returns a [`PairOffer`] the dialog shows for confirmation
//! ("Pair with Studio PC?"); nothing connects before the user confirms. [`pair`] then redeems
//! the code over every address of the link at once, keeps the first coordinator that passes
//! the certificate-authority pin the code carries, and writes the certificate bundle the same
//! way the token flow does ([`super::enroll::claim_into_folder`]).
//!
//! [`pair`] is blocking (real connections): `gui::remote` runs it on a background thread.
//! Nothing here keeps the code after it was used, and no message names any part of it.

use super::enroll::{EnrollFailure, StagedBundle, claim_into_folder};
use pleochroma_net::{
    enroll::{ClaimAnyError, ClaimAnyOutcome},
    messages::PeerRole,
    pairing::{PairingLink, PairingLinkError},
};
use std::{net::SocketAddr, path::Path};

/// A pairing link this viewer is willing to act on: a viewer code that parsed cleanly.
///
/// `Debug` is redacted like the link's, and the code is wiped on drop.
pub struct PairOffer {
    link: PairingLink,
}

impl std::fmt::Debug for PairOffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PairOffer")
            .field("name", &self.link.name)
            .field("addrs", &self.link.addrs)
            .field("enroll_port", &self.link.enroll_port)
            .finish_non_exhaustive()
    }
}

impl PairOffer {
    /// The computer's name as the link spells it, without surrounding spaces; may be empty.
    #[must_use]
    pub fn name(&self) -> String {
        self.link.name.trim().to_owned()
    }

    /// What the confirm step calls the computer: its name, or "the coordinator" without one.
    #[must_use]
    pub fn shown_name(&self) -> String {
        let name = self.name();
        if name.is_empty() {
            "the coordinator".to_owned()
        } else {
            name
        }
    }

    /// The rendering addresses the link carries, as `host:port`, main network first.
    #[must_use]
    pub fn addresses(&self) -> Vec<String> {
        self.link.addrs.iter().map(ToString::to_string).collect()
    }

    /// One line for the confirm step: the first address and how many more there are.
    #[must_use]
    pub fn address_summary(&self) -> String {
        let all = self.addresses();
        match all.split_first() {
            None => String::new(),
            Some((first, [])) => first.clone(),
            Some((first, rest)) => format!("{first} (+{} more)", rest.len()),
        }
    }

    /// The port of the coordinator's enrollment listener.
    #[must_use]
    pub const fn enroll_port(&self) -> u16 {
        self.link.enroll_port
    }

    /// The enrollment listener's addresses: each link address with the enrollment port.
    fn enrollment_addresses(&self) -> Vec<SocketAddr> {
        self.link
            .addrs
            .iter()
            .map(|addr| SocketAddr::new(addr.ip(), self.link.enroll_port))
            .collect()
    }
}

/// Reads pasted text as a pairing link for this viewer.
///
/// Only a viewer code is accepted. A render computer's code and the Monitor and Admin codes
/// are refused in plain words, so the viewer never takes a role it cannot use.
///
/// # Errors
///
/// A plain sentence for the user when the text is not a pairing link, is damaged or too new,
/// or carries a code for something other than a viewer. It never repeats the link.
pub fn read_pairing_link(text: &str) -> Result<PairOffer, String> {
    let link = PairingLink::parse(text.trim()).map_err(|e| link_error_words(e).to_owned())?;
    match link.role {
        PeerRole::Viewer => Ok(PairOffer { link }),
        PeerRole::Worker => Err("This code is for a render computer. Use Help another \
             coordinator on that computer."
            .to_owned()),
        PeerRole::Monitor | PeerRole::Admin => Err("This code is for managing a coordinator, \
             which this app cannot do. On the coordinator, choose Connect a computer."
            .to_owned()),
    }
}

/// The plain words for a link that could not be read. None of them contains any of the link.
#[must_use]
pub const fn link_error_words(error: PairingLinkError) -> &'static str {
    match error {
        PairingLinkError::NotAPairingLink => {
            "This is not a Pleochroma pairing link. On the coordinator, choose Connect a \
             computer."
        }
        PairingLinkError::TooLong => "This pairing link is too long to be real.",
        PairingLinkError::NeedsNewerVersion => {
            "This link needs a newer Pleochroma. Update the app, then try again."
        }
        PairingLinkError::MissingPart | PairingLinkError::RepeatedPart => {
            "This pairing link is incomplete or damaged. Show the code on the coordinator again."
        }
        PairingLinkError::UnknownRole => {
            "This pairing link names an access level this app does not know."
        }
        PairingLinkError::BadName => "This pairing link has a name this app cannot use.",
        PairingLinkError::BadAddress | PairingLinkError::NotIpv4 => {
            "This pairing link has an address this app cannot use."
        }
        PairingLinkError::NoAddress => "This pairing link has no address to connect to.",
        PairingLinkError::TooManyAddresses => "This pairing link has too many addresses.",
        PairingLinkError::BadPort => "This pairing link has a port this app cannot use.",
        PairingLinkError::MissingToken => "This pairing link has no code in it.",
        PairingLinkError::BadToken | PairingLinkError::BadEncoding => {
            "This pairing link is damaged. Show the code on the coordinator again."
        }
        // The enum can gain variants; any other link problem reads as a damaged link.
        _ => "This pairing link cannot be used. Show the code on the coordinator again.",
    }
}

/// The plain words for a failed claim. None of them contains the code.
#[must_use]
pub fn claim_error_words(error: &ClaimAnyError) -> String {
    match error {
        ClaimAnyError::NoAddresses => "The pairing link has no address to connect to. Show the \
             code on the coordinator again."
            .to_owned(),
        ClaimAnyError::InvalidCode => "That is not a valid pairing code. On the coordinator, \
             choose Connect a computer."
            .to_owned(),
        ClaimAnyError::AllTimedOut => {
            "The coordinator did not answer. Are both computers on the same network?".to_owned()
        }
        ClaimAnyError::Refused => "The coordinator refused the connection. Is Pleochroma \
             running there, with Connect a computer open?"
            .to_owned(),
        ClaimAnyError::Unreachable => {
            "This computer cannot reach the coordinator. Are both on the same network?".to_owned()
        }
        ClaimAnyError::WrongCoordinator => "A different coordinator answered than the one this \
             code belongs to, so pairing was stopped."
            .to_owned(),
        ClaimAnyError::CodeExpiredOrUsed => "This code expired or was already used. If you \
             didn't use it, someone else may have paired \u{2014} check Devices on the \
             coordinator."
            .to_owned(),
        ClaimAnyError::Failed(reason) => format!("Pairing failed: {reason}"),
        // The enum can gain variants; its own text is a plain sentence without secrets.
        other => format!("Pairing failed: {other}"),
    }
}

/// What the settings remember about a coordinator this viewer paired with.
#[derive(Debug)]
pub struct Paired {
    /// The coordinator's name as the link spells it; may be empty.
    pub name: String,
    /// Its rendering addresses (`host:port`); the one that answered the claim is first.
    pub addresses: Vec<String>,
    /// The port of its enrollment listener.
    pub enroll_port: u16,
    /// The private attempt, retained only after the settings commit.
    pub bundle: StagedBundle,
}

/// Why pairing failed, as the sentence to show.
#[derive(Debug, PartialEq, Eq)]
pub enum PairFailure {
    /// The code was not used: the same offer may be tried again.
    TryAgain(String),
    /// The code cannot work any more, or nobody can tell: a new link is needed.
    NewLink(String),
}

/// Redeems a confirmed offer over every address of its link at once and writes the bundle
/// under `settings_dir`.
///
/// Blocking. The folder of the bundle is made and tested before the code is sent, and every
/// attempt gets a folder of its own. A failed pairing leaves the folder of the coordinator in
/// use alone.
///
/// # Errors
///
/// A [`PairFailure`] with a plain sentence that says whether the code can still be used.
pub fn pair(offer: &PairOffer, settings_dir: &Path) -> Result<Paired, PairFailure> {
    pair_with(offer, settings_dir, pleochroma_net::enroll::claim_any)
}

/// [`pair`] with the claim as a parameter.
fn pair_with(
    offer: &PairOffer,
    settings_dir: &Path,
    claim: impl FnOnce(&str, &[SocketAddr]) -> Result<ClaimAnyOutcome, ClaimAnyError>,
) -> Result<Paired, PairFailure> {
    let (bundle, answered) = claim_into_folder(settings_dir, || {
        claim(offer.link.token(), &offer.enrollment_addresses())
            .map(|outcome| (outcome.bundle, outcome.addr))
    })
    .map_err(|failure| pair_failure(&failure))?;
    Ok(Paired {
        name: offer.name(),
        addresses: answered_first(offer.addresses(), answered),
        enroll_port: offer.enroll_port(),
        bundle,
    })
}

/// What a failed attempt says, and whether the code still works.
fn pair_failure(failure: &EnrollFailure<ClaimAnyError>) -> PairFailure {
    match failure {
        EnrollFailure::Folder(error) => PairFailure::TryAgain(format!(
            "The code was not used, because its certificates could not be stored here. {error}"
        )),
        EnrollFailure::Claim(error) => match error {
            ClaimAnyError::AllTimedOut
            | ClaimAnyError::Refused
            | ClaimAnyError::Unreachable => PairFailure::TryAgain(claim_error_words(error)),
            // The code may have left this computer.
            _ => PairFailure::NewLink(claim_error_words(error)),
        },
        EnrollFailure::Spent(error) => PairFailure::NewLink(format!(
            "The code is used up, but its certificates could not be stored. {error} Show a new \
             code on the coordinator."
        )),
    }
}

/// `addresses` with the one whose host answered the claim moved to the front (the rest keep
/// their order), so the next connection tries it first.
#[must_use]
pub fn answered_first(mut addresses: Vec<String>, answered: SocketAddr) -> Vec<String> {
    addresses.sort_by_key(|text| {
        !text
            .parse::<SocketAddr>()
            .is_ok_and(|addr| addr.ip() == answered.ip())
    });
    addresses
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "GW1-AbCdEf-0123456789";

    fn link_text(role: PeerRole, name: &str, addrs: &[&str]) -> String {
        PairingLink::new(
            role,
            name,
            addrs.iter().map(|a| a.parse().expect("address")).collect(),
            7879,
            TOKEN,
        )
        .build()
        .expect("a valid link")
    }

    #[test]
    fn a_viewer_link_becomes_an_offer_the_confirm_step_can_describe() {
        let text = link_text(
            PeerRole::Viewer,
            "Studio PC",
            &["192.168.178.20:7878", "10.0.0.5:7878"],
        );
        // Pasted text often carries a trailing newline or spaces.
        let offer = read_pairing_link(&format!("  {text}\n")).expect("a viewer link");
        assert_eq!(offer.name(), "Studio PC");
        assert_eq!(offer.shown_name(), "Studio PC");
        assert_eq!(offer.addresses(), ["192.168.178.20:7878", "10.0.0.5:7878"]);
        assert_eq!(offer.address_summary(), "192.168.178.20:7878 (+1 more)");
        assert_eq!(offer.enroll_port(), 7879);

        let one = read_pairing_link(&link_text(PeerRole::Viewer, "", &["10.0.0.5:7878"]))
            .expect("a link without a name");
        assert_eq!(one.name(), "");
        assert_eq!(one.shown_name(), "the coordinator");
        assert_eq!(one.address_summary(), "10.0.0.5:7878");
        // Enrollment listens on each link host at the enrollment port.
        assert_eq!(one.enrollment_addresses()[0].to_string(), "10.0.0.5:7879");
    }

    #[test]
    fn a_link_without_a_name_saves_no_name() {
        use crate::{
            bridge::remote::{enroll::fixture::claimed_fixture, rediscover::moved_status},
            settings::RemoteEndpoint,
        };

        let save = |name: &str| {
            let text = link_text(PeerRole::Viewer, name, &["10.0.0.5:7878"]);
            let offer = read_pairing_link(&text).expect("a viewer link");
            let folder = tempfile::tempdir().unwrap();
            let paired = pair_with(&offer, folder.path(), |_, _| {
                Ok(ClaimAnyOutcome {
                    bundle: claimed_fixture(),
                    addr: "10.0.0.5:7879".parse().unwrap(),
                })
            })
            .unwrap();
            let endpoint = RemoteEndpoint::default().paired(
                &paired.name,
                paired.addresses.clone(),
                paired.enroll_port,
                "/certs",
            );
            (paired.name, endpoint)
        };

        let (name, endpoint) = save("");
        assert_eq!(name, "");
        assert_eq!(endpoint.connection.name, "");
        assert_eq!(endpoint.display_name(), "10.0.0.5:7878");
        assert_eq!(
            moved_status(&endpoint.connection.name, &["192.168.1.40:7878".to_owned()]),
            "The coordinator moved to 192.168.1.40."
        );

        let (name, endpoint) = save("  Studio PC ");
        assert_eq!(name, "Studio PC");
        assert_eq!(endpoint.display_name(), "Studio PC");
    }

    #[test]
    fn the_offer_never_shows_the_code() {
        let offer = read_pairing_link(&link_text(PeerRole::Viewer, "Studio", &["10.0.0.5:7878"]))
            .expect("a viewer link");
        assert!(!format!("{offer:?}").contains(TOKEN));
    }

    #[test]
    fn a_render_computer_code_says_where_it_belongs() {
        let text = link_text(PeerRole::Worker, "Render box", &["10.0.0.5:7878"]);
        let error = read_pairing_link(&text).expect_err("a worker code is not for a viewer");
        assert_eq!(
            error,
            "This code is for a render computer. Use Help another coordinator on that computer."
        );
        for role in [PeerRole::Monitor, PeerRole::Admin] {
            let text = link_text(role, "Studio", &["10.0.0.5:7878"]);
            let error = read_pairing_link(&text).expect_err("a viewer only pairs as a viewer");
            assert!(error.contains("cannot do"), "{error}");
            assert!(!error.contains(TOKEN));
        }
    }

    #[test]
    fn damaged_links_get_plain_words_that_hold_none_of_the_link() {
        for text in [
            "",
            "hello",
            "https://example.com/pair?t=GW1-x",
            "pleochroma://pair?v=1",
            "pleochroma://pair?v=9&r=viewer&a=10.0.0.5:7878&e=7879&t=GW1-AbCdEf-0123456789",
        ] {
            let error = read_pairing_link(text).expect_err("not a usable link");
            assert_ne!(error, "");
            assert!(!error.contains("GW1-"), "{error}");
            assert!(!error.contains("pleochroma://"), "{error}");
        }
    }

    #[test]
    fn every_claim_error_has_its_own_plain_sentence_without_the_code() {
        let errors = [
            ClaimAnyError::NoAddresses,
            ClaimAnyError::InvalidCode,
            ClaimAnyError::AllTimedOut,
            ClaimAnyError::Refused,
            ClaimAnyError::Unreachable,
            ClaimAnyError::WrongCoordinator,
            ClaimAnyError::CodeExpiredOrUsed,
            ClaimAnyError::Failed("the connection broke".to_owned()),
        ];
        let words: Vec<String> = errors.iter().map(claim_error_words).collect();
        for (i, a) in words.iter().enumerate() {
            assert_ne!(a, "");
            assert!(!a.contains("GW1-"), "{a}");
            for b in &words[i + 1..] {
                assert_ne!(a, b);
            }
        }
        assert_eq!(
            claim_error_words(&ClaimAnyError::CodeExpiredOrUsed),
            "This code expired or was already used. If you didn't use it, someone else may \
             have paired \u{2014} check Devices on the coordinator."
        );
    }

    #[test]
    fn a_used_code_is_not_offered_again() {
        use crate::bridge::remote::enroll::fixture::claimed_fixture;
        use std::{cell::Cell, fs};

        let offer = read_pairing_link(&link_text(PeerRole::Viewer, "Studio", &["10.0.0.5:7878"]))
            .expect("a viewer link");
        let answered: SocketAddr = "10.0.0.5:7879".parse().expect("address");
        let empty_bundles = |folder: &Path| {
            fs::read_dir(folder.join("worker-certs"))
                .expect("the folder of the attempts")
                .count()
        };

        let blocked = tempfile::tempdir().unwrap();
        fs::write(blocked.path().join("worker-certs"), "a file").unwrap();
        let claimed = Cell::new(false);
        let result = pair_with(&offer, blocked.path(), |_, _| {
            claimed.set(true);
            Err(ClaimAnyError::Refused)
        });
        let Err(PairFailure::TryAgain(words)) = result else {
            panic!("the code was not sent: {result:?}");
        };
        assert!(
            words.starts_with(
                "The code was not used, because its certificates could not be stored here. \
                 Could not create"
            ),
            "{words}"
        );
        assert!(!claimed.get());

        let folder = tempfile::tempdir().unwrap();
        let result = pair_with(&offer, folder.path(), |_, _| {
            let mut bundle = claimed_fixture();
            bundle.ca_pem = "not a certificate".into();
            Ok(ClaimAnyOutcome {
                bundle,
                addr: answered,
            })
        });
        let Err(PairFailure::NewLink(words)) = result else {
            panic!("the code is used up: {result:?}");
        };
        assert!(
            words.starts_with("The code is used up, but its certificates could not be stored. "),
            "{words}"
        );
        assert!(
            words.ends_with(" Show a new code on the coordinator."),
            "{words}"
        );
        assert_eq!(empty_bundles(folder.path()), 0);

        for (error, again) in [
            (ClaimAnyError::AllTimedOut, true),
            (ClaimAnyError::Refused, true),
            (ClaimAnyError::Unreachable, true),
            (ClaimAnyError::CodeExpiredOrUsed, false),
            (ClaimAnyError::WrongCoordinator, false),
            (ClaimAnyError::NoAddresses, false),
            (ClaimAnyError::InvalidCode, false),
            (ClaimAnyError::Failed("the connection broke".into()), false),
        ] {
            let words = claim_error_words(&error);
            let expected = if again {
                PairFailure::TryAgain(words)
            } else {
                PairFailure::NewLink(words)
            };
            let failure = pair_with(&offer, folder.path(), |_, _| Err(error)).unwrap_err();
            assert_eq!(failure, expected);
            assert_eq!(empty_bundles(folder.path()), 0);
        }

        let paired = pair_with(&offer, folder.path(), |token, addrs| {
            assert_eq!(token, TOKEN);
            assert_eq!(addrs, [answered]);
            Ok(ClaimAnyOutcome {
                bundle: claimed_fixture(),
                addr: answered,
            })
        })
        .expect("a pairing");
        assert_eq!(paired.name, "Studio");
        assert_eq!(paired.addresses, ["10.0.0.5:7878"]);
        assert_eq!(paired.enroll_port, 7879);
    }

    #[test]
    fn the_address_that_answered_goes_first_and_the_rest_keep_their_order() {
        let list = vec![
            "192.168.1.20:7878".to_owned(),
            "10.0.0.5:7878".to_owned(),
            "172.16.0.9:7878".to_owned(),
        ];
        let answered: SocketAddr = "172.16.0.9:7879".parse().expect("address");
        assert_eq!(
            answered_first(list.clone(), answered),
            ["172.16.0.9:7878", "192.168.1.20:7878", "10.0.0.5:7878"]
        );
        let first: SocketAddr = "192.168.1.20:7879".parse().expect("address");
        assert_eq!(answered_first(list.clone(), first), list);
    }
}
