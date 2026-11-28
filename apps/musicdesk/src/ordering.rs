use std::collections::HashSet;

pub fn move_selected_to_top<T: Eq + Clone>(items: &mut Vec<T>, selected: &[T]) -> bool {
    if !items
        .iter()
        .skip_while(|item| selected.contains(item))
        .any(|item| selected.contains(item))
    {
        return false;
    }
    let (mut front, rest): (Vec<_>, Vec<_>) =
        items.drain(..).partition(|item| selected.contains(item));
    front.extend(rest);
    *items = front;
    true
}

#[allow(clippy::ptr_arg)]
pub fn move_selected_step<T: Eq>(items: &mut Vec<T>, selected: &[T], delta: isize) -> bool {
    let length = items.len();
    let mut changed = false;
    let mut swap = |from: usize, to: usize| {
        if selected.contains(&items[from]) && !selected.contains(&items[to]) {
            items.swap(from, to);
            changed = true;
        }
    };
    match delta.cmp(&0) {
        std::cmp::Ordering::Less => {
            for index in 1..length {
                swap(index, index - 1);
            }
        }
        std::cmp::Ordering::Greater => {
            for index in (1..length).rev() {
                swap(index - 1, index);
            }
        }
        std::cmp::Ordering::Equal => {}
    }
    changed
}

pub fn reorder_at<T>(items: &mut Vec<T>, from: usize, target: usize, after: bool) -> bool {
    if from >= items.len() || target >= items.len() || from == target {
        return false;
    }
    let insert = target + usize::from(after) - usize::from(from < target);
    if insert == from {
        return false;
    }
    let item = items.remove(from);
    items.insert(insert, item);
    true
}

pub fn reorder_by_key<T: PartialEq>(
    items: &mut Vec<T>,
    source: &T,
    target: &T,
    after: bool,
) -> bool {
    let Some(from) = items.iter().position(|item| item == source) else {
        return false;
    };
    let Some(target) = items.iter().position(|item| item == target) else {
        return false;
    };
    reorder_at(items, from, target, after)
}

pub fn reorder_to_end<T: PartialEq>(items: &mut Vec<T>, source: &T) -> bool {
    let Some(from) = items.iter().position(|item| item == source) else {
        return false;
    };
    reorder_at(items, from, items.len() - 1, true)
}

pub fn apply_list_click(
    selected: &mut HashSet<String>,
    anchor: &mut Option<String>,
    ordered_keys: &[String],
    clicked: &str,
    range: bool,
    multi: bool,
) {
    let Some(end) = ordered_keys.iter().position(|key| key == clicked) else {
        return;
    };
    if range
        && let Some(start) = anchor
            .as_ref()
            .and_then(|anchor| ordered_keys.iter().position(|key| key == anchor))
    {
        if !multi {
            selected.clear();
        }
        selected.extend(
            ordered_keys[start.min(end)..=start.max(end)]
                .iter()
                .cloned(),
        );
        return;
    }
    if !multi {
        selected.clear();
    }
    if !multi || !selected.remove(clicked) {
        selected.insert(clicked.to_owned());
    }
    *anchor = Some(clicked.to_owned());
}

#[cfg(test)]
mod tests {
    use super::{
        apply_list_click, move_selected_step, move_selected_to_top, reorder_at, reorder_by_key,
        reorder_to_end,
    };
    use std::collections::HashSet;

    #[test]
    fn pins_in_list_order_and_handles_noops() {
        let mut items = vec![1, 2, 3, 4, 3, 5];
        assert!(move_selected_to_top(&mut items, &[4]));
        assert_eq!(items, [4, 1, 2, 3, 3, 5]);
        assert!(move_selected_to_top(&mut items, &[3, 4]));
        assert_eq!(items, [4, 3, 3, 1, 2, 5]);
        assert!(!move_selected_to_top(&mut items, &[3, 4]));
        assert!(!move_selected_to_top(&mut items, &[9]));
    }

    #[test]
    fn steps_keep_selected_order_and_sticky_boundaries() {
        let mut items = vec![1, 2, 3, 4, 5, 6];
        assert!(move_selected_step(&mut items, &[2, 4, 5, 6], -99));
        assert_eq!(items, [2, 1, 4, 5, 6, 3]);
        assert!(move_selected_step(&mut items, &[2, 4, 5, 6], -1));
        assert_eq!(items, [2, 4, 5, 6, 1, 3]);
        assert!(!move_selected_step(&mut items, &[2, 4, 5, 6], -1));
        assert!(move_selected_step(&mut items, &[2, 4, 5, 6], 1));
        assert_eq!(items, [1, 2, 4, 5, 6, 3]);
        assert!(move_selected_step(&mut items, &[2, 4, 5, 6], 1));
        assert!(!move_selected_step(&mut items, &[2, 4, 5, 6], 1));
        assert!(!move_selected_step(&mut items, &[2], 0));
    }

    #[test]
    fn drags_before_and_after_in_both_directions() {
        let mut items = vec![1, 2, 3, 4];
        assert!(!reorder_at(&mut items, 0, 1, false));
        assert!(!reorder_at(&mut items, 1, 0, true));
        assert!(!reorder_at(&mut items, 2, 2, true));
        assert!(!reorder_at(&mut items, 4, 0, true));
        assert!(!reorder_at(&mut items, 0, 4, false));
        assert!(reorder_at(&mut items, 0, 2, true));
        assert_eq!(items, [2, 3, 1, 4]);
        assert!(reorder_at(&mut items, 3, 0, true));
        assert_eq!(items, [2, 4, 3, 1]);
        assert!(reorder_by_key(&mut items, &1, &4, false));
        assert_eq!(items, [2, 1, 4, 3]);
        assert!(reorder_at(&mut items, 0, 3, false));
        assert_eq!(items, [1, 4, 2, 3]);
        assert!(reorder_to_end(&mut items, &4));
        assert_eq!(items, [1, 2, 3, 4]);
        assert!(!reorder_to_end(&mut items, &4));
        assert!(!reorder_by_key(&mut items, &0, &3, true));
    }

    #[test]
    fn shift_ranges_retain_anchor_and_control_toggles() {
        let keys = ["a", "b", "c", "d", "e"].map(str::to_owned);
        let mut selected = HashSet::new();
        let mut anchor = None;
        apply_list_click(&mut selected, &mut anchor, &keys, "d", false, false);
        apply_list_click(&mut selected, &mut anchor, &keys, "b", true, false);
        assert_eq!(selected, HashSet::from(["b", "c", "d"].map(str::to_owned)));
        assert_eq!(anchor.as_deref(), Some("d"));
        apply_list_click(&mut selected, &mut anchor, &keys, "e", true, true);
        assert_eq!(selected.len(), 4);
        apply_list_click(&mut selected, &mut anchor, &keys, "b", false, true);
        assert!(!selected.contains("b"));
        assert_eq!(anchor.as_deref(), Some("b"));
        anchor = Some("removed".into());
        apply_list_click(&mut selected, &mut anchor, &keys, "a", true, false);
        assert_eq!(selected, HashSet::from(["a".to_owned()]));
        assert_eq!(anchor.as_deref(), Some("a"));
    }
}
