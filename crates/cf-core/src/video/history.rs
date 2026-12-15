//! Undo and redo for the video editor: whole-document snapshots (a project is small), with
//! a drag that changes it many times recorded as one step.

/// Most steps kept.
const LIMIT: usize = 200;

/// Past and undone states of a document.
#[derive(Debug, Clone)]
pub struct History<T> {
    past: Vec<T>,
    future: Vec<T>,
}

impl<T> Default for History<T> {
    fn default() -> Self {
        Self {
            past: Vec::new(),
            future: Vec::new(),
        }
    }
}

impl<T: Clone + PartialEq> History<T> {
    /// An empty history.
    pub fn new() -> Self {
        Self::default()
    }

    /// Remembers `before`, the state just before a change (no step when nothing changed:
    /// pass the state after as `after`).
    pub fn record(&mut self, before: T, after: &T) {
        if before == *after {
            return;
        }
        self.past.push(before);
        if self.past.len() > LIMIT {
            self.past.remove(0);
        }
        self.future.clear();
    }

    /// Goes one step back; `false` when there is nothing to undo.
    pub fn undo(&mut self, current: &mut T) -> bool {
        let Some(previous) = self.past.pop() else {
            return false;
        };
        self.future.push(std::mem::replace(current, previous));
        true
    }

    /// Re-applies an undone step; `false` when there is none.
    pub fn redo(&mut self, current: &mut T) -> bool {
        let Some(next) = self.future.pop() else {
            return false;
        };
        self.past.push(std::mem::replace(current, next));
        true
    }

    /// Whether there is something to undo.
    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    /// Whether there is something to redo.
    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_and_redo_walk_the_steps() {
        let mut history = History::new();
        let mut doc = 1;
        history.record(doc, &2);
        doc = 2;
        history.record(doc, &3);
        doc = 3;
        assert!(history.undo(&mut doc));
        assert_eq!(doc, 2);
        assert!(history.undo(&mut doc));
        assert!(!history.undo(&mut doc));
        assert_eq!(doc, 1);
        assert!(history.redo(&mut doc));
        assert_eq!(doc, 2);
        history.record(doc, &7);
        assert!(!history.can_redo(), "a new change drops the undone steps");
    }

    #[test]
    fn unchanged_states_add_no_step() {
        let mut history = History::new();
        history.record(5, &5);
        assert!(!history.can_undo());
    }
}
