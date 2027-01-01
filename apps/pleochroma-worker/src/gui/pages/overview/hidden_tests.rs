//! Test of the Overview page's event intake while the page is hidden.

use super::*;
use crate::test_support::gui::FakeBackend;

// Events taken in while the page is hidden keep the time of the snapshot that
// brought them, however late the page is shown; nothing is formatted before that.
// Fails if `collect` stamps the time the page is shown instead of the snapshot's.
#[test]
fn events_taken_in_while_hidden_keep_their_own_time() {
    let fake = Arc::new(FakeBackend::new(CoordinatorState::Running));
    let backend: Arc<dyn CoordinatorBackend> = Arc::clone(&fake) as Arc<dyn CoordinatorBackend>;
    let mut feed = Feed::new(Arc::clone(&backend));
    let warning = |text: &str| CoordinatorEvent::Warning {
        text: text.to_owned(),
    };
    fake.push_event(&warning("Disk is almost full"));
    feed.collect(&backend, 1_000);
    fake.push_event(&warning("Second"));
    feed.collect(&backend, 1_030);
    let rows = activity_rows(&feed, 1_100);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].text.as_str(), warning("Second").summary());
    assert_eq!(rows[0].when.as_str(), ago(70));
    assert_eq!(rows[1].when.as_str(), ago(100));
}
