//! Cancellable task scopes.
//!
//! One scope per feature (search, candidate lookup, ...). Starting work bumps the
//! generation and clears the cancel flag; a returned result is only accepted when
//! its ticket still matches. This replaces the hand-written
//! `if generation != this.x_generation` checks that used to be copied per feature.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// Shared cancel flag handed to worker threads and async tasks.
#[derive(Clone, Default, Debug)]
pub(crate) struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub(crate) fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub(crate) fn cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Identifies one run of a scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Ticket(u64);

/// Generation counter plus cancel flag for one feature.
#[derive(Default, Debug)]
pub(crate) struct TaskScope {
    generation: u64,
    cancel: CancelToken,
}

impl TaskScope {
    /// Marks a new run: earlier tickets go stale and their workers are cancelled.
    pub(crate) fn begin(&mut self) -> (Ticket, CancelToken) {
        self.generation = self.generation.wrapping_add(1);
        self.cancel.cancel();
        self.cancel = CancelToken::default();
        (Ticket(self.generation), self.cancel.clone())
    }

    /// Ticket of the current run, for code that attaches to work already started.
    pub(crate) fn ticket(&self) -> Ticket {
        Ticket(self.generation)
    }

    /// True when the ticket still describes the current, uncancelled run.
    pub(crate) fn is_current(&self, ticket: Ticket) -> bool {
        ticket == Ticket(self.generation) && !self.cancel.cancelled()
    }

    pub(crate) fn token(&self) -> CancelToken {
        self.cancel.clone()
    }

    pub(crate) fn cancel(&self) {
        self.cancel.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::TaskScope;

    #[test]
    fn a_new_run_invalidates_earlier_tickets() {
        let mut scope = TaskScope::default();
        let (first, _) = scope.begin();
        let (second, _) = scope.begin();
        assert!(!scope.is_current(first));
        assert!(scope.is_current(second));
    }

    #[test]
    fn cancelling_keeps_the_ticket_but_marks_it_stale() {
        let mut scope = TaskScope::default();
        let (ticket, token) = scope.begin();
        scope.cancel();
        assert!(token.cancelled());
        assert!(!scope.is_current(ticket));
        let (next, next_token) = scope.begin();
        assert!(scope.is_current(next));
        assert!(
            !next_token.cancelled(),
            "a new run gets a fresh cancel flag"
        );
        assert!(token.cancelled(), "the new run cancels the previous token");
    }

    #[test]
    fn ticket_reports_the_latest_run() {
        let mut scope = TaskScope::default();
        let (ticket, _) = scope.begin();
        assert!(scope.is_current(scope.ticket()));
        assert_eq!(scope.ticket(), ticket);
    }
}
