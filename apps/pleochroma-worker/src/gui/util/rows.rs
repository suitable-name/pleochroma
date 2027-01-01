//! Keeping a Slint row model in step with fresh rows.

use slint::{Model, VecModel};

/// What bringing a model to new rows takes.
#[derive(Debug, PartialEq, Eq)]
enum Plan {
    /// Same rows in the same order: change the differing ones in place.
    InPlace,
    /// Rows came, went or moved: replace the whole content.
    Replace,
}

/// Decides between updating in place and replacing, from the keys alone.
///
/// An old position without a row (`None`) forces a replacement.
fn plan<K: PartialEq>(old: &[Option<K>], new: &[K]) -> Plan {
    let same = old.len() == new.len()
        && old
            .iter()
            .zip(new)
            .all(|(old, new)| old.as_ref() == Some(new));
    if same { Plan::InPlace } else { Plan::Replace }
}

/// Brings `model` to `rows` without resetting it when only row contents changed, so an open
/// menu, dialog or confirmation on a row survives the refresh.
///
/// `key` names a row's identity (a job id, a fingerprint). When the rows have the same keys
/// in the same order, only the rows whose content differs are set; otherwise the model is
/// replaced. Matching by key rather than by position keeps a menu from jumping to another
/// row when the list is re-ordered or one row goes while another comes.
pub fn sync_rows<T, K>(model: &VecModel<T>, rows: Vec<T>, key: impl Fn(&T) -> K)
where
    T: Clone + PartialEq + 'static,
    K: PartialEq,
{
    let old: Vec<Option<K>> = (0..model.row_count())
        .map(|i| model.row_data(i).map(|row| key(&row)))
        .collect();
    let new: Vec<K> = rows.iter().map(&key).collect();
    match plan(&old, &new) {
        Plan::InPlace => {
            for (i, row) in rows.into_iter().enumerate() {
                if model.row_data(i).as_ref() != Some(&row) {
                    model.set_row_data(i, row);
                }
            }
        }
        Plan::Replace => model.set_vec(rows),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_keys_in_the_same_order_update_in_place() {
        assert_eq!(plan(&[Some(1), Some(2)], &[1, 2]), Plan::InPlace);
        assert_eq!(plan::<u8>(&[], &[]), Plan::InPlace);
    }

    #[test]
    fn a_changed_added_removed_or_moved_key_replaces() {
        assert_eq!(plan(&[Some(1), Some(2)], &[1, 3]), Plan::Replace);
        assert_eq!(plan(&[Some(1), Some(2)], &[2, 1]), Plan::Replace);
        assert_eq!(plan(&[Some(1)], &[1, 2]), Plan::Replace);
        assert_eq!(plan(&[Some(1), Some(2)], &[1]), Plan::Replace);
        assert_eq!(plan(&[Some(1), None], &[1, 2]), Plan::Replace);
    }

    #[test]
    fn sync_rows_updates_changed_content_and_keeps_the_count() {
        let model = VecModel::from(vec![(1, "a"), (2, "b")]);
        sync_rows(&model, vec![(1, "a"), (2, "B")], |row| row.0);
        assert_eq!(model.row_data(0), Some((1, "a")));
        assert_eq!(model.row_data(1), Some((2, "B")));
        assert_eq!(model.row_count(), 2);
    }

    #[test]
    fn sync_rows_follows_a_reordered_or_shorter_list() {
        let model = VecModel::from(vec![(1, "a"), (2, "b"), (3, "c")]);
        sync_rows(&model, vec![(3, "c"), (1, "a")], |row| row.0);
        assert_eq!(model.row_count(), 2);
        assert_eq!(model.row_data(0), Some((3, "c")));
        assert_eq!(model.row_data(1), Some((1, "a")));
        sync_rows(&model, Vec::new(), |row| row.0);
        assert_eq!(model.row_count(), 0);
    }

    #[test]
    fn two_rows_swapping_keys_do_not_get_each_others_content() {
        // By position the old copies would have rewritten row 0 with the other row's content.
        let model = VecModel::from(vec![(1, "a"), (2, "b")]);
        sync_rows(&model, vec![(2, "b"), (1, "a")], |row| row.0);
        assert_eq!(model.row_data(0), Some((2, "b")));
        assert_eq!(model.row_data(1), Some((1, "a")));
    }
}
