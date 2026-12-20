//! Shallow syntax walks keep their pending work inline. Deeper walks spill
//! onto the heap without imposing another limit on the language.

pub(crate) struct Stack<T, const N: usize> {
    inline: [T; N],
    used: usize,
    overflow: Vec<T>,
}

impl<T: Copy, const N: usize> Stack<T, N> {
    pub(crate) fn new(first: T) -> Self {
        const { assert!(N > 0) };
        Self {
            inline: [first; N],
            used: 1,
            overflow: Vec::new(),
        }
    }

    pub(crate) fn push(&mut self, item: T) {
        if self.used < N {
            self.inline[self.used] = item;
            self.used += 1;
        } else {
            self.overflow.push(item);
        }
    }

    pub(crate) fn last_mut(&mut self) -> Option<&mut T> {
        self.overflow
            .last_mut()
            .or_else(|| self.inline[..self.used].last_mut())
    }

    pub(crate) fn pop(&mut self) -> Option<T> {
        self.overflow.pop().or_else(|| {
            self.used = self.used.checked_sub(1)?;
            Some(self.inline[self.used])
        })
    }
}
