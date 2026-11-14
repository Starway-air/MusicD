//! Range selection follows the filtered/sorted order.
use std::{collections::HashSet, path::PathBuf};
pub fn select(
    selected: &mut HashSet<PathBuf>,
    anchor: &mut Option<PathBuf>,
    visible: &[PathBuf],
    path: &PathBuf,
    shift: bool,
    additive: bool,
    toggle: bool,
) {
    if shift {
        if let (Some(a), Some(b)) = (
            anchor
                .as_ref()
                .and_then(|p| visible.iter().position(|x| x == p)),
            visible.iter().position(|x| x == path),
        ) {
            if !additive {
                selected.clear()
            }
            selected.extend(visible[a.min(b)..=a.max(b)].iter().cloned());
            return;
        }
        if !additive {
            selected.clear()
        }
        selected.insert(path.clone());
        *anchor = Some(path.clone());
        return;
    }
    if !additive && !toggle {
        selected.clear()
    }
    if (toggle || additive) && selected.contains(path) {
        selected.remove(path);
    } else {
        selected.insert(path.clone());
    }
    *anchor = Some(path.clone());
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shift_selects_visible_order_and_ctrl_preserves() {
        let rows: Vec<_> = ["z", "a", "q", "b"]
            .into_iter()
            .map(PathBuf::from)
            .collect();
        let mut s = HashSet::new();
        let mut a = None;
        select(&mut s, &mut a, &rows, &rows[2], false, false, false);
        select(&mut s, &mut a, &rows, &rows[0], true, false, false);
        assert_eq!(s, rows[..3].iter().cloned().collect::<HashSet<_>>());
        assert_eq!(a, Some(rows[2].clone()));
        select(&mut s, &mut a, &rows, &rows[3], true, true, false);
        assert_eq!(s.len(), 4);
    }
    #[test]
    fn missing_filtered_anchor_starts_a_new_range() {
        let p = PathBuf::from("a");
        let mut a = Some(PathBuf::from("hidden"));
        let mut s = HashSet::from([PathBuf::from("old")]);
        select(
            &mut s,
            &mut a,
            std::slice::from_ref(&p),
            &p,
            true,
            false,
            false,
        );
        assert_eq!(s, HashSet::from([p]));
    }
}
