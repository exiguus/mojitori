/* indexing.rs
 *
 * SPDX-FileCopyrightText: 2026 Haydn Trowell
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

/// Adjusts an index that survived an item moving from `from` to `to` in the
/// same list (e.g. a drag-reorder), so it still points at the same logical
/// item.
pub(crate) fn reindex_after_move(index: Option<usize>, from: usize, to: usize) -> Option<usize> {
    index.map(|i| {
        if i == from {
            to
        } else if from < to {
            if i > from && i <= to { i - 1 } else { i }
        } else if i >= to && i < from {
            i + 1
        } else {
            i
        }
    })
}

/// Adjusts an index after the item at `from` is merged away into `into`
/// (i.e. removed, with `into` absorbing it), so it still points at the same
/// logical item.
pub(crate) fn reindex_after_merge(index: Option<usize>, from: usize, into: usize) -> Option<usize> {
    index.map(|i| {
        let mapped = if i == from { into } else { i };
        if mapped > from { mapped - 1 } else { mapped }
    })
}

/// Adjusts an index after the item at `removed` is deleted outright (no
/// replacement absorbing it): an index past it shifts down by one, and an
/// index pointing at it becomes `None`, since there's nothing left there
/// to point at.
pub(crate) fn reindex_after_delete(index: Option<usize>, removed: usize) -> Option<usize> {
    index.and_then(|i| match i.cmp(&removed) {
        std::cmp::Ordering::Equal => None,
        std::cmp::Ordering::Greater => Some(i - 1),
        std::cmp::Ordering::Less => Some(i),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn move_forward_shifts_the_gap_left() {
        assert_eq!(reindex_after_move(Some(1), 1, 4), Some(4));
        assert_eq!(reindex_after_move(Some(2), 1, 4), Some(1));
        assert_eq!(reindex_after_move(Some(4), 1, 4), Some(3));
        assert_eq!(reindex_after_move(Some(0), 1, 4), Some(0));
        assert_eq!(reindex_after_move(Some(5), 1, 4), Some(5));
    }

    #[test]
    fn move_backward_shifts_the_gap_right() {
        assert_eq!(reindex_after_move(Some(4), 4, 1), Some(1));
        assert_eq!(reindex_after_move(Some(1), 4, 1), Some(2));
        assert_eq!(reindex_after_move(Some(3), 4, 1), Some(4));
        assert_eq!(reindex_after_move(Some(0), 4, 1), Some(0));
        assert_eq!(reindex_after_move(Some(5), 4, 1), Some(5));
    }

    #[test]
    fn merge_maps_the_absorbed_index_onto_the_survivor() {
        assert_eq!(reindex_after_merge(Some(2), 2, 5), Some(4));
        assert_eq!(reindex_after_merge(Some(5), 2, 5), Some(4));
        assert_eq!(reindex_after_merge(Some(6), 2, 5), Some(5));
        assert_eq!(reindex_after_merge(Some(1), 2, 5), Some(1));
    }

    #[test]
    fn delete_clears_or_shifts_as_appropriate() {
        assert_eq!(reindex_after_delete(Some(2), 2), None);
        assert_eq!(reindex_after_delete(Some(3), 2), Some(2));
        assert_eq!(reindex_after_delete(Some(1), 2), Some(1));
    }

    #[test]
    fn none_stays_none() {
        assert_eq!(reindex_after_move(None, 1, 4), None);
        assert_eq!(reindex_after_merge(None, 1, 4), None);
        assert_eq!(reindex_after_delete(None, 1), None);
    }
}
