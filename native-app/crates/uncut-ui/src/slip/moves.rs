//! How far the window went, with its own undo.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Moves {
    /// In the item's frames. 0 is where it was.
    pub offset: f64,
    past: Vec<f64>,
    future: Vec<f64>,
    /// Where a drag or a held key began. All of it is one step.
    from: Option<f64>,
}

impl Moves {
    pub fn has_any(&self) -> bool {
        self.offset != 0.0 || !self.past.is_empty()
    }

    pub fn begin(&mut self) {
        self.from.get_or_insert(self.offset);
    }

    pub fn go(&mut self, offset: f64) {
        if offset == self.offset {
            return;
        }
        if self.from.is_none() {
            self.past.push(self.offset);
            self.future.clear();
        }
        self.offset = offset;
    }

    pub fn end(&mut self) {
        let from = self.from.take().filter(|from| *from != self.offset);
        if let Some(from) = from {
            self.past.push(from);
            self.future.clear();
        }
    }

    pub fn undo(&mut self) {
        self.end();
        if let Some(back) = self.past.pop() {
            self.future.push(self.offset);
            self.offset = back;
        }
    }

    pub fn redo(&mut self) {
        self.end();
        if let Some(ahead) = self.future.pop() {
            self.past.push(self.offset);
            self.offset = ahead;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_is_one_step_however_far_it_went() {
        let mut moves = Moves::default();
        moves.go(1.0);
        moves.begin();
        for offset in [5.0, 9.0, 4.0] {
            moves.go(offset);
        }
        moves.end();
        moves.undo();
        assert_eq!(moves.offset, 1.0);
        moves.undo();
        assert_eq!(moves.offset, 0.0);
        moves.undo();
        assert_eq!(moves.offset, 0.0);
        moves.redo();
        moves.redo();
        assert_eq!(moves.offset, 4.0);
    }

    #[test]
    fn a_new_move_forgets_what_was_undone() {
        let mut moves = Moves::default();
        moves.go(3.0);
        moves.undo();
        moves.go(-2.0);
        moves.redo();
        assert_eq!(moves.offset, -2.0);
    }

    #[test]
    fn a_drag_that_ends_where_it_began_is_no_step() {
        let mut moves = Moves::default();
        moves.begin();
        moves.go(8.0);
        moves.go(0.0);
        moves.end();
        assert!(!moves.has_any());
    }
}
