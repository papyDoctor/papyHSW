//! Undo and redo by keeping whole copies of the document.

/// The states a document has rested in.
///
/// The document itself lives elsewhere and is edited freely. Whenever it is at
/// rest (no drag under way, no number half typed) the owner calls
/// [`History::settle`], and a document that differs from the last settled one
/// becomes a step that can be undone. A whole drag is therefore one step.
pub struct History<T> {
    settled: T,
    undo: Vec<T>,
    redo: Vec<T>,
}

impl<T: Clone + PartialEq> History<T> {
    pub fn new(document: &T) -> Self {
        Self {
            settled: document.clone(),
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    pub fn settle(&mut self, document: &T) {
        if *document != self.settled {
            let before = std::mem::replace(&mut self.settled, document.clone());
            self.undo.push(before);
            self.redo.clear();
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self, document: &mut T) {
        self.settle(document);
        if let Some(before) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.settled, before));
            *document = self.settled.clone();
        }
    }

    pub fn redo(&mut self, document: &mut T) {
        self.settle(document);
        if let Some(after) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.settled, after));
            *document = self.settled.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_and_redo_walk_the_settled_states() {
        let mut doc = 1;
        let mut history = History::new(&doc);
        assert!(!history.can_undo() && !history.can_redo());
        for next in [2, 3] {
            doc = next;
            history.settle(&doc);
        }
        history.undo(&mut doc);
        assert_eq!(doc, 2);
        history.undo(&mut doc);
        assert_eq!(doc, 1);
        history.undo(&mut doc);
        assert_eq!(doc, 1, "nothing left to undo");
        history.redo(&mut doc);
        history.redo(&mut doc);
        assert_eq!(doc, 3);
        assert!(history.can_undo() && !history.can_redo());
    }

    #[test]
    fn settling_an_unchanged_document_is_not_a_step() {
        let mut doc = 1;
        let mut history = History::new(&doc);
        history.settle(&doc);
        doc = 2;
        history.settle(&doc);
        history.settle(&doc);
        history.undo(&mut doc);
        assert_eq!(doc, 1);
        assert!(!history.can_undo());
    }

    #[test]
    fn a_change_made_between_settles_is_one_step() {
        let mut doc = 1;
        let mut history = History::new(&doc);
        // A drag: many values, settled only once the button is released.
        for dragged in [5, 6, 7] {
            doc = dragged;
        }
        history.settle(&doc);
        history.undo(&mut doc);
        assert_eq!(doc, 1);
    }

    #[test]
    fn an_edit_after_undo_forgets_the_redo() {
        let mut doc = 1;
        let mut history = History::new(&doc);
        doc = 2;
        history.settle(&doc);
        history.undo(&mut doc);
        doc = 9;
        history.settle(&doc);
        assert!(!history.can_redo());
        history.undo(&mut doc);
        assert_eq!(doc, 1);
    }

    #[test]
    fn undo_keeps_an_unsettled_change_redoable() {
        let mut doc = 1;
        let mut history = History::new(&doc);
        doc = 2;
        history.undo(&mut doc);
        assert_eq!(doc, 1);
        history.redo(&mut doc);
        assert_eq!(doc, 2);
    }
}
