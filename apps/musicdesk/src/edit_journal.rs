//! Undo/redo as text-range operations instead of whole-document snapshots.
//!
//! Every lyrics edit goes through `replace_lyric_source`, which records the
//! difference between the old and new source in the journal. Undo reverts the
//! last operation, redo re-applies it; both operate on byte ranges that are
//! always inside UTF-8 character boundaries.
//!
//! This is the halfway step towards structural `Op`s: the journal already speaks
//! in ranges, so a later line-scoped operation only has to carry richer payloads.

/// One replacement inside the lyrics source: `removed` becomes `inserted`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TextEdit {
    start: usize,
    removed: String,
    inserted: String,
}

impl TextEdit {
    /// Minimal edit turning `before` into `after`, or `None` when they match.
    pub(crate) fn between(before: &str, after: &str) -> Option<Self> {
        if before == after {
            return None;
        }
        let prefix = common_prefix(before, after);
        let suffix = common_suffix(&before[prefix..], &after[prefix..]);
        let removed = before[prefix..before.len() - suffix].to_owned();
        let inserted = after[prefix..after.len() - suffix].to_owned();
        Some(Self {
            start: prefix,
            removed,
            inserted,
        })
    }

    /// Replaces the recorded range with `inserted`.
    pub(crate) fn apply(&self, text: &mut String) -> bool {
        self.splice(text, &self.inserted, &self.removed)
    }

    /// Replaces `inserted` with the original `removed` text.
    pub(crate) fn revert(&self, text: &mut String) -> bool {
        self.splice(text, &self.removed, &self.inserted)
    }

    fn splice(&self, text: &mut String, replacement: &str, expected: &str) -> bool {
        let end = self.start + expected.len();
        if end > text.len() {
            return false;
        }
        if !text.is_char_boundary(self.start) || !text.is_char_boundary(end) {
            return false;
        }
        if text[self.start..end] != *expected {
            return false;
        }
        text.replace_range(self.start..end, replacement);
        true
    }
}

fn common_prefix(left: &str, right: &str) -> usize {
    let mut count = 0;
    for (a, b) in left.chars().zip(right.chars()) {
        if a != b {
            break;
        }
        count += a.len_utf8();
    }
    count
}

fn common_suffix(left: &str, right: &str) -> usize {
    let mut count = 0;
    for (a, b) in left.chars().rev().zip(right.chars().rev()) {
        if a != b {
            break;
        }
        count += a.len_utf8();
    }
    count
}

/// Where the edit happened in structured terms: the selected lyric line at the
/// time it was recorded, so undo can put the selection back on that sentence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LineAnchor {
    pub time_ms: Option<u64>,
    pub text: String,
}

/// One undoable step: the text range plus the line it was made on.
#[derive(Clone, Debug)]
pub(crate) struct Step {
    edit: TextEdit,
    anchor: Option<LineAnchor>,
}

impl Step {
    pub(crate) fn anchor(&self) -> Option<&LineAnchor> {
        self.anchor.as_ref()
    }
}

/// Bounded undo/redo stack of text edits.
pub(crate) struct Journal {
    undo: Vec<Step>,
    redo: Vec<Step>,
    limit: usize,
}

impl Default for Journal {
    fn default() -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            limit: 200,
        }
    }
}

impl Journal {
    /// Records `before → after`, dropping the redo branch and old history.
    pub(crate) fn record(&mut self, before: &str, after: &str, anchor: Option<LineAnchor>) {
        let Some(edit) = TextEdit::between(before, after) else {
            return;
        };
        if self.undo.len() >= self.limit {
            self.undo.remove(0);
        }
        self.undo.push(Step { edit, anchor });
        self.redo.clear();
    }

    /// Reverts the last edit and returns it, or `None` when nothing to undo.
    pub(crate) fn undo(&mut self, text: &mut String) -> Option<Step> {
        let step = self.undo.pop()?;
        if !step.edit.revert(text) {
            self.undo.push(step);
            return None;
        }
        self.redo.push(step.clone());
        Some(step)
    }

    /// Re-applies the last undone edit and returns it.
    pub(crate) fn redo(&mut self, text: &mut String) -> Option<Step> {
        let step = self.redo.pop()?;
        if !step.edit.apply(text) {
            self.redo.push(step);
            return None;
        }
        self.undo.push(step.clone());
        Some(step)
    }

    pub(crate) fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    #[cfg(test)]
    pub(crate) fn depths(&self) -> (usize, usize) {
        (self.undo.len(), self.redo.len())
    }
}

#[cfg(test)]
mod tests {
    use super::{Journal, TextEdit};

    #[test]
    fn diff_is_minimal_and_round_trips() {
        let edit = TextEdit::between("hello world", "hello brave world").unwrap();
        assert_eq!(edit.start, 6);
        let mut text = "hello world".to_owned();
        assert!(edit.apply(&mut text));
        assert_eq!(text, "hello brave world");
        assert!(edit.revert(&mut text));
        assert_eq!(text, "hello world");
    }

    #[test]
    fn identical_text_is_not_an_edit() {
        assert!(TextEdit::between("same", "same").is_none());
    }

    #[test]
    fn multibyte_text_never_splits_a_character() {
        let edit = TextEdit::between("夜航·试曲 000", "夜航·试曲 001").unwrap();
        let mut text = "夜航·试曲 000".to_owned();
        assert!(edit.apply(&mut text));
        assert_eq!(text, "夜航·试曲 001");
        assert!(edit.revert(&mut text));
        assert_eq!(text, "夜航·试曲 000");
    }

    #[test]
    fn undo_and_redo_walk_the_history_both_ways() {
        let mut journal = Journal::default();
        let mut text = "a".to_owned();
        for next in ["ab", "abc", "abcd"] {
            journal.record(&text, next, None);
            text = next.to_owned();
        }
        assert_eq!(journal.depths(), (3, 0));
        assert!(journal.undo(&mut text).is_some());
        assert_eq!(text, "abc");
        assert!(journal.undo(&mut text).is_some());
        assert_eq!(text, "ab");
        assert!(journal.redo(&mut text).is_some());
        assert_eq!(text, "abc");
        assert_eq!(journal.depths(), (2, 1));
    }

    #[test]
    fn the_line_anchor_rides_along_with_the_step() {
        let mut journal = Journal::default();
        let mut text = "a".to_owned();
        let anchor = super::LineAnchor {
            time_ms: Some(1500),
            text: "第一句".into(),
        };
        journal.record(&text, "ab", Some(anchor.clone()));
        text = "ab".into();
        let step = journal.undo(&mut text).expect("undo applies");
        assert_eq!(step.anchor(), Some(&anchor));
        let step = journal.redo(&mut text).expect("redo applies");
        assert_eq!(step.anchor(), Some(&anchor));
    }

    #[test]
    fn a_new_edit_drops_the_redo_branch() {
        let mut journal = Journal::default();
        let mut text = "a".to_owned();
        journal.record(&text, "ab", None);
        text = "ab".into();
        assert!(journal.undo(&mut text).is_some());
        assert_eq!(text, "a");
        journal.record(&text, "az", None);
        assert_eq!(journal.depths(), (1, 0));
    }

    #[test]
    fn stale_or_out_of_range_edits_are_refused() {
        let mut journal = Journal::default();
        let mut text = "abc".to_owned();
        journal.record(&text, "abcd", None);
        text = "zzz".to_owned();
        assert!(
            journal.undo(&mut text).is_none(),
            "the text no longer matches"
        );
        assert_eq!(text, "zzz");
        let edit = TextEdit::between("abc", "abcd").unwrap();
        let mut short = "ab".to_owned();
        assert!(!edit.apply(&mut short));
    }

    #[test]
    fn history_is_bounded() {
        let mut journal = Journal {
            undo: Vec::new(),
            redo: Vec::new(),
            limit: 3,
        };
        let mut text = String::new();
        for length in 1..=5 {
            let next = "x".repeat(length);
            journal.record(&text, &next, None);
            text = next;
        }
        assert_eq!(journal.depths().0, 3);
        assert!(journal.undo(&mut text).is_some());
        assert_eq!(text, "xxxx");
    }
}
