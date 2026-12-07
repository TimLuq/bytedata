use super::byte_queue::QueueCursor;

/// An iterator over chunks of a `ByteQueue` separated by a byte sequence.
///
/// An empty queue yields no items.
/// An empty needle yields the whole queue as a single item.
#[allow(missing_debug_implementations)]
#[derive(Clone)]
pub struct SplitOn<'a, 'b> {
    needle: &'b [u8],
    /// Position of the start of the next item; lazily initialized on the first call to `next`.
    cursor: QueueCursor<'a, 'b>,
    max: usize,
    mode: crate::NeedleSplitMode,
    first: bool,
    done: bool,
}

impl<'a, 'b> SplitOn<'a, 'b> {
    pub(super) const fn new(queue: &'b super::ByteQueue<'a>, needle: &'b [u8], mode: crate::NeedleSplitMode, max: usize) -> Self {
        let done = queue.is_empty();
        let cursor = QueueCursor::new(queue);
        Self {
            needle,
            cursor,
            max,
            mode,
            first: true,
            done,
        }
    }
}

impl<'a> Iterator for SplitOn<'a, '_> {
    type Item = super::ByteQueue<'a>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        let cursor = &mut self.cursor;
        if self.max == 1 || self.needle.is_empty() {
            self.done = true;
            return Some(cursor.rest_queue());
        }
        let offset = if self.first || !matches!(self.mode, crate::NeedleSplitMode::KeepStart) {
            0
        } else {
            self.needle.len()
        };
        let Some(found) = cursor.find(self.needle, offset) else {
            self.done = true;
            return Some(cursor.rest_queue());
        };
        // `found` was searched from `cursor` advanced by `offset`, so `found.abs` already includes it
        let mut len = found.abs - cursor.abs;
        if matches!(self.mode, crate::NeedleSplitMode::KeepEnd) {
            len += self.needle.len();
        }
        let item = cursor.take_queue(len);
        if matches!(self.mode, crate::NeedleSplitMode::Remove) {
            cursor.advance(self.needle.len());
        }
        if self.max != 0 {
            self.max -= 1;
        }
        if matches!(self.mode, crate::NeedleSplitMode::KeepEnd) && cursor.rest.item_len() == 0 {
            self.done = true;
        }
        self.first = false;
        Some(item)
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        if self.done {
            (0, Some(0))
        } else {
            let max = if self.max == 0 { None } else { Some(self.max) };
            (1, max)
        }
    }
}

impl core::iter::FusedIterator for SplitOn<'_, '_> {}

/// An iterator over chunks of a `StringQueue` separated by a str sequence.
#[repr(transparent)]
#[allow(missing_debug_implementations)]
#[derive(Clone)]
pub struct SplitOnStr<'a, 'b> {
    inner: SplitOn<'a, 'b>,
}

impl<'a, 'b> SplitOnStr<'a, 'b> {
    pub(super) const fn new(
        queue: &'b super::StringQueue<'a>,
        needle: &'b str,
        mode: crate::NeedleSplitMode,
        max: usize,
    ) -> Self {
        Self {
            inner: SplitOn::new(queue.as_bytequeue(), needle.as_bytes(), mode, max),
        }
    }
}

impl<'a> Iterator for SplitOnStr<'a, '_> {
    type Item = super::StringQueue<'a>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let n = self.inner.next()?;
        // SAFETY: the haystack and the needle are both valid UTF-8, and the needle is found at its exact byte position.
        // A non-empty valid UTF-8 needle starts with a non-continuation byte and ends with a complete char,
        // so every match (and thus every split point) lies on a char boundary of the haystack.
        // An empty needle never splits.
        Some(unsafe { super::StringQueue::from_bytequeue(n) })
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}
