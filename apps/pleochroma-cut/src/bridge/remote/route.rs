//! Where the saved remote can be reached: its address list and how its certificate is verified.
//!
//! The connection code takes a [`crate::settings::WorkerSettings`] (one `address`, one
//! certificate folder). A paired remote has up to three addresses, and its coordinator may prove
//! itself with the fixed name every coordinator certificate carries, so that it is accepted at
//! any address (a certificate without that name must carry the dialed one, and either way it
//! must come from the saved certificate authority). The settings layer publishes that extra
//! knowledge here, keyed by the certificate folder, whenever the saved endpoint loads, changes
//! or is found at a new address ([`publish`]). [`super::remote_render`] asks [`lookup_for`]
//! before it dials and builds the TLS configuration.
//!
//! A folder nothing was published for (a remote entered by hand) has one address and is
//! verified by the dialed name.

use std::{
    collections::BTreeMap,
    sync::{Mutex, PoisonError},
};

/// How many current addresses a pairing link or a published route can supply.
pub const MAX_DIALED_ADDRESSES: usize = 3;

/// The reachability facts of one saved remote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    /// `host:port` addresses in the order they are tried.
    pub addresses: Vec<String>,
    /// Whether the coordinator may prove itself with the fixed name every coordinator
    /// certificate carries, so that it is accepted at any address. A certificate without that
    /// name must carry the dialed one. Either way it must come from the saved certificate
    /// authority. On for a remote paired through a link.
    pub fixed_name: bool,
}

/// How many left-behind addresses are kept per remote.
const MAX_RETIRED_ADDRESSES: usize = 8;

/// Long-lived clients still locate a moved fixed-name worker through its retired addresses.
struct PublishedRoute {
    route: Route,
    retired: Vec<String>,
}

static ROUTES: Mutex<BTreeMap<String, PublishedRoute>> = Mutex::new(BTreeMap::new());

/// Publishes both the current route and its retained address history under one lock.
pub fn publish(cert_dir: &str, addresses: &[String], fixed_name: bool) {
    if cert_dir.trim().is_empty() {
        return;
    }
    let mut routes = ROUTES.lock().unwrap_or_else(PoisonError::into_inner);
    let unchanged = |address: &str| addresses.iter().any(|now| now.trim() == address.trim());
    let mut retired = Vec::new();
    if let Some(old) = routes.get_mut(cert_dir)
        && old.route.fixed_name
        && fixed_name
    {
        retired = std::mem::take(&mut old.retired);
        retired.retain(|address| !unchanged(address));
        for address in &old.route.addresses {
            if !unchanged(address)
                && !retired
                    .iter()
                    .any(|previous| previous.trim() == address.trim())
            {
                retired.push(address.clone());
            }
        }
        let excess = retired.len().saturating_sub(MAX_RETIRED_ADDRESSES);
        retired.drain(..excess);
    }
    routes.insert(
        cert_dir.to_owned(),
        PublishedRoute {
            route: Route {
                addresses: addresses.to_vec(),
                fixed_name,
            },
            retired,
        },
    );
}

/// The route published for `cert_dir`, if any.
#[cfg(test)]
fn lookup(cert_dir: &str) -> Option<Route> {
    ROUTES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(cert_dir)
        .map(|published| published.route.clone())
}

/// Forgets the route of a removed remote, including its retired addresses.
pub fn remove(cert_dir: &str) {
    ROUTES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(cert_dir);
}

/// Looks up only a current or retired address belonging to this folder's route. An unsaved
/// form testing another address must not inherit the saved worker's verification setting.
#[must_use]
pub fn lookup_for(cert_dir: &str, address: &str) -> Option<Route> {
    let address = address.trim();
    let matches = |entry: &String| entry.trim() == address;
    let routes = ROUTES.lock().unwrap_or_else(PoisonError::into_inner);
    routes
        .get(cert_dir)
        .filter(|published| {
            published.route.addresses.iter().any(matches)
                || (published.route.fixed_name && published.retired.iter().any(matches))
        })
        .map(|published| published.route.clone())
}

/// The saved primary leads while it is current. A retired primary can locate the route
/// but is tried only after all of its current addresses, which have their own limit.
#[must_use]
pub fn dial_order(primary: &str, route: Option<&Route>) -> Vec<String> {
    let primary = primary.trim();
    let mut order = Vec::new();
    let Some(route) = route else {
        return (!primary.is_empty())
            .then(|| primary.to_owned())
            .into_iter()
            .collect();
    };
    let primary_is_current = route.addresses.iter().any(|a| a.trim() == primary);
    let preferred = primary_is_current.then_some(primary);
    for candidate in preferred
        .into_iter()
        .chain(route.addresses.iter().map(|a| a.trim()))
    {
        if !candidate.is_empty() && !order.iter().any(|seen| seen == candidate) {
            order.push(candidate.to_owned());
            if order.len() == MAX_DIALED_ADDRESSES {
                break;
            }
        }
    }
    if route.fixed_name && !primary_is_current && !primary.is_empty() {
        order.push(primary.to_owned());
    }
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(addresses: &[&str], fixed_name: bool) -> Route {
        Route {
            addresses: addresses.iter().map(|a| (*a).to_owned()).collect(),
            fixed_name,
        }
    }

    #[test]
    fn without_a_route_only_the_saved_address_is_dialed() {
        assert_eq!(dial_order("coord.lan:7878", None), vec!["coord.lan:7878"]);
        assert_eq!(dial_order("  ", None), [] as [String; 0]);
    }

    #[test]
    fn the_saved_address_goes_first_and_the_list_keeps_its_order() {
        let r = route(
            &["192.168.1.20:7878", "10.0.0.5:7878", "172.16.0.9:7878"],
            true,
        );
        assert_eq!(
            dial_order("192.168.1.20:7878", Some(&r)),
            vec!["192.168.1.20:7878", "10.0.0.5:7878", "172.16.0.9:7878"]
        );
        // A primary that is not first in the list still leads, without being repeated.
        assert_eq!(
            dial_order("10.0.0.5:7878", Some(&r)),
            vec!["10.0.0.5:7878", "192.168.1.20:7878", "172.16.0.9:7878"]
        );
    }

    #[test]
    fn all_three_current_addresses_precede_the_retired_primary() {
        let dir = "C:/certs/route-three-new";
        publish(dir, &["old:1".into()], true);
        publish(dir, &["new:1".into(), "new:2".into(), "new:3".into()], true);
        let found = lookup_for(dir, "old:1").expect("retired primary still finds the route");
        assert_eq!(
            dial_order("old:1", Some(&found)),
            ["new:1", "new:2", "new:3", "old:1"],
        );
        remove(dir);
    }

    #[test]
    fn duplicates_blanks_and_extra_addresses_are_dropped() {
        let r = route(&["a:1", " ", "a:1", "b:1", "c:1", "d:1"], false);
        assert_eq!(dial_order("a:1", Some(&r)), vec!["a:1", "b:1", "c:1"]);
    }

    #[test]
    fn a_published_route_is_found_by_its_certificate_folder() {
        publish("C:/certs/route-test", &["x:1".to_owned()], true);
        let found = lookup("C:/certs/route-test").expect("published");
        assert!(found.fixed_name);
        assert_eq!(found.addresses, vec!["x:1".to_owned()]);
        assert_eq!(lookup("C:/certs/never-published"), None);
        // A blank folder is never stored.
        publish("", &["y:1".to_owned()], true);
        assert_eq!(lookup(""), None);
        remove("C:/certs/route-test");
        assert_eq!(lookup("C:/certs/route-test"), None);
    }

    #[test]
    fn a_moved_fixed_name_remote_still_answers_for_its_old_address() {
        let dir = "C:/certs/route-moved-test";
        publish(dir, &["a:1".to_owned()], true);
        publish(dir, &["b:1".to_owned()], true);
        let found = lookup_for(dir, "a:1").expect("old address still maps to the route");
        assert_eq!(found.addresses, vec!["b:1".to_owned()]);
        // A hand-entered remote forgets what it left.
        publish(dir, &["c:1".to_owned()], false);
        assert_eq!(lookup_for(dir, "a:1"), None);
        remove(dir);
    }

    #[test]
    fn a_route_is_used_only_for_an_address_it_lists_and_ends_on_remove() {
        publish(
            "C:/certs/route-for-test",
            &["a:1".to_owned(), "b:1".to_owned()],
            true,
        );
        assert!(lookup_for("C:/certs/route-for-test", " b:1 ").is_some());
        // An unsaved form with its own address does not inherit the route.
        assert_eq!(lookup_for("C:/certs/route-for-test", "other:1"), None);
        remove("C:/certs/route-for-test");
        assert_eq!(lookup("C:/certs/route-for-test"), None);
    }
}
