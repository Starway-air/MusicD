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

/// Bounded undo/redo stack of text edits.
pub(crate) struct Journal {
    undo: Vec<TextEdit>,
    redo: Vec<TextEdit>,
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
    pub(crate) fn record(&mut self, before: &str, after: &str) {
        let Some(edit) = TextEdit::between(before, after) else {
            return;
        };
        if self.undo.len() >= self.limit {
            self.undo.remove(0);
        }
        self.undo.push(edit);
        self.redo.clear();
    }

    /// Reverts the last edit; returns false when there is nothing to undo.
    pub(crate) fn undo(&mut self, text: &mut String) -> bool {
        let Some(edit) = self.undo.pop() else {
            return false;
        };
        if !edit.revert(text) {
            self.undo.push(edit);
            return false;
        }
        self.redo.push(edit);
        true
    }

    /// Re-applies the last undone edit.
    pub(crate) fn redo(&mut self, text: &mut String) -> bool {
        let Some(edit) = self.redo.pop() else {
            return false;
        };
        if !edit.apply(text) {
            self.redo.push(edit);
            return false;
        }
        self.undo.push(edit);
        true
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
            journal.record(&text, next);
            text = next.to_owned();
        }
        assert_eq!(journal.depths(), (3, 0));
        assert!(journal.undo(&mut text));
        assert_eq!(text, "abc");
        assert!(journal.undo(&mut text));
        assert_eq!(text, "ab");
        assert!(journal.redo(&mut text));
        assert_eq!(text, "abc");
        assert_eq!(journal.depths(), (2, 1));
    }

    #[test]
    fn a_new_edit_drops_the_redo_branch() {
        let mut journal = Journal::default();
        let mut text = "a".to_owned();
        journal.record(&text, "ab");
        text = "ab".into();
        assert!(journal.undo(&mut text));
        assert_eq!(text, "a");
        journal.record(&text, "az");
        assert_eq!(journal.depths(), (1, 0));
    }

    #[test]
    fn stale_or_out_of_range_edits_are_refused() {
        let mut journal = Journal::default();
        let mut text = "abc".to_owned();
        journal.record(&text, "abcd");
        text = "zzz".to_owned();
        assert!(!journal.undo(&mut text), "the text no longer matches");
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
            journal.record(&text, &next);
            text = next;
        }
        assert_eq!(journal.depths().0, 3);
        assert!(journal.undo(&mut text));
        assert_eq!(text, "xxxx");
    }
}
